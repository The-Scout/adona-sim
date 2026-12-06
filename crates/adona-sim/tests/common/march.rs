//! A road with three stops shared by the tests of standing orders and
//! of working for hire: a fort with people and a garrison, a ford, and
//! an enemy town, with a third actor that has forces and money and no
//! ground of its own.

use super::{tags, DAY, YEAR_DAYS};
use adona_sim::actors::ActorSpec;
use adona_sim::catalog::{CommoditySpec, DesignSpec, Grade, Keep, Mass, ModeSpec, Speed};
use adona_sim::ids::*;
use adona_sim::ledger::{Money, Share};
use adona_sim::places::{PeopleSpec, PlaceSpec, Position, Taxes};
use adona_sim::routes::{Distance, RouteSpec};
use adona_sim::rules::{Fighting, Rules};
use adona_sim::things::Holder;
use adona_sim::time::{Calendar, Span};
use adona_sim::{World, WorldBuilder};

pub const WEEK: u64 = 7 * DAY;
/// The fort is 20 km from the ford and the ford 30 km from the town; a
/// pike marches at 2 m/s.
pub const TO_FORD: u64 = 10_000;
pub const TO_TOWN: u64 = 25_000;

/// Red's fort, a ford that is nobody's down the road, and Blue's town
/// beyond it. The fort and the town have a hundred workers each, paid
/// five coin a day. Red and Blue are at war; Green is at peace with both.
///
/// A pike does 10 harm a round and takes 40. It takes ten people to work
/// one, it carries a hundred kilos, and where there are supply periods
/// it eats two loaves in each. A wall cannot move.
pub struct March {
    pub red: ActorId,
    pub blue: ActorId,
    pub green: ActorId,
    pub fort: PlaceId,
    pub ford: PlaceId,
    pub town: PlaceId,
    pub bread: CommodityId,
    pub pike: DesignId,
    pub wall: DesignId,
    /// At the fort, in the order they were made.
    pub red_pikes: Vec<ThingId>,
    /// Green's, standing loose at the fort.
    pub green_pikes: Vec<ThingId>,
    /// The first is manned from the town and holds the place it starts
    /// at; the rest stand loose at the town.
    pub blue_pikes: Vec<ThingId>,
    /// Green's loaves at the fort, if it has any.
    pub green_bread: Option<ThingId>,
}

/// What a world of marches is made with.
pub struct Making {
    pub rules: Rules,
    pub reds: usize,
    pub blues: usize,
    pub red_funds: i64,
    /// Whether Red starts out knowing the ford and the town.
    pub charted: bool,
    /// Loaves each of them has lying at the fort.
    pub red_bread: u64,
    pub green_bread: u64,
    /// Whether Blue's first pike starts out holding Red's fort and not
    /// its own town.
    pub raid: bool,
    /// Whether the ford is Red's from the start and not nobody's.
    pub ford_is_reds: bool,
    /// Whether the ford is Green's from the start.
    pub ford_is_greens: bool,
}

impl Default for Making {
    fn default() -> Making {
        Making {
            rules: fighting(),
            reds: 5,
            blues: 1,
            red_funds: 1_000,
            charted: true,
            red_bread: 0,
            green_bread: 0,
            raid: false,
            ford_is_reds: false,
            ford_is_greens: false,
        }
    }
}

/// A round a day; the side on its own ground is half as strong again; a
/// quarter of a lost thing's crew die with it; claims take three days.
/// Crews serve unpaid and nothing is used up.
pub fn fighting() -> Rules {
    Rules {
        claim_after: Some(Span(3 * DAY)),
        fighting: Some(Fighting {
            every: Span(DAY),
            home_edge: Share(5_000),
            crew_lost: Share(2_500),
            dice: None,
        }),
        ..Rules::default()
    }
}

