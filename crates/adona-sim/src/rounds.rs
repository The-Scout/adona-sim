//! Rounds: a party that carries goods between places on a timetable.
//!
//! Goods bought or made in one place are only of use in another if
//! something takes them there. A round is a standing order to a party:
//! go to each stop in turn, and at each one set down what you carry, wait
//! a while, take up what this stop is to send on, and leave for the next.
//! After the last stop comes the first again.
//!
//! A round has no powers of its own. The party moves by its own speeds
//! along real routes and takes real time; it carries what its containers
//! can hold and no more; it loads only its owner's goods lying loose at
//! the stop, and what it sets down is its owner's still. Whether the
//! goods are then sold, used or sent on is someone else's business: the
//! owner's steward at that place, or the owner.
//!
//! It keeps a timetable and does not wait for a full load. That makes it
//! predictable and impossible to wedge: the only thing that can hold a
//! round up is having no way to the next stop, and then it looks again
//! after the stop's rest and says so once. While the party is on the road
//! the round has nothing booked: the party's own arrival brings it back.
//!
//! The owner can still give the party orders by hand. When a journey it
//! was sent on ends, the round takes it up again from wherever it is.

use crate::agenda::WakeKey;
use crate::catalog::Mass;
use crate::check::{Rule, Violation};
use crate::events::EventKind;
use crate::ids::*;
use crate::limits::Resource;
use crate::parties::Whereabouts;
use crate::things::{Body, Holder};
use crate::time::Span;
use crate::world::{Wake, World};
use crate::SimError;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Goods a stop sends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Load {
    pub commodity: CommodityId,
    /// How much of it is left behind at the stop.
    #[serde(default)]
    pub keep: u64,
    /// Take only enough to bring what the owner has lying at the next
    /// stop up to this much. For keeping a place supplied without
    /// burying it. `None` takes all there is room for.
    #[serde(default)]
    pub fill: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stop {
    pub place: PlaceId,
    /// How long the party stands here between setting down and taking
    /// up. Whatever comes in during the rest goes with it.
    pub rest: Span,
    /// What it takes up here, in order of preference while there is
    /// room.
    #[serde(default)]
    pub loads: Vec<Load>,
}

/// Why a round is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RoundEnd {
    /// Its owner ended it.
    Cancelled,
    /// The party that made it no longer exists.
    PartyGone,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Round {
    pub id: RoundId,
    pub actor: ActorId,
    pub party: PartyId,
    pub stops: Vec<Stop>,
    /// The stop the party is making for, or standing at.
    pub heading: usize,
    /// The wake booked while the party stands still in the round's care:
    /// resting at a stop, or waiting for a way to open.
    pub wake: Option<WakeKey>,
    /// True while it has found no way to the stop it is making for.
    pub blocked: bool,
}

impl World {
    pub fn round(&self, id: RoundId) -> Result<&Round, SimError> {
        self.rounds.get(&id).ok_or(SimError::UnknownRound(id))
    }

    pub fn rounds(&self) -> impl Iterator<Item = &Round> {
        self.rounds.values()
    }

    /// The round a party is on, if it is on one.
    pub fn round_of(&self, party: PartyId) -> Option<&Round> {
        self.rounds.get(self.rounds_by.get(&party)?)
    }

    /// Puts a party on a round, in place of any it was on. The party must
    /// be standing at a place. If that is the first stop it rests there
    /// and then loads; otherwise it makes for the first stop.
    pub(crate) fn set_round(
        &mut self,
        actor: ActorId,
        party: PartyId,
        stops: &[Stop],
    ) -> Result<RoundId, SimError> {
        let record = self.party(party)?;
        if record.owner != actor {
            return Err(SimError::NotYourParty { actor, party });
        }
        let Whereabouts::At(here) = record.whereabouts else {
            return Err(SimError::NotAtAPlace);
        };
        if stops.len() < 2 {
            return Err(SimError::InvalidDefinition(
                "a round needs at least two stops",
            ));
        }
        let limit = self.limits.round_stops;
        let over = |length: usize| {
            let count = u64::try_from(length).unwrap_or(u64::MAX);
            (count > limit).then_some(SimError::LimitReached {
                what: Resource::RoundStops,
                count,
                limit,
            })
        };
        if let Some(refusal) = over(stops.len()) {
            return Err(refusal);
        }
        for (index, stop) in stops.iter().enumerate() {
            self.place(stop.place)?;
            if stop.rest.is_zero() {
                return Err(SimError::InvalidDefinition(
                    "a party must rest a positive time at each stop",
                ));
            }
            if let Some(refusal) = over(stop.loads.len()) {
                return Err(refusal);
            }
            for load in &stop.loads {
                self.catalog.commodity(load.commodity)?;
            }
            // The stop after the last is the first.
            let next = &stops[(index + 1) % stops.len()];
            if next.place == stop.place {
                return Err(SimError::InvalidDefinition(
                    "one stop and the next must be different places",
                ));
            }
        }
        let existing = self.rounds_by.get(&party).copied();
        if existing.is_none() {
            self.room_for(Resource::Rounds)?;
        }
        self.room_for(Resource::BookedWakes)?;

        // Nothing above changed the world.
        let id = match existing {
            Some(id) => {
                self.take_round(id)?;
                id
            }
            None => RoundId(self.ids.take()?),
        };
        self.rounds.insert(
            id,
            Round {
                id,
                actor,
                party,
                stops: stops.to_vec(),
                heading: 0,
                wake: None,
                blocked: false,
            },
        );
        self.rounds_by.insert(party, id);
        self.emit(EventKind::RoundSet {
            round: id,
            party,
            actor,
        });
        if here == stops[0].place {
            self.round_wait(id)?;
        } else {
            self.round_depart(id)?;
        }
        Ok(id)
    }

    /// Takes a round's record out of the world and cancels its wake.
    fn take_round(&mut self, id: RoundId) -> Result<Round, SimError> {
        let round = self.rounds.remove(&id).ok_or(SimError::UnknownRound(id))?;
        self.rounds_by.remove(&round.party);
        if let Some(wake) = round.wake {
            self.agenda.cancel(wake);
        }
        Ok(round)
    }

    /// Ends the round a party is on. The party stays where it is, or
    /// finishes the leg it is on, and keeps whatever it is carrying.
    pub(crate) fn end_round(&mut self, actor: ActorId, party: PartyId) -> Result<(), SimError> {
        if self.party(party)?.owner != actor {
            return Err(SimError::NotYourParty { actor, party });
        }
        let id = self
            .rounds_by
            .get(&party)
            .copied()
            .ok_or(SimError::NothingToDo)?;
        self.take_round(id)?;
        self.emit(EventKind::RoundEnded {
            round: id,
            why: RoundEnd::Cancelled,
        });
        Ok(())
    }

    /// Ends the round of a party that has ceased to exist.
    pub(crate) fn round_lost_its_party(&mut self, party: PartyId) -> Result<(), SimError> {
        let Some(id) = self.rounds_by.get(&party).copied() else {
            return Ok(());
        };
        self.take_round(id)?;
        self.emit(EventKind::RoundEnded {
            round: id,
            why: RoundEnd::PartyGone,
        });
        Ok(())
    }

    /// Books the round's wake for one rest of the stop it is heading for
    /// from now, in place of any it had booked.
    fn round_wait(&mut self, id: RoundId) -> Result<(), SimError> {
        let round = self.round(id)?;
        let (old, rest) = (round.wake, round.stops[round.heading].rest);
        if let Some(old) = old {
            self.agenda.cancel(old);
        }
        let wake = self.book(rest, Wake::Round(id))?;
        if let Some(round) = self.rounds.get_mut(&id) {
            round.wake = Some(wake);
        }
        Ok(())
    }

    /// Sends the party towards the stop it is heading for. If there is no
    /// way there for it, the round waits a rest and will look again.
    fn round_depart(&mut self, id: RoundId) -> Result<(), SimError> {
        let round = self.round(id)?;
        let (party, was_blocked) = (round.party, round.blocked);
        let target = round.stops[round.heading].place;
        let Whereabouts::At(here) = self.party(party)?.whereabouts else {
            // Out on the road on someone's order: its arrival will bring
            // the round back to it.
            return Ok(());
        };
        let speeds = self.party_speeds(party)?;
        let way = self.fastest_way(&speeds, here, target)?;
        let left = match way {
            Some(steps) if !steps.is_empty() => match self.set_out(party, &steps) {
                Ok(()) => true,
                // A journey that cannot be made changes nothing, so the
                // round waits.
                Err(
                    SimError::CannotTravel { .. }
                    | SimError::NotConnected { .. }
                    | SimError::CannotMove(_)
                    | SimError::Unmanned(_)
                    | SimError::LimitReached {
                        what: Resource::JourneySteps,
                        ..
                    },
                ) => false,
                Err(other) => return Err(other),
            },
            _ => false,
        };
        if left {
            if let Some(round) = self.rounds.get_mut(&id) {
                round.blocked = false;
                if let Some(wake) = round.wake.take() {
                    self.agenda.cancel(wake);
                }
            }
            return Ok(());
        }
        if !was_blocked {
            if let Some(round) = self.rounds.get_mut(&id) {
                round.blocked = true;
            }
            self.emit(EventKind::RoundBlocked {
                round: id,
                at: here,
                making_for: target,
            });
        }
        self.round_wait(id)
    }

    /// The members of a party that can carry cargo, and how much each can.
    fn carriers(&self, party: PartyId) -> Result<Vec<(ThingId, Mass)>, SimError> {
        let mut carriers = Vec::new();
        for member in self.things.at(Holder::Party(party)) {
            if let Body::Serial { design, .. } = member.body {
                let carries = self.catalog.design(design)?.spec.carries;
                if carries > Mass::ZERO {
                    carriers.push((member.id, carries));
                }
            }
        }
        Ok(carriers)
    }

    /// Sets down at `place` everything the party carries that is its
    /// owner's and is one of the goods the round deals in.
    fn round_unload(&mut self, id: RoundId, place: PlaceId) -> Result<(), SimError> {
        let round = self.round(id)?;
        let (actor, party) = (round.actor, round.party);
        let dealt_in: BTreeSet<CommodityId> = round
            .stops
            .iter()
            .flat_map(|stop| stop.loads.iter().map(|load| load.commodity))
            .collect();
        // Collected first because moving cargo changes the shelves being
        // read.
        let mut cargo: Vec<ThingId> = Vec::new();
        for (carrier, _) in self.carriers(party)? {
            for thing in self.things.at(Holder::Inside(carrier)) {
                let theirs = thing.owner == actor
                    && matches!(thing.body, Body::Bulk { commodity, .. } if dealt_in.contains(&commodity));
                if theirs {
                    cargo.push(thing.id);
                }
            }
        }
        for thing in cargo {
            self.hand_over(thing, None, actor, Holder::Place(place))?;
        }
        Ok(())
    }

    /// Takes up what the stop the party stands at is to send on, as far
    /// as there is room.
    fn round_load(&mut self, id: RoundId, place: PlaceId) -> Result<(), SimError> {
        let round = self.round(id)?;
        let (actor, party) = (round.actor, round.party);
        // Cloned so the round is not borrowed while cargo moves.
        let loads = round.stops[round.heading].loads.clone();
        let next = round.stops[(round.heading + 1) % round.stops.len()].place;
        let carriers = self.carriers(party)?;
        let shelf = Holder::Place(place);
        for load in loads {
            let unit = self.catalog.commodity(load.commodity)?.spec.unit_mass;
            let mut spare = self
                .things
                .quantity(shelf, actor, load.commodity)
                .saturating_sub(load.keep);
            if let Some(fill) = load.fill {
                let there = self
                    .things
                    .quantity(Holder::Place(next), actor, load.commodity);
                spare = spare.min(fill.saturating_sub(there));
            }
            for (carrier, carries) in &carriers {
                if spare == 0 {
                    break;
                }
                let free = carries.0.saturating_sub(self.load_of(*carrier)?.0);
                // Goods that weigh nothing take up no room.
                let fits = free.checked_div(unit.0).unwrap_or(spare);
                let mut taking = fits.min(spare);
                // Collected first because loading changes the shelf.
                let piles: Vec<(ThingId, u64)> = self
                    .things
                    .piles(shelf, actor, load.commodity)
                    .map(|pile| (pile.id, pile.quantity()))
                    .collect();
                for (pile, has) in piles {
                    if taking == 0 {
                        break;
                    }
                    let part = has.min(taking);
                    self.hand_over(pile, Some(part), actor, Holder::Inside(*carrier))?;
                    // `part` is at most `taking`, which is at most `spare`.
                    taking -= part;
                    spare -= part;
                }
            }
        }
        Ok(())
    }

    /// The round's own wake: a rest is over, or it is time to look again
    /// for a way.
    pub(crate) fn run_round(&mut self, id: RoundId, key: WakeKey) -> Result<(), SimError> {
        let (party, heading, stops) = match self.rounds.get_mut(&id) {
            Some(round) if round.wake == Some(key) => {
                round.wake = None;
                (round.party, round.heading, round.stops.len())
            }
            // A round cancels its wake whenever it stops waiting, so any
            // other wake means the agenda and the rounds disagree.
            _ => {
                return Err(SimError::Broken(vec![Violation::new(
                    Rule::AgendaMatchesProcesses,
                    format!("a wake ran for {id}, which was not waiting for it"),
                )]))
            }
        };
        let Whereabouts::At(here) = self.party(party)?.whereabouts else {
            // Taken on a journey by hand while it rested.
            return Ok(());
        };
        if here == self.round(id)?.stops[heading].place {
            self.round_load(id, here)?;
            if let Some(round) = self.rounds.get_mut(&id) {
                round.heading = (heading + 1) % stops;
            }
        }
        self.round_depart(id)
    }

    /// Called when a party comes to the end of a journey. If it is on a
    /// round and this is the stop it was making for, it sets down and
    /// rests; if it is somewhere else, it makes for the stop.
    pub(crate) fn round_arrived(&mut self, party: PartyId) -> Result<(), SimError> {
        let Some(id) = self.rounds_by.get(&party).copied() else {
            return Ok(());
        };
        let Whereabouts::At(here) = self.party(party)?.whereabouts else {
            return Ok(());
        };
        let round = self.round(id)?;
        if here == round.stops[round.heading].place {
            self.round_unload(id, here)?;
            self.round_wait(id)
        } else {
            self.round_depart(id)
        }
    }

    pub(crate) fn find_round_violations(
        &self,
        out: &mut Vec<Violation>,
        waiting: &mut BTreeMap<WakeKey, Wake>,
    ) {
        if self.rounds_by.len() != self.rounds.len() {
            out.push(Violation::new(
                Rule::IndexesAgree,
                "the rounds and the list of which party is on one differ in size".to_string(),
            ));
        }
        for round in self.rounds.values() {
            let id = round.id;
            if let Some(wake) = round.wake {
                waiting.insert(wake, Wake::Round(id));
            }
            if self.rounds_by.get(&round.party) != Some(&id) {
                out.push(Violation::new(
                    Rule::IndexesAgree,
                    format!("{id} is not listed for its party"),
                ));
            }
            let owned = self
                .parties
                .get(&round.party)
                .is_some_and(|party| party.owner == round.actor);
            if !owned {
                out.push(Violation::new(
                    Rule::ReferencesResolve,
                    format!("{id} is for a party that is gone or is not its actor's"),
                ));
            }
            if round.stops.len() < 2 || round.heading >= round.stops.len() {
                out.push(Violation::new(
                    Rule::NoEmptyRecords,
                    format!("{id} has too few stops, or is heading for one it does not have"),
                ));
            }
            for stop in &round.stops {
                let known = self.places.contains_key(&stop.place)
                    && stop
                        .loads
                        .iter()
                        .all(|load| self.catalog.commodity(load.commodity).is_ok());
                if !known || stop.rest.is_zero() {
                    out.push(Violation::new(
                        Rule::ReferencesResolve,
                        format!(
                            "{id} has a stop at an unknown place, with unknown goods or no rest"
                        ),
                    ));
                }
            }
        }
    }
}
