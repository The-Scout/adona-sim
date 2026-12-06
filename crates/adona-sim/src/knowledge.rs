//! Knowledge: what each actor knows of each place.
//!
//! An actor knows a place as it is for as long as it has someone there:
//! while it controls the place or has a party standing at it. The moment
//! it has nobody there, what it knows stops. It remembers the place as it
//! was at that moment and learns nothing more until it has someone there
//! again, or somebody tells it. A place it has never had anyone at, and
//! has never been told of, it knows nothing about.
//!
//! What is known of a place is who controls it and what forces stand
//! there: for each actor with parties at it, the harm they would do in a
//! round of battle and the harm they could take, counted apart for the
//! parties holding the place and for those only standing at it.
//!
//! Knowing can be passed on. An actor can tell another what it knows of a
//! place, and the other then knows it as of the same moment, unless it
//! knows better already. Telling takes no time and costs nothing here;
//! what it is worth is between the two of them.
//!
//! Nothing here polls, and nothing is copied while an actor is watching:
//! what a watcher knows is read from the world as it stands. Who is
//! watching what is looked at again at just the places a change touches,
//! which is where a party forms, arrives, leaves or ceases to exist and
//! where control changes hands, and a memory is written only at the
//! moment an actor stops watching.
//!
//! This is what whatever decides for an actor is allowed to see. A
//! marshal (see [`crate::marshals`]) picks where to send an actor's
//! forces from it and from nothing else.

use crate::check::{Rule, Violation};
use crate::events::EventKind;
use crate::ids::*;
use crate::things::{Body, Holder};
use crate::time::SimTime;
use crate::world::World;
use crate::SimError;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// How an actor knows a place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Known {
    /// It has someone there, and knows the place as it is.
    Watching,
    /// It has nobody there, and knows the place as it was.
    Remembered(Memory),
}

/// What is kept of a place nobody of the actor's is at. The forces that
/// stood there are kept beside it, one record for each actor that had
/// any.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Memory {
    /// The moment it describes.
    pub at: SimTime,
    pub controller: Option<ActorId>,
    /// Who told the actor, if it did not see for itself.
    pub from: Option<ActorId>,
}

/// What some parties come to in a fight.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Force {
    /// The harm they would do in a round of battle where they stand.
    pub strength: u64,
    /// The harm they could take before the last of them fell.
    pub can_take: u64,
}

/// What one actor has standing at a place.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Presence {
    /// Its parties under orders to hold the place.
    pub holding: Force,
    /// Its parties that are only standing there.
    pub standing: Force,
}

/// What an actor knows of a place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sighting {
    /// The moment this describes: now, for an actor that is watching.
    pub at: SimTime,
    /// Whether the actor has someone there to see for it.
    pub watching: bool,
    /// Who told the actor, if it did not see for itself.
    pub from: Option<ActorId>,
    pub controller: Option<ActorId>,
    /// What each actor had standing there.
    pub forces: BTreeMap<ActorId, Presence>,
}

impl World {
    /// Whether an actor has someone at a place: it controls it, or has a
    /// party standing there.
    pub fn watches(&self, actor: ActorId, place: PlaceId) -> bool {
        self.known.get(&(actor, place)) == Some(&Known::Watching)
    }

    /// How an actor knows each place it knows anything of.
    pub fn known_to(&self, actor: ActorId) -> impl Iterator<Item = (PlaceId, &Known)> {
        self.known
            .range((actor, PlaceId(0))..=(actor, PlaceId(u64::MAX)))
            .map(|((_, place), known)| (*place, known))
    }

