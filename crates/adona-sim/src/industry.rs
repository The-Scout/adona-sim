//! Industry: facilities turning real inputs into real outputs.
//!
//! A mine, a refinery and a factory are the same thing here: an object at
//! a place whose design gives it the capacity to work by some method. Give
//! it a job and it runs a recipe. Each run
//!
//! - uses up its inputs, which must be the operator's own goods at the
//!   facility's place, or come out of the ground there;
//! - keeps workers from that place's people busy for as long as it takes;
//! - pays those workers' wages, from the operator to the households of the
//!   place, before the work starts;
//! - and when its time is up, leaves what it made at the place.
//!
//! Nothing appears from nowhere and nothing is free. A run that cannot be
//! supplied, staffed or paid for does not start.
//!
//! Only whoever controls a place may take anything out of its ground.
//! Ground that is nobody's becomes the operator's when a run starts on
//! it, where the world's rules let ground change hands at all: the first
//! to build has it, as the first to hold it would.
//!
//! A job repeats without further orders: when a run finishes, the next one
//! starts at once if everything it needs is there. When something is
//! missing the job ends and says what was missing. It does not wait and
//! look again, because a waiting job would have to keep asking, and a
//! world of idle factories should cost nothing. Whoever supplies the
//! facility gives the order again.
//!
//! Like every process, a job has exactly one wake booked: the end of the
//! run in progress.

use crate::agenda::WakeKey;
use crate::catalog::{Grade, GradeRule, Input, Output, RecipeSpec};
use crate::check::{Rule, Violation};
use crate::events::{Ending, EventKind, Reason};
use crate::ids::*;
use crate::ledger::Money;
use crate::things::{Body, Holder, Origin};
use crate::time::{SimTime, Span};
use crate::world::{Wake, World};
use crate::SimError;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// How long a job goes on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Repeat {
    /// This many runs, then stop.
    Times(u32),
    /// Run after run for as long as each can be supplied, staffed and paid.
    WhileSupplied,
}

/// What a run needed and did not have.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shortage {
    /// The operator does not have enough of the recipe's numbered input,
    /// of a good enough grade, at the facility's place.
    Input { input: u16 },
    /// There is not enough in the ground here for the numbered input.
    Ground { input: u16 },
    /// The operator does not control the place and so may not dig there.
    NotInControl,
    /// The place does not have this many workers free.
    Workers { needed: u64, free: u64 },
    /// The operator cannot pay the wages.
    Wages { needed: Money, held: Money },
    /// The facility no longer has a line free for the method, because
    /// tooling was taken off while the last run was going.
    Capacity,
}

impl std::fmt::Display for Shortage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Shortage::Input { input } => write!(f, "not enough of input {input} is at hand"),
            Shortage::Ground { input } => {
                write!(f, "not enough is left in the ground for input {input}")
            }
            Shortage::NotInControl => write!(f, "the operator does not control the place"),
            Shortage::Workers { needed, free } => {
                write!(f, "{needed} workers are needed and {free} are free")
            }
            Shortage::Wages { needed, held } => {
                write!(f, "wages of {needed} are due and only {held} is held")
            }
            Shortage::Capacity => write!(f, "the facility has no line free"),
        }
    }
}

/// Why a job is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum JobEnd {
    /// It did every run it was asked for.
    Completed,
    /// Its operator ordered it stopped.
    Stopped,
    /// The next run could not start.
    Stalled(Shortage),
    /// The facility was lost with a run in progress. What that run had
    /// used up is gone.
    Aborted,
}

/// The run a job has in progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub started: SimTime,
    /// When it finishes.
    pub wake: WakeKey,
    /// Workers it is keeping busy.
    pub workers: u64,
    /// The grade of what it will make, settled by what went in.
    pub grade: Grade,
    /// The one deposit everything it used came from, when it did nothing
    /// but dig. Its output of that deposit's commodity keeps the stamp.
    pub dug_from: Option<DepositId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Job {
    pub id: JobId,
    pub facility: ThingId,
    pub recipe: RecipeId,
    pub operator: ActorId,
    pub place: PlaceId,
    /// Runs still to start after the one in progress. `None` means as many
    /// as can be supplied.
    pub more: Option<u32>,
    /// Set when the operator has ordered the job stopped; the run in
    /// progress is paid for and finishes.
    pub stopping: bool,
    pub run: Run,
}