pub fn march(making: Making) -> (World, March) {
    let mut b = WorldBuilder::new(13, Calendar::new(DAY, YEAR_DAYS).unwrap());
    b.rules(making.rules).unwrap();
    let coin = b.currency("coin").unwrap();
    let road = b
        .mode(ModeSpec {
            key: "road".into(),
            name: "Road".into(),
        })
        .unwrap();
    let actor = |b: &mut WorldBuilder, key: &str, funds: i64| {
        let id = b
            .actor(ActorSpec {
                key: key.into(),
                name: key.into(),
                currency: coin,
                tags: tags(&[]),
            })
            .unwrap();
        if funds > 0 {
            b.issue(id, Money(funds)).unwrap();
        }
        id
    };
    let red = actor(&mut b, "red", making.red_funds);
    let blue = actor(&mut b, "blue", 1_000);
    let green = actor(&mut b, "green", 5_000);
    let fort_folk = actor(&mut b, "fort folk", 0);
    let town_folk = actor(&mut b, "town folk", 0);
    b.hostile(red, blue).unwrap();

    let place = |b: &mut WorldBuilder,
                 key: &str,
                 x: i64,
                 controller: Option<ActorId>,
                 folk: Option<ActorId>| {
        b.place(PlaceSpec {
            key: key.into(),
            name: key.into(),
            position: Position { x, y: 0 },
            controller,
            people: folk.map(|households| PeopleSpec {
                households,
                workers: 100,
                wage: Money(5),
                living: None,
            }),
            taxes: Taxes::default(),
            tags: tags(&[]),
        })
        .unwrap()
    };
    let fort = place(&mut b, "fort", 0, Some(red), Some(fort_folk));
    let ford = place(
        &mut b,
        "ford",
        20_000,
        making
            .ford_is_reds
            .then_some(red)
            .or(making.ford_is_greens.then_some(green)),
        None,
    );
    let town = place(&mut b, "town", 50_000, Some(blue), Some(town_folk));
    let mut route = |key: &str, a: PlaceId, b_end: PlaceId, metres: u64| {
        b.route(RouteSpec {
            key: key.into(),
            a,
            b: b_end,
            mode: road,
            length: Distance(metres),
        })
        .unwrap();
    };
    route("fort-ford", fort, ford, 20_000);
    route("ford-town", ford, town, 30_000);

    let bread = b
        .commodity(CommoditySpec {
            key: "bread".into(),
            name: "bread".into(),
            unit: "kg".into(),
            unit_mass: Mass(1_000),
            tags: tags(&[]),
        })
        .unwrap();
    let pike = b
        .design(DesignSpec {
            key: "pike".into(),
            name: "pike".into(),
            mass: Mass(1_000_000),
            carries: Mass(100_000),
            speeds: [(road, Speed(2_000))].into(),
            crew: 10,
            upkeep: vec![Keep {
                commodity: bread,
                quantity: 2,
            }],
            strength: 10,
            toughness: 40,
            ..DesignSpec::default()
        })
        .unwrap();
    let wall = b
        .design(DesignSpec {
            key: "wall".into(),
            name: "wall".into(),
            mass: Mass(9_000_000),
            strength: 5,
            toughness: 500,
            ..DesignSpec::default()
        })
        .unwrap();

    let put = |b: &mut WorldBuilder, owner: ActorId, place: PlaceId, count: usize| {
        (0..count)
            .map(|_| {
                b.serial(owner, Holder::Place(place), pike, Grade(1))
                    .unwrap()
            })
            .collect::<Vec<ThingId>>()
    };
    let red_pikes = put(&mut b, red, fort, making.reds);
    let green_pikes = put(&mut b, green, fort, 3);
    let post = if making.raid { fort } else { town };
    let mut blue_pikes = put(&mut b, blue, post, making.blues.min(1));
    blue_pikes.extend(put(&mut b, blue, town, making.blues.saturating_sub(1)));
    if let Some(first) = blue_pikes.first() {
        let party = b.party(blue, post, &[*first]).unwrap();
        b.muster(party, town).unwrap();
        b.hold(party).unwrap();
    }
    let loaves = |b: &mut WorldBuilder, owner: ActorId, count: u64| {
        (count > 0).then(|| {
            b.bulk(owner, Holder::Place(fort), bread, Grade(1), count)
                .unwrap()
        })
    };
    loaves(&mut b, red, making.red_bread);
    let green_bread = loaves(&mut b, green, making.green_bread);
    // Green has been everywhere; Red only if the test says so. Asked
    // last, so that what they know is how things stand at the start.
    for place in [fort, ford, town] {
        b.acquaint(green, place).unwrap();
        if making.charted {
            b.acquaint(red, place).unwrap();
        }
    }

    let mut world = b.build().unwrap();
    world.take_events();
    let march = March {
        red,
        blue,
        green,
        fort,
        ford,
        town,
        bread,
        pike,
        wall,
        red_pikes,
        green_pikes,
        blue_pikes,
        green_bread,
    };
    (world, march)
}
