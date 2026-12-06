//! Scenarios: a whole starting world written down as data.
//!
//! Everything else in this crate refers to things by the ids they were
//! given when they were made, which is right for a running world and
//! useless for a file somebody has to write. A [`Scenario`] describes the
//! same things by name: a recipe names its method, a design names the
//! parts it accepts, a place names who holds it. Building the scenario
//! looks each name up, makes everything through the [`WorldBuilder`] in
//! an order that works, and reports a name that leads nowhere together
//! with where it was written.
//!
//! What stands at a place is described once, as a *kind* of site, and
//! used wherever a site of that kind is wanted. A kind says who lives
//! there, what is in the ground, what works stand there and whose they
//! are, what standing instructions their owners have left, what rounds
//! set out from there and what garrison holds it. A kind is written without knowing where its
//! sites will be, so it can say `@seat` for the seat of whichever realm a
//! site falls in. A place can be put on the map by hand, or the scenario
//! can ask for a map to be laid out from the seed and say how its sites
//! are to be shared out: each *realm* gets a seat, the ground near it,
//! and kinds of site to fill that ground with.
//!
//! Nothing here reads a file. A host reads the text and hands it over,
//! and what comes back is an ordinary world.

use crate::actors::ActorSpec;
use crate::build::WorldBuilder;
use crate::catalog::{
    CommoditySpec, DesignSpec, Grade, GradeRule, Input, Keep, LivingSpec, Mass, MethodSpec,
    ModeSpec, Need, Output, RecipeSpec, SlotSpec, Speed,
};
use crate::chain::{ChainSpec, TierSpec};
use crate::deposits::DepositSpec;
use crate::ids::*;
use crate::layout::{LayoutSpec, Seat};
use crate::ledger::{Money, Share};
use crate::limits::Limits;
use crate::marshals::{Orders, Strike};
use crate::places::{PeopleSpec, PlaceSpec, Position, Taxes};
use crate::rounds::{Load, Stop};
use crate::routes::{Distance, RouteSpec};
use crate::rules::Rules;
use crate::stewards::Duty;
use crate::tempers::Temper;
use crate::things::Holder;
use crate::time::{Calendar, Span};
use crate::world::World;
use crate::SimError;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// A stretch factor of exactly the straight-line distance.
const STRAIGHT: u32 = 10_000;

fn straight() -> u32 {
    STRAIGHT
}

fn whole() -> Share {
    Share::ALL
}

/// Why a scenario could not be built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScenarioError {
    /// The text is not a scenario at all.
    Unreadable(String),
    /// Something was referred to by a name nothing has.
    Unknown {
        what: &'static str,
        key: String,
        within: String,
    },
    /// Something is written in a way that cannot be meant.
    Invalid { why: String, within: String },
    /// The world refused something the scenario asked for.
    Refused { error: SimError, within: String },
}

impl std::fmt::Display for ScenarioError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ScenarioError::Unreadable(why) => write!(f, "the scenario could not be read: {why}"),
            ScenarioError::Unknown { what, key, within } => {
                write!(f, "{within} names the {what} {key:?}, which is not defined")
            }
            ScenarioError::Invalid { why, within } => write!(f, "{within}: {why}"),
            ScenarioError::Refused { error, within } => write!(f, "{within}: {error}"),
        }
    }
}

impl std::error::Error for ScenarioError {}

/// A quantity that is either written out or rolled for each site.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Amount {
    Exactly(u64),
    /// Anywhere from `min` to `max`, both included.
    Between {
        min: u64,
        max: u64,
    },
}

