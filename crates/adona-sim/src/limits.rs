//! Limits: how big and how busy a world may get.
//!
//! A simulation that can grow without bound will, given a large enough
//! scenario or a careless enough loop, eventually take the machine it runs
//! on down with it. Limits are the answer to that. They cap how many records
//! a world may hold, how much work one call may do, and how large a save may
//! be. When a limit is reached the simulation stops and says which one,
//! with the world intact, instead of carrying on until the computer gives
//! out.
//!
//! Two properties make them safe to rely on and safe to change:
//!
//! - **A limit never changes what happens, only whether the simulation goes
//!   on.** A world stopped by a limit is exactly the world an unlimited run
//!   would have had at that point. Raise the limit and it carries on to the
//!   same history. Limits are therefore not part of a world's saved state
//!   or its digest: they belong to the machine running it, and a save can
//!   move to a bigger machine with bigger limits.
//! - **Every call returns.** [`World::advance`] does at most
//!   `wakes_per_advance` wakes' worth of work before handing control back,
//!   so a host is never stuck inside the simulation however much is due.
//!
//! The core never reads a clock, so the same run stops at the same place on
//! any machine. A host that wants a budget in real time sets a small
//! `wakes_per_advance` and looks at its own clock between calls: being
//! stopped by that budget is an invitation to call again, not a failure.
//!
//! The defaults are sized by measurement. A thing costs from about 300
//! bytes to a little over a kilobyte of memory depending on how it is held,
//! so a world filled to every default cap at once takes roughly two
//! gigabytes, and its snapshot stays under the default snapshot limit. A
//! scenario that genuinely needs more says so in its data.

use crate::world::World;
use crate::SimError;
use serde::{Deserialize, Serialize};

/// What a limit is counted in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Resource {
    /// Currencies, modes of travel, methods, commodities, designs,
    /// recipes and ways of living together.
    Definitions,
    Actors,
    Places,
    Routes,
    Deposits,
    Things,
    Parties,
    Jobs,
    /// Offers and bids standing in the world's markets.
    Orders,
    /// Sets of standing instructions left with stewards.
    Stewards,
    /// Sets of standing orders left with marshals.
    Marshals,
    /// Parties on a round of stops.
    Rounds,
    /// Hostilities: one actor's choice to be hostile to another.
    Hostilities,
    /// What actors know of places: one record for each place an actor
    /// is watching or remembers, and one for each force remembered there.
    Sightings,
    /// Offers of work that stand and contracts that are running.
    Contracts,
    /// Wakes booked on the agenda at one time.
    BookedWakes,
    /// Events produced by commands and not yet taken by the host.
    PendingEvents,
    /// Wakes run by a single call to advance.
    WakesPerAdvance,
    /// Steps in one journey order.
    JourneySteps,
    /// Duties in one steward's instructions.
    Duties,
    /// Stops in one round, and kinds of goods taken up at one stop.
    RoundStops,
    /// Bytes in one snapshot.
    SnapshotBytes,
}

impl Resource {
    fn noun(self) -> &'static str {
        match self {
            Resource::Definitions => "definitions",
            Resource::Actors => "actors",
            Resource::Places => "places",
            Resource::Routes => "routes",
            Resource::Deposits => "deposits",
            Resource::Things => "things",
            Resource::Parties => "parties",
            Resource::Jobs => "jobs",
            Resource::Orders => "offers and bids",
            Resource::Stewards => "stewards",
            Resource::Marshals => "marshals",
            Resource::Rounds => "rounds",
            Resource::Hostilities => "hostilities between actors",
            Resource::Sightings => "records of what actors know of places",
            Resource::Contracts => "offers of work and contracts",
            Resource::BookedWakes => "booked wakes",
            Resource::PendingEvents => "events waiting to be collected",
            Resource::WakesPerAdvance => "wakes in one advance",
            Resource::JourneySteps => "steps in one journey",
            Resource::Duties => "duties for one steward",
            Resource::RoundStops => "stops in one round or loads at one stop",
            Resource::SnapshotBytes => "bytes in one snapshot",
        }
    }

    /// What whoever hit the limit can do about it.
    fn way_on(self) -> &'static str {
        match self {
            Resource::Definitions
            | Resource::Actors
            | Resource::Places
            | Resource::Routes
            | Resource::Deposits
            | Resource::Things
            | Resource::Parties
            | Resource::Jobs
            | Resource::Orders
            | Resource::Stewards
            | Resource::Marshals
            | Resource::Rounds
            | Resource::Hostilities
            | Resource::Sightings
            | Resource::Contracts
            | Resource::BookedWakes => "raise the limit or make the world smaller to go on",
            Resource::PendingEvents => "collect the events to go on",
            Resource::WakesPerAdvance => "advance again to carry on",
            Resource::JourneySteps => "give a shorter order",
            Resource::Duties => "give fewer instructions at once",
            Resource::RoundStops => "give a shorter round",
            Resource::SnapshotBytes => "raise the limit to save or load it",
        }
    }

    /// The sentence shown when this limit stops the simulation.
    pub(crate) fn stop_message(self, count: u64, limit: u64) -> String {
        format!(
            "stopped at a safety limit: {count} {}, and the limit is {limit}. \
             Nothing is lost; {}",
            self.noun(),
            self.way_on()
        )
    }
}

