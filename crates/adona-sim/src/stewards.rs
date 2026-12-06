//! Stewards: standing instructions an actor leaves at a place.
//!
//! Nobody who runs a firm or a state gives every order by hand. An actor
//! can leave a steward at a place with a short list of duties: keep these
//! works going, sell what they make, keep them supplied. The steward
//! looks things over at a set interval and does what the duties call for.
//!
//! A steward has no powers of its own. Each thing it does is something
//! its actor could have ordered at that moment, done through the same
//! mechanics under the same rules: it sells only the actor's goods, bids
//! only with the actor's money, and can start only works the actor owns
//! and can supply, staff and pay for. When a duty cannot be carried out
//! the steward leaves it for the next review; it never bends a rule to
//! get it done.
//!
//! What it decides is deliberately simple, because prices are not written
//! anywhere in this world and a steward is not the place to start:
//!
//! - It **sells** to whoever is bidding, for what they bid, and leaves
//!   nothing standing on a stall. What the bids will not take is kept.
//! - It **buys** by keeping one bid standing for what it lacks, putting a
//!   set share of the actor's treasury behind it. The more it lacks, the
//!   less it can offer for each unit.
//! - It **makes** to stock: works run until enough of what they make is
//!   on hand, and start again when it has run down.
//!
//! Whoever wants cleverer management, a player or a faction's planning,
//! changes the instructions. The steward is the hands, not the head.

use crate::agenda::WakeKey;
use crate::catalog::{Grade, Output};
use crate::check::{Rule, Violation};
use crate::events::EventKind;
use crate::ids::*;
use crate::industry::{Repeat, Shortage};
use crate::ledger::{Money, Share};
use crate::limits::Resource;
use crate::market::{Closing, Side, Terms, Ware};
use crate::things::{Body, Holder};
use crate::time::Span;
use crate::world::{Wake, World};
use crate::SimError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One standing instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Duty {
    /// Sell to whoever is bidding here: all the actor has loose at the
    /// place of this commodity beyond `keep` units, for no less than
    /// `floor` a unit.
    Sell {
        commodity: CommodityId,
        #[serde(default)]
        keep: u64,
        floor: Money,
    },
    /// Keep `upto` units of this commodity on hand at the place, by
    /// bidding for whatever is lacking with up to `spends` of the
    /// actor's treasury.
    Buy {
        commodity: CommodityId,
        /// The lowest grade that will do.
        #[serde(default)]
        at_least: Grade,
        upto: u64,
        spends: Share,
        /// The most to bid for a unit, however much there is to spend.
        /// Without one, a rich actor short of a little bids a fortune
        /// for it.
        #[serde(default)]
        at_most: Option<Money>,
    },
    /// Keep the facility running the recipe until the actor has `upto`
    /// of the first thing the recipe makes loose at the place, and start
    /// it again once no more than `from` is left.
    Make {
        facility: ThingId,
        recipe: RecipeId,
        upto: u64,
        #[serde(default)]
        from: u64,
    },
}

/// A duty and what the steward remembers about carrying it out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    pub duty: Duty,
    /// The bid a buying duty left standing at the last review. It may
    /// have been filled since, in which case it no longer exists.
    pub bid: Option<OrderId>,
    /// Why a making duty could not get its works going at the last
    /// review, if it could not.
    pub idle: Option<Shortage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Steward {
    pub id: StewardId,
    pub actor: ActorId,
    pub place: PlaceId,
    /// How long from one review to the next.
    pub every: Span,
    /// The duties in the order they are seen to. Selling before buying
    /// before making lets one review's takings pay for its supplies and
    /// its wages.
    pub tasks: Vec<Task>,
    /// The wake booked for the next review.
    pub wake: WakeKey,
}

impl World {
    pub fn steward(&self, id: StewardId) -> Result<&Steward, SimError> {
        self.stewards.get(&id).ok_or(SimError::UnknownSteward(id))
    }

    pub fn stewards(&self) -> impl Iterator<Item = &Steward> {
        self.stewards.values()
    }