impl Default for Amount {
    fn default() -> Amount {
        Amount::Exactly(0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CalendarSheet {
    pub seconds_per_day: u64,
    pub days_per_year: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TierSheet {
    pub name: String,
    pub method: String,
    pub uses: u64,
    pub makes: u64,
    pub takes: Span,
    #[serde(default)]
    pub workers: u64,
}

/// A tiered chain of production. See [`crate::chain`]: tier `n` of a
/// chain keyed `iron` becomes the commodity `iron.n` and the recipe
/// `iron.n.make`, and the rest of the scenario refers to them so.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChainSheet {
    pub key: String,
    pub name: String,
    pub unit: String,
    pub unit_mass: Mass,
    pub tiers: Vec<TierSheet>,
    #[serde(default)]
    pub tags: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SlotSheet {
    pub key: String,
    /// The designs that fit, by key. They must be listed before this one.
    pub accepts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DesignSheet {
    pub key: String,
    pub name: String,
    pub mass: Mass,
    #[serde(default)]
    pub slots: Vec<SlotSheet>,
    #[serde(default)]
    pub carries: Mass,
    /// Speed by mode of travel.
    #[serde(default)]
    pub speeds: BTreeMap<String, Speed>,
    /// Lines by method.
    #[serde(default)]
    pub capacity: BTreeMap<String, u32>,
    /// People it takes to work one as a member of a party.
    #[serde(default)]
    pub crew: u64,
    /// What one uses up in every supply period as a member of a party.
    #[serde(default)]
    pub upkeep: Vec<KeepSheet>,
    /// The harm one does the enemy in each round of a battle.
    #[serde(default)]
    pub strength: u64,
    /// The harm it takes to destroy one.
    #[serde(default)]
    pub toughness: u64,
    #[serde(default)]
    pub tags: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeepSheet {
    pub commodity: String,
    pub quantity: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "from", rename_all = "snake_case", deny_unknown_fields)]
pub enum InputSheet {
    Goods {
        commodity: String,
        #[serde(default)]
        at_least: Grade,
        quantity: u64,
    },
    Object {
        design: String,
        #[serde(default)]
        at_least: Grade,
    },
    Ground {
        commodity: String,
        quantity: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "as", rename_all = "snake_case", deny_unknown_fields)]
pub enum OutputSheet {
    Goods { commodity: String, quantity: u64 },
    Object { design: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecipeSheet {
    pub key: String,
    pub name: String,
    pub method: String,
    #[serde(default)]
    pub inputs: Vec<InputSheet>,
    pub outputs: Vec<OutputSheet>,
    pub grade: GradeRule,
    pub takes: Span,
    #[serde(default)]
    pub workers: u64,
    #[serde(default)]
    pub tags: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NeedSheet {
    pub commodity: String,
    #[serde(default)]
    pub at_least: Grade,
    pub per_thousand: u64,
    pub weight: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LivingSheet {
    pub key: String,
    pub name: String,
    pub needs: Vec<NeedSheet>,
    pub every: Span,
    pub spends: Share,
    /// Parts in a million by which their number grows on a shopping day
    /// that leaves them short of nothing.
    #[serde(default)]
    pub grows: u32,
    /// Parts in a million by which it shrinks on one that finds them
    /// with none of something they need.
    #[serde(default)]
    pub shrinks: u32,
}

/// An actor that exists apart from any one place: a state, a company.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActorSheet {
    pub key: String,
    pub name: String,
    pub currency: String,
    #[serde(default)]
    pub tags: BTreeSet<String>,
    /// Money in its treasury at the start.
    #[serde(default)]
    pub funds: Money,
    /// Whether it starts out knowing every place as it stands at the
    /// start, the way anyone at home in a settled country would. Left
    /// out, it knows only the places it controls or has a party at.
    #[serde(default)]
    pub charted: bool,
    /// Standing orders for its forces from the start. See
    /// [`crate::marshals`].
    #[serde(default)]
    pub marshal: Option<MarshalSheet>,
    /// What done to it makes it hostile to whoever did it, from the
    /// start. It is in force before the scenario's wars are declared, so
    /// a war declared on it there provokes it if it minds that. See
    /// [`crate::tempers`].
    #[serde(default)]
    pub temper: Option<Temper>,
}

/// Standing orders an actor starts with for its forces.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarshalSheet {
    /// How long from one review to the next.
    pub every: Span,
    /// The key of the design it musters and marches.
    pub design: String,
    /// How many of them are to hold each place the actor controls.
    #[serde(default)]
    pub guard: u64,
    /// The most of them it is to have under arms at once.
    #[serde(default)]
    pub most: Option<u64>,
    /// Whether what is beyond the guard takes the field, and how.
    #[serde(default)]
    pub strike: Option<Strike>,
}

/// The people of a kind of site. Every site of the kind gets its own
/// households, keyed by the place's key followed by `.people`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PeopleSheet {
    pub workers: Amount,
    pub wage: Money,
    #[serde(default)]
    pub living: Option<String>,
    /// What the households have saved at the start.
    #[serde(default)]
    pub funds: Amount,
    /// The currency they are paid and save in. The scenario's first
    /// currency if not given.
    #[serde(default)]
    pub currency: Option<String>,
}

/// An actor made for each site of a kind: the local bakers, the mine's
/// company. It is keyed by the place's key followed by a dot and its
/// role, and the rest of the kind refers to it as `@role`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FirmSheet {
    pub role: String,
    /// `{place}` in the name is replaced by the place's name.
    pub name: String,
    #[serde(default)]
    pub funds: Amount,
    #[serde(default)]
    pub currency: Option<String>,
    #[serde(default)]
    pub tags: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroundSheet {
    pub commodity: String,
    #[serde(default)]
    pub grade: Grade,
    pub quantity: Amount,
}

/// Goods lying at a site at the start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StockSheet {
    /// Whose they are. See [`KindSheet`] for how owners are named.
    pub owner: String,
    pub commodity: String,
    #[serde(default)]
    pub grade: Grade,
    pub quantity: Amount,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartSheet {
    pub slot: u16,
    pub design: String,
    #[serde(default)]
    pub grade: Grade,
}

/// An object standing at a site at the start: a mill, a mine head, a
/// truck.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorksSheet {
    /// What the kind's standing instructions call it.
    pub key: String,
    pub owner: String,
    pub design: String,
    #[serde(default)]
    pub grade: Grade,
    /// Parts fitted to it at the start. They are its owner's.
    #[serde(default)]
    pub parts: Vec<PartSheet>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "duty", rename_all = "snake_case", deny_unknown_fields)]
pub enum DutySheet {
    Sell {
        commodity: String,
        #[serde(default)]
        keep: u64,
        floor: Money,
    },
    Buy {
        commodity: String,
        #[serde(default)]
        at_least: Grade,
        upto: u64,
        spends: Share,
        #[serde(default)]
        at_most: Option<Money>,
    },
    Make {
        /// The key of one of the kind's works.
        works: String,
        recipe: String,
        upto: u64,
        #[serde(default)]
        from: u64,
    },
}

/// Standing instructions left for every site of a kind. See
/// [`crate::stewards`].
///
/// An actor has one steward at a place. Where several sheets give the
/// same actor duties at the same place, as when every quarry of a realm
/// has its owner buy bread at the seat, the duties are put together in
/// the order the sites were made, and the sheets must agree on how often
/// the steward looks things over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StewardSheet {
    pub actor: String,
    /// Where the steward is: the site itself if not given, `@seat` for
    /// the seat of the realm the site is in, or the key of a place.
    /// Works can only be run by a steward at the site they stand at.
    #[serde(default)]
    pub at: Option<String>,
    pub every: Span,
    pub duties: Vec<DutySheet>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoadSheet {
    pub commodity: String,
    #[serde(default)]
    pub keep: u64,
    #[serde(default)]
    pub fill: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StopSheet {
    /// `@here` for the site itself, `@seat` for the seat of the realm
    /// the site is in, or the key of a place.
    pub at: String,
    pub rest: Span,
    #[serde(default)]
    pub loads: Vec<LoadSheet>,
}

/// A party formed at every site of a kind and put on a round. See
/// [`crate::rounds`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoundSheet {
    /// The keys of the kind's works that make up the party. They must
    /// have one owner and be able to move.
    pub carts: Vec<String>,
    /// Where the party's crew is raised from, written like a stop's
    /// place. Needed only if its members take people to work them.
    #[serde(default)]
    pub raised: Option<String>,
    pub stops: Vec<StopSheet>,
}

/// A party formed at every site of a kind and told to hold it. See
/// [`crate::holding`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GarrisonSheet {
    /// The keys of the kind's works that make up the party. They must
    /// have one owner and be able to move.
    pub members: Vec<String>,
    /// Where the party's crew is raised from: `@here`, `@seat` or the
    /// key of a place. Needed only if its members take people to work
    /// them. See [`crate::crews`].
    #[serde(default)]
    pub raised: Option<String>,
}

/// A kind of site: everything that stands at a place of this kind when
/// the world begins.
///
/// Owners and actors inside a kind are named in one of four ways:
/// `@controller` is whoever holds the site, `@people` is its households,
/// `@` followed by a role is one of the kind's own firms, and anything
/// else is the key of an actor defined for the whole scenario.
///
/// Places inside a kind are named in one of three ways: `@here` is the
/// site itself, `@seat` is the seat of the realm the site is in (the
/// site itself, at a seat), and anything else is the key of a place.
/// Only a site made as part of a realm has a seat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KindSheet {
    pub key: String,
    /// What a site of this kind is called when it has no name of its
    /// own: the name here and a number.
    pub name: String,
    #[serde(default)]
    pub tags: BTreeSet<String>,
    #[serde(default)]
    pub taxes: Taxes,
    #[serde(default)]
    pub people: Option<PeopleSheet>,
    #[serde(default)]
    pub firms: Vec<FirmSheet>,
    #[serde(default)]
    pub ground: Vec<GroundSheet>,
    #[serde(default)]
    pub stock: Vec<StockSheet>,
    #[serde(default)]
    pub works: Vec<WorksSheet>,
    #[serde(default)]
    pub rounds: Vec<RoundSheet>,
    #[serde(default)]
    pub garrisons: Vec<GarrisonSheet>,
    #[serde(default)]
    pub stewards: Vec<StewardSheet>,
}

/// A place put on the map by hand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlaceSheet {
    pub key: String,
    pub name: String,
    pub position: Position,
    #[serde(default)]
    pub controller: Option<String>,
    /// The kind of site it is. Bare ground if not given.
    #[serde(default)]
    pub kind: Option<String>,
}

/// A route put on the map by hand, between places placed by hand or, as
/// `site.` and a number, laid out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RouteSheet {
    pub key: String,
    pub a: String,
    pub b: String,
    pub mode: String,
    pub length: Distance,
}

