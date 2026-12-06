//! Relations: who is at war with whom.
//!
//! Each actor says for itself whether it is hostile to another. Two
//! actors are at war while either of them is hostile to the other, and at
//! peace when neither is. So it takes one to start a war and both to end
//! it, with no treaty to keep track of: an actor that stops being hostile
//! has offered peace, and the war ends when the other does the same.
//!
//! Actors who have said nothing about each other are at peace. Only what
//! was said is stored, so a world of many actors who mostly ignore one
//! another costs nothing.
//!
//! Being at war is what lets one actor take another's ground by holding
//! it (see [`crate::holding`]). It does not by itself stop the two
//! trading or sharing a road.
//!
//! An actor can also say ahead of time what makes it hostile, and leave
//! it at that: see [`crate::tempers`].

use crate::check::{Rule, Violation};
use crate::events::EventKind;
use crate::ids::*;
use crate::limits::Resource;
use crate::tempers::Provocation;
use crate::world::World;
use crate::SimError;
use std::collections::BTreeSet;

impl World {
    /// Whether `actor` has itself chosen to be hostile to `other`,
    /// whatever `other` has chosen.
    pub fn is_hostile(&self, actor: ActorId, other: ActorId) -> bool {
        self.hostile.contains(&(actor, other))
    }

    /// Whether two actors are at war: either is hostile to the other.
    pub fn at_war(&self, a: ActorId, b: ActorId) -> bool {
        self.is_hostile(a, b) || self.is_hostile(b, a)
    }

    /// Every hostility there is, as who is hostile and to whom.
    pub fn hostilities(&self) -> impl Iterator<Item = (ActorId, ActorId)> + '_ {
        self.hostile.iter().copied()
    }

    /// Makes `actor` hostile to `toward`, or no longer so. If that starts
    /// or ends a war between them, ground one of them is holding on the
    /// other's land is looked at again.
    pub(crate) fn set_stance(
        &mut self,
        actor: ActorId,
        toward: ActorId,
        hostile: bool,
    ) -> Result<(), SimError> {
        if hostile && !self.is_hostile(actor, toward) {
            self.room_for(Resource::Hostilities)?;
        }
        self.stand(actor, toward, hostile)
    }

    /// [`set_stance`](World::set_stance) without asking whether there is
    /// room for one more hostility: for one that comes about while the
    /// world is running, which like anything a wake adds is counted
    /// between instants (see [`crate::limits`]).
    pub(crate) fn stand(
        &mut self,
        actor: ActorId,
        toward: ActorId,
        hostile: bool,
    ) -> Result<(), SimError> {
        self.actor(actor)?;
        self.actor(toward)?;
        if actor == toward {
            return Err(SimError::Oneself);
        }
        let was_at_war = self.at_war(actor, toward);
        if hostile {
            if self.is_hostile(actor, toward) {
                return Err(SimError::NothingToDo);
            }
            self.hostile.insert((actor, toward));
        } else if !self.hostile.remove(&(actor, toward)) {
            return Err(SimError::NothingToDo);
        } else {
            // Peace of its own choosing ends a grudge too.
            self.drop_grudge(actor, toward);
        }
        self.emit(EventKind::StanceSet {
            actor,
            toward,
            hostile,
        });
        let at_war = self.at_war(actor, toward);
        if at_war == was_at_war {
            return self.resented(actor, toward, hostile);
        }
        self.emit(if at_war {
            EventKind::WarBegan {
                by: actor,
                on: toward,
            }
        } else {
            EventKind::PeaceMade {
                by: actor,
                with: toward,
            }
        });
        // A war or a peace between these two can only matter where one of
        // them is holding ground. Places are gathered first because
        // looking at one again can change the claims being read.
        let places: BTreeSet<PlaceId> = self
            .holding
            .iter()
            .filter(|(_, holder)| **holder == actor || **holder == toward)
            .map(|((place, _), _)| *place)
            .collect();
        for place in places {
            self.reckon(place)?;
        }
        self.resented(actor, toward, hostile)
    }

    /// Being made hostile to is something the other may mind (see
    /// [`crate::tempers`]). Asked last, when the stance and all that
    /// follows from it are settled.
    fn resented(&mut self, actor: ActorId, toward: ActorId, hostile: bool) -> Result<(), SimError> {
        if hostile {
            self.provoke(toward, actor, Provocation::War)?;
        }
        Ok(())
    }

    pub(crate) fn find_relation_violations(&self, out: &mut Vec<Violation>) {
        for (actor, toward) in &self.hostile {
            let known = self.actors.contains_key(actor) && self.actors.contains_key(toward);
            if !known || actor == toward {
                out.push(Violation::new(
                    Rule::ReferencesResolve,
                    format!("{actor} is hostile to {toward}, and one of them is unknown or they are the same"),
                ));
            }
        }
    }
}
