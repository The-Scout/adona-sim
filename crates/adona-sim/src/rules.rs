//! Rules: the few settings that belong to the world as a whole.
//!
//! Most of what a scenario tunes belongs to something in particular: how
//! long a recipe takes, how fast a design goes, what a place taxes. A rule
//! belongs to no one thing. Each one is off until a scenario sets it, so a
//! world that never mentions a mechanism is a world without it, and no
//! number here was chosen with any one setting in mind.
//!
//! The rules are part of the state: they are saved with the world and two
//! worlds with different rules have different digests, because they will
//! not have the same history.

use crate::time::Span;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Rules {
    /// How long an actor must hold a place of its enemy's with nobody
    /// holding it against them before the place is theirs. With this set,
    /// ground that is nobody's goes at once to the first to hold it.
    /// `None` means holding ground decides nothing and every place keeps
    /// whoever it began with. See [`crate::holding`].
    pub claim_after: Option<Span>,
    /// How often the crews of parties are paid, in advance, at the wage
    /// of the place they were raised from. `None` means crews serve
    /// unpaid. See [`crate::crews`].
    pub pay_every: Option<Span>,
    /// How long a supply period is: how often a party uses up what its
    /// members' designs list. `None` means nothing is used up in
    /// service. See [`crate::supply`].
    pub supply_every: Option<Span>,
}

impl crate::world::World {
    /// The rules this world runs by.
    pub fn rules(&self) -> Rules {
        self.rules
    }
}
