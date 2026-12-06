//! Actors: whoever can own, pay and decide.
//!
//! A state, a company, a lone trader and the households of a town are all
//! the same kind of record here. What sets them apart is data: their tags,
//! what they own, and (later) how they make decisions. Keeping one kind
//! means every rule about owning and paying is written once and applies to
//! all of them, the player's company included.

use crate::ids::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActorSpec {
    pub key: String,
    pub name: String,
    /// The currency its treasury is kept in.
    pub currency: CurrencyId,
    #[serde(default)]
    pub tags: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Actor {
    pub id: ActorId,
    pub key: String,
    pub name: String,
    pub tags: BTreeSet<String>,
    /// The account its ordinary income and spending go through.
    pub treasury: AccountId,
    /// Money set aside against the bids it has standing and the
    /// contracts it is party to, kept apart from the treasury so it
    /// cannot be spent twice. Opened the first time the actor sets any
    /// aside.
    #[serde(default)]
    pub held: Option<AccountId>,
}
