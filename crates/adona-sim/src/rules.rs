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

use crate::ledger::Share;
use crate::time::Span;
use crate::SimError;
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
    /// How battles go. `None` means nobody fights: parties of enemies
    /// holding the same place only stop each other's claims. See
    /// [`crate::battles`].
    pub fighting: Option<Fighting>,
    /// Whether taking a place takes what the taker's enemies have there.
    /// Unset, nothing changes hands by itself: whoever controls a place
    /// can still seize by command. See [`crate::spoils`].
    pub spoils: bool,
}

/// How battles go in this world.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fighting {
    /// How long one round of a battle lasts: how often each side does the
    /// other the harm its strength comes to.
    pub every: Span,
    /// What fighting on its own ground is worth: whoever controls a place
    /// fights there with this share of its strength added.
    #[serde(default)]
    pub home_edge: Share,
    /// Of the crew of a thing lost in battle, the share who die with it.
    /// The rest go home.
    #[serde(default)]
    pub crew_lost: Share,
    /// If set, a round is decided by a throw of dice and not by what
    /// each side's strength comes to: whoever is beaten loses all it has
    /// holding there at once, and `home_edge` plays no part.
    #[serde(default)]
    pub dice: Option<Throw>,
}

/// How a round of a battle is decided by dice. Each actor with an enemy
/// at the place throws, and counts the highest few of what it threw.
/// Between two enemies the lower count is beaten. Level, whichever of
/// the two controls the place wins, and if neither does nobody is beaten
/// and they throw again next round.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Throw {
    /// How many faces a die has, numbered from one.
    pub sides: u8,
    /// How many dice an actor throws on ground it does not control.
    pub attacker: u8,
    /// How many dice whoever controls the ground throws.
    pub defender: u8,
    /// How many of its dice, the highest, each actor counts.
    pub keep: u8,
}

impl Rules {
    /// Refuses rules no world could run by: a period of no length, which
    /// would have its process wake itself at the same instant for ever,
    /// or a share of more than the whole.
    pub fn validate(&self) -> Result<(), SimError> {
        let periods = [
            self.pay_every,
            self.supply_every,
            self.fighting.map(|fighting| fighting.every),
        ];
        if periods.iter().flatten().any(|period| period.is_zero()) {
            return Err(SimError::InvalidDefinition(
                "a rule's period must be a positive time",
            ));
        }
        if let Some(fighting) = self.fighting {
            if !fighting.home_edge.is_valid() || !fighting.crew_lost.is_valid() {
                return Err(SimError::InvalidDefinition(
                    "a share cannot be more than the whole",
                ));
            }
            let empty = |throw: Throw| {
                throw.sides == 0 || throw.attacker == 0 || throw.defender == 0 || throw.keep == 0
            };
            if fighting.dice.is_some_and(empty) {
                return Err(SimError::InvalidDefinition(
                    "a throw needs dice with faces, at least one for each side, and at least \
                     one counted",
                ));
            }
        }
        Ok(())
    }
}

impl crate::world::World {
    /// The rules this world runs by.
    pub fn rules(&self) -> Rules {
        self.rules
    }
}
