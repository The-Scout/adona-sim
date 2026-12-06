//! Simulation errors.
//!
//! An error means the request was refused and the world is exactly as it
//! was. That is how the rule that everything is real is enforced at the
//! door: nobody can move a thing that is not there, spend money they do not
//! hold, or act on what belongs to someone else.

use crate::check::Violation;
use crate::ids::*;
use crate::industry::Shortage;
use crate::ledger::Money;
use crate::limits::Resource;
use crate::time::SimTime;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SimError {
    UnknownActor(ActorId),
    UnknownPlace(PlaceId),
    UnknownCommodity(CommodityId),
    UnknownDesign(DesignId),
    UnknownThing(ThingId),
    UnknownCurrency(CurrencyId),
    UnknownAccount(AccountId),
    UnknownDeposit(DepositId),
    UnknownMode(ModeId),
    UnknownRoute(RouteId),
    UnknownParty(PartyId),
    UnknownMethod(MethodId),
    UnknownRecipe(RecipeId),
    UnknownJob(JobId),
    UnknownOrder(OrderId),
    UnknownLiving(LivingId),
    UnknownSteward(StewardId),
    UnknownRound(RoundId),
    UnknownContract(ContractId),

    /// A definition was rejected; the text says which rule it broke.
    InvalidDefinition(&'static str),
    /// Keys name definitions in data files, so each must be unique.
    DuplicateKey(String),

    /// The actor does not own the thing it is trying to use.
    NotOwner {
        actor: ActorId,
        thing: ThingId,
    },
    /// The actor does not control the place it is trying to use.
    NotController {
        actor: ActorId,
        place: PlaceId,
    },
    /// Two things that must be physically together are not.
    NotTogether,
    /// A quantity or amount of zero would change nothing.
    NothingToDo,
    /// The action is between two actors and was asked of one and itself.
    Oneself,
    /// The action is against an enemy, and the two are not at war.
    NotAtWar {
        actor: ActorId,
        with: ActorId,
    },
    /// The owner of what was to be taken has a party holding the place.
    Guarded {
        place: PlaceId,
        by: ActorId,
    },
    /// The actor knows nothing of the place, so has nothing to tell.
    KnowsNothing {
        actor: ActorId,
        place: PlaceId,
    },
    /// There is no battle at the place.
    NoBattle(PlaceId),
    /// The battle at the place is the world's to fight: a host has to
    /// take it in hand before saying how it went.
    NotInHand(PlaceId),
    /// The thing is not standing in the battle at the place with an
    /// enemy there to harm it.
    NotInBattle {
        thing: ThingId,
        place: PlaceId,
    },
    /// The party's members take people to work them and it has none.
    Unmanned(PartyId),
    /// The party has a crew, which must be sent home before its members
    /// change.
    Manned(PartyId),
    /// The party's last supply day found too little, and it can hold no
    /// ground until one finds enough.
    OutOfSupply(PartyId),
    /// A crew was to be raised from a place with no people.
    NobodyLivesThere(PlaceId),
    /// A crew was to be raised from a place with too few people free.
    TooFewPeople {
        place: PlaceId,
        wanted: u64,
        free: u64,
    },
    /// A quantity was asked of something that is not a pile.
    NotBulk(ThingId),
    /// The operation needs an individual object, not a pile.
    NotSerial(ThingId),
    /// The pile holds less than was asked for.
    InsufficientQuantity {
        thing: ThingId,
        wanted: u64,
        available: u64,
    },
    /// The account holds less than the payment. Money is real too.
    InsufficientFunds {
        account: AccountId,
        wanted: Money,
        available: Money,
    },
    /// Money in different currencies cannot be moved between accounts.
    CurrencyMismatch,
    /// A thing still attached to its host must be detached first.
    Fitted(ThingId),
    /// A thing travelling as a member of a party must leave it first.
    InParty(ThingId),
    /// The thing is not a member of any party.
    NotInParty(ThingId),
    /// The party belongs to someone else.
    NotYourParty {
        actor: ActorId,
        party: PartyId,
    },
    /// The thing's design cannot move under its own power.
    CannotMove(ThingId),
    /// The party cannot use the route: some member cannot travel that way.
    CannotTravel {
        party: PartyId,
        route: RouteId,
    },
    /// The route does not lead from where the party would be to that place.
    NotConnected {
        route: RouteId,
        to: PlaceId,
    },
    /// This can only be done at a place, not out on a route.
    NotAtAPlace,
    /// The thing is not fitted or stowed in anything.
    NotHeldByThing(ThingId),
    /// The host's design has no such slot.
    NoSuchSlot {
        host: ThingId,
        slot: u16,
    },
    /// The slot already holds a part.
    SlotOccupied {
        host: ThingId,
        slot: u16,
    },
    /// The slot's accept-list does not include the part's design.
    SlotRejects {
        host: ThingId,
        slot: u16,
        design: DesignId,
    },
    /// The target cannot carry cargo at all.
    NotAContainer(ThingId),
    /// The load would exceed what the container can carry.
    OverCapacity {
        container: ThingId,
    },
    /// A thing cannot be put inside itself, directly or through its contents.
    WouldContainItself(ThingId),
    /// The thing still has contents or parts; they must be dealt with first.
    NotEmpty(ThingId),
    /// The job is another actor's to give orders to.
    NotYourJob {
        actor: ActorId,
        job: JobId,
    },
    /// The thing has a job going and cannot be moved or change hands
    /// until its jobs are over.
    Busy(ThingId),
    /// The facility has no line free to work by this method.
    NoCapacity {
        facility: ThingId,
        method: MethodId,
    },
    /// A run of the recipe cannot start for want of something.
    CannotRun {
        recipe: RecipeId,
        shortage: Shortage,
    },
    /// An offer or a bid needs a price above zero for each unit.
    NoPrice,
    /// The order is another actor's to withdraw.
    NotYourOrder {
        actor: ActorId,
        order: OrderId,
    },
    /// The thing is set out for sale, or is part of something that is.
    /// The offer must be withdrawn before anything else is done with it.
    OnOffer(ThingId),
    /// The actor is not the party to the contract who may do this with
    /// it: only the employer takes an offer back, only whoever it was
    /// offered to signs it, and only whoever signed carries it out or
    /// gives it up.
    NotYourContract {
        actor: ActorId,
        contract: ContractId,
    },
    /// The contract has been signed, so it can be neither signed again
    /// nor taken back.
    AlreadySigned(ContractId),
    /// The contract is an offer nobody has signed, so there is nobody
    /// to carry it out or give it up.
    NotSigned(ContractId),
    /// The thing is not what the contract asks to have delivered, or not
    /// where it asks to have it.
    NotWhatWasAsked {
        contract: ContractId,
        thing: ThingId,
    },
    /// More was offered in delivery than the contract still wants.
    OverDelivery {
        contract: ContractId,
        wanted: u64,
        offered: u64,
    },
    /// A limit was reached and the simulation stopped rather than grow or
    /// run on past it. The world is intact and nothing is lost: deal with
    /// the limit and carry on. See [`crate::limits`].
    LimitReached {
        what: Resource,
        count: u64,
        limit: u64,
    },
    /// Time only runs forward; going back is done by restoring a snapshot.
    TimeRunsForward,
    /// Arithmetic on a quantity, amount or time left its range.
    Overflow,
    /// A snapshot could not be read back, or did not match its digest.
    BadSnapshot(String),
    /// A rewind asked for a moment the store no longer reaches: nothing it
    /// still holds was saved at or before then.
    HistoryGone(SimTime),
    /// The world failed its own consistency check. Always a bug in the
    /// simulation, never a consequence of valid play.
    Broken(Vec<Violation>),
}

impl std::fmt::Display for SimError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use SimError::*;
        match self {
            UnknownActor(id) => write!(f, "unknown {id}"),
            UnknownPlace(id) => write!(f, "unknown {id}"),
            UnknownCommodity(id) => write!(f, "unknown {id}"),
            UnknownDesign(id) => write!(f, "unknown {id}"),
            UnknownThing(id) => write!(f, "unknown {id}"),
            UnknownCurrency(id) => write!(f, "unknown {id}"),
            UnknownAccount(id) => write!(f, "unknown {id}"),
            UnknownDeposit(id) => write!(f, "unknown {id}"),
            UnknownMode(id) => write!(f, "unknown {id}"),
            UnknownRoute(id) => write!(f, "unknown {id}"),
            UnknownParty(id) => write!(f, "unknown {id}"),
            UnknownMethod(id) => write!(f, "unknown {id}"),
            UnknownRecipe(id) => write!(f, "unknown {id}"),
            UnknownJob(id) => write!(f, "unknown {id}"),
            UnknownOrder(id) => write!(f, "unknown {id}"),
            UnknownLiving(id) => write!(f, "unknown {id}"),
            UnknownSteward(id) => write!(f, "unknown {id}"),
            UnknownRound(id) => write!(f, "unknown {id}"),
            UnknownContract(id) => write!(f, "unknown {id}"),
            InvalidDefinition(rule) => write!(f, "invalid definition: {rule}"),
            DuplicateKey(key) => write!(f, "the key {key:?} is already in use"),
            NotOwner { actor, thing } => write!(f, "{actor} does not own {thing}"),
            NotController { actor, place } => write!(f, "{actor} does not control {place}"),
            NotTogether => write!(f, "the things involved are not in the same place"),
            NothingToDo => write!(f, "the request would change nothing"),
            Oneself => write!(f, "this takes two different actors"),
            NotAtWar { actor, with } => write!(f, "{actor} is not at war with {with}"),
            Guarded { place, by } => write!(f, "{by} has a party holding {place}"),
            KnowsNothing { actor, place } => write!(f, "{actor} knows nothing of {place}"),
            NoBattle(place) => write!(f, "there is no battle at {place}"),
            NotInHand(place) => write!(
                f,
                "the battle at {place} has not been taken in hand, so the world is fighting it"
            ),
            NotInBattle { thing, place } => write!(
                f,
                "{thing} is not in the battle at {place} with an enemy there to harm it"
            ),
            Unmanned(party) => write!(f, "{party} has no crew"),
            Manned(party) => write!(f, "{party} has a crew, which must be sent home first"),
            OutOfSupply(party) => write!(f, "{party} is out of supply"),
            NobodyLivesThere(place) => write!(f, "nobody lives at {place}"),
            TooFewPeople {
                place,
                wanted,
                free,
            } => write!(f, "{place} has {free} people free and {wanted} are wanted"),
            NotBulk(id) => write!(f, "{id} is not a pile"),
            NotSerial(id) => write!(f, "{id} is not an individual object"),
            InsufficientQuantity {
                thing,
                wanted,
                available,
            } => {
                write!(f, "{thing} holds {available}, not the {wanted} asked for")
            }
            InsufficientFunds {
                account,
                wanted,
                available,
            } => {
                write!(f, "{account} holds {available}, not the {wanted} needed")
            }
            CurrencyMismatch => write!(f, "the accounts are in different currencies"),
            Fitted(id) => write!(f, "{id} is fitted to a host and must be detached first"),
            InParty(id) => write!(f, "{id} is travelling with a party and must leave it first"),
            NotInParty(id) => write!(f, "{id} is not a member of a party"),
            NotYourParty { actor, party } => write!(f, "{party} does not belong to {actor}"),
            CannotMove(id) => write!(f, "{id} cannot move under its own power"),
            CannotTravel { party, route } => write!(f, "{party} cannot travel {route}"),
            NotConnected { route, to } => {
                write!(
                    f,
                    "{route} does not lead to {to} from where the party would be"
                )
            }
            NotAtAPlace => write!(f, "this can only be done at a place"),
            NotHeldByThing(id) => write!(f, "{id} is not fitted to or stowed in anything"),
            NoSuchSlot { host, slot } => write!(f, "{host} has no slot {slot}"),
            SlotOccupied { host, slot } => write!(f, "slot {slot} of {host} is occupied"),
            SlotRejects { host, slot, design } => {
                write!(f, "slot {slot} of {host} does not accept {design}")
            }
            NotAContainer(id) => write!(f, "{id} cannot carry cargo"),
            OverCapacity { container } => write!(f, "{container} cannot carry that much"),
            WouldContainItself(id) => write!(f, "{id} cannot be put inside itself"),
            NotEmpty(id) => write!(f, "{id} still has contents or parts"),
            NotYourJob { actor, job } => write!(f, "{job} is not {actor}'s to command"),
            Busy(id) => write!(f, "{id} has a job going"),
            NoCapacity { facility, method } => {
                write!(f, "{facility} has no line free for {method}")
            }
            CannotRun { recipe, shortage } => write!(f, "{recipe} cannot run: {shortage}"),
            NoPrice => write!(f, "an offer or a bid needs a price above zero"),
            NotYourOrder { actor, order } => write!(f, "{order} is not {actor}'s to withdraw"),
            OnOffer(id) => write!(
                f,
                "{id} is set out for sale; withdraw the offer before doing anything else with it"
            ),
            NotYourContract { actor, contract } => {
                write!(f, "{contract} is not {actor}'s to do that with")
            }
            AlreadySigned(id) => write!(f, "{id} has been signed"),
            NotSigned(id) => write!(f, "{id} has not been signed by anyone"),
            NotWhatWasAsked { contract, thing } => write!(
                f,
                "{thing} is not what {contract} asks for, or not where it asks for it"
            ),
            OverDelivery {
                contract,
                wanted,
                offered,
            } => write!(
                f,
                "{contract} still wants {wanted} and {offered} were offered"
            ),
            LimitReached { what, count, limit } => {
                write!(f, "{}", what.stop_message(*count, *limit))
            }
            TimeRunsForward => write!(f, "time cannot be advanced backwards"),
            Overflow => write!(f, "arithmetic overflow"),
            BadSnapshot(why) => write!(f, "bad snapshot: {why}"),
            HistoryGone(at) => write!(
                f,
                "cannot go back to {at}: nothing saved that early is still kept. \
                 Checkpoint more often, or let the store keep more"
            ),
            Broken(violations) => {
                write!(
                    f,
                    "the world failed its consistency check ({} violation(s))",
                    violations.len()
                )
            }
        }
    }
}

impl std::error::Error for SimError {}
