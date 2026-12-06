//! Rulings: how a host tells the world what happened in something it
//! played out itself.
//!
//! The world works everything out for itself, in outline. A game built
//! on it will sometimes want to play a piece of it in detail instead: a
//! battle fought shot by shot, with a player in it. For that the host
//! takes the matter in hand, which stops the world from deciding it,
//! plays it however it likes, and tells the world how it went. That
//! telling is a ruling.
//!
//! A ruling is not a [`Command`](crate::command::Command), because it is
//! nobody's decision. A command is something one actor does, and the
//! world refuses whatever that actor has no right to do; if saying how a
//! battle went were a command, winning one would be something an actor
//! could simply order. Keeping the two apart keeps the command door
//! honest: nothing an actor, its steward or its planning can ask for
//! reaches in here.
//!
//! What both have in common is that they come from outside and so cannot
//! be worked out again from the world alone. A ruling is counted with
//! the commands and recorded with them by a
//! [`Session`](crate::storage::Session), and replaying the two together
//! in order gives the same world.
//!
//! The world does not ask whether a ruling is likely. A player may win
//! against any odds. It does hold a ruling to what is really there: only
//! something standing in the battle can be harmed in it, and only if an
//! enemy is there to have done it. What a ruling says then happens
//! through the same mechanics the world's own working uses (see
//! [`crate::battles`]), so everything that follows from a loss follows
//! from this one too. And like a command, a ruling happens completely or
//! is refused with the world untouched.
//!
//! Only battles can be taken in hand so far.

use crate::ids::*;
use crate::limits::Resource;
use crate::world::World;
use crate::SimError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ruling {
    /// Take the battle at a place in hand. The world fights no more
    /// rounds of it until it is handed back. Everything else goes on as
    /// before: parties come and go, eat and are paid, and the battle
    /// ends of itself when nobody is left there to fight anybody else.
    /// A battle that begins there afterwards is the world's again.
    TakeOver { place: PlaceId },
    /// What harm was done in the battle in hand at a place, by thing,
    /// since the host took it over or last said. A thing that has taken
    /// all it could falls, exactly as in a round the world fought; less
    /// stays with it. Can be given as often as the host likes.
    Fought {
        place: PlaceId,
        harm: BTreeMap<ThingId, u64>,
    },
    /// Give the battle at a place back to the world, which fights its
    /// next round a whole round from now.
    HandBack { place: PlaceId },
}

impl Ruling {
    /// The kinds of record this ruling can add to the world, as
    /// [`Action`](crate::command::Action) has for commands.
    fn may_add(&self) -> &'static [Resource] {
        match self {
            Ruling::TakeOver { .. } => &[],
            // Losses can change who holds a place, which can set a claim
            // running, and can leave an actor with nobody there to see
            // for it.
            Ruling::Fought { .. } => &[Resource::BookedWakes, Resource::Sightings],
            // Handing back books the next round.
            Ruling::HandBack { .. } => &[Resource::BookedWakes],
        }
    }
}

impl World {
    /// Takes a host's word for how something it played out went.
    pub fn rule(&mut self, ruling: &Ruling) -> Result<(), SimError> {
        self.room_for(Resource::PendingEvents)?;
        for what in ruling.may_add() {
            self.room_for(*what)?;
        }
        match ruling {
            Ruling::TakeOver { place } => self.take_over(*place)?,
            Ruling::Fought { place, harm } => self.fought(*place, harm)?,
            Ruling::HandBack { place } => self.hand_back(*place)?,
        }
        self.inputs_applied = self
            .inputs_applied
            .checked_add(1)
            .ok_or(SimError::Overflow)?;
        Ok(())
    }
}
