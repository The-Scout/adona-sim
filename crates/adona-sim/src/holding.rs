//! Holding ground: how a place comes to be someone's.
//!
//! A place changes hands by being held. An actor holds a place while it
//! has a party there under orders to hold it; a party merely passing
//! through, or resting on its round, holds nothing.
//!
//! - Ground that is nobody's goes at once to the first actor to hold it,
//!   or to put works to work on it (see [`crate::industry`]).
//! - Ground that is someone's can be taken only by an actor at war with
//!   them, and only by holding it *unopposed* for a set time: while the
//!   owner has a party of its own holding the place, or a second enemy is
//!   holding it too, nobody's claim runs. The moment a claim is opposed
//!   or its claimant stops holding, it lapses, and a later one starts
//!   from nothing.
//!
//! How long a claim takes is one of the world's [`Rules`](crate::rules).
//! With that rule unset, holding decides nothing.
//!
//! Nothing here polls. Who holds what only changes when a party is told
//! to hold or stand down, leaves, or ceases to exist, or when two actors
//! go to war or make peace, and each of those looks again at just the
//! places it touches. A claim that is running has one wake booked for the
//! day it comes due.
//!
//! Taking a place changes who controls it. What stands there still
//! belongs to whoever owned it, unless they are the taker's enemy and the
//! rules give the taker their property with the place: see
//! [`crate::spoils`].

use crate::agenda::WakeKey;
use crate::check::{Rule, Violation};
use crate::events::EventKind;
use crate::ids::*;
use crate::parties::Whereabouts;
use crate::tempers::Provocation;
use crate::time::SimTime;
use crate::world::{Wake, World};
use crate::SimError;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// A place being taken: held by an enemy of its controller, unopposed,
/// with the time not yet up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Claim {
    pub place: PlaceId,
    pub by: ActorId,
    pub since: SimTime,
    /// The wake booked for the moment the place becomes the claimant's.
    pub wake: WakeKey,
}

/// Why a claim ended before it came due.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClaimEnd {
    /// The claimant no longer has a party holding the place.
    Withdrawn,
    /// The claimant and the controller are no longer at war.
    Peace,
    /// The controller has a party holding the place.
    Opposed,
    /// Another enemy of the controller is holding the place as well.
    Contested,
}

/// What holding a place comes to at this moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Standing {
    /// Nobody controls it and exactly this actor holds it: it is theirs
    /// for the taking.
    Free(ActorId),
    /// It is controlled, and this enemy of the controller holds it
    /// unopposed.
    Claimable(ActorId),
    /// Nothing is in train. For controlled ground, why a claim by the
    /// actor asked about would not run.
    Settled(ClaimEnd),
}

impl World {
    /// Whether a party is under orders to hold the place it stands at.
    pub fn is_holding(&self, party: PartyId) -> bool {
        match self.parties.get(&party).map(|record| record.whereabouts) {
            Some(Whereabouts::At(place)) => self.holding.contains_key(&(place, party)),
            _ => false,
        }
    }

    /// The actors with a party holding a place.
    pub fn holders_at(&self, place: PlaceId) -> BTreeSet<ActorId> {
        self.holding
            .range((place, PartyId(0))..=(place, PartyId(u64::MAX)))
            .map(|(_, actor)| *actor)
            .collect()
    }