/// Everything one run will take, worked out before anything is taken.
struct Plan {
    /// Goods and objects to use up; `None` for a whole record.
    takes: Vec<(ThingId, Option<u64>)>,
    draws: Vec<(DepositId, u64)>,
    grade: Grade,
    dug_from: Option<DepositId>,
    workers: u64,
    /// The wage bill, and the account it is paid into.
    wages: Option<(Money, AccountId)>,
}

/// What `workers` are owed for working `takes`, at `wage` a day each. Part
/// days are paid in proportion and rounded up, so work is never had for
/// nothing by being short.
fn wage_bill(
    workers: u64,
    wage: Money,
    takes: Span,
    seconds_per_day: u64,
) -> Result<Money, SimError> {
    let wage = u128::try_from(wage.0).map_err(|_| SimError::Overflow)?;
    let total = u128::from(workers)
        .checked_mul(wage)
        .and_then(|sum| sum.checked_mul(u128::from(takes.0)))
        .ok_or(SimError::Overflow)?;
    // `seconds_per_day` is non-zero: a calendar cannot be built otherwise.
    let per_day = u128::from(seconds_per_day);
    let bill = total.div_ceil(per_day);
    i64::try_from(bill)
        .map(Money)
        .map_err(|_| SimError::Overflow)
}

impl World {
    pub fn job(&self, id: JobId) -> Result<&Job, SimError> {
        self.jobs.get(&id).ok_or(SimError::UnknownJob(id))
    }

    pub fn jobs(&self) -> impl Iterator<Item = &Job> {
        self.jobs.values()
    }

    /// The jobs a facility has going.
    pub fn jobs_at(&self, facility: ThingId) -> impl Iterator<Item = &Job> {
        self.jobs_at
            .get(&facility)
            .into_iter()
            .flatten()
            .filter_map(|id| self.jobs.get(id))
    }

    /// True while a thing has a job going. A facility at work stays where
    /// it is and whose it is until its jobs are over.
    pub fn is_busy(&self, thing: ThingId) -> bool {
        self.jobs_at.contains_key(&thing)
    }

    /// How many runs by `method` a thing can have going at once: what its
    /// own design gives it plus what the parts fitted to it lend.
    pub fn capacity(&self, thing: ThingId, method: MethodId) -> Result<u32, SimError> {
        let lines_of = |body: Body| -> Result<u32, SimError> {
            let Body::Serial { design, .. } = body else {
                return Ok(0);
            };
            Ok(self
                .catalog
                .design(design)?
                .spec
                .capacity
                .get(&method)
                .copied()
                .unwrap_or(0))
        };
        let mut lines = lines_of(self.things.get(thing)?.body)?;
        for part in self.things.parts(thing) {
            lines = lines.saturating_add(lines_of(part.body)?);
        }
        Ok(lines)
    }

    /// How many of a facility's jobs are working by `method`.
    fn lines_in_use(&self, facility: ThingId, method: MethodId) -> Result<u32, SimError> {
        let mut in_use: u32 = 0;
        for job in self.jobs_at(facility) {
            if self.catalog.recipe(job.recipe)?.spec.method == method {
                in_use = in_use.saturating_add(1);
            }
        }
        Ok(in_use)
    }