    /// What stands at a place at this moment, by whose it is. This is the
    /// truth of the matter, for hosts and for whoever is watching; what
    /// an actor may act on is [`World::knows`].
    pub fn forces_at(&self, place: PlaceId) -> Result<BTreeMap<ActorId, Presence>, SimError> {
        let mut forces: BTreeMap<ActorId, Presence> = BTreeMap::new();
        for party in self.parties_at(place) {
            let mut members = false;
            let mut can_take: u64 = 0;
            for member in self.things.at(Holder::Party(party.id)) {
                if let Body::Serial { design, .. } = member.body {
                    members = true;
                    can_take = can_take
                        .checked_add(self.left_to_take(member.id, design)?)
                        .ok_or(SimError::Overflow)?;
                }
            }
            if !members {
                // A party whose last member has just fallen is about to
                // cease, and is nothing to see.
                continue;
            }
            let strength = self.strength_of(party.id)?;
            let presence = forces.entry(party.owner).or_default();
            let force = if self.holding.contains_key(&(place, party.id)) {
                &mut presence.holding
            } else {
                &mut presence.standing
            };
            force.strength = force
                .strength
                .checked_add(strength)
                .ok_or(SimError::Overflow)?;
            force.can_take = force
                .can_take
                .checked_add(can_take)
                .ok_or(SimError::Overflow)?;
        }
        Ok(forces)
    }

    /// What an actor knows of a place: as it is if the actor is watching
    /// it, as it was when the actor last saw or heard if not, and nothing
    /// if it never has.
    pub fn knows(&self, actor: ActorId, place: PlaceId) -> Result<Option<Sighting>, SimError> {
        self.actor(actor)?;
        let record = self.place(place)?;
        Ok(match self.known.get(&(actor, place)) {
            None => None,
            Some(Known::Watching) => Some(Sighting {
                at: self.now,
                watching: true,
                from: None,
                controller: record.controller,
                forces: self.forces_at(place)?,
            }),
            Some(Known::Remembered(memory)) => Some(Sighting {
                at: memory.at,
                watching: false,
                from: memory.from,
                controller: memory.controller,
                forces: self
                    .sighted
                    .range((actor, place, ActorId(0))..=(actor, place, ActorId(u64::MAX)))
                    .map(|((_, _, whose), presence)| (*whose, *presence))
                    .collect(),
            }),
        })
    }

    /// Whether an actor has someone at a place, worked out from the
    /// place and the parties there and not from what is recorded.
    fn has_someone_at(&self, actor: ActorId, place: PlaceId) -> bool {
        self.places
            .get(&place)
            .is_some_and(|record| record.controller == Some(actor))
            || self.parties_at(place).any(|party| party.owner == actor)
    }

    /// Brings what is recorded of an actor's watch on a place into line
    /// with whether it has anyone there now. Called wherever that can
    /// have changed. An actor that has just lost its last eyes on a place
    /// remembers it as it stands at this moment.
    pub(crate) fn look_again(&mut self, actor: ActorId, place: PlaceId) -> Result<(), SimError> {
        match (
            self.has_someone_at(actor, place),
            self.watches(actor, place),
        ) {
            (true, false) => {
                // Seeing for itself replaces whatever it remembered.
                self.forget_forces(actor, place);
                self.known.insert((actor, place), Known::Watching);
            }
            (false, true) => {
                let memory = Memory {
                    at: self.now,
                    controller: self.place(place)?.controller,
                    from: None,
                };
                let forces = self.forces_at(place)?;
                self.remember(actor, place, memory, forces);
                self.emit(EventKind::LostSight { actor, place });
            }
            _ => {}
        }
        Ok(())
    }

    /// Drops the forces an actor remembers at a place.
    fn forget_forces(&mut self, actor: ActorId, place: PlaceId) {
        // Collected first because removing changes what is listed.
        let gone: Vec<(ActorId, PlaceId, ActorId)> = self
            .sighted
            .range((actor, place, ActorId(0))..=(actor, place, ActorId(u64::MAX)))
            .map(|(key, _)| *key)
            .collect();
        for key in gone {
            self.sighted.remove(&key);
        }
    }

    /// Replaces what an actor remembers of a place.
    fn remember(
        &mut self,
        actor: ActorId,
        place: PlaceId,
        memory: Memory,
        forces: BTreeMap<ActorId, Presence>,
    ) {
        self.forget_forces(actor, place);
        self.known.insert((actor, place), Known::Remembered(memory));
        for (whose, presence) in forces {
            self.sighted.insert((actor, place, whose), presence);
        }
    }