impl std::fmt::Display for Resource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.noun())
    }
}

/// The limits of one world on one machine. Plain data: a scenario or a
/// host's settings file names the ones it wants to change and the rest
/// keep their defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Limits {
    /// Currencies, modes of travel, methods, commodities, designs,
    /// recipes and ways of living together.
    pub definitions: u64,
    pub actors: u64,
    pub places: u64,
    pub routes: u64,
    pub deposits: u64,
    pub things: u64,
    pub parties: u64,
    pub jobs: u64,
    /// Offers and bids standing in the world's markets.
    pub orders: u64,
    /// Sets of standing instructions left with stewards.
    pub stewards: u64,
    /// Sets of standing orders left with marshals.
    pub marshals: u64,
    /// Parties on a round of stops.
    pub rounds: u64,
    /// Hostilities: one actor's choice to be hostile to another.
    pub hostilities: u64,
    /// What actors know of places: one record for each place an actor
    /// is watching or remembers, and one for each force remembered there.
    pub sightings: u64,
    /// Offers of work that stand and contracts that are running.
    pub contracts: u64,
    /// Wakes booked on the agenda at one time.
    pub booked_wakes: u64,
    /// Events produced by commands that the host has not yet collected.
    pub pending_events: u64,
    /// Wakes one call to advance may run before it hands control back.
    pub wakes_per_advance: u64,
    /// Steps in one journey order.
    pub journey_steps: u64,
    /// Duties in one steward's instructions: what one review may have to
    /// work through.
    pub duties: u64,
    /// Stops in one round, and kinds of goods taken up at one stop.
    pub round_stops: u64,
    /// Bytes in one snapshot, whether being taken or being read back.
    pub snapshot_bytes: u64,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            definitions: 100_000,
            actors: 100_000,
            places: 100_000,
            routes: 400_000,
            deposits: 200_000,
            // The dominant cost: with its index entries a thing can take
            // over a kilobyte in the worst case, so a million of them is
            // the bulk of the memory budget described in the module docs.
            things: 1_000_000,
            parties: 100_000,
            jobs: 200_000,
            // An order with its places in the books is a few hundred
            // bytes, so this many is about a hundred megabytes.
            orders: 400_000,
            // A steward is a short list of duties and one booked wake.
            stewards: 200_000,
            // One for an actor at most, so this is as many as there
            // may be actors.
            marshals: 100_000,
            rounds: 100_000,
            // Two ids each. Enough for a few hundred actors all at war
            // with one another, both ways.
            hostilities: 200_000,
            // A place known and a force remembered are each a few ids
            // and numbers: this many is some tens of megabytes. Enough
            // for a hundred actors to know ten thousand places each.
            sightings: 1_000_000,
            // A contract is its terms, a few ids and one booked wake.
            // Only offers that stand and contracts that are running
            // count: one that has ended is gone.
            contracts: 100_000,
            booked_wakes: 1_000_000,
            pending_events: 100_000,
            // Around a second of work in an unoptimized build and a
            // fraction of that in an optimized one.
            wakes_per_advance: 250_000,
            journey_steps: 1_024,
            duties: 64,
            round_stops: 32,
            snapshot_bytes: 512 * 1024 * 1024,
        }
    }
}

impl Limits {
    /// No limits at all. For tools that knowingly take on the risk.
    pub fn unlimited() -> Limits {
        Limits {
            definitions: u64::MAX,
            actors: u64::MAX,
            places: u64::MAX,
            routes: u64::MAX,
            deposits: u64::MAX,
            things: u64::MAX,
            parties: u64::MAX,
            jobs: u64::MAX,
            orders: u64::MAX,
            stewards: u64::MAX,
            marshals: u64::MAX,
            rounds: u64::MAX,
            hostilities: u64::MAX,
            sightings: u64::MAX,
            contracts: u64::MAX,
            booked_wakes: u64::MAX,
            pending_events: u64::MAX,
            wakes_per_advance: u64::MAX,
            journey_steps: u64::MAX,
            duties: u64::MAX,
            round_stops: u64::MAX,
            snapshot_bytes: u64::MAX,
        }
    }

