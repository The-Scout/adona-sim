//! Events: what happened, for whoever is listening.
//!
//! Events are how history leaves the simulation. The world does not keep
//! them: it hands each one to the host's [`EventSink`] and forgets it, so a
//! long war does not make the running state heavier. A save backend keeps
//! them as the permanent record, a viewer turns them into what the player
//! sees, and a test can simply collect them in a `Vec`.
//!
//! A record that leaves play travels out in full inside its event, which is
//! what lets an archive answer "where did this come from?" long after the
//! thing itself is gone.

use crate::catalog::{Grade, Speed};
use crate::contracts::{Contract, Outcome};
use crate::crews::CrewEnd;
use crate::holding::ClaimEnd;
use crate::ids::*;
use crate::industry::{JobEnd, Shortage};
use crate::ledger::Money;
use crate::market::{Closing, Order, Ware};
use crate::places::Taxes;
use crate::rounds::RoundEnd;
use crate::routes::Distance;
use crate::stewards::Duty;
use crate::tempers::{Provocation, Temper};
use crate::things::{Holder, Thing};
use crate::time::SimTime;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    /// Position in the world's whole history, counted from zero.
    pub seq: u64,
    pub at: SimTime,
    pub kind: EventKind,
}

/// Why money moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reason {
    /// One actor chose to pay another.
    Payment,
    /// An operator paid the workers of one run of a job.
    Wages { job: JobId },
    /// A party's owner paid its crew for the period ahead.
    CrewPay { party: PartyId },
    /// A buyer paid a seller for goods that changed hands at this place.
    Purchase { place: PlaceId },
    /// A bidder's money was set aside against a bid left standing.
    BidHeld { order: OrderId },
    /// Money set aside against a bid went back to the bidder's treasury.
    BidReleased { order: OrderId },
    /// Whoever controls this place took its share.
    Tax { place: PlaceId },
    /// Money was set aside against a contract: the employer's pay and
    /// advance when it was offered, or the contractor's bond when it was
    /// signed.
    ContractHeld { contract: ContractId },
    /// Money set aside against a contract went back to whoever set it
    /// aside.
    ContractReleased { contract: ContractId },
    /// The employer's advance went to the contractor on signing.
    ContractAdvance { contract: ContractId },
    /// The employer's pay went to the contractor for a contract met.
    ContractPay { contract: ContractId },
    /// The contractor's bond went to the employer for a contract failed.
    ContractForfeit { contract: ContractId },
}