/// A way of travelling laid along the links of a generated map.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WaySheet {
    pub mode: String,
    /// How much longer than the straight line a route by this mode is,
    /// in ten-thousandths: 10,000 is straight, 12,500 a quarter longer.
    #[serde(default = "straight")]
    pub stretch: u32,
    /// The share of links that have a route by this mode. All of them
    /// if not given.
    #[serde(default = "whole")]
    pub share: Share,
    /// Which links it is laid along. Every link if not given.
    #[serde(default)]
    pub over: Over,
}

/// Which of a drawn map's links a way of travelling is laid along.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Over {
    /// Every link.
    #[default]
    Any,
    /// Only the links that keep to the land.
    Land,
    /// Only the links that cross water.
    Water,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dealt {
    pub kind: String,
    pub weight: u32,
}

/// A point on a generated map, in ten-thousandths of its width and
/// height from the corner where both are zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Anchor {
    pub x: u16,
    pub y: u16,
}

/// One actor's ground on a generated map.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RealmSheet {
    /// Who holds it: the key of one of the scenario's actors.
    pub actor: String,
    /// Roughly where its seat is. The seat is the free site nearest this
    /// point. Realms without one are seated as far from the others as
    /// the map allows.
    #[serde(default)]
    pub anchor: Option<Anchor>,
    /// How far along the routes its ground runs from the seat.
    #[serde(default)]
    pub reach: Option<Distance>,
    /// The most sites it may hold, the seat included.
    #[serde(default)]
    pub most: Option<usize>,
    /// How far from the shore of a drawn map its ground keeps, the seat
    /// excepted. Without it the realm may run down to the sea.
    #[serde(default)]
    pub inland: Option<Distance>,
    /// The kind of site its seat is.
    pub seat: String,
    /// Kinds given, in this order, to the sites nearest the seat, so a
    /// realm can be sure of having one of each thing it cannot do
    /// without.
    #[serde(default)]
    pub first: Vec<String>,
    /// Kinds the rest of its sites are dealt, by weight. With none, the
    /// rest are bare ground it holds.
    #[serde(default)]
    pub rest: Vec<Dealt>,
    /// Names for its sites, the seat's first and then outward. Sites
    /// beyond the end of the list are named for their kind.
    #[serde(default)]
    pub names: Vec<String>,
}

/// A map to be laid out from the seed. Its places are keyed `site.` and
/// the site's number in the layout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MapSheet {
    pub layout: LayoutSpec,
    /// The land, if it has been drawn: the shore of each landmass as its
    /// corners in order round it. Sites are put only on land. With none
    /// the whole map is land.
    #[serde(default)]
    pub land: Vec<Vec<Anchor>>,
    /// What the links are travelled by. The first should cover every
    /// link, or some sites may not be reachable.
    pub ways: Vec<WaySheet>,
    #[serde(default)]
    pub realms: Vec<RealmSheet>,
    /// Kinds dealt, by weight, to the sites no realm holds. With none
    /// they are bare ground.
    #[serde(default)]
    pub wilds: Vec<Dealt>,
}

impl MapSheet {
    /// Where on the map, in metres, a point given in parts of it is.
    pub fn point(&self, anchor: Anchor) -> Position {
        let scale = |part: u16, of: u64| {
            // A u64 times a u16 always fits in a u128, and a
            // ten-thousandth part of it back in an i64 for any map the
            // layout accepts.
            let along = u128::from(of) * u128::from(part) / u128::from(STRAIGHT);
            i64::try_from(along).unwrap_or(i64::MAX)
        };
        Position {
            x: scale(anchor.x, self.layout.width),
            y: scale(anchor.y, self.layout.height),
        }
    }