    /// The steward an actor has at a place, if it has left one there.
    pub fn steward_at(&self, actor: ActorId, place: PlaceId) -> Option<&Steward> {
        let id = self.stewards_by.get(&(actor, place))?;
        self.stewards.get(id)
    }

    /// Refuses a duty that could never be carried out as written.
    fn vet_duty(&self, actor: ActorId, place: PlaceId, duty: &Duty) -> Result<(), SimError> {
        match *duty {
            Duty::Sell {
                commodity, floor, ..
            } => {
                self.catalog.commodity(commodity)?;
                if !floor.is_positive() {
                    return Err(SimError::NoPrice);
                }
            }
            Duty::Buy {
                commodity,
                upto,
                spends,
                at_most,
                ..
            } => {
                self.catalog.commodity(commodity)?;
                if at_most.is_some_and(|most| !most.is_positive()) {
                    return Err(SimError::NoPrice);
                }
                if upto == 0 {
                    return Err(SimError::InvalidDefinition(
                        "a buying duty must say how much to keep on hand",
                    ));
                }
                if !spends.is_valid() || spends == Share::NONE {
                    return Err(SimError::InvalidDefinition(
                        "a buying duty must put some share of the treasury behind it, \
                         and no more than all of it",
                    ));
                }
            }
            Duty::Make {
                facility,
                recipe,
                upto,
                from,
            } => {
                let record = self.things.get(facility)?;
                if record.owner != actor {
                    return Err(SimError::NotOwner {
                        actor,
                        thing: facility,
                    });
                }
                if record.holder != Holder::Place(place) {
                    return Err(SimError::NotTogether);
                }
                let method = self.catalog.recipe(recipe)?.spec.method;
                if self.capacity(facility, method)? == 0 {
                    return Err(SimError::NoCapacity { facility, method });
                }
                if from >= upto {
                    return Err(SimError::InvalidDefinition(
                        "works must start again at a lower stock than they stop at",
                    ));
                }
            }
        }
        Ok(())
    }

    /// Leaves `duties` with the actor's steward at a place, in place of
    /// any it had there before. Bids the old instructions left standing
    /// are withdrawn; works they started are left running. The first
    /// review comes one interval from now.
    pub(crate) fn instruct(
        &mut self,
        actor: ActorId,
        place: PlaceId,
        every: Span,
        duties: &[Duty],
    ) -> Result<StewardId, SimError> {
        self.actor(actor)?;
        self.place(place)?;
        if duties.is_empty() {
            return Err(SimError::NothingToDo);
        }
        if every.is_zero() {
            return Err(SimError::InvalidDefinition(
                "a steward must wait a positive time between reviews",
            ));
        }
        let (count, limit) = (
            u64::try_from(duties.len()).unwrap_or(u64::MAX),
            self.limits.duties,
        );
        if count > limit {
            return Err(SimError::LimitReached {
                what: Resource::Duties,
                count,
                limit,
            });
        }
        for duty in duties {
            self.vet_duty(actor, place, duty)?;
        }
        let existing = self.stewards_by.get(&(actor, place)).copied();
        if existing.is_none() {
            self.room_for(Resource::Stewards)?;
            self.room_for(Resource::BookedWakes)?;
        }

        // Nothing above changed the world.
        let id = match existing {
            Some(id) => {
                self.lay_down(id)?;
                id
            }
            None => StewardId(self.ids.take()?),
        };
        let wake = self.book(every, Wake::Review(id))?;
        let tasks = duties
            .iter()
            .map(|duty| Task {
                duty: *duty,
                bid: None,
                idle: None,
            })
            .collect();
        self.stewards.insert(
            id,
            Steward {
                id,
                actor,
                place,
                every,
                tasks,
                wake,
            },
        );
        self.stewards_by.insert((actor, place), id);
        self.emit(EventKind::StewardInstructed {
            steward: id,
            actor,
            place,
        });
        Ok(id)
    }