    pub fn of(&self, what: Resource) -> u64 {
        match what {
            Resource::Definitions => self.definitions,
            Resource::Actors => self.actors,
            Resource::Places => self.places,
            Resource::Routes => self.routes,
            Resource::Deposits => self.deposits,
            Resource::Things => self.things,
            Resource::Parties => self.parties,
            Resource::Jobs => self.jobs,
            Resource::Orders => self.orders,
            Resource::Stewards => self.stewards,
            Resource::Marshals => self.marshals,
            Resource::Rounds => self.rounds,
            Resource::Hostilities => self.hostilities,
            Resource::Sightings => self.sightings,
            Resource::Contracts => self.contracts,
            Resource::BookedWakes => self.booked_wakes,
            Resource::PendingEvents => self.pending_events,
            Resource::WakesPerAdvance => self.wakes_per_advance,
            Resource::JourneySteps => self.journey_steps,
            Resource::Duties => self.duties,
            Resource::RoundStops => self.round_stops,
            Resource::SnapshotBytes => self.snapshot_bytes,
        }
    }
}

/// The kinds of record whose number grows while a world runs.
const GROWS_IN_PLAY: [Resource; 7] = [
    Resource::Things,
    Resource::Parties,
    Resource::Jobs,
    Resource::Orders,
    Resource::Sightings,
    // A temper can make its actor hostile as a party arrives.
    Resource::Hostilities,
    Resource::BookedWakes,
];

/// Every kind of record a world is made of.
const RECORDS: [Resource; 16] = [
    Resource::Definitions,
    Resource::Actors,
    Resource::Places,
    Resource::Routes,
    Resource::Deposits,
    Resource::Things,
    Resource::Parties,
    Resource::Jobs,
    Resource::Orders,
    Resource::Stewards,
    Resource::Marshals,
    Resource::Rounds,
    Resource::Hostilities,
    Resource::Sightings,
    Resource::Contracts,
    Resource::BookedWakes,
];

fn as_count(length: usize) -> u64 {
    u64::try_from(length).unwrap_or(u64::MAX)
}

impl World {
    pub fn limits(&self) -> Limits {
        self.limits
    }

    /// Replaces the limits. Safe at any time: limits never alter a world's
    /// history, only whether it is allowed to continue.
    pub fn set_limits(&mut self, limits: Limits) {
        self.limits = limits;
    }

    /// How much of a countable resource the world holds right now. Zero for
    /// the limits that are not about the size of the world.
    pub fn count(&self, what: Resource) -> u64 {
        match what {
            Resource::Definitions => {
                as_count(self.catalog.len()).saturating_add(as_count(self.ledger.currency_count()))
            }
            Resource::Actors => as_count(self.actors.len()),
            Resource::Places => as_count(self.places.len()),
            Resource::Routes => as_count(self.routes.len()),
            Resource::Deposits => as_count(self.deposits.len()),
            Resource::Things => as_count(self.things.len()),
            Resource::Parties => as_count(self.parties.len()),
            Resource::Jobs => as_count(self.jobs.len()),
            Resource::Orders => as_count(self.orders.len()),
            Resource::Stewards => as_count(self.stewards.len()),
            Resource::Marshals => as_count(self.marshals.len()),
            Resource::Rounds => as_count(self.rounds.len()),
            Resource::Hostilities => as_count(self.hostile.len()),
            Resource::Sightings => {
                as_count(self.known.len()).saturating_add(as_count(self.sighted.len()))
            }
            Resource::Contracts => as_count(self.contracts.len()),
            Resource::BookedWakes => as_count(self.agenda.len()),
            Resource::PendingEvents => as_count(self.outbox.len()),
            Resource::WakesPerAdvance
            | Resource::JourneySteps
            | Resource::Duties
            | Resource::RoundStops
            | Resource::SnapshotBytes => 0,
        }
    }

    /// Refuses if there is no room for one more of `what`.
    pub(crate) fn room_for(&self, what: Resource) -> Result<(), SimError> {
        let (count, limit) = (self.count(what), self.limits.of(what));
        if count >= limit {
            return Err(SimError::LimitReached { what, count, limit });
        }
        Ok(())
    }

    /// Refuses if the world has grown past any of its size limits. Asked
    /// between instants while advancing, since wakes are allowed to finish
    /// what they started.
    pub(crate) fn within_limits(&self) -> Result<(), SimError> {
        self.none_over(&GROWS_IN_PLAY)
    }

    /// Refuses if the world as a whole is larger than its limits allow.
    /// Asked of a world that did not grow here but was read from a save.
    pub(crate) fn fits_limits(&self) -> Result<(), SimError> {
        self.none_over(&RECORDS)
    }

    fn none_over(&self, kinds: &[Resource]) -> Result<(), SimError> {
        for &what in kinds {
            let (count, limit) = (self.count(what), self.limits.of(what));
            if count > limit {
                return Err(SimError::LimitReached { what, count, limit });
            }
        }
        Ok(())
    }
}