    /// The drawn land in metres, as the layout takes it and as a host
    /// needs it to draw the coast. The world itself keeps no coast: it
    /// only matters to where the sites and links were put.
    pub fn shores(&self) -> Vec<Vec<Position>> {
        let shore = |corners: &Vec<Anchor>| corners.iter().map(|at| self.point(*at)).collect();
        self.land.iter().map(shore).collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    pub seed: u64,
    pub calendar: CalendarSheet,
    #[serde(default)]
    pub limits: Limits,
    /// The settings that belong to the world as a whole. See
    /// [`crate::rules`].
    #[serde(default)]
    pub rules: Rules,
    pub currencies: Vec<String>,
    #[serde(default)]
    pub modes: Vec<ModeSpec>,
    #[serde(default)]
    pub methods: Vec<MethodSpec>,
    #[serde(default)]
    pub commodities: Vec<CommoditySpec>,
    #[serde(default)]
    pub chains: Vec<ChainSheet>,
    /// Parts before what they fit into.
    #[serde(default)]
    pub designs: Vec<DesignSheet>,
    #[serde(default)]
    pub recipes: Vec<RecipeSheet>,
    #[serde(default)]
    pub livings: Vec<LivingSheet>,
    #[serde(default)]
    pub actors: Vec<ActorSheet>,
    /// Who begins at war. Each entry is a list of actors, every one of
    /// them hostile to every other in the same list. See
    /// [`crate::relations`].
    #[serde(default)]
    pub wars: Vec<Vec<String>>,
    #[serde(default)]
    pub kinds: Vec<KindSheet>,
    #[serde(default)]
    pub places: Vec<PlaceSheet>,
    #[serde(default)]
    pub map: Option<MapSheet>,
    #[serde(default)]
    pub routes: Vec<RouteSheet>,
}

/// Turns a refusal by the world into one that says where in the scenario
/// it came from.
trait Within<T> {
    fn within(self, within: &str) -> Result<T, ScenarioError>;
}

impl<T> Within<T> for Result<T, SimError> {
    fn within(self, within: &str) -> Result<T, ScenarioError> {
        self.map_err(|error| ScenarioError::Refused {
            error,
            within: within.to_string(),
        })
    }
}

fn unknown(what: &'static str, key: &str, within: &str) -> ScenarioError {
    ScenarioError::Unknown {
        what,
        key: key.to_string(),
        within: within.to_string(),
    }
}

fn invalid(why: &str, within: &str) -> ScenarioError {
    ScenarioError::Invalid {
        why: why.to_string(),
        within: within.to_string(),
    }
}

/// The actors a site's own sheet can name with an `@`.
struct Locals {
    controller: Option<ActorId>,
    people: Option<ActorId>,
    firms: BTreeMap<String, ActorId>,
}

/// What `@seat` means at a site.
#[derive(Clone, Copy)]
enum Home {
    /// The site is in no realm.
    None,
    /// The site is its realm's seat.
    Itself,
    /// The seat of the realm the site is in.
    Seat(PlaceId),
}

/// The duties gathered for one actor's steward at one place.
struct Gathered {
    every: Span,
    duties: Vec<Duty>,
}

struct Loader<'a> {
    scenario: &'a Scenario,
    builder: WorldBuilder,
    kinds: BTreeMap<&'a str, &'a KindSheet>,
    /// How many sites have been made, for telling their rolls apart.
    sites: u64,
    /// How many sites of each kind have been named for their kind.
    numbered: BTreeMap<&'a str, u64>,
    /// Standing instructions, gathered as sites are made and left with
    /// their stewards once every site is there.
    instructions: BTreeMap<(ActorId, PlaceId), Gathered>,
}

impl<'a> Loader<'a> {
    fn currency(&self, key: &str, within: &str) -> Result<CurrencyId, ScenarioError> {
        let found = self.builder.world().ledger().currency_by_key(key);
        found.ok_or_else(|| unknown("currency", key, within))
    }

    /// The currency named, or the scenario's first when none is.
    fn currency_or_first(
        &self,
        key: &Option<String>,
        within: &str,
    ) -> Result<CurrencyId, ScenarioError> {
        match key
            .as_deref()
            .or(self.scenario.currencies.first().map(String::as_str))
        {
            Some(key) => self.currency(key, within),
            None => Err(invalid("the scenario has no currency", within)),
        }
    }

    fn mode(&self, key: &str, within: &str) -> Result<ModeId, ScenarioError> {
        let found = self.builder.world().catalog().mode_by_key(key);
        found.ok_or_else(|| unknown("mode of travel", key, within))
    }

    fn method(&self, key: &str, within: &str) -> Result<MethodId, ScenarioError> {
        let found = self.builder.world().catalog().method_by_key(key);
        found.ok_or_else(|| unknown("method", key, within))
    }

    fn commodity(&self, key: &str, within: &str) -> Result<CommodityId, ScenarioError> {
        let found = self.builder.world().catalog().commodity_by_key(key);
        found.ok_or_else(|| unknown("commodity", key, within))
    }

    fn design(&self, key: &str, within: &str) -> Result<DesignId, ScenarioError> {
        let found = self.builder.world().catalog().design_by_key(key);
        found.ok_or_else(|| unknown("design", key, within))
    }

    fn recipe(&self, key: &str, within: &str) -> Result<RecipeId, ScenarioError> {
        let found = self.builder.world().catalog().recipe_by_key(key);
        found.ok_or_else(|| unknown("recipe", key, within))
    }

    fn actor(&self, key: &str, within: &str) -> Result<ActorId, ScenarioError> {
        let found = self.builder.world().actor_by_key(key);
        found.ok_or_else(|| unknown("actor", key, within))
    }

    fn place(&self, key: &str, within: &str) -> Result<PlaceId, ScenarioError> {
        let found = self.builder.world().place_by_key(key);
        found.ok_or_else(|| unknown("place", key, within))
    }

