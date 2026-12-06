//! Places: the sites on the map.
//!
//! A place is somewhere things can be and something an actor can control.
//! What kind of site it is (a city, a mine, a ruin) is a tag for the scenario
//! to read, not a type the engine switches on: what a place can do follows
//! from what is actually there.

use crate::ids::*;
use crate::ledger::Money;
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
    pub wage: Money,
}

impl People {
    /// Workers not at work.
    pub fn free(&self) -> u64 {
        self.workers.saturating_sub(self.employed)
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
    pub tags: BTreeSet<String>,
}
