//! Tempers: actors that keep the peace until they are crossed.
//!
//! An actor chooses its own wars (see [`crate::relations`]). A temper is
//! that choice made ahead of time. It names what another actor can do
//! that makes this one hostile to them without anyone giving the order,
//! and how long it stays so:
//!
//! - **war**: the other becomes hostile to it;
//! - **holding**: a party of the other's is told to hold a place it
//!   controls, which is how a place is taken;
//! - **trespass**: a party of the other's of at least a set strength
//!   comes to a place it controls, to stop there or on its way through.
//!
//! Being crossed makes the actor hostile to whoever did it, and that is
//! all a temper does. What follows is the business of whatever acts for
//! the actor. A marshal with leave to strike sends what it can spare
//! against whoever its actor is at war with (see [`crate::marshals`]), so
//! an actor at war with nobody sends nothing anywhere until it is
//! roused, and then sends all it can spare at whoever roused it. An
//! actor left in peace by its neighbours, with a temper and such a
//! marshal, is one they have good reason to go on leaving in peace.
//!
//! A hostility begun this way is a grudge. If the temper says how long
//! one lasts, the actor stops being hostile that long after the last
//! thing done to keep it alive, unless the other still has a party
//! holding a place the actor controls, in which case it waits as long
//! again. A temper never ends a war its actor chose for itself, and an
//! actor that makes peace by its own choice drops the grudge with it.
//!
//! Nothing here polls. A temper is consulted only when one of the three
//! things happens, by the mechanic that makes it happen, and a grudge
//! that will end has one wake booked for the day it does. There is one
//! temper to an actor and a grudge is one of its hostilities, so the
//! limits on actors and on hostilities are the limits here.

use crate::agenda::WakeKey;
use crate::check::{Rule, Violation};
use crate::events::EventKind;
use crate::ids::*;
use crate::limits::Resource;
use crate::parties::Whereabouts;
use crate::time::Span;
use crate::world::{Wake, World};
use crate::SimError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// What makes an actor hostile without its being told to be, and for
/// how long. Whatever is left out provokes nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Temper {
    /// Whether another actor's becoming hostile to it provokes it.
    #[serde(default)]
    pub war: bool,
    /// Whether another actor's party being told to hold a place it
    /// controls provokes it.
    #[serde(default)]
    pub holding: bool,
    /// The least strength a party of another actor's has to be for its
    /// coming to a place this actor controls to provoke it. Left out,
    /// anyone may come and go.
    #[serde(default)]
    pub trespass: Option<u64>,
    /// How long a grudge lasts after the last thing that fed it. Left
    /// out, it lasts until the actor makes peace by its own choice.
    #[serde(default)]
    pub lasts: Option<Span>,
}

/// What was done to an actor with a temper.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Provocation {
    /// The other became hostile to it.
    War,
    /// A party of the other's was told to hold a place it controls.
    Holding { place: PlaceId, party: PartyId },
    /// A party of the other's came to a place it controls.
    Trespass { place: PlaceId, party: PartyId },
}

/// A hostility a temper began and has not ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grudge {
    /// The wake booked for the day it ends, if it is to end by itself.
    pub wake: Option<WakeKey>,
}

impl World {
    /// The temper an actor has, if it has one.
    pub fn temper_of(&self, actor: ActorId) -> Option<&Temper> {
        self.tempers.get(&actor)
    }