    /// Works out what one run of `recipe` at `facility` would take, without
    /// taking it. The outer error is something wrong with the world or the
    /// request; the inner one is an ordinary shortage.
    fn plan_run(
        &self,
        operator: ActorId,
        facility: ThingId,
        place: PlaceId,
        recipe: &RecipeSpec,
    ) -> Result<Result<Plan, Shortage>, SimError> {
        let shelf = Holder::Place(place);
        // What earlier inputs of this same run have already claimed.
        let mut claimed_goods: BTreeMap<ThingId, u64> = BTreeMap::new();
        let mut claimed_objects: BTreeSet<ThingId> = BTreeSet::new();
        let mut claimed_ground: BTreeMap<DepositId, u64> = BTreeMap::new();
        let mut lowest: Option<Grade> = None;
        let mut note_grade = |grade: Grade| {
            lowest = Some(lowest.map_or(grade, |seen: Grade| seen.min(grade)));
        };

        for (index, input) in recipe.inputs.iter().enumerate() {
            // A recipe's inputs were counted into a u16 when it was defined.
            let number = u16::try_from(index).map_err(|_| SimError::Overflow)?;
            match *input {
                Input::Goods {
                    commodity,
                    at_least,
                    quantity,
                } => {
                    let mut needed = quantity;
                    // Lowest grade first, so the good stuff is kept for
                    // work that needs it.
                    for pile in self.things.piles(shelf, operator, commodity) {
                        if needed == 0 {
                            break;
                        }
                        let Body::Bulk { grade, .. } = pile.body else {
                            continue;
                        };
                        if grade < at_least {
                            continue;
                        }
                        let already = claimed_goods.get(&pile.id).copied().unwrap_or(0);
                        let take = pile.quantity().saturating_sub(already).min(needed);
                        if take == 0 {
                            continue;
                        }
                        claimed_goods.insert(pile.id, already.saturating_add(take));
                        // `take <= needed` by the `min` above.
                        needed -= take;
                        note_grade(grade);
                    }
                    if needed > 0 {
                        return Ok(Err(Shortage::Input { input: number }));
                    }
                }
                Input::Object { design, at_least } => {
                    // The oldest that will do. The facility never eats
                    // itself, and nothing is taken that is at work or has
                    // parts or cargo that would vanish with it.
                    let found = self
                        .things
                        .serials(shelf, operator, design)
                        .find(|candidate| {
                            let good_enough = matches!(
                                candidate.body,
                                Body::Serial { grade, .. } if grade >= at_least
                            );
                            good_enough
                                && candidate.id != facility
                                && !claimed_objects.contains(&candidate.id)
                                && !self.is_busy(candidate.id)
                                && !self.things.has_dependents(candidate.id)
                        });
                    let Some(object) = found else {
                        return Ok(Err(Shortage::Input { input: number }));
                    };
                    claimed_objects.insert(object.id);
                    if let Body::Serial { grade, .. } = object.body {
                        note_grade(grade);
                    }
                }
                Input::Ground {
                    commodity,
                    quantity,
                } => {
                    // Ground the run itself would make the operator's
                    // counts as the operator's for planning it.
                    if self.place(place)?.controller != Some(operator) && !self.can_settle(place)? {
                        return Ok(Err(Shortage::NotInControl));
                    }
                    let mut needed = quantity;
                    for deposit in self.deposits_at(place) {
                        if needed == 0 {
                            break;
                        }
                        if deposit.commodity != commodity {
                            continue;
                        }
                        let already = claimed_ground.get(&deposit.id).copied().unwrap_or(0);
                        let take = deposit.remaining.saturating_sub(already).min(needed);
                        if take == 0 {
                            continue;
                        }
                        claimed_ground.insert(deposit.id, already.saturating_add(take));
                        // `take <= needed` by the `min` above.
                        needed -= take;
                        note_grade(deposit.grade);
                    }
                    if needed > 0 {
                        return Ok(Err(Shortage::Ground { input: number }));
                    }
                }
            }
        }

        let grade = match recipe.grade {
            GradeRule::Fixed(grade) => grade,
            // A recipe that takes its grade from its inputs has at least
            // one, or it could not have been defined.
            GradeRule::LowestInput => lowest.ok_or(SimError::InvalidDefinition(
                "a recipe with no inputs has no input grade to take",
            ))?,
        };

        let wages = if recipe.workers == 0 {
            None
        } else {
            let Some(people) = self.place(place)?.people else {
                return Ok(Err(Shortage::Workers {
                    needed: recipe.workers,
                    free: 0,
                }));
            };
            if people.free() < recipe.workers {
                return Ok(Err(Shortage::Workers {
                    needed: recipe.workers,
                    free: people.free(),
                }));
            }
            let bill = wage_bill(
                recipe.workers,
                people.wage,
                recipe.takes,
                self.calendar.seconds_per_day(),
            )?;
            let from = self.actor(operator)?.treasury;
            let to = self.actor(people.households)?.treasury;
            // Nothing moves when the bill is nothing, or when the people
            // of the place are working for themselves.
            if bill.is_positive() && from != to {
                if self.ledger.account(from)?.currency != self.ledger.account(to)?.currency {
                    return Err(SimError::CurrencyMismatch);
                }
                let held = self.ledger.balance(from)?;
                if held < bill {
                    return Ok(Err(Shortage::Wages { needed: bill, held }));
                }
                Some((bill, to))
            } else {
                None
            }
        };

        let dug_from = match (
            claimed_goods.is_empty() && claimed_objects.is_empty(),
            claimed_ground.len(),
        ) {
            (true, 1) => claimed_ground.keys().next().copied(),
            _ => None,
        };
        let takes = claimed_goods
            .into_iter()
            .map(|(pile, quantity)| (pile, Some(quantity)))
            .chain(claimed_objects.into_iter().map(|object| (object, None)))
            .collect();
        Ok(Ok(Plan {
            takes,
            draws: claimed_ground.into_iter().collect(),
            grade,
            dug_from,
            workers: recipe.workers,
            wages,
        }))
    }

