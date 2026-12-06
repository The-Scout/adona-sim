//! A small battlefield shared by the tests of war: three actors, two
//! places a road apart, and a handful of things that fight.

use super::{by, party_of, tags, DAY, YEAR_DAYS};
use adona_sim::actors::ActorSpec;
use adona_sim::catalog::{CommoditySpec, DesignSpec, Grade, Mass, ModeSpec, SlotSpec, Speed};
use adona_sim::events::{Event, EventKind};
use adona_sim::ids::*;
use adona_sim::ledger::{Money, Share};
use adona_sim::places::{PeopleSpec, PlaceSpec, Position, Taxes};
use adona_sim::routes::{Distance, RouteSpec};
use adona_sim::rules::{Fighting, Rules};
use adona_sim::things::Holder;
use adona_sim::time::{Calendar, SimTime, Span};
use adona_sim::{Action, World, WorldBuilder};

/// A hill that is nobody's and, 30 km down the road, a keep that is
/// Blue's and has a hundred workers living at it. Red is at war with
/// Blue and with Green; Blue and Green are at peace.
///
/// A spear does 10 harm a round and takes 40. A levy is a spear that
/// takes twenty people to work it. A ram does 25 and takes 100. A cart
/// does none and takes none.
pub struct Field {
    pub red: ActorId,
    pub blue: ActorId,
    pub green: ActorId,
    pub hill: PlaceId,
    pub keep: PlaceId,
    pub ore: CommodityId,
    /// At the hill.
    pub red_spear: ThingId,
    pub red_ram: ThingId,
    pub blue_spear: ThingId,
    pub blue_cart: ThingId,
    pub green_spear: ThingId,
    /// At the keep. Red's levy carries half a tonne of Red's ore and has
    /// a banner fitted.
    pub red_levy: ThingId,
    pub red_banner: ThingId,
    pub red_second: ThingId,
    pub red_second_ram: ThingId,
    pub blue_second: ThingId,
    pub blue_third: ThingId,
}

