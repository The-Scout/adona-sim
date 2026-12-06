//! Spoils: what becomes of an enemy's property on ground one controls.
//!
//! Controlling a place does not make what stands there one's own. It
//! does let an actor take, by command, everything an enemy has lying
//! loose or set out for sale there: works, stores, and whatever a fallen
//! party left behind. Works that were running stop, and the run in
//! progress is lost. What the enemy's parties there carry is not touched,
//! and nothing can be taken from an enemy who has a party holding the
//! place: that has to be settled first, by a battle.
//!
//! The standing instructions the enemy left at the place go with what
//! they were about. Whoever takes the works takes over the steward that
//! ran them, with its duties as they stood, unless the taker has left
//! instructions of its own there already. So a mill that changes hands
//! is grinding for its new owner by the steward's next review, bought
//! for and sold from with the new owner's money and goods, and a taker
//! who wants it run differently says so. See [`crate::stewards`].
//!
//! Only enemies can be robbed. What belongs to anyone else there, the
//! people of the place included, stays theirs whoever comes to control
//! it.
//!
//! With the `spoils` [rule](crate::rules) set, taking a place takes all
//! of this at once from every enemy of the taker who has anything there.
//! It is the same seizure a command would make, so a scenario without
//! the rule loses nothing but the automation.

use crate::events::EventKind;
use crate::ids::*;
use crate::market::{Closing, Side};
use crate::things::Holder;
use crate::world::World;
use crate::SimError;
use std::collections::BTreeSet;

impl World {
    /// Refuses unless `by` may take what `from` has at `place`.
    fn may_seize(&self, by: ActorId, place: PlaceId, from: ActorId) -> Result<(), SimError> {
        if self.place(place)?.controller != Some(by) {
            return Err(SimError::NotController { actor: by, place });
        }
        self.actor(from)?;
        if !self.at_war(by, from) {
            return Err(SimError::NotAtWar {
                actor: by,
                with: from,
            });
        }
        if self.holders_at(place).contains(&from) {
            return Err(SimError::Guarded { place, by: from });
        }
        Ok(())
    }

    /// Takes for `by` everything `from` has lying loose or on offer at a
    /// place `by` controls, and returns how many things changed hands.
    pub(crate) fn seize(
        &mut self,
        by: ActorId,
        place: PlaceId,
        from: ActorId,
    ) -> Result<u64, SimError> {
        self.may_seize(by, place, from)?;
        // Both lists are made before anything moves, so that finding
        // nothing to take changes nothing.
        let offers: Vec<OrderId> = self
            .orders_by
            .get(&from)
            .into_iter()
            .flatten()
            .copied()
            .filter(|id| {
                self.orders
                    .get(id)
                    .is_some_and(|order| order.side == Side::Sell && order.stand.place == place)
            })
            .collect();
        let lying = |world: &World| -> Vec<ThingId> {
            world
                .things
                .owned_at(Holder::Place(place), from)
                .map(|thing| thing.id)
                .collect()
        };
        if offers.is_empty() && lying(self).is_empty() {
            return Err(SimError::NothingToDo);
        }
        // What was set out for sale comes off the stall first, back to
        // lying loose, where it is taken with the rest.
        for offer in offers {
            self.close_order(offer, Closing::Seized)?;
        }
        let mut taken: u64 = 0;
        // Everything taken is looked into in turn: what the enemy has
        // inside it is taken too, however deep. Fitted parts already go
        // with their host, and are looked into as well.
        let mut open: Vec<ThingId> = Vec::new();
        for thing in lying(self) {
            // Works change hands idle: whatever they were making is lost.
            self.abort_jobs_at(thing)?;
            open.push(self.hand_over(thing, None, by, Holder::Place(place))?);
            taken = taken.checked_add(1).ok_or(SimError::Overflow)?;
        }
        while let Some(host) = open.pop() {
            let inside = Holder::Inside(host);
            let cargo: Vec<ThingId> = self
                .things
                .owned_at(inside, from)
                .map(|thing| thing.id)
                .collect();
            for thing in cargo {
                open.push(self.hand_over(thing, None, by, inside)?);
                taken = taken.checked_add(1).ok_or(SimError::Overflow)?;
            }
            open.extend(self.things.parts(host).map(|part| part.id));
        }
        self.emit(EventKind::Seized {
            place,
            from,
            by,
            things: taken,
        });
        self.hand_steward_over(place, from, by)?;
        Ok(taken)
    }

    /// What taking a place brings with it, where the rules say it brings
    /// anything: all that the taker's enemies have there, apart from any
    /// who are holding the place themselves.
    pub(crate) fn take_spoils(&mut self, place: PlaceId, by: ActorId) -> Result<(), SimError> {
        if !self.rules.spoils {
            return Ok(());
        }
        let holders = self.holders_at(place);
        let owners: BTreeSet<ActorId> = self
            .things
            .at(Holder::Place(place))
            .chain(self.things.at(Holder::Stall(place)))
            .map(|thing| thing.owner)
            .filter(|owner| self.at_war(by, *owner) && !holders.contains(owner))
            .collect();
        for owner in owners {
            self.seize(by, place, owner)?;
        }
        Ok(())
    }
}
