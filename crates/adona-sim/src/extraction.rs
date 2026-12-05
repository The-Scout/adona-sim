//! Deposits: what is in the ground, and getting it out.
//!
//! A deposit is a finite stock of one commodity at a place. Working it
//! brings up a batch at a steady interval until nothing is left. The stock
//! is real in the same sense as everything else: what comes out is exactly
//! what the deposit loses, and it arrives as goods owned by the operator at
//! that place, stamped with the deposit they came from.
//!
//! How fast a deposit can be worked is a property of the deposit, supplied
//! as data, not something the operator chooses.
//!
//! This is also the first process built on the agenda, and the pattern for
//! the rest: the works book one wake for their next batch, do their work
//! when it comes, and book the next. A world with a thousand idle deposits
//! pays nothing for them.

use crate::agenda::WakeKey;
use crate::catalog::Grade;
use crate::check::{Rule, Violation};
use crate::events::EventKind;
use crate::ids::*;
use crate::things::{Body, Holder, Origin};
use crate::time::Span;
use crate::world::{Wake, World};
use crate::SimError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DepositSpec {
    pub place: PlaceId,
    pub commodity: CommodityId,
    pub grade: Grade,
    /// How much is in the ground at the start.
    pub quantity: u64,
    /// How much one cycle of work brings up.
    pub batch: u64,
    /// How long one cycle takes.
    pub every: Span,
}

/// Active extraction: who is working the deposit and when the next batch
/// comes up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Works {
    pub operator: ActorId,
    pub wake: WakeKey,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deposit {
    pub id: DepositId,
    pub place: PlaceId,
    pub commodity: CommodityId,
    pub grade: Grade,
    /// How much was in the ground when the scenario began.
    pub initial: u64,
    /// How much is still in the ground.
    pub remaining: u64,
    pub batch: u64,
    pub every: Span,
    pub works: Option<Works>,
}

impl World {
    pub(crate) fn add_deposit(&mut self, spec: DepositSpec) -> Result<DepositId, SimError> {
        self.place(spec.place)?;
        self.catalog.commodity(spec.commodity)?;
        if spec.quantity == 0 || spec.batch == 0 {
            return Err(SimError::InvalidDefinition(
                "a deposit needs a quantity and a batch size",
            ));
        }
        if spec.every.is_zero() {
            return Err(SimError::InvalidDefinition(
                "a deposit's work cycle must take time",
            ));
        }
        let id = DepositId(self.ids.take()?);
        self.deposits.insert(
            id,
            Deposit {
                id,
                place: spec.place,
                commodity: spec.commodity,
                grade: spec.grade,
                initial: spec.quantity,
                remaining: spec.quantity,
                batch: spec.batch,
                every: spec.every,
                works: None,
            },
        );
        Ok(id)
    }

    pub(crate) fn start_works(
        &mut self,
        deposit: DepositId,
        operator: ActorId,
    ) -> Result<(), SimError> {
        self.actor(operator)?;
        let record = self.deposit(deposit)?;
        if record.works.is_some() {
            return Err(SimError::AlreadyWorked(deposit));
        }
        if record.remaining == 0 {
            return Err(SimError::Exhausted(deposit));
        }
        let wake = self.book(record.every, Wake::Works(deposit))?;
        if let Some(record) = self.deposits.get_mut(&deposit) {
            record.works = Some(Works { operator, wake });
        }
        self.emit(EventKind::WorksStarted { deposit, operator });
        Ok(())
    }

    pub(crate) fn stop_works(&mut self, deposit: DepositId) -> Result<(), SimError> {
        let Some(works) = self.deposit(deposit)?.works else {
            return Err(SimError::NotWorked(deposit));
        };
        self.agenda.cancel(works.wake);
        if let Some(record) = self.deposits.get_mut(&deposit) {
            record.works = None;
        }
        self.emit(EventKind::WorksStopped {
            deposit,
            operator: works.operator,
        });
        Ok(())
    }