    /// Takes what a planned run needs and books its end.
    fn begin_run(
        &mut self,
        job: JobId,
        operator: ActorId,
        place: PlaceId,
        takes: Span,
        plan: Plan,
    ) -> Result<Run, SimError> {
        // Works set to work on ground that is nobody's make it their
        // operator's. Done first, so that the run digs, hires and pays
        // on ground that already is.
        if self.can_settle(place)? {
            self.take_place(place, operator)?;
        }
        for (thing, quantity) in plan.takes {
            self.remove(thing, quantity, Ending::Consumed { job })?;
        }
        for (deposit, quantity) in plan.draws {
            self.draw(deposit, quantity, job)?;
        }
        if plan.workers > 0 {
            let people = self
                .places
                .get_mut(&place)
                .and_then(|record| record.people.as_mut())
                .ok_or(SimError::UnknownPlace(place))?;
            people.employed = people
                .employed
                .checked_add(plan.workers)
                .ok_or(SimError::Overflow)?;
        }
        if let Some((bill, to)) = plan.wages {
            let from = self.actor(operator)?.treasury;
            self.pay(from, to, bill, Reason::Wages { job })?;
            // Whoever controls the place takes its share of what the
            // people were just paid.
            let share = self.place(place)?.taxes.on_wages;
            self.levy(place, to, bill, share)?;
        }
        let wake = self.book(takes, Wake::Job(job))?;
        Ok(Run {
            started: self.now,
            wake,
            workers: plan.workers,
            grade: plan.grade,
            dug_from: plan.dug_from,
        })
    }

    /// Sends a run's workers home.
    fn release_workers(&mut self, place: PlaceId, workers: u64) -> Result<(), SimError> {
        if workers == 0 {
            return Ok(());
        }
        let people = self
            .places
            .get_mut(&place)
            .and_then(|record| record.people.as_mut())
            .ok_or(SimError::UnknownPlace(place))?;
        people.employed = people
            .employed
            .checked_sub(workers)
            .ok_or(SimError::Overflow)?;
        Ok(())
    }

    /// Gives a facility a job and starts its first run. The facility must
    /// stand directly at a place; `operator` is taken to own it.
    pub(crate) fn start_job(
        &mut self,
        operator: ActorId,
        facility: ThingId,
        recipe: RecipeId,
        repeat: Repeat,
    ) -> Result<JobId, SimError> {
        let more = match repeat {
            Repeat::Times(0) => return Err(SimError::NothingToDo),
            Repeat::Times(runs) => Some(runs - 1),
            Repeat::WhileSupplied => None,
        };
        let record = *self.things.get(facility)?;
        let Holder::Place(place) = record.holder else {
            return Err(SimError::NotAtAPlace);
        };
        // The clone ends the borrow of the catalog so the world can be
        // changed below; a recipe is a few short lists.
        let spec = self.catalog.recipe(recipe)?.spec.clone();
        if self.lines_in_use(facility, spec.method)? >= self.capacity(facility, spec.method)? {
            return Err(SimError::NoCapacity {
                facility,
                method: spec.method,
            });
        }
        let plan = match self.plan_run(operator, facility, place, &spec)? {
            Ok(plan) => plan,
            Err(Shortage::NotInControl) => {
                return Err(SimError::NotController {
                    actor: operator,
                    place,
                })
            }
            Err(shortage) => return Err(SimError::CannotRun { recipe, shortage }),
        };

        let id = JobId(self.ids.take()?);
        let run = self.begin_run(id, operator, place, spec.takes, plan)?;
        self.jobs.insert(
            id,
            Job {
                id,
                facility,
                recipe,
                operator,
                place,
                more,
                stopping: false,
                run,
            },
        );
        self.jobs_at.entry(facility).or_default().insert(id);
        self.emit(EventKind::JobStarted {
            job: id,
            facility,
            recipe,
            operator,
            place,
        });
        Ok(id)
    }

