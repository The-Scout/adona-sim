//! Parties: groups that travel together.
//!
//! A combat formation, a supply convoy, a patrol and a lone courier are all
//! the same thing here: a party. It has an owner, members that are real
//! things able to move themselves, whatever those members carry, and a
//! position. What makes one a convoy and another an army is what is in it.
//!
//! The point of a party is that it is always somewhere. At a place, or part
//! of the way along a route with a known distance behind it. A force on the
//! march can therefore be seen, met, overtaken or cut off like anything else
//! in the world, instead of vanishing at one end of a journey and appearing
//! at the other.
//!
//! A party moves as fast as its slowest member in the mode the route calls
//! for, and cannot take a route some member cannot travel at all.

use crate::agenda::WakeKey;
use crate::catalog::Speed;
use crate::check::{Rule, Violation};
use crate::crews::Crew;
use crate::events::EventKind;
use crate::ids::*;
use crate::limits::Resource;
use crate::places::Position;
use crate::routes::{distance_covered, travel_time, Distance, Step};
use crate::supply::Supply;
use crate::things::{Body, Holder};
use crate::time::SimTime;
use crate::world::{Wake, World};
use crate::SimError;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Under way: how fast, and the wake booked for reaching the end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moving {
    pub speed: Speed,
    pub wake: WakeKey,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Whereabouts {
    At(PlaceId),
    /// On a route, heading from one end to the other.
    Between {
        route: RouteId,
        from: PlaceId,
        to: PlaceId,
        /// Distance from `from` as it stood at `since`.
        travelled: Distance,
        since: SimTime,
        /// `None` when halted on the road.
        moving: Option<Moving>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Party {
    pub id: PartyId,
    pub owner: ActorId,
    pub whereabouts: Whereabouts,
    /// The legs still to travel after the current one.
    pub plan: VecDeque<Step>,
    /// The people serving with it, if it has been manned.
    #[serde(default)]
    pub crew: Option<Crew>,
    /// Its supply clock, while its members use anything up.
    #[serde(default)]
    pub supply: Option<Supply>,
}

/// Where a party on a route is right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnRoute {
    pub route: RouteId,
    pub from: PlaceId,
    pub to: PlaceId,
    /// Distance from `from` at this moment.
    pub travelled: Distance,
    pub length: Distance,
    pub moving: bool,
}

/// A point on the straight line between two positions, `part` out of
/// `whole` of the way along.
fn between(a: Position, b: Position, part: u64, whole: u64) -> Position {
    let along = |from: i64, to: i64| -> i64 {
        if whole == 0 {
            return from;
        }
        // i128 holds the difference of two i64s times a u64.
        let offset = (i128::from(to) - i128::from(from)) * i128::from(part) / i128::from(whole);
        i64::try_from(i128::from(from) + offset).unwrap_or(to)
    };
    Position {
        x: along(a.x, b.x),
        y: along(a.y, b.y),
    }
}

impl World {
    pub fn party(&self, id: PartyId) -> Result<&Party, SimError> {
        self.parties.get(&id).ok_or(SimError::UnknownParty(id))
    }

    pub fn parties(&self) -> impl Iterator<Item = &Party> {
        self.parties.values()
    }

    /// The parties standing at a place.
    pub fn parties_at(&self, place: PlaceId) -> impl Iterator<Item = &Party> {
        self.parties_at
            .get(&place)
            .into_iter()
            .flatten()
            .filter_map(|id| self.parties.get(id))
    }

    /// The parties somewhere along a route, moving or halted.
    pub fn parties_on(&self, route: RouteId) -> impl Iterator<Item = &Party> {
        self.parties_on
            .get(&route)
            .into_iter()
            .flatten()
            .filter_map(|id| self.parties.get(id))
    }

    /// Where on its route a party is at this moment; `None` if it is at a
    /// place.
    pub fn on_route(&self, party: PartyId) -> Result<Option<OnRoute>, SimError> {
        let Whereabouts::Between {
            route,
            from,
            to,
            travelled,
            since,
            moving,
        } = self.party(party)?.whereabouts
        else {
            return Ok(None);
        };
        let length = self.route(route)?.length;
        let travelled = match moving {
            Some(moving) => {
                let further = distance_covered(moving.speed, self.now.since(since));
                Distance(travelled.0.saturating_add(further.0).min(length.0))
            }
            None => travelled,
        };
        Ok(Some(OnRoute {
            route,
            from,
            to,
            travelled,
            length,
            moving: moving.is_some(),
        }))
    }

    /// Where a party is on the map at this moment. A party on a route is
    /// placed on the straight line between the route's two ends.
    pub fn coordinates(&self, party: PartyId) -> Result<Position, SimError> {
        match self.party(party)?.whereabouts {
            Whereabouts::At(place) => Ok(self.place(place)?.position),
            Whereabouts::Between { .. } => {
                let Some(on) = self.on_route(party)? else {
                    return Err(SimError::UnknownParty(party));
                };
                let (from, to) = (self.place(on.from)?.position, self.place(on.to)?.position);
                Ok(between(from, to, on.travelled.0, on.length.0))
            }
        }
    }

    /// How fast a party can go in each mode: its slowest member's speed, and
    /// only the modes every member can travel in.
    pub fn party_speeds(&self, party: PartyId) -> Result<BTreeMap<ModeId, Speed>, SimError> {
        self.party(party)?;
        let mut shared: Option<BTreeMap<ModeId, Speed>> = None;
        for member in self.things.at(Holder::Party(party)) {
            let Body::Serial { design, .. } = member.body else {
                continue;
            };
            let speeds = &self.catalog.design(design)?.spec.speeds;
            shared = Some(match shared {
                None => speeds.clone(),
                Some(so_far) => so_far
                    .into_iter()
                    .filter_map(|(mode, speed)| {
                        speeds.get(&mode).map(|other| (mode, speed.min(*other)))
                    })
                    .collect(),
            });
        }
        Ok(shared.unwrap_or_default())
    }

    // ----- Mechanics ------------------------------------------------------

    fn index_party(&mut self, party: PartyId, whereabouts: Whereabouts) {
        match whereabouts {
            Whereabouts::At(place) => self.parties_at.entry(place).or_default().insert(party),
            Whereabouts::Between { route, .. } => {
                self.parties_on.entry(route).or_default().insert(party)
            }
        };
    }

    fn unindex_party(&mut self, party: PartyId, whereabouts: Whereabouts) {
        match whereabouts {
            Whereabouts::At(place) => {
                if let Some(set) = self.parties_at.get_mut(&place) {
                    set.remove(&party);
                    if set.is_empty() {
                        self.parties_at.remove(&place);
                    }
                }
            }
            Whereabouts::Between { route, .. } => {
                if let Some(set) = self.parties_on.get_mut(&route) {
                    set.remove(&party);
                    if set.is_empty() {
                        self.parties_on.remove(&route);
                    }
                }
            }
        }
    }

    fn set_whereabouts(&mut self, party: PartyId, whereabouts: Whereabouts) {
        let Some(record) = self.parties.get(&party) else {
            return;
        };
        let old = record.whereabouts;
        self.unindex_party(party, old);
        if let Some(record) = self.parties.get_mut(&party) {
            record.whereabouts = whereabouts;
        }
        self.index_party(party, whereabouts);
    }

    /// Forms a party at a place out of things already there. Every member
    /// must belong to `owner` and be able to move itself.
    pub(crate) fn form_party(
        &mut self,
        owner: ActorId,
        place: PlaceId,
        members: &[ThingId],
    ) -> Result<PartyId, SimError> {
        self.actor(owner)?;
        self.place(place)?;
        if members.is_empty() {
            return Err(SimError::NothingToDo);
        }
        let distinct: BTreeSet<ThingId> = members.iter().copied().collect();
        for member in &distinct {
            self.check_member(owner, place, *member)?;
        }
        let id = PartyId(self.ids.take()?);
        let whereabouts = Whereabouts::At(place);
        self.parties.insert(
            id,
            Party {
                id,
                owner,
                whereabouts,
                plan: VecDeque::new(),
                crew: None,
                supply: None,
            },
        );
        self.index_party(id, whereabouts);
        self.emit(EventKind::PartyFormed {
            party: id,
            owner,
            place,
        });
        self.look_again(owner, place)?;
        for member in distinct {
            self.hand_over(member, None, owner, Holder::Party(id))?;
        }
        self.start_supply(id)?;
        Ok(id)
    }

    /// What a thing needs to travel as a member: owned by the party's
    /// owner, loose on the ground at the party's place, and self-moving.
    fn check_member(&self, owner: ActorId, place: PlaceId, thing: ThingId) -> Result<(), SimError> {
        let record = self.things.get(thing)?;
        if record.owner != owner {
            return Err(SimError::NotOwner {
                actor: owner,
                thing,
            });
        }
        if record.holder != Holder::Place(place) {
            return Err(SimError::NotTogether);
        }
        match record.body {
            Body::Serial { design, .. } if !self.catalog.design(design)?.spec.speeds.is_empty() => {
                Ok(())
            }
            _ => Err(SimError::CannotMove(thing)),
        }
    }

    pub(crate) fn join_party(&mut self, party: PartyId, thing: ThingId) -> Result<(), SimError> {
        let record = self.party(party)?;
        let Whereabouts::At(place) = record.whereabouts else {
            return Err(SimError::NotAtAPlace);
        };
        let owner = record.owner;
        // A crew is as many people as the members took when it was
        // raised, so the members stay as they are while it serves.
        if record.crew.is_some() {
            return Err(SimError::Manned(party));
        }
        self.check_member(owner, place, thing)?;
        self.hand_over(thing, None, owner, Holder::Party(party))?;
        self.start_supply(party)?;
        Ok(())
    }

    /// Takes a member out of its party and leaves it on the ground. A party
    /// with no members left ceases to exist.
    pub(crate) fn leave_party(&mut self, thing: ThingId) -> Result<(), SimError> {
        let record = *self.things.get(thing)?;
        let Holder::Party(party) = record.holder else {
            return Err(SimError::NotInParty(thing));
        };
        let from = self.party(party)?;
        let Whereabouts::At(place) = from.whereabouts else {
            return Err(SimError::NotAtAPlace);
        };
        if from.crew.is_some() {
            return Err(SimError::Manned(party));
        }
        self.hand_over(thing, None, record.owner, Holder::Place(place))?;
        if self.things.at(Holder::Party(party)).next().is_none() {
            self.disband(party, place)?;
        }
        Ok(())
    }

    /// Ends a party standing at `place` that has no members left.
    pub(crate) fn disband(&mut self, party: PartyId, place: PlaceId) -> Result<(), SimError> {
        self.unindex_party(party, Whereabouts::At(place));
        let gone = self.parties.remove(&party);
        // A party that is gone has no supply day to come.
        if let Some(supply) = gone.as_ref().and_then(|gone| gone.supply) {
            self.agenda.cancel(supply.wake);
        }
        self.emit(EventKind::PartyDisbanded { party, place });
        self.round_lost_its_party(party)?;
        self.lift_hold(party, place)?;
        // Its owner may have had nobody else there, and may have had
        // it out on an errand.
        match gone {
            Some(gone) => {
                self.column_lost(gone.owner, party);
                self.look_again(gone.owner, place)
            }
            None => Ok(()),
        }
    }

    /// Gives a party a journey. `steps` must lead on from where the party
    /// is: from its place, or, out on a route, onward or back along that
    /// same route first. Replaces any journey already under way.
    pub(crate) fn set_out(&mut self, party: PartyId, steps: &[Step]) -> Result<(), SimError> {
        let record = self.party(party)?;
        let Some(first) = steps.first() else {
            return Err(SimError::NothingToDo);
        };
        let (count, limit) = (
            u64::try_from(steps.len()).unwrap_or(u64::MAX),
            self.limits.journey_steps,
        );
        if count > limit {
            return Err(SimError::LimitReached {
                what: Resource::JourneySteps,
                count,
                limit,
            });
        }
        self.must_be_manned(party)?;
        let speeds = self.party_speeds(party)?;

        // Check the whole journey before changing anything.
        let record_at = record.whereabouts;
        let mut at = match record_at {
            Whereabouts::At(place) => place,
            Whereabouts::Between {
                route, from, to, ..
            } => {
                if first.route != route || (first.to != from && first.to != to) {
                    return Err(SimError::NotConnected {
                        route: first.route,
                        to: first.to,
                    });
                }
                // Whichever way it goes first, it sets off from the far end
                // as far as the chain of steps is concerned.
                if first.to == to {
                    from
                } else {
                    to
                }
            }
        };
        for step in steps {
            let route = self.route(step.route)?;
            if route.other_end(at) != Some(step.to) {
                return Err(SimError::NotConnected {
                    route: step.route,
                    to: step.to,
                });
            }
            if !speeds.contains_key(&route.mode) {
                return Err(SimError::CannotTravel {
                    party,
                    route: step.route,
                });
            }
            at = step.to;
        }

        // The journey can be made. A party that leaves a place it was
        // holding holds it no longer.
        if let Whereabouts::At(place) = record_at {
            self.lift_hold(party, place)?;
        }

        // Stop where it is, turn around if asked to, and take the new plan.
        if let Some(on) = self.on_route(party)? {
            self.stop_moving(party)?;
            let (from, to, travelled) = if first.to == on.to {
                (on.from, on.to, on.travelled)
            } else {
                // `travelled` never exceeds the length; see `on_route`.
                (on.to, on.from, Distance(on.length.0 - on.travelled.0))
            };
            self.set_whereabouts(
                party,
                Whereabouts::Between {
                    route: on.route,
                    from,
                    to,
                    travelled,
                    since: self.now,
                    moving: None,
                },
            );
        }
        if let Some(record) = self.parties.get_mut(&party) {
            record.plan = steps.iter().skip(1).copied().collect();
        }
        self.travel(party, *first)
    }

    /// Cancels the booked arrival and fixes the party's position where it
    /// has got to. Does nothing for a party that is not moving.
    fn stop_moving(&mut self, party: PartyId) -> Result<(), SimError> {
        let Some(on) = self.on_route(party)? else {
            return Ok(());
        };
        if let Whereabouts::Between {
            moving: Some(moving),
            ..
        } = self.party(party)?.whereabouts
        {
            self.agenda.cancel(moving.wake);
        }
        self.set_whereabouts(
            party,
            Whereabouts::Between {
                route: on.route,
                from: on.from,
                to: on.to,
                travelled: on.travelled,
                since: self.now,
                moving: None,
            },
        );
        Ok(())
    }

    /// Halts a party on the road and drops the rest of its journey.
    pub(crate) fn halt(&mut self, party: PartyId) -> Result<(), SimError> {
        match self.party(party)?.whereabouts {
            Whereabouts::Between {
                moving: Some(_), ..
            } => {}
            _ => return Err(SimError::NothingToDo),
        }
        self.stop_moving(party)?;
        if let Some(record) = self.parties.get_mut(&party) {
            record.plan.clear();
        }
        if let Some(on) = self.on_route(party)? {
            self.emit(EventKind::PartyHalted {
                party,
                route: on.route,
                travelled: on.travelled,
            });
        }
        Ok(())
    }

    /// Sets a party moving along `step`, then along whatever its plan holds
    /// next if a leg turns out to have no distance left in it.
    fn travel(&mut self, party: PartyId, step: Step) -> Result<(), SimError> {
        let mut next = Some(step);
        while let Some(step) = next.take() {
            let route = self.route(step.route)?;
            let (length, mode) = (route.length, route.mode);
            let Some(speed) = self.party_speeds(party)?.get(&mode).copied() else {
                // The journey was checked when it was ordered and members
                // cannot change on the road, so this is a party that has
                // lost the means to go on. It stays where it is.
                if let Some(record) = self.parties.get_mut(&party) {
                    record.plan.clear();
                }
                return Ok(());
            };
            let record = self.party(party)?;
            let owner = record.owner;
            let (from, travelled) = match record.whereabouts {
                Whereabouts::At(place) => {
                    self.set_whereabouts(
                        party,
                        Whereabouts::Between {
                            route: step.route,
                            from: place,
                            to: step.to,
                            travelled: Distance(0),
                            since: self.now,
                            moving: None,
                        },
                    );
                    // Its owner may have nobody left at the place.
                    self.look_again(owner, place)?;
                    (place, Distance(0))
                }
                Whereabouts::Between {
                    from, travelled, ..
                } => (from, travelled),
            };
            let remaining = Distance(length.0.saturating_sub(travelled.0));
            if remaining.0 == 0 {
                next = self.arrive(party, step.to)?;
                continue;
            }
            let wake = self.book(travel_time(remaining, speed)?, Wake::Arrival(party))?;
            self.emit(EventKind::PartyMoving {
                party,
                route: step.route,
                from,
                to: step.to,
                travelled,
                speed,
                arrives: wake.at,
            });
            if let Some(Party {
                whereabouts: Whereabouts::Between { moving, since, .. },
                ..
            }) = self.parties.get_mut(&party)
            {
                *moving = Some(Moving { speed, wake });
                *since = self.now;
            }
        }
        Ok(())
    }

    /// Puts a party at the place it has reached and returns the next leg of
    /// its plan, if it has one.
    fn arrive(&mut self, party: PartyId, place: PlaceId) -> Result<Option<Step>, SimError> {
        let owner = self.party(party)?.owner;
        self.set_whereabouts(party, Whereabouts::At(place));
        self.emit(EventKind::PartyArrived { party, place });
        self.look_again(owner, place)?;
        Ok(self
            .parties
            .get_mut(&party)
            .and_then(|record| record.plan.pop_front()))
    }

    pub(crate) fn run_arrival(&mut self, party: PartyId, key: WakeKey) -> Result<(), SimError> {
        let to = match self.party(party)?.whereabouts {
            Whereabouts::Between {
                to,
                moving: Some(moving),
                ..
            } if moving.wake == key => to,
            // A party that halts or turns cancels its wake, so one arriving
            // for a party not expecting it means the agenda and the party
            // disagree.
            _ => {
                return Err(SimError::Broken(vec![Violation::new(
                    Rule::AgendaMatchesProcesses,
                    format!("a wake ran for {party}, which was not waiting for it"),
                )]))
            }
        };
        let next = self.arrive(party, to)?;
        // Coming to a place is something whoever controls it may mind,
        // whether the party stops or goes on (see [`crate::tempers`]).
        self.trespassed(party, to)?;
        match next {
            Some(step) => self.travel(party, step),
            // The journey is over. If the party is on a round, the round
            // takes it from here; if a marshal sent it to take this
            // place, it sets about that.
            None => {
                self.round_arrived(party)?;
                self.column_arrived(party)
            }
        }
    }

    pub(crate) fn find_party_violations(
        &self,
        out: &mut Vec<Violation>,
        waiting: &mut BTreeMap<WakeKey, Wake>,
    ) {
        let mut at_rebuilt: BTreeMap<PlaceId, BTreeSet<PartyId>> = BTreeMap::new();
        let mut on_rebuilt: BTreeMap<RouteId, BTreeSet<PartyId>> = BTreeMap::new();
        for party in self.parties.values() {
            let mut broken = |detail: String| {
                out.push(Violation::new(Rule::PartiesAreWellFormed, detail));
            };
            if !self.actors.contains_key(&party.owner) {
                broken(format!("{} is owned by unknown {}", party.id, party.owner));
            }
            let mut members = 0usize;
            for member in self.things.at(Holder::Party(party.id)) {
                members += 1;
                if member.owner != party.owner {
                    broken(format!(
                        "{} travels with {} but has another owner",
                        member.id, party.id
                    ));
                }
                let moves = match member.body {
                    Body::Serial { design, .. } => self
                        .catalog
                        .design(design)
                        .is_ok_and(|definition| !definition.spec.speeds.is_empty()),
                    Body::Bulk { .. } => false,
                };
                if !moves {
                    broken(format!(
                        "{} is a member of {} but cannot move",
                        member.id, party.id
                    ));
                }
            }
            if members == 0 {
                broken(format!("{} has no members", party.id));
            }
            let mut at = match party.whereabouts {
                Whereabouts::At(place) => {
                    at_rebuilt.entry(place).or_default().insert(party.id);
                    if !self.places.contains_key(&place) {
                        broken(format!("{} is at unknown {place}", party.id));
                    }
                    place
                }
                Whereabouts::Between {
                    route,
                    from,
                    to,
                    travelled,
                    since,
                    moving,
                } => {
                    on_rebuilt.entry(route).or_default().insert(party.id);
                    match self.routes.get(&route) {
                        Some(record) => {
                            if record.other_end(from) != Some(to) {
                                broken(format!(
                                    "{} is on {route} between the wrong ends",
                                    party.id
                                ));
                            }
                            if travelled > record.length {
                                broken(format!("{} is past the end of {route}", party.id));
                            }
                        }
                        None => broken(format!("{} is on unknown {route}", party.id)),
                    }
                    if since > self.now {
                        broken(format!("{} set off in the future", party.id));
                    }
                    match moving {
                        Some(moving) => {
                            if moving.speed.0 == 0 {
                                broken(format!("{} is moving at no speed", party.id));
                            }
                            waiting.insert(moving.wake, Wake::Arrival(party.id));
                        }
                        None => {
                            if !party.plan.is_empty() {
                                broken(format!("{} is halted but still has a plan", party.id));
                            }
                        }
                    }
                    to
                }
            };
            if matches!(party.whereabouts, Whereabouts::At(_)) && !party.plan.is_empty() {
                broken(format!("{} is at a place but still has a plan", party.id));
            }
            for step in &party.plan {
                let leads_on = self
                    .routes
                    .get(&step.route)
                    .and_then(|route| route.other_end(at));
                if leads_on != Some(step.to) {
                    broken(format!("{}'s plan does not lead on from {at}", party.id));
                    break;
                }
                at = step.to;
            }
        }
        if at_rebuilt != self.parties_at || on_rebuilt != self.parties_on {
            out.push(Violation::new(
                Rule::IndexesAgree,
                "the party lookups do not match where the parties are".to_string(),
            ));
        }
        for thing in self.things.iter() {
            if let Holder::Party(party) = thing.holder {
                if !self.parties.contains_key(&party) {
                    out.push(Violation::new(
                        Rule::ThingsAreSomewhere,
                        format!("{} travels with unknown {party}", thing.id),
                    ));
                }
            }
        }
    }
}
