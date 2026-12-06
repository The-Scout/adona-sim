//! A small made-up world shared by the integration tests.
//!
//! Two actors, four places joined by road and rail, ore in the ground, and
//! a handful of objects that nest and move. Nothing about it belongs to any
//! particular game.

// Each test file uses its own part of this module, so every one of them
// would otherwise warn about the parts it leaves alone.
#![allow(dead_code)]

pub mod field;
pub mod march;

use adona_sim::actors::ActorSpec;
use adona_sim::catalog::{
    CommoditySpec, DesignSpec, Grade, GradeRule, Input, Mass, MethodSpec, ModeSpec, Output,
    RecipeSpec, SlotSpec, Speed,
};
use adona_sim::deposits::DepositSpec;
use adona_sim::ids::*;
use adona_sim::industry::Repeat;
use adona_sim::ledger::Money;
use adona_sim::places::{PlaceSpec, Position};
use adona_sim::routes::{Distance, RouteSpec};
use adona_sim::things::Holder;
use adona_sim::time::{Calendar, Span};
use adona_sim::{Action, Command, Receipt, SimError, World, WorldBuilder};
use std::collections::BTreeSet;

pub const DAY: u64 = 86_400;
pub const YEAR_DAYS: u64 = 365;

/// Ids of everything in the toy world, so tests can refer to it by name.
pub struct Toy {
    pub north: ActorId,
    pub south: ActorId,
    pub mine: PlaceId,
    pub town: PlaceId,
    pub port: PlaceId,
    pub island: PlaceId,
    pub road: ModeId,
    pub rail: ModeId,
    /// Mine to town by road, 40 km.
    pub mine_town: RouteId,
    /// Town to port by road, 30 km.
    pub town_port: RouteId,
    /// Mine to port by rail, 100 km.
    pub mine_port_rail: RouteId,
    pub ore: CommodityId,
    pub barrel: DesignId,
    pub stock: DesignId,
    pub gun: DesignId,
    /// Road, 15 m/s, carries five tonnes.
    pub truck: DesignId,
    /// Road, 2 m/s, carries one tonne.
    pub cart: DesignId,
    /// Rail only, 20 m/s, carries fifty tonnes.
    pub railcar: DesignId,
    pub digging: MethodId,
    /// Digs by itself: one line, no crew.
    pub pit: DesignId,
    /// Thirty ore out of the ground a day.
    pub dig: RecipeId,
    pub seam: DepositId,
    /// North's pit at the mine, idle until told to dig.
    pub north_pit: ThingId,
    pub north_ore: ThingId,
    pub north_gun: ThingId,
    pub north_barrel: ThingId,
    pub north_truck: ThingId,
}

pub fn tags(labels: &[&str]) -> BTreeSet<String> {
    labels.iter().map(|label| label.to_string()).collect()
}