    /// Orders a job to stop. The run in progress has been supplied and paid
    /// for, so it finishes; no further run starts.
    pub(crate) fn stop_job(&mut self, job: JobId) -> Result<(), SimError> {
        let record = self.jobs.get_mut(&job).ok_or(SimError::UnknownJob(job))?;
        if record.stopping {
            return Err(SimError::NothingToDo);
        }
        record.stopping = true;
        self.emit(EventKind::JobStopping { job });
        Ok(())
    }

    /// Ends every job a facility has going, losing the runs in progress.
    /// For when the facility itself is about to be lost.
    pub(crate) fn abort_jobs_at(&mut self, facility: ThingId) -> Result<(), SimError> {
        let Some(jobs) = self.jobs_at.remove(&facility) else {
            return Ok(());
        };
        for id in jobs {
            let Some(job) = self.jobs.remove(&id) else {
                continue;
            };
            self.agenda.cancel(job.run.wake);
            self.release_workers(job.place, job.run.workers)?;
            self.emit(EventKind::JobEnded {
                job: id,
                facility,
                why: JobEnd::Aborted,
            });
        }
        Ok(())
    }

    fn end_job(&mut self, job: &Job, why: JobEnd) {
        self.jobs.remove(&job.id);
        if let Some(jobs) = self.jobs_at.get_mut(&job.facility) {
            jobs.remove(&job.id);
            if jobs.is_empty() {
                self.jobs_at.remove(&job.facility);
            }
        }
        self.emit(EventKind::JobEnded {
            job: job.id,
            facility: job.facility,
            why,
        });
    }

    /// A run's time is up: what it made appears, its workers go home, and
    /// the next run starts if there is to be one and it can.
    pub(crate) fn finish_run(&mut self, id: JobId, key: WakeKey) -> Result<(), SimError> {
        let job = match self.jobs.get(&id) {
            Some(job) if job.run.wake == key => *job,
            // Ending a job cancels its wake, so a wake that arrives for a
            // job that is gone or rebooked means the agenda and the jobs
            // disagree.
            _ => {
                return Err(SimError::Broken(vec![Violation::new(
                    Rule::AgendaMatchesProcesses,
                    format!("a wake ran for {id}, which was not waiting for it"),
                )]))
            }
        };
        // Same reason for the clone as in `start_job`.
        let spec = self.catalog.recipe(job.recipe)?.spec.clone();

        for output in &spec.outputs {
            let (body, quantity, origin) = match *output {
                Output::Goods {
                    commodity,
                    quantity,
                } => {
                    let body = Body::Bulk {
                        commodity,
                        quantity,
                        grade: job.run.grade,
                    };
                    // What was only dug keeps the stamp of where it was
                    // dug; anything worked on is the facility's make.
                    let origin = match job.run.dug_from {
                        Some(deposit) if self.deposit(deposit)?.commodity == commodity => {
                            Origin::Extracted { deposit }
                        }
                        _ => Origin::Made {
                            maker: job.facility,
                        },
                    };
                    (body, quantity, origin)
                }
                Output::Object { design } => {
                    let body = Body::Serial {
                        design,
                        grade: job.run.grade,
                    };
                    let origin = Origin::Made {
                        maker: job.facility,
                    };
                    (body, 1, origin)
                }
            };
            let added = self.put(job.operator, Holder::Place(job.place), origin, body)?;
            self.emit(EventKind::Made {
                job: id,
                into: added.thing,
                quantity,
            });
        }
        self.release_workers(job.place, job.run.workers)?;

        if job.stopping {
            self.end_job(&job, JobEnd::Stopped);
            return Ok(());
        }
        if job.more == Some(0) {
            self.end_job(&job, JobEnd::Completed);
            return Ok(());
        }
        // This job still holds its line, so capacity is short only if
        // tooling came off while the run was going.
        if self.lines_in_use(job.facility, spec.method)?
            > self.capacity(job.facility, spec.method)?
        {
            self.end_job(&job, JobEnd::Stalled(Shortage::Capacity));
            return Ok(());
        }
        match self.plan_run(job.operator, job.facility, job.place, &spec)? {
            Ok(plan) => {
                let run = self.begin_run(id, job.operator, job.place, spec.takes, plan)?;
                if let Some(record) = self.jobs.get_mut(&id) {
                    record.run = run;
                    // `more` is not `Some(0)`: that case returned above.
                    record.more = job.more.map(|runs| runs.saturating_sub(1));
                }
            }
            Err(shortage) => self.end_job(&job, JobEnd::Stalled(shortage)),
        }
        Ok(())
    }