    /// Every grudge there is, as who bears it and against whom.
    pub fn grudges(&self) -> impl ExactSizeIterator<Item = (ActorId, ActorId)> + '_ {
        self.grudges.keys().copied()
    }

    /// Gives an actor a temper, changes the one it has, or with `None`
    /// takes it away. A grudge already borne keeps the day it was due to
    /// end. Taking the temper away leaves the actor hostile to whoever
    /// it bore a grudge against, as its own choice from then on.
    pub(crate) fn set_temper(
        &mut self,
        actor: ActorId,
        temper: Option<Temper>,
    ) -> Result<(), SimError> {
        self.actor(actor)?;
        if self.tempers.get(&actor).copied() == temper {
            return Err(SimError::NothingToDo);
        }
        let Some(temper) = temper else {
            self.tempers.remove(&actor);
            // Collected first because the grudges are what is changed.
            let borne: Vec<(ActorId, ActorId)> = self
                .grudges
                .range((actor, ActorId(0))..=(actor, ActorId(u64::MAX)))
                .map(|(pair, _)| *pair)
                .collect();
            for pair in borne {
                if let Some(wake) = self.grudges.remove(&pair).and_then(|grudge| grudge.wake) {
                    self.agenda.cancel(wake);
                }
            }
            self.emit(EventKind::TemperSet {
                actor,
                temper: None,
            });
            return Ok(());
        };
        if !temper.war && !temper.holding && temper.trespass.is_none() {
            return Err(SimError::InvalidDefinition(
                "a temper must name something that provokes",
            ));
        }
        if temper.lasts.is_some_and(|lasts| lasts.is_zero()) {
            return Err(SimError::InvalidDefinition(
                "a grudge must last a positive time, or be left to last",
            ));
        }
        self.tempers.insert(actor, temper);
        self.emit(EventKind::TemperSet {
            actor,
            temper: Some(temper),
        });
        Ok(())
    }

    /// `by` has done something to `actor`. If `actor` has a temper that
    /// minds, it becomes hostile to `by`, or a grudge it bears already is
    /// kept alive. The caller says what was done; whether it matters is
    /// decided here.
    pub(crate) fn provoke(
        &mut self,
        actor: ActorId,
        by: ActorId,
        why: Provocation,
    ) -> Result<(), SimError> {
        if actor == by {
            return Ok(());
        }
        let Some(temper) = self.tempers.get(&actor).copied() else {
            return Ok(());
        };
        let minds = match why {
            Provocation::War => temper.war,
            Provocation::Holding { .. } => temper.holding,
            Provocation::Trespass { party, .. } => match temper.trespass {
                Some(least) => self.strength_of(party)? >= least,
                None => false,
            },
        };
        if !minds {
            return Ok(());
        }
        let borne = self.grudges.get(&(actor, by)).copied();
        if borne.is_none() {
            // Hostile already, by its own choice: there is nothing for a
            // temper to add, and nothing of its to end later.
            if self.is_hostile(actor, by) {
                return Ok(());
            }
            self.emit(EventKind::Provoked { actor, by, why });
            // Entered before the stance is set, because setting it can
            // come back here: the other may have a temper too.
            self.grudges.insert((actor, by), Grudge { wake: None });
            // Not asked whether there is room: this can come about in a
            // wake, and what a wake adds is counted between instants.
            self.stand(actor, by, true)?;
        }
        // The day it ends is counted from now, whatever it was before.
        let old = self
            .grudges
            .get(&(actor, by))
            .and_then(|grudge| grudge.wake);
        if let Some(old) = old {
            self.agenda.cancel(old);
        }
        let wake = match temper.lasts {
            Some(lasts) => Some(self.book(lasts, Wake::Calm(actor, by))?),
            None => None,
        };
        if let Some(grudge) = self.grudges.get_mut(&(actor, by)) {
            grudge.wake = wake;
        }
        Ok(())
    }

    /// Refuses if telling a party to hold where it stands would provoke
    /// whoever controls the place and there is no room for the hostility
    /// that makes. Asked of a command before it changes anything; a party
    /// told to hold while the world is running is not asked, because what
    /// a wake adds is counted between instants.
    pub(crate) fn room_to_hold(&self, party: PartyId) -> Result<(), SimError> {
        let record = self.party(party)?;
        let Whereabouts::At(place) = record.whereabouts else {
            return Ok(());
        };
        let owner = record.owner;
        let Some(controller) = self.place(place)?.controller else {
            return Ok(());
        };
        let minds = self
            .tempers
            .get(&controller)
            .is_some_and(|temper| temper.holding);
        if minds && controller != owner && !self.is_hostile(controller, owner) {
            self.room_for(Resource::Hostilities)?;
        }
        Ok(())
    }

    /// An actor stopped being hostile to another by its own choice: any
    /// grudge it bore them goes with it.
    pub(crate) fn drop_grudge(&mut self, actor: ActorId, toward: ActorId) {
        if let Some(wake) = self
            .grudges
            .remove(&(actor, toward))
            .and_then(|grudge| grudge.wake)
        {
            self.agenda.cancel(wake);
        }
    }

    /// A party has come to a place. If someone else controls it and
    /// minds, they are provoked.
    pub(crate) fn trespassed(&mut self, party: PartyId, place: PlaceId) -> Result<(), SimError> {
        let Some(controller) = self.place(place)?.controller else {
            return Ok(());
        };
        // Asked first so that a world with no tempers pays nothing more
        // for an arrival.
        if !self.tempers.contains_key(&controller) {
            return Ok(());
        }
        let owner = self.party(party)?.owner;
        self.provoke(controller, owner, Provocation::Trespass { place, party })
    }

    /// The day a grudge was due to end.
    pub(crate) fn run_calm(
        &mut self,
        actor: ActorId,
        toward: ActorId,
        key: WakeKey,
    ) -> Result<(), SimError> {
        match self.grudges.get(&(actor, toward)) {
            Some(grudge) if grudge.wake == Some(key) => {}
            // A grudge has one wake booked and cancels it when it is fed
            // or dropped, so any other wake means the agenda and the
            // grudges disagree.
            _ => {
                return Err(SimError::Broken(vec![Violation::new(
                    Rule::AgendaMatchesProcesses,
                    format!("a grudge of {actor} against {toward} came due that was not waiting"),
                )]))
            }
        }
        // Not while they are still standing on its ground: that is the
        // thing it minds, going on. One pass over the parties holding
        // anywhere, once, on the day itself.
        let still_there = self.holding.iter().any(|((place, _), holder)| {
            *holder == toward
                && self
                    .places
                    .get(place)
                    .is_some_and(|record| record.controller == Some(actor))
        });
        let again = match self.tempers.get(&actor).and_then(|temper| temper.lasts) {
            Some(lasts) if still_there => Some(lasts),
            _ => None,
        };
        if let Some(lasts) = again {
            let wake = self.book(lasts, Wake::Calm(actor, toward))?;
            if let Some(grudge) = self.grudges.get_mut(&(actor, toward)) {
                grudge.wake = Some(wake);
            }
            return Ok(());
        }
        if still_there {
            // The temper now says grudges last: this one does too.
            if let Some(grudge) = self.grudges.get_mut(&(actor, toward)) {
                grudge.wake = None;
            }
            return Ok(());
        }
        self.grudges.remove(&(actor, toward));
        self.stand(actor, toward, false)
    }

    pub(crate) fn find_temper_violations(
        &self,
        out: &mut Vec<Violation>,
        waiting: &mut BTreeMap<WakeKey, Wake>,
    ) {
        for (actor, temper) in &self.tempers {
            if !self.actors.contains_key(actor) {
                out.push(Violation::new(
                    Rule::ReferencesResolve,
                    format!("unknown {actor} has a temper"),
                ));
            }
            let nothing = !temper.war && !temper.holding && temper.trespass.is_none();
            if nothing || temper.lasts.is_some_and(|lasts| lasts.is_zero()) {
                out.push(Violation::new(
                    Rule::NoEmptyRecords,
                    format!("the temper of {actor} minds nothing, or forgets at once"),
                ));
            }
        }
        for ((actor, toward), grudge) in &self.grudges {
            if let Some(wake) = grudge.wake {
                waiting.insert(wake, Wake::Calm(*actor, *toward));
            }
            if !self.tempers.contains_key(actor) || !self.hostile.contains(&(*actor, *toward)) {
                out.push(Violation::new(
                    Rule::IndexesAgree,
                    format!(
                        "{actor} bears {toward} a grudge with no temper, or without being hostile"
                    ),
                ));
            }
        }
    }
}
