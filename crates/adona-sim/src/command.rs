//! Commands: how anything from outside changes the world.
//!
//! A command says which actor is acting and what they do. The player's
//! company, a faction's planning, an admin tool and a mod all go through
//! this one door, under the same rules. That is what makes the list of
//! accepted commands, with their times, a complete account of everything
//! that was decided, and so enough to rebuild the world from a snapshot.
//!
//! A command either happens completely or is refused with the world
//! untouched. This module decides whether the actor *may* do the thing; the
//! mechanics it calls decide whether the thing is physically and financially
//! possible.

use crate::events::{Ending, Reason};
use crate::ids::*;
use crate::ledger::Money;
use crate::things::Holder;
use crate::world::World;
use crate::SimError;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Command {
    pub actor: ActorId,
    pub action: Action,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    /// Pay another actor from the treasury.
    Pay { to: ActorId, amount: Money },
    /// Make another actor the owner of a thing. The thing stays where it is.
    /// `quantity` picks part of a pile; `None` means all of it.
    Give {
        thing: ThingId,
        quantity: Option<u64>,
        to: ActorId,
    },
    /// Load a thing into a container that is in the same place.
    Stow {
        thing: ThingId,
        quantity: Option<u64>,
        into: ThingId,
    },
    /// Unload a thing from its container onto the ground the container is on.
    Unstow {
        thing: ThingId,
        quantity: Option<u64>,
    },
    /// Fit a part to a slot of a host that is in the same place.
    Fit {
        part: ThingId,
        host: ThingId,
        slot: u16,
    },
    /// Remove a fitted part and leave it where its host is.
    Unfit { part: ThingId },
    /// Destroy one's own goods.
    Destroy {
        thing: ThingId,
        quantity: Option<u64>,
    },
    /// Begin working a deposit at a place the actor controls.
    StartWorks { deposit: DepositId },
    /// Stop working a deposit.
    StopWorks { deposit: DepositId },
}

/// What an accepted command produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Receipt {
    Done,
    /// The record the goods concerned are in now.
    Thing(ThingId),
}

impl World {
    pub fn apply(&mut self, command: &Command) -> Result<Receipt, SimError> {
        let actor = command.actor;
        self.actor(actor)?;
        let receipt = match command.action {
            Action::Pay { to, amount } => {
                let from = self.actor(actor)?.treasury;
                let to = self.actor(to)?.treasury;
                self.pay(from, to, amount, Reason::Payment)?;
                Receipt::Done
            }
            Action::Give {
                thing,
                quantity,
                to,
            } => {
                let holder = self.owned_loose(actor, thing)?;
                Receipt::Thing(self.hand_over(thing, quantity, to, holder)?)
            }
            Action::Stow {
                thing,
                quantity,
                into,
            } => {
                let from = self.owned_loose(actor, thing)?;
                let container = self.owned(actor, into)?;
                if self.things.site(from)? != self.things.site(container)? {
                    return Err(SimError::NotTogether);
                }
                Receipt::Thing(self.hand_over(thing, quantity, actor, Holder::Inside(into))?)
            }
            Action::Unstow { thing, quantity } => {
                let record = *self.things.get(thing)?;
                let Holder::Inside(container) = record.holder else {
                    return Err(SimError::NotHeldByThing(thing));
                };
                // Either party may unload: the cargo's owner, or whoever
                // owns the container it is sitting in.
                if record.owner != actor && self.things.get(container)?.owner != actor {
                    return Err(SimError::NotOwner { actor, thing });
                }
                let ground = self.things.site(record.holder)?;
                Receipt::Thing(self.hand_over(thing, quantity, record.owner, ground)?)
            }
            Action::Fit { part, host, slot } => {
                let from = self.owned_loose(actor, part)?;
                let host_holder = self.owned(actor, host)?;
                if self.things.site(from)? != self.things.site(host_holder)? {
                    return Err(SimError::NotTogether);
                }
                Receipt::Thing(self.hand_over(part, None, actor, Holder::Fitted { host, slot })?)
            }
            Action::Unfit { part } => {
                let holder = self.owned(actor, part)?;
                if !matches!(holder, Holder::Fitted { .. }) {
                    return Err(SimError::NotHeldByThing(part));
                }
                let ground = self.things.site(holder)?;
                Receipt::Thing(self.hand_over(part, None, actor, ground)?)
            }
            Action::Destroy { thing, quantity } => {
                self.owned_loose(actor, thing)?;
                self.remove(thing, quantity, Ending::Destroyed)?;
                Receipt::Done
            }
            Action::StartWorks { deposit } => {
                let place = self.deposit(deposit)?.place;
                if self.place(place)?.controller != Some(actor) {
                    return Err(SimError::NotController { actor, place });
                }
                self.start_works(deposit, actor)?;
                Receipt::Done
            }
            Action::StopWorks { deposit } => {
                let record = self.deposit(deposit)?;
                let Some(works) = record.works else {
                    return Err(SimError::NotWorked(deposit));
                };
                if works.operator != actor {
                    return Err(SimError::NotController {
                        actor,
                        place: record.place,
                    });
                }
                self.stop_works(deposit)?;
                Receipt::Done
            }
        };
        self.commands_applied = self
            .commands_applied
            .checked_add(1)
            .ok_or(SimError::Overflow)?;
        Ok(receipt)
    }

    /// The holder of a thing, provided `actor` owns it.
    fn owned(&self, actor: ActorId, thing: ThingId) -> Result<Holder, SimError> {
        let record = self.things.get(thing)?;
        if record.owner != actor {
            return Err(SimError::NotOwner { actor, thing });
        }
        Ok(record.holder)
    }

    /// As [`World::owned`], and the thing must not be fitted to a host. A
    /// fitted part goes wherever its host goes and belongs to whoever owns
    /// the host, so it has to come off before it can be dealt with alone.
    fn owned_loose(&self, actor: ActorId, thing: ThingId) -> Result<Holder, SimError> {
        let holder = self.owned(actor, thing)?;
        if matches!(holder, Holder::Fitted { .. }) {
            return Err(SimError::Fitted(thing));
        }
        Ok(holder)
    }
}