    /// Takes a steward's record out of the world, withdrawing the bids it
    /// left standing and cancelling its next review. Says nothing: the
    /// caller knows whether this is a dismissal or a change of
    /// instructions.
    fn lay_down(&mut self, id: StewardId) -> Result<Steward, SimError> {
        let steward = self
            .stewards
            .remove(&id)
            .ok_or(SimError::UnknownSteward(id))?;
        self.stewards_by.remove(&(steward.actor, steward.place));
        self.agenda.cancel(steward.wake);
        for task in &steward.tasks {
            if let Some(bid) = task.bid.filter(|bid| self.orders.contains_key(bid)) {
                self.close_order(bid, Closing::Withdrawn)?;
            }
        }
        Ok(steward)
    }

    /// Ends an actor's standing instructions at a place.
    pub(crate) fn dismiss(&mut self, actor: ActorId, place: PlaceId) -> Result<(), SimError> {
        let id = self
            .stewards_by
            .get(&(actor, place))
            .copied()
            .ok_or(SimError::NothingToDo)?;
        self.lay_down(id)?;
        self.emit(EventKind::StewardDismissed { steward: id });
        Ok(())
    }

    /// Makes the standing instructions `from` left at a place `to`'s, if
    /// `from` left any there and `to` has none of its own. The duties
    /// are kept as they were given. Bids they left standing are
    /// withdrawn, because they were made with the old actor's money, and
    /// the next review bids afresh with the new one's. Duties about
    /// works that did not change hands with them lapse at that review
    /// like any others. Returns whether anything was handed over.
    pub(crate) fn hand_steward_over(
        &mut self,
        place: PlaceId,
        from: ActorId,
        to: ActorId,
    ) -> Result<bool, SimError> {
        let Some(id) = self.stewards_by.get(&(from, place)).copied() else {
            return Ok(false);
        };
        if self.stewards_by.contains_key(&(to, place)) {
            return Ok(false);
        }
        // Collected first because withdrawing changes the orders.
        let bids: Vec<OrderId> = self
            .steward(id)?
            .tasks
            .iter()
            .filter_map(|task| task.bid)
            .filter(|bid| self.orders.contains_key(bid))
            .collect();
        for bid in bids {
            self.close_order(bid, Closing::Withdrawn)?;
        }
        let steward = self
            .stewards
            .get_mut(&id)
            .ok_or(SimError::UnknownSteward(id))?;
        steward.actor = to;
        for task in &mut steward.tasks {
            task.bid = None;
            task.idle = None;
        }
        self.stewards_by.remove(&(from, place));
        self.stewards_by.insert((to, place), id);
        self.emit(EventKind::StewardHandedOver {
            steward: id,
            place,
            from,
            to,
        });
        Ok(true)
    }

    /// How much an actor has loose at a place of something that would do
    /// for a buying duty.
    fn on_hand(
        &self,
        place: PlaceId,
        actor: ActorId,
        commodity: CommodityId,
        at_least: Grade,
    ) -> u64 {
        self.things
            .piles(Holder::Place(place), actor, commodity)
            .filter(|pile| matches!(pile.body, Body::Bulk { grade, .. } if grade >= at_least))
            .fold(0u64, |total, pile| total.saturating_add(pile.quantity()))
    }

    fn see_to_selling(
        &mut self,
        actor: ActorId,
        place: PlaceId,
        commodity: CommodityId,
        keep: u64,
        floor: Money,
    ) -> Result<(), SimError> {
        // Collected first because selling changes the shelf being read.
        // Lowest grade first, so the better goods are the ones kept.
        let piles: Vec<(ThingId, u64)> = self
            .things
            .piles(Holder::Place(place), actor, commodity)
            .map(|pile| (pile.id, pile.quantity()))
            .collect();
        let total = piles
            .iter()
            .fold(0u64, |sum, (_, has)| sum.saturating_add(*has));
        let mut spare = total.saturating_sub(keep);
        for (pile, has) in piles {
            if spare == 0 {
                break;
            }
            let selling = has.min(spare);
            self.offer(actor, pile, Some(selling), floor, false)?;
            // `selling` is at most `spare`. What the bids would not take
            // of this pile is not offered again from the next.
            spare -= selling;
        }
        Ok(())
    }