/// Why goods left play.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ending {
    /// The record's goods became part of another pile of the same goods.
    Joined { pile: ThingId },
    /// The owner deliberately destroyed them.
    Destroyed,
    /// A run of this job used them up.
    Consumed { job: JobId },
    /// The people of this place used them up in the course of living.
    Used { place: PlaceId },
    /// This party used them up by being in service.
    Supplied { party: PartyId },
    /// It was destroyed in the battle at this place.
    Fell { place: PlaceId },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum EventKind {
    MoneyIssued {
        account: AccountId,
        amount: Money,
    },
    MoneyMoved {
        from: AccountId,
        to: AccountId,
        amount: Money,
        reason: Reason,
    },
    /// A new record entered play.
    ThingAdded {
        thing: Thing,
    },
    /// Goods that existed before the clock started were added to a pile.
    PileSeeded {
        thing: ThingId,
        quantity: u64,
    },
    /// Goods changed owner, holder, or both. `from` and `into` differ when
    /// only part of a pile moved, or when it joined a pile already there.
    ThingReassigned {
        from: ThingId,
        into: ThingId,
        quantity: u64,
        owner: ActorId,
        holder: Holder,
    },
    /// Part of a pile left play; the rest remains.
    PileReduced {
        thing: ThingId,
        quantity: u64,
        cause: Ending,
    },
    /// A record left play. It is carried here whole so an archive can keep it.
    ThingRetired {
        thing: Thing,
        cause: Ending,
    },
    /// A run of a job took this much out of the ground.
    GroundDrawn {
        deposit: DepositId,
        job: JobId,
        quantity: u64,
    },
    DepositExhausted {
        deposit: DepositId,
    },
    /// A facility was given a job and its first run began.
    JobStarted {
        job: JobId,
        facility: ThingId,
        recipe: RecipeId,
        operator: ActorId,
        place: PlaceId,
    },
    /// A run of a job finished and left this much in this record.
    Made {
        job: JobId,
        into: ThingId,
        quantity: u64,
    },
    /// The operator ordered a job stopped; its run in progress will finish.
    JobStopping {
        job: JobId,
    },
    JobEnded {
        job: JobId,
        facility: ThingId,
        why: JobEnd,
    },
    /// An offer or a bid was left standing at a place. Carried whole, so
    /// that a listener need not ask the world what it was.
    OrderPlaced {
        order: Order,
    },
    /// Goods changed hands at a place. `resting` is the order that was
    /// already standing; its price is the price paid.
    Traded {
        place: PlaceId,
        ware: Ware,
        grade: Grade,
        quantity: u64,
        /// For each unit.
        price: Money,
        seller: ActorId,
        buyer: ActorId,
        resting: OrderId,
    },
    OrderClosed {
        order: OrderId,
        why: Closing,
    },
    /// The people of a place had less of something than they use.
    WentShort {
        place: PlaceId,
        commodity: CommodityId,
        wanted: u64,
        got: u64,
    },
    /// The number of people living at a place changed with how they
    /// live: more after days of plenty, fewer after days of want.
    PeopleChanged {
        place: PlaceId,
        was: u64,
        now: u64,
    },
    /// The controller of a place changed what it takes.
    TaxesSet {
        place: PlaceId,
        taxes: Taxes,
    },
    /// An actor left standing instructions at a place, or changed them.
    StewardInstructed {
        steward: StewardId,
        actor: ActorId,
        place: PlaceId,
    },
    /// The standing instructions one actor left at a place became
    /// another's, with the works they were about.
    StewardHandedOver {
        steward: StewardId,
        place: PlaceId,
        from: ActorId,
        to: ActorId,
    },
    /// A steward has nothing left to see to and is gone.
    StewardDismissed {
        steward: StewardId,
    },
    /// A duty was dropped because what it was about is no longer the
    /// actor's to direct at that place.
    DutyLapsed {
        steward: StewardId,
        duty: Duty,
    },
    /// A party was put on a round of stops, or its round was changed.
    RoundSet {
        round: RoundId,
        party: PartyId,
        actor: ActorId,
    },
    RoundEnded {
        round: RoundId,
        why: RoundEnd,
    },
    /// A party on a round found no way from where it stands to the stop
    /// it is making for. Said once; it keeps looking.
    RoundBlocked {
        round: RoundId,
        at: PlaceId,
        making_for: PlaceId,
    },
    /// A steward could not get works going, for a reason it had not
    /// already given.
    WorksIdle {
        steward: StewardId,
        facility: ThingId,
        why: Shortage,
    },
    /// An actor was given a temper, a different one, or none.
    TemperSet {
        actor: ActorId,
        temper: Option<Temper>,
    },
    /// Something `by` did made `actor` hostile to it, as its temper said
    /// it would. The stance and any war follow as events of their own.
    Provoked {
        actor: ActorId,
        by: ActorId,
        why: Provocation,
    },
    /// An employer offered work on these terms and set the money aside.
    ContractOffered {
        contract: Contract,
    },
    /// An actor took an offer up. Its terms are fixed from here.
    ContractSigned {
        contract: ContractId,
        by: ActorId,
    },
    /// The contractor handed the employer part or all of a delivery.
    /// `thing` is the record the goods are in now.
    Delivered {
        contract: ContractId,
        thing: ThingId,
        quantity: u64,
    },
    /// A contract ended and is no longer part of the world. The money
    /// that was set aside for it moved as its own events just before.
    ContractEnded {
        contract: ContractId,
        how: Outcome,
    },
    /// An actor became hostile to another, or stopped being so.
    StanceSet {
        actor: ActorId,
        toward: ActorId,
        hostile: bool,
    },
    /// Two actors who were at peace are at war, by the choice of `by`.
    WarBegan {
        by: ActorId,
        on: ActorId,
    },
    /// An actor left standing orders for its forces, or changed them.
    MarshalAppointed {
        actor: ActorId,
    },
    /// An actor ended the standing orders for its forces.
    MarshalDismissed {
        actor: ActorId,
    },
    /// A marshal sent a party from one place to hold another.
    ColumnSent {
        party: PartyId,
        from: PlaceId,
        to: PlaceId,
    },
    /// A party a marshal had sent found more at `at` than it was sent to
    /// beat, and set off back to `to`.
    ColumnTurnedBack {
        party: PartyId,
        at: PlaceId,
        to: PlaceId,
    },
    /// A party a marshal had standing at `at`, one of its actor's
    /// places, was out of supply with nothing there to feed it, and set
    /// off for the actor's stores at `to`.
    FellBack {
        party: PartyId,
        at: PlaceId,
        to: PlaceId,
    },
    /// Two actors who were at war are at peace: `by` was the last of them
    /// to stop being hostile.
    PeaceMade {
        by: ActorId,
        with: ActorId,
    },
    /// A party was manned with people of `home`.
    CrewMustered {
        party: PartyId,
        home: PlaceId,
        count: u64,
    },
    /// A party's crew went home. The party stops where it is and holds
    /// nothing.
    CrewReleased {
        party: PartyId,
        home: PlaceId,
        count: u64,
        why: CrewEnd,
    },
    /// A supply day found a party too little of what it uses. It holds
    /// no ground until one finds enough. Said once.
    PartyOutOfSupply {
        party: PartyId,
        commodity: CommodityId,
        wanted: u64,
        had: u64,
    },
    /// A party that was out of supply found everything it uses.
    PartyResupplied {
        party: PartyId,
    },
    /// The controller of a place took everything an enemy had lying or on
    /// offer there. Each thing's change of owner is its own event;
    /// `things` counts the objects and piles that lay loose and what
    /// was inside them, and not the parts fitted to those, which go
    /// with them.
    Seized {
        place: PlaceId,
        from: ActorId,
        by: ActorId,
        things: u64,
    },
    /// Parties of actors at war are holding the same place: they fight.
    BattleBegun {
        place: PlaceId,
    },
    /// An actor threw for a round of a battle decided by dice. `count` is
    /// what its highest dice came to, and `beaten` whether an enemy
    /// there did better: if so everything it had holding the place fell.
    BattleThrown {
        place: PlaceId,
        actor: ActorId,
        count: u64,
        beaten: bool,
    },
    /// Nobody is left at a place to fight anybody else there.
    BattleEnded {
        place: PlaceId,
    },
    /// An actor no longer has anyone at a place. What it knows of the
    /// place from here on is how it stood at this moment.
    LostSight {
        actor: ActorId,
        place: PlaceId,
    },
    /// One actor told another what it knew of a place, which was how it
    /// stood at `as_of`.
    Told {
        by: ActorId,
        to: ActorId,
        place: PlaceId,
        as_of: SimTime,
    },
    /// A host took the battle at a place in hand: the world fights no
    /// rounds of it until it is handed back.
    BattleTakenOver {
        place: PlaceId,
    },
    /// The host gave the battle at a place back to the world.
    BattleHandedBack {
        place: PlaceId,
    },
    /// A thing took harm in battle that fell short of destroying it.
    /// `total` is all the harm it now carries.
    ThingHarmed {
        thing: ThingId,
        harm: u64,
        total: u64,
    },
    /// The crew of a thing lost in battle: `dead` are gone from their
    /// home for good, and `spared` are back among its workers.
    CrewFell {
        party: PartyId,
        home: PlaceId,
        dead: u64,
        spared: u64,
    },
    /// A party was told to hold the place it stands at.
    PartyHolding {
        party: PartyId,
        place: PlaceId,
    },
    /// A party is no longer holding a place: it was stood down, set out,
    /// or is gone.
    PartyStoodDown {
        party: PartyId,
        place: PlaceId,
    },
    /// An actor began taking a place by holding it unopposed. The place
    /// is theirs at `due` unless something changes first.
    ClaimBegun {
        place: PlaceId,
        by: ActorId,
        due: SimTime,
    },
    /// A claim ended before it came due.
    ClaimLapsed {
        place: PlaceId,
        by: ActorId,
        why: ClaimEnd,
    },
    /// Control of a place passed to `by`. `from` is `None` for ground
    /// that was nobody's.
    PlaceTaken {
        place: PlaceId,
        from: Option<ActorId>,
        by: ActorId,
    },
    PartyFormed {
        party: PartyId,
        owner: ActorId,
        place: PlaceId,
    },
    /// The party's last member left it.
    PartyDisbanded {
        party: PartyId,
        place: PlaceId,
    },
    /// A party set off, resumed or turned around. It is `travelled` along
    /// the route from `from` now and reaches `to` at `arrives` unless
    /// something changes first.
    PartyMoving {
        party: PartyId,
        route: RouteId,
        from: PlaceId,
        to: PlaceId,
        travelled: Distance,
        speed: Speed,
        arrives: SimTime,
    },
    PartyArrived {
        party: PartyId,
        place: PlaceId,
    },
    /// A party stopped on the road, `travelled` from where it set off.
    PartyHalted {
        party: PartyId,
        route: RouteId,
        travelled: Distance,
    },
}

/// Receives events as they happen.
pub trait EventSink {
    fn event(&mut self, event: Event);
}

impl EventSink for Vec<Event> {
    fn event(&mut self, event: Event) {
        self.push(event);
    }
}

/// A sink for hosts that do not want the events.
#[derive(Debug, Clone, Copy, Default)]
pub struct Discard;

impl EventSink for Discard {
    fn event(&mut self, _event: Event) {}
}