pub fn toy_builder() -> (WorldBuilder, Toy) {
    let calendar = Calendar::new(DAY, YEAR_DAYS).unwrap();
    let mut b = WorldBuilder::new(42, calendar);

    let coin = b.currency("coin").unwrap();
    let road = b
        .mode(ModeSpec {
            key: "road".into(),
            name: "Road".into(),
        })
        .unwrap();
    let rail = b
        .mode(ModeSpec {
            key: "rail".into(),
            name: "Rail".into(),
        })
        .unwrap();
    let ore = b
        .commodity(CommoditySpec {
            key: "ore".into(),
            name: "Ore".into(),
            unit: "kg".into(),
            unit_mass: Mass(1_000),
            tags: tags(&["raw"]),
        })
        .unwrap();

    let barrel = b
        .design(DesignSpec {
            key: "barrel".into(),
            name: "Barrel".into(),
            mass: Mass(4_000),
            tags: tags(&["part"]),
            ..DesignSpec::default()
        })
        .unwrap();
    let stock = b
        .design(DesignSpec {
            key: "stock".into(),
            name: "Stock".into(),
            mass: Mass(1_500),
            tags: tags(&["part"]),
            ..DesignSpec::default()
        })
        .unwrap();
    let gun = b
        .design(DesignSpec {
            key: "gun".into(),
            name: "Gun".into(),
            mass: Mass(6_000),
            slots: vec![
                SlotSpec {
                    key: "barrel".into(),
                    accepts: [barrel].into(),
                },
                SlotSpec {
                    key: "stock".into(),
                    accepts: [stock].into(),
                },
            ],
            tags: tags(&["weapon"]),
            ..DesignSpec::default()
        })
        .unwrap();
    let truck = b
        .design(DesignSpec {
            key: "truck".into(),
            name: "Truck".into(),
            mass: Mass(8_000_000),
            carries: Mass(5_000_000),
            speeds: [(road, Speed(15_000))].into(),
            tags: tags(&["vehicle"]),
            ..DesignSpec::default()
        })
        .unwrap();
    let cart = b
        .design(DesignSpec {
            key: "cart".into(),
            name: "Cart".into(),
            mass: Mass(300_000),
            carries: Mass(1_000_000),
            speeds: [(road, Speed(2_000))].into(),
            tags: tags(&["vehicle"]),
            ..DesignSpec::default()
        })
        .unwrap();
    let railcar = b
        .design(DesignSpec {
            key: "railcar".into(),
            name: "Railcar".into(),
            mass: Mass(30_000_000),
            carries: Mass(50_000_000),
            speeds: [(rail, Speed(20_000))].into(),
            tags: tags(&["vehicle"]),
            ..DesignSpec::default()
        })
        .unwrap();

    let digging = b
        .method(MethodSpec {
            key: "digging".into(),
            name: "Digging".into(),
        })
        .unwrap();
    let pit = b
        .design(DesignSpec {
            key: "pit".into(),
            name: "Pit".into(),
            mass: Mass(900_000_000),
            capacity: [(digging, 1)].into(),
            tags: tags(&["facility"]),
            ..DesignSpec::default()
        })
        .unwrap();
    let dig = b
        .recipe(RecipeSpec {
            key: "dig".into(),
            name: "Dig ore".into(),
            method: digging,
            inputs: vec![Input::Ground {
                commodity: ore,
                quantity: 30,
            }],
            outputs: vec![Output::Goods {
                commodity: ore,
                quantity: 30,
            }],
            grade: GradeRule::LowestInput,
            takes: Span(DAY),
            workers: 0,
            tags: tags(&[]),
        })
        .unwrap();

    let north = b
        .actor(ActorSpec {
            key: "north".into(),
            name: "North".into(),
            currency: coin,
            tags: tags(&[]),
        })
        .unwrap();
    let south = b
        .actor(ActorSpec {
            key: "south".into(),
            name: "South".into(),
            currency: coin,
            tags: tags(&[]),
        })
        .unwrap();
    b.issue(north, Money(10_000)).unwrap();
    b.issue(south, Money(2_500)).unwrap();

    let mut place = |key: &str, x: i64, y: i64, controller: Option<ActorId>| {
        b.place(PlaceSpec {
            key: key.into(),
            name: key.into(),
            position: Position { x, y },
            controller,
            people: None,
            taxes: Default::default(),
            tags: tags(&[]),
        })
        .unwrap()
    };
    let mine = place("mine", 0, 0, Some(north));
    let town = place("town", 40_000, 0, Some(south));
    let port = place("port", 40_000, 30_000, None);
    // Nothing leads to the island.
    let island = place("island", 500_000, 500_000, None);

    let mut route = |key: &str, a: PlaceId, b_end: PlaceId, mode: ModeId, metres: u64| {
        b.route(RouteSpec {
            key: key.into(),
            a,
            b: b_end,
            mode,
            length: Distance(metres),
        })
        .unwrap()
    };
    let mine_town = route("mine-town", mine, town, road, 40_000);
    let town_port = route("town-port", town, port, road, 30_000);
    let mine_port_rail = route("mine-port-rail", mine, port, rail, 100_000);

    let seam = b
        .deposit(DepositSpec {
            place: mine,
            commodity: ore,
            grade: Grade(2),
            quantity: 10_000,
        })
        .unwrap();

    let at_mine = Holder::Place(mine);
    let north_pit = b.serial(north, at_mine, pit, Grade(2)).unwrap();
    let north_ore = b.bulk(north, at_mine, ore, Grade(2), 3_000).unwrap();
    let north_gun = b.serial(north, at_mine, gun, Grade(2)).unwrap();
    let north_barrel = b.serial(north, at_mine, barrel, Grade(2)).unwrap();
    let north_truck = b.serial(north, at_mine, truck, Grade(2)).unwrap();

    let toy = Toy {
        north,
        south,
        mine,
        town,
        port,
        island,
        road,
        rail,
        mine_town,
        town_port,
        mine_port_rail,
        ore,
        barrel,
        stock,
        gun,
        truck,
        cart,
        railcar,
        digging,
        pit,
        dig,
        seam,
        north_pit,
        north_ore,
        north_gun,
        north_barrel,
        north_truck,
    };
    (b, toy)
}

pub fn toy_world() -> (World, Toy) {
    let (builder, toy) = toy_builder();
    (builder.build().unwrap(), toy)
}

pub fn by(actor: ActorId, action: Action) -> Command {
    Command { actor, action }
}

pub fn thing_of(receipt: Receipt) -> ThingId {
    match receipt {
        Receipt::Thing(thing) => thing,
        other => panic!("expected the command to report a thing, got {other:?}"),
    }
}

pub fn job_of(receipt: Receipt) -> JobId {
    match receipt {
        Receipt::Job(job) => job,
        other => panic!("expected the command to report a job, got {other:?}"),
    }
}

/// The order that sets North's pit digging until the seam runs out.
pub fn dig_order(toy: &Toy) -> Command {
    by(
        toy.north,
        Action::StartJob {
            facility: toy.north_pit,
            recipe: toy.dig,
            repeat: Repeat::WhileSupplied,
        },
    )
}

pub fn party_of(receipt: Receipt) -> PartyId {
    match receipt {
        Receipt::Party(party) => party,
        other => panic!("expected the command to report a party, got {other:?}"),
    }
}

pub fn total_money(world: &World) -> i64 {
    world
        .ledger()
        .accounts()
        .map(|account| account.balance.0)
        .sum()
}

/// Asserts a command is refused with `expected` and changes nothing at all.
pub fn assert_refused(world: &mut World, command: Command, expected: SimError) {
    let before = world.digest().unwrap();
    assert_eq!(world.apply(&command), Err(expected));
    assert_eq!(
        world.digest().unwrap(),
        before,
        "a refused command changed the world"
    );
    world.check().unwrap();
}
