//! The consistency check.
//!
//! [`World::check`](crate::World::check) proves, from the state alone, that
//! the rules the simulation promises still hold. It is deliberately
//! independent of the code paths that change the world: it recomputes totals
//! and indexes from scratch and compares, so a bug in a mutation cannot hide
//! behind the bookkeeping that mutation also updated.
//!
//! It walks everything, so it is for tests, tools and checkpoints, not for
//! every step of a running game.

use serde::{Deserialize, Serialize};

/// The promises a world keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Rule {
    /// Balances in a currency sum to what was issued; nothing is overdrawn.
    MoneyConserved,
    /// Every id stored in the state names a record that exists.
    ReferencesResolve,
    /// Every thing has an owner and is somewhere that exists, exactly once.
    ThingsAreSomewhere,
    /// No record represents nothing: no empty piles.
    NoEmptyRecords,
    /// Identical goods in the same hands at the same spot are one pile.
    PilesAreMerged,
    /// Parts sit in slots that exist, accept them, and hold nothing else.
    PartsFitTheirSlots,
    /// Cargo is inside containers that can carry it.
    CargoFitsItsContainer,
    /// Every party has members that can move, belongs to their owner, and is
    /// at a place or on a route that exists.
    PartiesAreWellFormed,
    /// What is in the ground only ever goes down.
    DepositsOnlyShrink,
    /// No recipe makes more mass than it uses.
    RecipesBalance,
    /// Every job is run by its operator's own facility, standing at a
    /// place.
    JobsAreWellFormed,
    /// The workers a place counts as employed are exactly the workers its
    /// jobs are keeping busy, and never more than live there.
    PeopleAreAccountedFor,
    /// Every offer has its goods set aside and every bid has its money set
    /// aside: what stands on a place's stalls is exactly what the open
    /// offers there add up to, and what an actor holds back is exactly
    /// what its open bids could cost and its contracts have set aside.
    OrdersAreBacked,
    /// No bid is left standing beside an offer from someone else that it
    /// could have taken.
    BooksAreSettled,
    /// Every waiting process has exactly one wake booked, and every booked
    /// wake has a process waiting for it, none of them in the past.
    AgendaMatchesProcesses,
    /// Lookup structures say the same thing as the records they summarise.
    IndexesAgree,
    /// Every party listed as holding a place is standing there, and each
    /// place's control and claims are what its holders make them: free
    /// ground with one holder has been taken, a claim runs exactly where
    /// one enemy of the controller holds unopposed, and nowhere else.
    GroundIsReckoned,
    /// A battle is being fought exactly where parties of actors at war
    /// hold the same place, and the harm a thing carries is less than
    /// would have destroyed it.
    BattlesAreFought,
    /// An actor is down as watching a place exactly while it controls it
    /// or has a party standing there, and what anyone remembers of a
    /// place is of a moment that has been.
    KnowledgeIsKept,
    /// Every contract is between actors who could have made it, on terms
    /// an offer could have been made on, and about something that is
    /// still there and still undecided.
    ContractsAreKept,
    /// The id counter is ahead of every id in use.
    IdsAreUnique,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Violation {
    pub rule: Rule,
    pub detail: String,
}

impl Violation {
    pub(crate) fn new(rule: Rule, detail: String) -> Violation {
        Violation { rule, detail }
    }
}

impl std::fmt::Display for Violation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}: {}", self.rule, self.detail)
    }
}