    /// Keeps one bid standing for what a buying duty lacks. Returns the
    /// bid left standing, if any.
    fn see_to_buying(
        &mut self,
        actor: ActorId,
        place: PlaceId,
        task: &Task,
    ) -> Result<Option<OrderId>, SimError> {
        let Duty::Buy {
            commodity,
            at_least,
            upto,
            spends,
            at_most,
        } = task.duty
        else {
            return Ok(task.bid);
        };
        // The last review's bid, if any of it is still waiting.
        let old = task.bid.and_then(|id| self.orders.get(&id).copied());
        let lack = upto.saturating_sub(self.on_hand(place, actor, commodity, at_least));

        // What there is to spend counts the money still behind the old
        // bid, which comes home before a new one is placed.
        let mut means = self.funds(actor)?;
        if let Some(order) = old {
            let units = i64::try_from(order.open).map_err(|_| SimError::Overflow)?;
            let aside = order.price.0.checked_mul(units).ok_or(SimError::Overflow)?;
            means = means.plus(Money(aside))?;
        }
        // Rounded down, so the limit times what is lacking never comes
        // to more than the share of the treasury set for it.
        let afforded = match i64::try_from(lack) {
            Ok(units) if units > 0 => Money(spends.of(means).0 / units),
            _ => Money::ZERO,
        };
        let limit = at_most.map_or(afforded, |most| afforded.min(most));
        let wanted = limit.is_positive();

        if let Some(order) = old {
            let right =
                wanted && order.open == lack && order.price == limit && order.grade == at_least;
            if right {
                return Ok(Some(order.id));
            }
            self.close_order(order.id, Closing::Withdrawn)?;
        }
        if !wanted {
            return Ok(None);
        }
        let terms = Terms {
            place,
            ware: Ware::Goods(commodity),
            at_least,
            quantity: lack,
            price: limit,
        };
        Ok(self.bid(actor, terms, false)?.standing)
    }

    /// Starts or stops works as their stock calls for. Returns why they
    /// could not be started, if they should have been and were not.
    fn see_to_making(
        &mut self,
        actor: ActorId,
        place: PlaceId,
        task: &Task,
    ) -> Result<Option<Shortage>, SimError> {
        let Duty::Make {
            facility,
            recipe,
            upto,
            from,
        } = task.duty
        else {
            return Ok(None);
        };
        let shelf = Holder::Place(place);
        let stock = match self.catalog.recipe(recipe)?.spec.outputs.first() {
            Some(Output::Goods { commodity, .. }) => self.things.quantity(shelf, actor, *commodity),
            Some(Output::Object { design }) => {
                u64::try_from(self.things.serials(shelf, actor, *design).count())
                    .unwrap_or(u64::MAX)
            }
            None => 0,
        };
        let going = self
            .jobs_at(facility)
            .find(|job| job.recipe == recipe && job.operator == actor)
            .map(|job| (job.id, job.stopping));
        match going {
            Some((job, stopping)) => {
                if stock >= upto && !stopping {
                    self.stop_job(job)?;
                }
                Ok(None)
            }
            None if stock > from => Ok(None),
            None => match self.start_job(actor, facility, recipe, Repeat::WhileSupplied) {
                Ok(_) => Ok(None),
                // A job that cannot start changes nothing, so these are
                // not failures of the review: the works wait.
                Err(SimError::CannotRun { shortage, .. }) => Ok(Some(shortage)),
                Err(SimError::NotController { .. }) => Ok(Some(Shortage::NotInControl)),
                Err(SimError::NoCapacity { .. }) => Ok(Some(Shortage::Capacity)),
                Err(other) => Err(other),
            },
        }
    }