    fn kind(&self, key: &str, within: &str) -> Result<&'a KindSheet, ScenarioError> {
        let found = self.kinds.get(key).copied();
        found.ok_or_else(|| unknown("kind of site", key, within))
    }

    /// Settles an amount for one item of one site. The same scenario
    /// always rolls the same amounts.
    fn amount(&self, amount: Amount, purpose: &str, item: usize) -> u64 {
        match amount {
            Amount::Exactly(exactly) => exactly,
            Amount::Between { min, max } => {
                let (low, high) = (min.min(max), min.max(max));
                // One more than the gap, so that `max` itself can come
                // up; a gap of the whole range of a u64 rolls freely.
                let keys = [self.sites, item as u64];
                match (high - low).checked_add(1) {
                    Some(choices) => {
                        let roll = self.builder.world().dice().below(purpose, &keys, choices);
                        low.saturating_add(roll)
                    }
                    None => self.builder.world().dice().roll(purpose, &keys),
                }
            }
        }
    }

    fn money(&self, amount: Amount, purpose: &str, item: usize) -> Result<Money, SimError> {
        i64::try_from(self.amount(amount, purpose, item))
            .map(Money)
            .map_err(|_| SimError::Overflow)
    }

    fn definitions(&mut self) -> Result<(), ScenarioError> {
        let scenario = self.scenario;
        for key in &scenario.currencies {
            self.builder
                .currency(key)
                .within(&format!("currency {key:?}"))?;
        }
        for mode in &scenario.modes {
            let within = format!("mode of travel {:?}", mode.key);
            self.builder.mode(mode.clone()).within(&within)?;
        }
        for method in &scenario.methods {
            let within = format!("method {:?}", method.key);
            self.builder.method(method.clone()).within(&within)?;
        }
        for commodity in &scenario.commodities {
            let within = format!("commodity {:?}", commodity.key);
            self.builder.commodity(commodity.clone()).within(&within)?;
        }
        for chain in &scenario.chains {
            let within = format!("chain {:?}", chain.key);
            let mut tiers = Vec::with_capacity(chain.tiers.len());
            for tier in &chain.tiers {
                tiers.push(TierSpec {
                    name: tier.name.clone(),
                    method: self.method(&tier.method, &within)?,
                    uses: tier.uses,
                    makes: tier.makes,
                    takes: tier.takes,
                    workers: tier.workers,
                });
            }
            let spec = ChainSpec {
                key: chain.key.clone(),
                name: chain.name.clone(),
                unit: chain.unit.clone(),
                unit_mass: chain.unit_mass,
                tiers,
                tags: chain.tags.clone(),
            };
            self.builder.chain(&spec).within(&within)?;
        }
        for design in &scenario.designs {
            let within = format!("design {:?}", design.key);
            let mut slots = Vec::with_capacity(design.slots.len());
            for slot in &design.slots {
                let mut accepts = BTreeSet::new();
                for part in &slot.accepts {
                    accepts.insert(self.design(part, &within)?);
                }
                slots.push(SlotSpec {
                    key: slot.key.clone(),
                    accepts,
                });
            }
            let mut speeds = BTreeMap::new();
            for (mode, speed) in &design.speeds {
                speeds.insert(self.mode(mode, &within)?, *speed);
            }
            let mut capacity = BTreeMap::new();
            for (method, lines) in &design.capacity {
                capacity.insert(self.method(method, &within)?, *lines);
            }
            let mut upkeep = Vec::with_capacity(design.upkeep.len());
            for keep in &design.upkeep {
                upkeep.push(Keep {
                    commodity: self.commodity(&keep.commodity, &within)?,
                    quantity: keep.quantity,
                });
            }
            let spec = DesignSpec {
                key: design.key.clone(),
                name: design.name.clone(),
                mass: design.mass,
                slots,
                carries: design.carries,
                speeds,
                capacity,
                crew: design.crew,
                upkeep,
                strength: design.strength,
                toughness: design.toughness,
                tags: design.tags.clone(),
            };
            self.builder.design(spec).within(&within)?;
        }
        for recipe in &scenario.recipes {
            let within = format!("recipe {:?}", recipe.key);
            let mut inputs = Vec::with_capacity(recipe.inputs.len());
            for input in &recipe.inputs {
                inputs.push(match input {
                    InputSheet::Goods {
                        commodity,
                        at_least,
                        quantity,
                    } => Input::Goods {
                        commodity: self.commodity(commodity, &within)?,
                        at_least: *at_least,
                        quantity: *quantity,
                    },
                    InputSheet::Object { design, at_least } => Input::Object {
                        design: self.design(design, &within)?,
                        at_least: *at_least,
                    },
                    InputSheet::Ground {
                        commodity,
                        quantity,
                    } => Input::Ground {
                        commodity: self.commodity(commodity, &within)?,
                        quantity: *quantity,
                    },
                });
            }
            let mut outputs = Vec::with_capacity(recipe.outputs.len());
            for output in &recipe.outputs {
                outputs.push(match output {
                    OutputSheet::Goods {
                        commodity,
                        quantity,
                    } => Output::Goods {
                        commodity: self.commodity(commodity, &within)?,
                        quantity: *quantity,
                    },
                    OutputSheet::Object { design } => Output::Object {
                        design: self.design(design, &within)?,
                    },
                });
            }
            let spec = RecipeSpec {
                key: recipe.key.clone(),
                name: recipe.name.clone(),
                method: self.method(&recipe.method, &within)?,
                inputs,
                outputs,
                grade: recipe.grade,
                takes: recipe.takes,
                workers: recipe.workers,
                tags: recipe.tags.clone(),
            };
            self.builder.recipe(spec).within(&within)?;
        }
        for living in &scenario.livings {
            let within = format!("way of living {:?}", living.key);
            let mut needs = Vec::with_capacity(living.needs.len());
            for need in &living.needs {
                needs.push(Need {
                    commodity: self.commodity(&need.commodity, &within)?,
                    at_least: need.at_least,
                    per_thousand: need.per_thousand,
                    weight: need.weight,
                });
            }
            let spec = LivingSpec {
                key: living.key.clone(),
                name: living.name.clone(),
                needs,
                every: living.every,
                spends: living.spends,
                grows: living.grows,
                shrinks: living.shrinks,
            };
            self.builder.living(spec).within(&within)?;
        }
        for actor in &scenario.actors {
            let within = format!("actor {:?}", actor.key);
            let spec = ActorSpec {
                key: actor.key.clone(),
                name: actor.name.clone(),
                currency: self.currency(&actor.currency, &within)?,
                tags: actor.tags.clone(),
            };
            let id = self.builder.actor(spec).within(&within)?;
            if actor.funds.is_positive() {
                self.builder.issue(id, actor.funds).within(&within)?;
            }
            if let Some(temper) = actor.temper {
                self.builder.temper(id, temper).within(&within)?;
            }
        }
        for (number, war) in scenario.wars.iter().enumerate() {
            let within = format!("war {number}");
            let mut sides = Vec::with_capacity(war.len());
            for key in war {
                sides.push(self.actor(key, &within)?);
            }
            for actor in &sides {
                for toward in &sides {
                    // Listing an actor twice, or the same two in two
                    // wars, says nothing new and is let pass.
                    if actor != toward && !self.builder.world().is_hostile(*actor, *toward) {
                        self.builder.hostile(*actor, *toward).within(&within)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Forms a party at a site out of some of its kind's works, and mans
    /// it if the kind says where its crew is raised.
    fn band(
        &mut self,
        names: &[String],
        raised: Option<&str>,
        works: &BTreeMap<&str, ThingId>,
        place: PlaceId,
        home: Home,
        within: &str,
    ) -> Result<PartyId, ScenarioError> {
        let mut members = Vec::with_capacity(names.len());
        for name in names {
            let found = works.get(name.as_str()).copied();
            members.push(found.ok_or_else(|| unknown("works", name, within))?);
        }
        let Some(first) = members.first() else {
            return Err(invalid("a party needs at least one member", within));
        };
        let owner = self
            .builder
            .world()
            .things()
            .get(*first)
            .within(within)?
            .owner;
        let party = self.builder.party(owner, place, &members).within(within)?;
        if let Some(raised) = raised {
            let from = self.spot(raised, place, home, within)?;
            self.builder.muster(party, from).within(within)?;
        }
        Ok(party)
    }

    /// Who an owner's name inside a kind means at one site.
    fn who(&self, name: &str, locals: &Locals, within: &str) -> Result<ActorId, ScenarioError> {
        match name.strip_prefix('@') {
            None => self.actor(name, within),
            Some("controller") => locals
                .controller
                .ok_or_else(|| invalid("nobody holds this site to be its @controller", within)),
            Some("people") => locals
                .people
                .ok_or_else(|| invalid("nobody lives at this site to be its @people", within)),
            Some(role) => {
                let found = locals.firms.get(role).copied();
                found.ok_or_else(|| unknown("firm", name, within))
            }
        }
    }

    /// The place a kind means by `@here`, `@seat` or a place's key.
    fn spot(
        &self,
        name: &str,
        here: PlaceId,
        home: Home,
        within: &str,
    ) -> Result<PlaceId, ScenarioError> {
        match (name, home) {
            ("@here", _) | ("@seat", Home::Itself) => Ok(here),
            ("@seat", Home::Seat(seat)) => Ok(seat),
            ("@seat", Home::None) => Err(invalid(
                "this site is in no realm, so it has no @seat",
                within,
            )),
            _ => self.place(name, within),
        }
    }

    /// Makes one place and everything its kind says stands there.
    fn site(
        &mut self,
        key: &str,
        name: Option<&str>,
        position: Position,
        controller: Option<ActorId>,
        kind: Option<&'a KindSheet>,
        home: Home,
    ) -> Result<PlaceId, ScenarioError> {
        self.sites = self.sites.saturating_add(1);
        let name = match (name, kind) {
            (Some(name), _) => name.to_string(),
            (None, Some(kind)) => {
                let number = self.numbered.entry(kind.key.as_str()).or_default();
                *number = number.saturating_add(1);
                format!("{} {number}", kind.name)
            }
            (None, None) => key.to_string(),
        };
        let within = match kind {
            Some(kind) => format!("place {key:?} of kind {:?}", kind.key),
            None => format!("place {key:?}"),
        };
        let within = within.as_str();
        let mut locals = Locals {
            controller,
            people: None,
            firms: BTreeMap::new(),
        };
        let Some(kind) = kind else {
            let bare = PlaceSpec {
                key: key.to_string(),
                name,
                position,
                controller,
                ..PlaceSpec::default()
            };
            return self.builder.place(bare).within(within);
        };

        let mut people = None;
        if let Some(sheet) = &kind.people {
            let households = self
                .builder
                .actor(ActorSpec {
                    key: format!("{key}.people"),
                    name: format!("People of {name}"),
                    currency: self.currency_or_first(&sheet.currency, within)?,
                    tags: BTreeSet::new(),
                })
                .within(within)?;
            let savings = self
                .money(sheet.funds, "scenario.savings", 0)
                .within(within)?;
            if savings.is_positive() {
                self.builder.issue(households, savings).within(within)?;
            }
            let living = match &sheet.living {
                Some(living) => {
                    let found = self.builder.world().catalog().living_by_key(living);
                    Some(found.ok_or_else(|| unknown("way of living", living, within))?)
                }
                None => None,
            };
            locals.people = Some(households);
            people = Some(PeopleSpec {
                households,
                workers: self.amount(sheet.workers, "scenario.workers", 0),
                wage: sheet.wage,
                living,
            });
        }
        for (item, firm) in kind.firms.iter().enumerate() {
            if matches!(firm.role.as_str(), "controller" | "people") {
                return Err(invalid(
                    "a firm cannot have the role \"controller\" or \"people\"",
                    within,
                ));
            }
            let id = self
                .builder
                .actor(ActorSpec {
                    key: format!("{key}.{}", firm.role),
                    name: firm.name.replace("{place}", &name),
                    currency: self.currency_or_first(&firm.currency, within)?,
                    tags: firm.tags.clone(),
                })
                .within(within)?;
            let funds = self
                .money(firm.funds, "scenario.funds", item)
                .within(within)?;
            if funds.is_positive() {
                self.builder.issue(id, funds).within(within)?;
            }
            locals.firms.insert(firm.role.clone(), id);
        }

        let place = self
            .builder
            .place(PlaceSpec {
                key: key.to_string(),
                name,
                position,
                controller,
                people,
                taxes: kind.taxes,
                tags: kind.tags.clone(),
            })
            .within(within)?;
        let shelf = Holder::Place(place);

        for (item, ground) in kind.ground.iter().enumerate() {
            let spec = DepositSpec {
                place,
                commodity: self.commodity(&ground.commodity, within)?,
                grade: ground.grade,
                quantity: self.amount(ground.quantity, "scenario.ground", item),
            };
            self.builder.deposit(spec).within(within)?;
        }
        for (item, stock) in kind.stock.iter().enumerate() {
            let quantity = self.amount(stock.quantity, "scenario.stock", item);
            // A roll of nothing is no stock, not an empty pile.
            if quantity == 0 {
                continue;
            }
            let owner = self.who(&stock.owner, &locals, within)?;
            let commodity = self.commodity(&stock.commodity, within)?;
            self.builder
                .bulk(owner, shelf, commodity, stock.grade, quantity)
                .within(within)?;
        }
        let mut works: BTreeMap<&str, ThingId> = BTreeMap::new();
        for sheet in &kind.works {
            let owner = self.who(&sheet.owner, &locals, within)?;
            let design = self.design(&sheet.design, within)?;
            let host = self
                .builder
                .serial(owner, shelf, design, sheet.grade)
                .within(within)?;
            for part in &sheet.parts {
                let design = self.design(&part.design, within)?;
                let fitted = Holder::Fitted {
                    host,
                    slot: part.slot,
                };
                self.builder
                    .serial(owner, fitted, design, part.grade)
                    .within(within)?;
            }
            if works.insert(sheet.key.as_str(), host).is_some() {
                return Err(invalid("two works have the same key", within));
            }
        }
        for round in &kind.rounds {
            let raised = round.raised.as_deref();
            let party = self.band(&round.carts, raised, &works, place, home, within)?;
            let mut stops = Vec::with_capacity(round.stops.len());
            for stop in &round.stops {
                let mut loads = Vec::with_capacity(stop.loads.len());
                for load in &stop.loads {
                    loads.push(Load {
                        commodity: self.commodity(&load.commodity, within)?,
                        keep: load.keep,
                        fill: load.fill,
                    });
                }
                stops.push(Stop {
                    place: self.spot(&stop.at, place, home, within)?,
                    rest: stop.rest,
                    loads,
                });
            }
            self.builder.round(party, &stops).within(within)?;
        }
        for garrison in &kind.garrisons {
            let raised = garrison.raised.as_deref();
            let party = self.band(&garrison.members, raised, &works, place, home, within)?;
            self.builder.hold(party).within(within)?;
        }
        for steward in &kind.stewards {
            let actor = self.who(&steward.actor, &locals, within)?;
            let at = match &steward.at {
                Some(at) => self.spot(at, place, home, within)?,
                None => place,
            };
            let mut duties = Vec::with_capacity(steward.duties.len());
            for duty in &steward.duties {
                duties.push(match duty {
                    DutySheet::Sell {
                        commodity,
                        keep,
                        floor,
                    } => Duty::Sell {
                        commodity: self.commodity(commodity, within)?,
                        keep: *keep,
                        floor: *floor,
                    },
                    DutySheet::Buy {
                        commodity,
                        at_least,
                        upto,
                        spends,
                        at_most,
                    } => Duty::Buy {
                        commodity: self.commodity(commodity, within)?,
                        at_least: *at_least,
                        upto: *upto,
                        spends: *spends,
                        at_most: *at_most,
                    },
                    DutySheet::Make {
                        works: named,
                        recipe,
                        upto,
                        from,
                    } => Duty::Make {
                        facility: *works
                            .get(named.as_str())
                            .ok_or_else(|| unknown("works", named, within))?,
                        recipe: self.recipe(recipe, within)?,
                        upto: *upto,
                        from: *from,
                    },
                });
            }
            let gathered = self.instructions.entry((actor, at)).or_insert(Gathered {
                every: steward.every,
                duties: Vec::new(),
            });
            if gathered.every != steward.every {
                return Err(invalid(
                    "an actor's instructions at one place disagree about how often its \
                     steward looks things over",
                    within,
                ));
            }
            gathered.duties.extend(duties);
        }
        Ok(place)
    }

    /// Picks a kind from a weighted list for one site. `None` when the
    /// list is empty or weighs nothing.
    fn deal(
        &self,
        from: &'a [Dealt],
        site: usize,
        variant: u64,
        within: &str,
    ) -> Result<Option<&'a KindSheet>, ScenarioError> {
        let total = from.iter().fold(0u64, |sum, dealt| {
            sum.saturating_add(u64::from(dealt.weight))
        });
        if total == 0 {
            return Ok(None);
        }
        let dice = self.builder.world().dice();
        let mut roll = dice.below("scenario.kind", &[variant, site as u64], total);
        for dealt in from {
            let weight = u64::from(dealt.weight);
            if roll < weight {
                return self.kind(&dealt.kind, within).map(Some);
            }
            // `roll` is at least `weight` here.
            roll -= weight;
        }
        Ok(None)
    }

    fn map(&mut self, map: &'a MapSheet) -> Result<(), ScenarioError> {
        let within = "the map";
        let land = map.shores();
        let layout = self.builder.lay_out_on(&map.layout, &land).within(within)?;
        let variant = map.layout.variant;

        // Seats: first the realms that say where they want to be, then
        // the rest as far from them and one another as can be.
        let mut seats: Vec<Option<usize>> = vec![None; map.realms.len()];
        let mut taken: BTreeSet<usize> = BTreeSet::new();
        for (number, realm) in map.realms.iter().enumerate() {
            let Some(anchor) = realm.anchor else { continue };
            let point = map.point(anchor);
            let site = layout.nearest_free(point, &taken);
            let site = site.ok_or_else(|| invalid("there are more realms than sites", within))?;
            taken.insert(site);
            seats[number] = Some(site);
        }
        let anchored: Vec<usize> = taken.iter().copied().collect();
        let unseated = seats.iter().filter(|seat| seat.is_none()).count();
        let mut spread = layout.spread(unseated, &anchored).into_iter();
        for seat in seats.iter_mut().filter(|seat| seat.is_none()) {
            *seat = spread.next();
        }
        let mut chosen: Vec<Seat> = Vec::with_capacity(map.realms.len());
        for (realm, seat) in map.realms.iter().zip(&seats) {
            let site = seat.ok_or_else(|| invalid("there are more realms than sites", within))?;
            chosen.push(Seat {
                site,
                reach: realm.reach,
                most: realm.most,
                inland: realm.inland,
            });
        }
        let regions = layout.regions(&chosen);

        // Places are made realm by realm, each from its seat outward,
        // and then the ground nobody holds. Their keys go by the site's
        // number in the layout, whatever order they are made in.
        let mut made: Vec<Option<PlaceId>> = vec![None; layout.sites().len()];
        for (number, realm) in map.realms.iter().enumerate() {
            let within = format!("the realm of {:?}", realm.actor);
            let holder = self.actor(&realm.actor, &within)?;
            for (nth, site) in regions.sites_of(number).into_iter().enumerate() {
                let kind = if nth == 0 {
                    Some(self.kind(&realm.seat, &within)?)
                } else if let Some(first) = realm.first.get(nth - 1) {
                    Some(self.kind(first, &within)?)
                } else {
                    self.deal(&realm.rest, site, variant, &within)?
                };
                let key = format!("site.{site}");
                let name = realm.names.get(nth).map(String::as_str);
                let position = layout.sites()[site];
                // A realm's sites come nearest first, so its seat is
                // made before any site that refers to it.
                let home = match made[chosen[number].site] {
                    Some(seat) => Home::Seat(seat),
                    None => Home::Itself,
                };
                let place = self.site(&key, name, position, Some(holder), kind, home)?;
                made[site] = Some(place);
            }
        }
        for site in regions.unclaimed() {
            let kind = self.deal(&map.wilds, site, variant, "the map's wilds")?;
            let key = format!("site.{site}");
            let position = layout.sites()[site];
            made[site] = Some(self.site(&key, None, position, None, kind, Home::None)?);
        }

        for (number, way) in map.ways.iter().enumerate() {
            let within = format!("the map's way by {:?}", way.mode);
            let mode = self.mode(&way.mode, &within)?;
            if way.stretch < STRAIGHT {
                return Err(invalid(
                    "a route cannot be shorter than the straight line between its ends",
                    &within,
                ));
            }
            if !way.share.is_valid() {
                return Err(invalid("a share cannot be more than the whole", &within));
            }
            let dice = self.builder.world().dice();
            for (index, link) in layout.links().iter().enumerate() {
                let laid = match way.over {
                    Over::Any => true,
                    Over::Land => !link.by_water,
                    Over::Water => link.by_water,
                };
                if !laid {
                    continue;
                }
                let keys = [variant, number as u64, index as u64];
                let (wanted, all) = (u64::from(way.share.0), u64::from(Share::ALL.0));
                if !dice.chance("scenario.way", &keys, wanted, all) {
                    continue;
                }
                // A u64 times a u32 always fits in a u128.
                let stretched = (u128::from(link.length.0) * u128::from(way.stretch))
                    .div_ceil(u128::from(STRAIGHT));
                let length = u64::try_from(stretched).map_err(|_| SimError::Overflow);
                let (Some(a), Some(b)) = (made[link.a], made[link.b]) else {
                    // Every site was made above, as one realm's or as
                    // nobody's.
                    return Err(invalid("a link joins a site that was not made", &within));
                };
                let spec = RouteSpec {
                    key: format!("{}.{}-{}", way.mode, link.a, link.b),
                    a,
                    b,
                    mode,
                    length: Distance(length.within(&within)?),
                };
                self.builder.route(spec).within(&within)?;
            }
        }
        Ok(())
    }

    fn by_hand(&mut self) -> Result<(), ScenarioError> {
        let scenario = self.scenario;
        for place in &scenario.places {
            let within = format!("place {:?}", place.key);
            let controller = match &place.controller {
                Some(key) => Some(self.actor(key, &within)?),
                None => None,
            };
            let kind = match &place.kind {
                Some(key) => Some(self.kind(key, &within)?),
                None => None,
            };
            self.site(
                &place.key,
                Some(place.name.as_str()),
                place.position,
                controller,
                kind,
                Home::None,
            )?;
        }
        Ok(())
    }

    /// Gives every actor that starts with the lie of the land its
    /// knowledge of each place. Done last, so that what it knows is how
    /// the places really start.
    fn charts(&mut self) -> Result<(), ScenarioError> {
        let scenario = self.scenario;
        if !scenario.actors.iter().any(|actor| actor.charted) {
            return Ok(());
        }
        let places: Vec<PlaceId> = self
            .builder
            .world()
            .places()
            .map(|place| place.id)
            .collect();
        for actor in scenario.actors.iter().filter(|actor| actor.charted) {
            let within = format!("actor {:?}", actor.key);
            let id = self.actor(&actor.key, &within)?;
            for place in &places {
                self.builder.acquaint(id, *place).within(&within)?;
            }
        }
        Ok(())
    }

    /// Leaves each actor that starts with standing orders for its forces
    /// its marshal.
    fn marshals(&mut self) -> Result<(), ScenarioError> {
        let scenario = self.scenario;
        for actor in &scenario.actors {
            let Some(sheet) = &actor.marshal else {
                continue;
            };
            let within = format!("the marshal of actor {:?}", actor.key);
            let id = self.actor(&actor.key, &within)?;
            let orders = Orders {
                design: self.design(&sheet.design, &within)?,
                guard: sheet.guard,
                most: sheet.most,
                strike: sheet.strike,
            };
            self.builder
                .marshal(id, sheet.every, orders)
                .within(&within)?;
        }
        Ok(())
    }

    /// Leaves each actor's gathered duties with its steward at each
    /// place, once every site and everything standing at it exists.
    fn stewards(&mut self) -> Result<(), ScenarioError> {
        let instructions = std::mem::take(&mut self.instructions);
        for ((actor, place), gathered) in instructions {
            let within = match self.builder.world().place(place) {
                Ok(found) => format!("the standing instructions at {:?}", found.key),
                Err(_) => "the standing instructions".to_string(),
            };
            self.builder
                .steward(actor, place, gathered.every, &gathered.duties)
                .within(&within)?;
        }
        Ok(())
    }

    fn routes(&mut self) -> Result<(), ScenarioError> {
        let scenario = self.scenario;
        for route in &scenario.routes {
            let within = format!("route {:?}", route.key);
            let spec = RouteSpec {
                key: route.key.clone(),
                a: self.place(&route.a, &within)?,
                b: self.place(&route.b, &within)?,
                mode: self.mode(&route.mode, &within)?,
                length: route.length,
            };
            self.builder.route(spec).within(&within)?;
        }
        Ok(())
    }
}

impl Scenario {
    /// Reads a scenario from JSON text. A field the format does not have
    /// is an error, so a mistyped name is caught and not passed over.
    pub fn from_json(text: &str) -> Result<Scenario, ScenarioError> {
        serde_json::from_str(text).map_err(|error| ScenarioError::Unreadable(error.to_string()))
    }

    /// Builds the world the scenario describes. The same scenario always
    /// builds the same world.
    pub fn build(&self) -> Result<World, ScenarioError> {
        let within = "the calendar";
        let calendar = Calendar::new(self.calendar.seconds_per_day, self.calendar.days_per_year)
            .within(within)?;
        let mut builder = WorldBuilder::new(self.seed, calendar);
        builder.limits(self.limits);
        builder.rules(self.rules).within("the rules")?;
        let mut kinds: BTreeMap<&str, &KindSheet> = BTreeMap::new();
        for kind in &self.kinds {
            if kinds.insert(kind.key.as_str(), kind).is_some() {
                return Err(invalid(
                    "two kinds of site have this key",
                    &format!("kind {:?}", kind.key),
                ));
            }
        }
        let mut loader = Loader {
            scenario: self,
            builder,
            kinds,
            sites: 0,
            numbered: BTreeMap::new(),
            instructions: BTreeMap::new(),
        };
        loader.definitions()?;
        loader.by_hand()?;
        if let Some(map) = &self.map {
            loader.map(map)?;
        }
        loader.routes()?;
        loader.stewards()?;
        loader.marshals()?;
        loader.charts()?;
        loader.builder.build().within("the finished world")
    }
}