    /// One cycle of work: bring up a batch, then book the next cycle or shut
    /// down if the ground is empty.
    pub(crate) fn run_works(&mut self, deposit: DepositId, key: WakeKey) -> Result<(), SimError> {
        let record = self.deposit(deposit)?;
        let works = match record.works {
            Some(works) if works.wake == key => works,
            // Stopping the works cancels their wake, so a wake that arrives
            // for works that are gone or rebooked means the agenda and the
            // deposit disagree.
            _ => {
                return Err(SimError::Broken(vec![Violation::new(
                    Rule::AgendaMatchesProcesses,
                    format!("a wake ran for {deposit}, which was not waiting for it"),
                )]))
            }
        };
        let quantity = record.batch.min(record.remaining);
        // `quantity <= remaining` by the line above.
        let left = record.remaining - quantity;
        let (place, commodity, grade, every) =
            (record.place, record.commodity, record.grade, record.every);

        let added = self.put(
            works.operator,
            Holder::Place(place),
            Origin::Extracted { deposit },
            Body::Bulk {
                commodity,
                quantity,
                grade,
            },
        )?;
        self.emit(EventKind::Extracted {
            deposit,
            into: added.thing,
            quantity,
        });

        let next = if left > 0 {
            Some(self.book(every, Wake::Works(deposit))?)
        } else {
            None
        };
        if let Some(record) = self.deposits.get_mut(&deposit) {
            record.remaining = left;
            record.works = next.map(|wake| Works {
                operator: works.operator,
                wake,
            });
        }
        if left == 0 {
            self.emit(EventKind::DepositExhausted { deposit });
            self.emit(EventKind::WorksStopped {
                deposit,
                operator: works.operator,
            });
        }
        Ok(())
    }

    pub(crate) fn find_extraction_violations(&self, out: &mut Vec<Violation>) {
        // One pass over things to total what is in play from each deposit,
        // rather than a scan of all things per deposit.
        let mut in_play: BTreeMap<DepositId, u128> = BTreeMap::new();
        for thing in self.things.iter() {
            if let Origin::Extracted { deposit } = thing.origin {
                // u128 cannot overflow summing u64 quantities.
                *in_play.entry(deposit).or_default() += u128::from(thing.quantity());
                if !self.deposits.contains_key(&deposit) {
                    out.push(Violation::new(
                        Rule::ReferencesResolve,
                        format!("{} came from unknown {deposit}", thing.id),
                    ));
                }
            }
        }

        let mut waiting: BTreeMap<WakeKey, DepositId> = BTreeMap::new();
        for deposit in self.deposits.values() {
            if !self.places.contains_key(&deposit.place) {
                out.push(Violation::new(
                    Rule::ReferencesResolve,
                    format!("{} is at unknown {}", deposit.id, deposit.place),
                ));
            }
            if deposit.remaining > deposit.initial {
                out.push(Violation::new(
                    Rule::DepositsOnlyShrink,
                    format!("{} holds more than it started with", deposit.id),
                ));
            }
            let brought_up = u128::from(deposit.initial.saturating_sub(deposit.remaining));
            let existing = in_play.get(&deposit.id).copied().unwrap_or(0);
            if existing > brought_up {
                out.push(Violation::new(
                    Rule::DepositsOnlyShrink,
                    format!(
                        "{existing} units from {} exist but only {brought_up} left the ground",
                        deposit.id
                    ),
                ));
            }
            if let Some(works) = deposit.works {
                if deposit.remaining == 0 {
                    out.push(Violation::new(
                        Rule::AgendaMatchesProcesses,
                        format!("{} is exhausted but still worked", deposit.id),
                    ));
                }
                if !self.actors.contains_key(&works.operator) {
                    out.push(Violation::new(
                        Rule::ReferencesResolve,
                        format!("{} is worked by unknown {}", deposit.id, works.operator),
                    ));
                }
                waiting.insert(works.wake, deposit.id);
            }
        }

        for (key, wake) in self.agenda.iter() {
            let Wake::Works(deposit) = *wake;
            if waiting.remove(&key) != Some(deposit) {
                out.push(Violation::new(
                    Rule::AgendaMatchesProcesses,
                    format!("a wake is booked for {deposit}, which is not waiting for it"),
                ));
            }
        }
        for deposit in waiting.values() {
            out.push(Violation::new(
                Rule::AgendaMatchesProcesses,
                format!("{deposit} is waiting for a wake that is not booked"),
            ));
        }
    }
}
