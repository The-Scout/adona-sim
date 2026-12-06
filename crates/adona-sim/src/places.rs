//! Places: the sites on the map.
//!
//! A place is somewhere things can be and something an actor can control.
//! What kind of site it is (a city, a mine, a ruin) is a tag for the scenario
//! to read, not a type the engine switches on: what a place can do follows
//! from what is actually there.

use crate::agenda::WakeKey;
use crate::ids::*;
use crate::ledger::{Money, Share};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// A point on the map, in metres from the scenario's chosen origin.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub struct Position {
    pub x: i64,
    pub y: i64,
}

/// The people who live at a place, as the scenario describes them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeopleSpec {
    /// The actor that stands for the households here: wages are paid into
    /// its treasury, and what the people spend comes out of it.
    pub households: ActorId,
    /// How many people here can work.
    pub workers: u64,
    /// What one worker is paid for one day of work.
    pub wage: Money,
    /// How they live: what they use up and shop for. `None` for people
    /// who need nothing from anyone.
    #[serde(default)]
    pub living: Option<LivingId>,
}

/// The people who live at a place. They are counted, not named: a pool of
/// workers that employers draw on and pay. Whoever is employed is not
/// available to anyone else until the work is done.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct People {
    pub households: ActorId,
    pub workers: u64,
    /// How many of the workers are at work right now.
    pub employed: u64,
    /// How many of the workers are away serving in the crews of parties.
    #[serde(default)]
    pub serving: u64,
    pub wage: Money,
    pub living: Option<LivingId>,
    /// The wake booked for their next shopping day, when they have a way
    /// of living to shop for.
    pub shops: Option<WakeKey>,
    /// Growth or loss that has not yet come to a whole person, in
    /// millionths of one. Below zero it is owed: more are due to be lost
    /// than were free to go. See [`crate::households`].
    #[serde(default)]
    pub tally: i64,
}

/// What whoever controls a place takes of the money that changes hands
/// there. It goes to the controller of the moment, so a place that is
/// taken pays its new holder from then on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Taxes {
    /// Taken from what a seller is paid for goods sold here.
    #[serde(default)]
    pub on_sales: Share,
    /// Taken from wages paid to the people here.
    #[serde(default)]
    pub on_wages: Share,
}

impl People {
    /// Workers neither at work nor serving in a crew.
    pub fn free(&self) -> u64 {
        self.workers
            .saturating_sub(self.employed)
            .saturating_sub(self.serving)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaceSpec {
    pub key: String,
    pub name: String,
    pub position: Position,
    /// Who holds the place at the start; `None` for unclaimed ground.
    #[serde(default)]
    pub controller: Option<ActorId>,
    /// Who lives here, if anyone does.
    #[serde(default)]
    pub people: Option<PeopleSpec>,
    #[serde(default)]
    pub taxes: Taxes,
    #[serde(default)]
    pub tags: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub id: PlaceId,
    pub key: String,
    pub name: String,
    pub position: Position,
    pub controller: Option<ActorId>,
    pub people: Option<People>,
    pub taxes: Taxes,
    pub tags: BTreeSet<String>,
}