    /// Starts an actor off knowing a place as it stands. For scenarios:
    /// an actor that is watching the place already needs no telling.
    pub(crate) fn acquaint(&mut self, actor: ActorId, place: PlaceId) -> Result<(), SimError> {
        self.actor(actor)?;
        let controller = self.place(place)?.controller;
        if self.watches(actor, place) {
            return Ok(());
        }
        let memory = Memory {
            at: self.now,
            controller,
            from: None,
        };
        let forces = self.forces_at(place)?;
        self.remember(actor, place, memory, forces);
        Ok(())
    }

    /// One actor tells another what it knows of a place.
    pub(crate) fn tell(
        &mut self,
        by: ActorId,
        to: ActorId,
        place: PlaceId,
    ) -> Result<(), SimError> {
        if by == to {
            return Err(SimError::Oneself);
        }
        self.actor(to)?;
        let Some(sighting) = self.knows(by, place)? else {
            return Err(SimError::KnowsNothing { actor: by, place });
        };
        match self.known.get(&(to, place)) {
            // Nothing to learn from an account no newer than its own.
            Some(Known::Watching) => return Err(SimError::NothingToDo),
            Some(Known::Remembered(memory)) if memory.at >= sighting.at => {
                return Err(SimError::NothingToDo)
            }
            _ => {}
        }
        let memory = Memory {
            at: sighting.at,
            controller: sighting.controller,
            from: Some(by),
        };
        self.remember(to, place, memory, sighting.forces);
        self.emit(EventKind::Told {
            by,
            to,
            place,
            as_of: sighting.at,
        });
        Ok(())
    }

    pub(crate) fn find_knowledge_violations(&self, out: &mut Vec<Violation>) {
        // Who has someone where, worked out from scratch.
        let mut there: BTreeSet<(ActorId, PlaceId)> = BTreeSet::new();
        for place in self.places.values() {
            if let Some(controller) = place.controller {
                there.insert((controller, place.id));
            }
        }
        for (place, parties) in &self.parties_at {
            for party in parties {
                if let Some(record) = self.parties.get(party) {
                    there.insert((record.owner, *place));
                }
            }
        }
        for ((actor, place), known) in &self.known {
            if !self.actors.contains_key(actor) || !self.places.contains_key(place) {
                out.push(Violation::new(
                    Rule::ReferencesResolve,
                    format!(
                        "something is known by {actor} of {place}, and one of them does not exist"
                    ),
                ));
            }
            match known {
                Known::Watching => {
                    if !there.remove(&(*actor, *place)) {
                        out.push(Violation::new(
                            Rule::KnowledgeIsKept,
                            format!("{actor} is down as watching {place} and has nobody there"),
                        ));
                    }
                }
                Known::Remembered(memory) => {
                    let strangers = [memory.controller, memory.from]
                        .into_iter()
                        .flatten()
                        .any(|named| !self.actors.contains_key(&named));
                    if memory.at > self.now || strangers {
                        out.push(Violation::new(
                            Rule::KnowledgeIsKept,
                            format!(
                                "what {actor} remembers of {place} is from the future or names \
                                 an actor that does not exist"
                            ),
                        ));
                    }
                }
            }
        }
        // Whoever is left has someone at a place and is not down as
        // watching it.
        for (actor, place) in there {
            out.push(Violation::new(
                Rule::KnowledgeIsKept,
                format!("{actor} has someone at {place} and is not down as watching it"),
            ));
        }
        for (actor, place, whose) in self.sighted.keys() {
            let remembered = matches!(
                self.known.get(&(*actor, *place)),
                Some(Known::Remembered(_))
            );
            if !remembered || !self.actors.contains_key(whose) {
                out.push(Violation::new(
                    Rule::KnowledgeIsKept,
                    format!(
                        "{actor} has a force of {whose} down at {place} with no memory of the \
                         place to go with it, or {whose} does not exist"
                    ),
                ));
            }
        }
    }
}
