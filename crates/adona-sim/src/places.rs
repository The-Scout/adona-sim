//! Places: the sites on the map.
//!
//! A place is somewhere things can be and something an actor can control.
//! What kind of site it is (a city, a mine, a ruin) is a tag for the scenario
//! to read, not a type the engine switches on: what a place can do follows
//! from what is actually there.

use crate::ids::*;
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaceSpec {
    pub key: String,
    pub name: String,
    pub position: Position,
    /// Who holds the place at the start; `None` for unclaimed ground.
    #[serde(default)]
    pub controller: Option<ActorId>,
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
    pub tags: BTreeSet<String>,
}