    pub(crate) fn find_industry_violations(
        &self,
        out: &mut Vec<Violation>,
        waiting: &mut BTreeMap<WakeKey, Wake>,
    ) {
        // Totalled in one pass over the jobs, then compared place by place.
        let mut at_work: BTreeMap<PlaceId, u128> = BTreeMap::new();
        for job in self.jobs.values() {
            waiting.insert(job.run.wake, Wake::Job(job.id));
            // u128 cannot overflow summing u64 counts.
            *at_work.entry(job.place).or_default() += u128::from(job.run.workers);

            let standing = self.things.get(job.facility).ok().is_some_and(|facility| {
                matches!(facility.body, Body::Serial { .. })
                    && facility.holder == Holder::Place(job.place)
                    && facility.owner == job.operator
            });
            if !standing {
                out.push(Violation::new(
                    Rule::JobsAreWellFormed,
                    format!(
                        "{} is not run by its operator's own facility at its place",
                        job.id
                    ),
                ));
            }
            if self.catalog.recipe(job.recipe).is_err() {
                out.push(Violation::new(
                    Rule::ReferencesResolve,
                    format!("{} runs unknown {}", job.id, job.recipe),
                ));
            }
            if !self.actors.contains_key(&job.operator) {
                out.push(Violation::new(
                    Rule::ReferencesResolve,
                    format!("{} is run by unknown {}", job.id, job.operator),
                ));
            }
            if let Some(deposit) = job.run.dug_from {
                if !self.deposits.contains_key(&deposit) {
                    out.push(Violation::new(
                        Rule::ReferencesResolve,
                        format!("{} dug from unknown {deposit}", job.id),
                    ));
                }
            }
            let listed = self
                .jobs_at
                .get(&job.facility)
                .is_some_and(|jobs| jobs.contains(&job.id));
            if !listed {
                out.push(Violation::new(
                    Rule::IndexesAgree,
                    format!("{} is missing from the list of its facility", job.id),
                ));
            }
        }
        for (facility, jobs) in &self.jobs_at {
            if jobs.is_empty() {
                out.push(Violation::new(
                    Rule::IndexesAgree,
                    format!("{facility} has an empty list of jobs"),
                ));
            }
            for id in jobs {
                if self.jobs.get(id).map(|job| job.facility) != Some(*facility) {
                    out.push(Violation::new(
                        Rule::IndexesAgree,
                        format!("{id} is listed at {facility} but does not run there"),
                    ));
                }
            }
        }

        for place in self.places.values() {
            let working = at_work.remove(&place.id).unwrap_or(0);
            match place.people {
                Some(people) => {
                    if !self.actors.contains_key(&people.households) {
                        out.push(Violation::new(
                            Rule::ReferencesResolve,
                            format!("{} has unknown households", place.id),
                        ));
                    }
                    if people.employed > people.workers || u128::from(people.employed) != working {
                        out.push(Violation::new(
                            Rule::PeopleAreAccountedFor,
                            format!(
                                "{} counts {} of {} workers employed, and its jobs employ {working}",
                                place.id, people.employed, people.workers
                            ),
                        ));
                    }
                }
                None if working > 0 => out.push(Violation::new(
                    Rule::PeopleAreAccountedFor,
                    format!(
                        "{working} workers are employed at {}, where nobody lives",
                        place.id
                    ),
                )),
                None => {}
            }
        }
        for place in at_work.keys() {
            out.push(Violation::new(
                Rule::ReferencesResolve,
                format!("jobs run at unknown {place}"),
            ));
        }
    }
}