/// A round a day; the side on its own ground is half as strong again;
/// a quarter of a lost thing's crew die with it; claims take three days.
pub fn at_war() -> Rules {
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

pub fn field_with(rules: Rules) -> (World, Field) {
    field_seeded(rules, 7)
}

/// The same field with the world's dice seeded as asked, for tests of
/// what is left to chance.
pub fn field_seeded(rules: Rules, seed: u64) -> (World, Field) {
    let mut b = WorldBuilder::new(seed, Calendar::new(DAY, YEAR_DAYS).unwrap());
    b.rules(rules).unwrap();
    let coin = b.currency("coin").unwrap();
    let road = b
        .mode(ModeSpec {
            key: "road".into(),
            name: "Road".into(),
        })
        .unwrap();
    let actor = |b: &mut WorldBuilder, key: &str| {
        let id = b
            .actor(ActorSpec {
                key: key.into(),
                name: key.into(),
                currency: coin,
                tags: tags(&[]),
            })
            .unwrap();
        b.issue(id, Money(1_000)).unwrap();
        id
    };
    let red = actor(&mut b, "red");
    let blue = actor(&mut b, "blue");
    let green = actor(&mut b, "green");
    let folk = actor(&mut b, "folk");
    b.hostile(red, blue).unwrap();
    b.hostile(red, green).unwrap();

    let hill = b
        .place(PlaceSpec {
            key: "hill".into(),
            name: "hill".into(),
            position: Position { x: 0, y: 0 },
            controller: None,
            people: None,
            taxes: Taxes::default(),
            tags: tags(&[]),
        })
        .unwrap();
    let keep = b
        .place(PlaceSpec {
            key: "keep".into(),
            name: "keep".into(),
            position: Position { x: 30_000, y: 0 },
            controller: Some(blue),
            people: Some(PeopleSpec {
                households: folk,
                workers: 100,
                wage: Money(5),
                living: None,
            }),
            taxes: Taxes::default(),
            tags: tags(&[]),
        })
        .unwrap();
    b.route(RouteSpec {
        key: "road".into(),
        a: hill,
        b: keep,
        mode: road,
        length: Distance(30_000),
    })
    .unwrap();
    let ore = b
        .commodity(CommoditySpec {
            key: "ore".into(),
            name: "ore".into(),
            unit: "kg".into(),
            unit_mass: Mass(1_000),
            tags: tags(&[]),
        })
        .unwrap();

    let banner = b
        .design(DesignSpec {
            key: "banner".into(),
            name: "banner".into(),
            mass: Mass(1_000),
            ..DesignSpec::default()
        })
        .unwrap();
    let fighter = |b: &mut WorldBuilder, key: &str, strength: u64, toughness: u64, crew: u64| {
        b.design(DesignSpec {
            key: key.into(),
            name: key.into(),
            mass: Mass(1_000_000),
            carries: Mass(1_000_000),
            speeds: [(road, Speed(2_000))].into(),
            slots: vec![SlotSpec {
                key: "banner".into(),
                accepts: [banner].into(),
            }],
            crew,
            strength,
            toughness,
            ..DesignSpec::default()
        })
        .unwrap()
    };
    let spear = fighter(&mut b, "spear", 10, 40, 0);
    let levy = fighter(&mut b, "levy", 10, 40, 20);
    let ram = fighter(&mut b, "ram", 25, 100, 0);
    let cart = fighter(&mut b, "cart", 0, 0, 0);

    let mut put = |owner: ActorId, place: PlaceId, design: DesignId| {
        b.serial(owner, Holder::Place(place), design, Grade(1))
            .unwrap()
    };
    let red_spear = put(red, hill, spear);
    let red_ram = put(red, hill, ram);
    let blue_spear = put(blue, hill, spear);
    let blue_cart = put(blue, hill, cart);
    let green_spear = put(green, hill, spear);
    let red_levy = put(red, keep, levy);
    let red_second = put(red, keep, spear);
    let red_second_ram = put(red, keep, ram);
    let blue_second = put(blue, keep, spear);
    let blue_third = put(blue, keep, spear);
    b.bulk(red, Holder::Inside(red_levy), ore, Grade(1), 500)
        .unwrap();
    let red_banner = b
        .serial(
            red,
            Holder::Fitted {
                host: red_levy,
                slot: 0,
            },
            banner,
            Grade(1),
        )
        .unwrap();

    let mut world = b.build().unwrap();
    world.take_events();
    let field = Field {
        red,
        blue,
        green,
        hill,
        keep,
        ore,
        red_spear,
        red_ram,
        blue_spear,
        blue_cart,
        green_spear,
        red_levy,
        red_banner,
        red_second,
        red_second_ram,
        blue_second,
        blue_third,
    };
    (world, field)
}

pub fn field() -> (World, Field) {
    field_with(at_war())
}

/// Gives a command and returns what it did.
pub fn order(world: &mut World, actor: ActorId, action: Action) -> Vec<EventKind> {
    world.take_events();
    world.apply(&by(actor, action)).unwrap();
    world.check().unwrap();
    world
        .take_events()
        .into_iter()
        .map(|event| event.kind)
        .collect()
}

/// Forms a party of `members` and has it hold where it stands.
pub fn hold(world: &mut World, actor: ActorId, members: &[ThingId]) -> PartyId {
    let members = members.to_vec();
    let party = party_of(
        world
            .apply(&by(actor, Action::FormParty { members }))
            .unwrap(),
    );
    order(world, actor, Action::Hold { party });
    party
}

/// Runs the world on and returns what happened as time passed.
pub fn until(world: &mut World, seconds: u64) -> Vec<EventKind> {
    world.take_events();
    let mut events: Vec<Event> = Vec::new();
    world.advance(SimTime(seconds), &mut events).unwrap();
    world.check().unwrap();
    events.into_iter().map(|event| event.kind).collect()
}