    /// Every party holding a place: where, which party, and whose.
    pub fn holds(&self) -> impl ExactSizeIterator<Item = (PlaceId, PartyId, ActorId)> + '_ {
        self.holding
            .iter()
            .map(|((place, party), actor)| (*place, *party, *actor))
    }

    /// The claim running on a place, if there is one.
    pub fn claim_at(&self, place: PlaceId) -> Option<&Claim> {
        self.claims.get(&place)
    }

    pub fn claims(&self) -> impl ExactSizeIterator<Item = &Claim> {
        self.claims.values()
    }

    /// Tells a party to hold the place it stands at.
    pub(crate) fn hold(&mut self, party: PartyId) -> Result<(), SimError> {
        let record = self.party(party)?;
        let Whereabouts::At(place) = record.whereabouts else {
            return Err(SimError::NotAtAPlace);
        };
        let owner = record.owner;
        if self.holding.contains_key(&(place, party)) {
            return Err(SimError::NothingToDo);
        }
        self.must_be_manned(party)?;
        self.must_be_supplied(party)?;
        self.holding.insert((place, party), owner);
        self.emit(EventKind::PartyHolding { party, place });
        self.reckon(place)?;
        // Holding someone else's place is something they may mind (see
        // [`crate::tempers`]). If they do they are at war from here, and
        // becoming so looks at the place again.
        match self.place(place)?.controller {
            Some(controller) if controller != owner => {
                self.provoke(controller, owner, Provocation::Holding { place, party })
            }
            _ => Ok(()),
        }
    }

    /// Tells a party to stop holding the place it stands at.
    pub(crate) fn stand_down(&mut self, party: PartyId) -> Result<(), SimError> {
        let Whereabouts::At(place) = self.party(party)?.whereabouts else {
            return Err(SimError::NotAtAPlace);
        };
        if !self.holding.contains_key(&(place, party)) {
            return Err(SimError::NothingToDo);
        }
        self.lift_hold(party, place)
    }

    /// Ends a party's hold on `place`, if it had one: it was stood down,
    /// is leaving, or is gone. Does nothing for a party that was not
    /// holding.
    pub(crate) fn lift_hold(&mut self, party: PartyId, place: PlaceId) -> Result<(), SimError> {
        if !self.drop_hold(party, place) {
            return Ok(());
        }
        self.reckon(place)
    }

    /// Ends a party's hold on `place` without looking at the ground
    /// again, and says whether it had one. For when several holds end at
    /// the same moment: the caller reckons the place once they all have.
    pub(crate) fn drop_hold(&mut self, party: PartyId, place: PlaceId) -> bool {
        if self.holding.remove(&(place, party)).is_none() {
            return false;
        }
        self.emit(EventKind::PartyStoodDown { party, place });
        true
    }

    /// What holding `place` comes to right now, and for controlled ground
    /// with no rightful claimant, why a claim by `asked` would not run.
    fn standing(&self, place: PlaceId, asked: Option<ActorId>) -> Result<Standing, SimError> {
        let holders = self.holders_at(place);
        let Some(controller) = self.place(place)?.controller else {
            let mut all = holders.iter();
            return Ok(match (all.next(), all.next()) {
                (Some(only), None) => Standing::Free(*only),
                _ => Standing::Settled(ClaimEnd::Contested),
            });
        };
        let opposed = holders.contains(&controller);
        let mut enemies = holders
            .iter()
            .copied()
            .filter(|holder| *holder != controller && self.at_war(*holder, controller));
        let sole = match (enemies.next(), enemies.next()) {
            (Some(only), None) => Some(only),
            _ => None,
        };
        Ok(match (sole, opposed) {
            (Some(only), false) => Standing::Claimable(only),
            _ => Standing::Settled(match asked {
                Some(actor) if !holders.contains(&actor) => ClaimEnd::Withdrawn,
                Some(actor) if !self.at_war(actor, controller) => ClaimEnd::Peace,
                _ if opposed => ClaimEnd::Opposed,
                _ => ClaimEnd::Contested,
            }),
        })
    }

    /// Looks again at who holds a place and sets what follows from it in
    /// train: a battle begins or ends, free ground is taken, a claim that
    /// may run is started, and one that may not is ended. Called after anything that changes who
    /// holds the place or who is at war with whom there.
    pub(crate) fn reckon(&mut self, place: PlaceId) -> Result<(), SimError> {
        self.reckon_battle(place)?;
        let Some(claim_after) = self.rules.claim_after else {
            return Ok(());
        };
        if let Standing::Free(holder) = self.standing(place, None)? {
            self.take_place(place, holder)?;
        }
        let running = self.claims.get(&place).copied();
        let standing = self.standing(place, running.map(|claim| claim.by))?;
        if let (Some(claim), Standing::Claimable(by)) = (running, standing) {
            if claim.by == by {
                // Still theirs to take; the time already served counts.
                return Ok(());
            }
        }
        if let Some(claim) = running {
            let why = match standing {
                Standing::Settled(why) => why,
                // Someone else is now the one entitled to it.
                Standing::Free(_) | Standing::Claimable(_) => ClaimEnd::Withdrawn,
            };
            self.agenda.cancel(claim.wake);
            self.claims.remove(&place);
            self.emit(EventKind::ClaimLapsed {
                place,
                by: claim.by,
                why,
            });
        }
        let Standing::Claimable(by) = standing else {
            return Ok(());
        };
        if claim_after.is_zero() {
            // No time to serve: holding it unopposed is taking it. The
            // new controller is holding the place, so nothing further
            // can start here.
            return self.take_place(place, by);
        }
        let wake = self.book(claim_after, Wake::Claim(place))?;
        self.claims.insert(
            place,
            Claim {
                place,
                by,
                since: self.now,
                wake,
            },
        );
        self.emit(EventKind::ClaimBegun {
            place,
            by,
            due: wake.at,
        });
        Ok(())
    }

    /// Whether a place is free for whoever first puts works to work
    /// there: nobody controls it and nobody is holding it. Where holding
    /// ground decides nothing, neither does building on it.
    pub(crate) fn can_settle(&self, place: PlaceId) -> Result<bool, SimError> {
        Ok(self.rules.claim_after.is_some()
            && self.place(place)?.controller.is_none()
            && self
                .holding
                .range((place, PartyId(0))..=(place, PartyId(u64::MAX)))
                .next()
                .is_none())
    }

    /// Makes `by` the controller of a place.
    pub(crate) fn take_place(&mut self, place: PlaceId, by: ActorId) -> Result<(), SimError> {
        self.actor(by)?;
        let from = self.place(place)?.controller;
        if let Some(record) = self.places.get_mut(&place) {
            record.controller = Some(by);
        }
        self.emit(EventKind::PlaceTaken { place, from, by });
        // Whoever has it now has someone there; whoever had it may not.
        self.look_again(by, place)?;
        if let Some(from) = from {
            self.look_again(from, place)?;
        }
        self.take_spoils(place, by)?;
        // Someone may have been paid to bring this about, or to prevent
        // it (see [`crate::contracts`]).
        self.place_passed(place, from, by)
    }

    /// A claim has run its time: the place is the claimant's.
    pub(crate) fn run_claim(&mut self, place: PlaceId, key: WakeKey) -> Result<(), SimError> {
        let claim = match self.claims.get(&place) {
            Some(claim) if claim.wake == key => *claim,
            // A claim cancels its wake when it lapses, so any other wake
            // means the agenda and the claims disagree.
            _ => {
                return Err(SimError::Broken(vec![Violation::new(
                    Rule::AgendaMatchesProcesses,
                    format!("a claim on {place} came due that was not running"),
                )]))
            }
        };
        self.claims.remove(&place);
        self.take_place(place, claim.by)?;
        self.reckon(place)
    }

    pub(crate) fn find_holding_violations(
        &self,
        out: &mut Vec<Violation>,
        waiting: &mut BTreeMap<WakeKey, Wake>,
    ) {
        let mut held: BTreeSet<PlaceId> = BTreeSet::new();
        for ((place, party), actor) in &self.holding {
            held.insert(*place);
            let stands = self.parties.get(party).is_some_and(|record| {
                record.owner == *actor && record.whereabouts == Whereabouts::At(*place)
            });
            if !stands {
                out.push(Violation::new(
                    Rule::GroundIsReckoned,
                    format!("{party} is listed as holding {place} for {actor} and is not there, or is not theirs"),
                ));
            }
        }
        for claim in self.claims.values() {
            waiting.insert(claim.wake, Wake::Claim(claim.place));
            held.insert(claim.place);
        }
        if self.rules.claim_after.is_none() {
            if !self.claims.is_empty() {
                out.push(Violation::new(
                    Rule::GroundIsReckoned,
                    "claims are running in a world where holding ground decides nothing"
                        .to_string(),
                ));
            }
            return;
        }
        // Every place anyone holds or claims must be exactly as a fresh
        // look at it would leave it.
        for place in held {
            let running = self.claims.get(&place).map(|claim| claim.by);
            let settled = match self.standing(place, None) {
                Ok(Standing::Free(_)) => false,
                Ok(Standing::Claimable(by)) => running == Some(by),
                Ok(Standing::Settled(_)) => running.is_none(),
                Err(_) => false,
            };
            if !settled {
                out.push(Violation::new(
                    Rule::GroundIsReckoned,
                    format!("{place} is held in a way that its control and claims do not reflect"),
                ));
            }
        }
    }
}