    pub(crate) fn run_review(&mut self, id: StewardId, key: WakeKey) -> Result<(), SimError> {
        let (actor, place, every, tasks) = match self.stewards.get(&id) {
            // The list is cloned so the steward is not borrowed while the
            // world changes below; it is a few short records.
            Some(steward) if steward.wake == key => (
                steward.actor,
                steward.place,
                steward.every,
                steward.tasks.clone(),
            ),
            // A steward has one review booked and books the next as this
            // one runs, so any other wake means the agenda and the
            // stewards disagree.
            _ => {
                return Err(SimError::Broken(vec![Violation::new(
                    Rule::AgendaMatchesProcesses,
                    format!("a review came for {id}, which was not waiting for it"),
                )]))
            }
        };

        let mut kept: Vec<Task> = Vec::with_capacity(tasks.len());
        for mut task in tasks {
            match task.duty {
                Duty::Sell {
                    commodity,
                    keep,
                    floor,
                } => self.see_to_selling(actor, place, commodity, keep, floor)?,
                Duty::Buy { .. } => task.bid = self.see_to_buying(actor, place, &task)?,
                Duty::Make { facility, .. } => {
                    // Works that were sold, moved, lost or used up are no
                    // longer this steward's to run.
                    let still_here = self.things.get(facility).is_ok_and(|record| {
                        record.owner == actor && record.holder == Holder::Place(place)
                    });
                    if !still_here {
                        self.emit(EventKind::DutyLapsed {
                            steward: id,
                            duty: task.duty,
                        });
                        continue;
                    }
                    let idle = self.see_to_making(actor, place, &task)?;
                    if let Some(why) = idle.filter(|why| task.idle != Some(*why)) {
                        self.emit(EventKind::WorksIdle {
                            steward: id,
                            facility,
                            why,
                        });
                    }
                    task.idle = idle;
                }
            }
            kept.push(task);
        }

        if kept.is_empty() {
            self.stewards.remove(&id);
            self.stewards_by.remove(&(actor, place));
            self.emit(EventKind::StewardDismissed { steward: id });
            return Ok(());
        }
        let wake = self.book(every, Wake::Review(id))?;
        let steward = self
            .stewards
            .get_mut(&id)
            .ok_or(SimError::UnknownSteward(id))?;
        steward.tasks = kept;
        steward.wake = wake;
        Ok(())
    }

    pub(crate) fn find_steward_violations(
        &self,
        out: &mut Vec<Violation>,
        waiting: &mut BTreeMap<WakeKey, Wake>,
    ) {
        if self.stewards_by.len() != self.stewards.len() {
            out.push(Violation::new(
                Rule::IndexesAgree,
                "the stewards and the list of who has one where differ in size".to_string(),
            ));
        }
        for steward in self.stewards.values() {
            let id = steward.id;
            waiting.insert(steward.wake, Wake::Review(id));
            if self.stewards_by.get(&(steward.actor, steward.place)) != Some(&id) {
                out.push(Violation::new(
                    Rule::IndexesAgree,
                    format!("{id} is not listed for its actor and place"),
                ));
            }
            if !self.actors.contains_key(&steward.actor)
                || !self.places.contains_key(&steward.place)
            {
                out.push(Violation::new(
                    Rule::ReferencesResolve,
                    format!("{id} serves an unknown actor or place"),
                ));
            }
            if steward.tasks.is_empty() || steward.every.is_zero() {
                out.push(Violation::new(
                    Rule::NoEmptyRecords,
                    format!("{id} has nothing to see to, or no time between reviews"),
                ));
            }
            for task in &steward.tasks {
                let known = match task.duty {
                    Duty::Sell { commodity, .. } | Duty::Buy { commodity, .. } => {
                        self.catalog.commodity(commodity).is_ok()
                    }
                    Duty::Make { recipe, .. } => self.catalog.recipe(recipe).is_ok(),
                };
                if !known {
                    out.push(Violation::new(
                        Rule::ReferencesResolve,
                        format!("{id} has a duty about something undefined"),
                    ));
                }
                // A bid that has been filled is gone, and that is fine.
                // One that still stands must be what the duty asked for.
                let Some(order) = task.bid.and_then(|bid| self.orders.get(&bid)) else {
                    continue;
                };
                let theirs = matches!(
                    task.duty,
                    Duty::Buy { commodity, .. }
                        if order.stand.ware == Ware::Goods(commodity)
                );
                if !theirs
                    || order.actor != steward.actor
                    || order.side != Side::Buy
                    || order.stand.place != steward.place
                    || order.shopping
                {
                    out.push(Violation::new(
                        Rule::OrdersAreBacked,
                        format!("{id} counts {} as its bid and it is not", order.id),
                    ));
                }
            }
        }
    }
}
