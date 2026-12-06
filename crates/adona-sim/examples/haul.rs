//! A week in a very small world, narrated.
//!
//! A quarry, a town and one road between them. A haulier owns the quarry
//! face, pays the people who live there to cut stone, drives each day's
//! stone to town and sells it there. Nothing here is from any particular
//! game; it exists to show the core doing its job where it can be read:
//! goods that are dug by paid hands, loaded, carried, sold and paid for,
//! with a truck that is somewhere on the road while it travels.
//!
//! Run with `cargo run --example haul -p adona-sim`. It prints to the
//! terminal and writes nothing to disk.

use adona_sim::actors::ActorSpec;
use adona_sim::catalog::{
    CommoditySpec, DesignSpec, Grade, GradeRule, Input, Mass, MethodSpec, ModeSpec, Output,
    RecipeSpec, Speed,
};
use adona_sim::deposits::DepositSpec;
use adona_sim::events::{Event, EventKind, Reason};
use adona_sim::industry::Repeat;
use adona_sim::ledger::Money;
use adona_sim::places::{PeopleSpec, PlaceSpec, Position};
use adona_sim::routes::{Distance, RouteSpec, Step};
use adona_sim::things::{Holder, Origin};
use adona_sim::time::{Calendar, SimTime, Span};
use adona_sim::{Action, Command, Receipt, SimError, World, WorldBuilder};

const HOUR: u64 = 3_600;
const DAY: u64 = 24 * HOUR;

fn clock(world: &World, at: SimTime) -> String {
    let date = world.calendar().date(at);
    let (hours, minutes) = (date.second_of_day / HOUR, date.second_of_day % HOUR / 60);
    format!("day {:>2} {hours:02}:{minutes:02}", date.day_of_year)
}

/// Prints the events worth reading and passes over the bookkeeping ones.
fn narrate(world: &World, events: Vec<Event>) {
    for event in events {
        let line = match event.kind {
            EventKind::Made { quantity, .. } => {
                format!("the quarry hands finish cutting {quantity} kg of stone")
            }
            EventKind::PartyMoving { to, arrives, .. } => format!(
                "the truck sets off for {}, due in at {}",
                world.place(to).map_or("?", |place| place.name.as_str()),
                clock(world, arrives)
            ),
            EventKind::PartyArrived { place, .. } => {
                format!(
                    "the truck pulls in at {}",
                    world.place(place).map_or("?", |place| place.name.as_str())
                )
            }
            EventKind::MoneyMoved {
                amount,
                reason: Reason::Wages { .. },
                ..
            } => format!("the haulier pays the quarry hands {amount} coin for the day ahead"),
            EventKind::MoneyMoved { amount, .. } => {
                format!("the town pays {amount} coin for the stone")
            }
            EventKind::DepositExhausted { .. } => {
                "the last of the stone is cut loose from the face".to_string()
            }
            EventKind::JobEnded { .. } => "work at the quarry stops".to_string(),
            _ => continue,
        };
        println!("  {}  {line}", clock(world, event.at));
    }
}

fn main() -> Result<(), SimError> {
    let mut b = WorldBuilder::new(7, Calendar::new(DAY, 365)?);
    let coin = b.currency("coin")?;
    let road = b.mode(ModeSpec {
        key: "road".into(),
        name: "Road".into(),
    })?;
    let stone = b.commodity(CommoditySpec {
        key: "stone".into(),
        name: "Stone".into(),
        unit: "kg".into(),
        unit_mass: Mass(1_000),
        ..CommoditySpec::default()
    })?;
    let quarrying = b.method(MethodSpec {
        key: "quarrying".into(),
        name: "Quarrying".into(),
    })?;
    let face_design = b.design(DesignSpec {
        key: "quarry-face".into(),
        name: "Quarry face".into(),
        mass: Mass(50_000_000),
        capacity: [(quarrying, 1)].into(),
        ..DesignSpec::default()
    })?;
    // A day's work for six people: a tonne and a half cut from the ground.
    let cut_stone = b.recipe(RecipeSpec {
        key: "cut-stone".into(),
        name: "Cut stone".into(),
        method: quarrying,
        inputs: vec![Input::Ground {
            commodity: stone,
            quantity: 1_500,
        }],
        outputs: vec![Output::Goods {
            commodity: stone,
            quantity: 1_500,
        }],
        grade: GradeRule::LowestInput,
        takes: Span(DAY),
        workers: 6,
        tags: Default::default(),
    })?;
    let truck_design = b.design(DesignSpec {
        key: "truck".into(),
        name: "Truck".into(),
        mass: Mass(8_000_000),
        carries: Mass(5_000_000),
        speeds: [(road, Speed(12_000))].into(),
        ..DesignSpec::default()
    })?;

    let actor = |key: &str, name: &str| ActorSpec {
        key: key.into(),
        name: name.into(),
        currency: coin,
        tags: Default::default(),
    };
    let haulier = b.actor(actor("haulier", "the haulier"))?;
    let townsfolk = b.actor(actor("townsfolk", "the townsfolk"))?;
    let hands = b.actor(actor("hands", "the quarry hands"))?;
    b.issue(haulier, Money(200))?;
    b.issue(townsfolk, Money(5_000))?;

    let place = |key: &str, name: &str, x: i64, controller, people| PlaceSpec {
        key: key.into(),
        name: name.into(),
        position: Position { x, y: 0 },
        controller,
        people,
        tags: Default::default(),
    };
    // Eight people live by the quarry and work for three coin a day each.
    let living_there = PeopleSpec {
        households: hands,
        workers: 8,
        wage: Money(3),
    };
    let quarry = b.place(place(
        "quarry",
        "the quarry",
        0,
        Some(haulier),
        Some(living_there),
    ))?;
    let town = b.place(place("town", "the town", 90_000, Some(townsfolk), None))?;
    let the_road = b.route(RouteSpec {
        key: "quarry-town".into(),
        a: quarry,
        b: town,
        mode: road,
        length: Distance(90_000),
    })?;
    let face = b.deposit(DepositSpec {
        place: quarry,
        commodity: stone,
        grade: Grade(1),
        quantity: 10_500,
    })?;
    let workings = b.serial(haulier, Holder::Place(quarry), face_design, Grade(1))?;
    let truck = b.serial(haulier, Holder::Place(quarry), truck_design, Grade(1))?;
    let party = b.party(haulier, quarry, &[truck])?;
    let mut world = b.build()?;
    let supply: i64 = world
        .ledger()
        .accounts()
        .map(|account| account.balance.0)
        .sum();

    let act = |world: &mut World, actor, action| world.apply(&Command { actor, action });
    let to = |place| {
        vec![Step {
            route: the_road,
            to: place,
        }]
    };
    act(
        &mut world,
        haulier,
        Action::StartJob {
            facility: workings,
            recipe: cut_stone,
            repeat: Repeat::WhileSupplied,
        },
    )?;

    println!("A week of hauling stone, 90 km each way at 12 m/s:\n");
    for day in 1..=7u64 {
        // 06:00: load whatever is at the quarry face and set off.
        let mut events = world.take_events();
        world.advance(SimTime(day * DAY + 6 * HOUR), &mut events)?;
        let dug = world
            .things()
            .piles(Holder::Place(quarry), haulier, stone)
            .find(|pile| pile.origin == Origin::Extracted { deposit: face })
            .map(|pile| pile.id);
        if let Some(pile) = dug {
            act(
                &mut world,
                haulier,
                Action::Stow {
                    thing: pile,
                    quantity: None,
                    into: truck,
                },
            )?;
        }
        act(
            &mut world,
            haulier,
            Action::Travel {
                party,
                steps: to(town),
            },
        )?;

        // 07:00: an hour out, the truck is on the road and nowhere else.
        world.advance(SimTime(day * DAY + 7 * HOUR), &mut events)?;
        narrate(&world, std::mem::take(&mut events));
        if let Some(on) = world.on_route(party)? {
            let at = world.coordinates(party)?;
            println!(
                "  {}  ...{} km down the road with {} kg aboard, at map position ({}, {})",
                clock(&world, world.now()),
                on.travelled.0 / 1_000,
                world.load_of(truck)?.0 / 1_000,
                at.x,
                at.y
            );
        }

        // 12:00: in town. Unload, sell at one coin per ten kilos, head home.
        world.advance(SimTime(day * DAY + 12 * HOUR), &mut events)?;
        let aboard: Vec<_> = world
            .things()
            .at(Holder::Inside(truck))
            .map(|cargo| (cargo.id, cargo.quantity()))
            .collect();
        for (cargo, quantity) in aboard {
            let Receipt::Thing(unloaded) = act(
                &mut world,
                haulier,
                Action::Unstow {
                    thing: cargo,
                    quantity: None,
                },
            )?
            else {
                continue;
            };
            act(
                &mut world,
                haulier,
                Action::Give {
                    thing: unloaded,
                    quantity: None,
                    to: townsfolk,
                },
            )?;
            let price = Money(i64::try_from(quantity / 10).unwrap_or(i64::MAX));
            act(
                &mut world,
                townsfolk,
                Action::Pay {
                    to: haulier,
                    amount: price,
                },
            )?;
        }
        act(
            &mut world,
            haulier,
            Action::Travel {
                party,
                steps: to(quarry),
            },
        )?;
        // 18:00: back at the quarry by now.
        world.advance(SimTime(day * DAY + 18 * HOUR), &mut events)?;
        narrate(&world, events);
        println!();
    }
    let mut events = Vec::new();
    world.advance(SimTime(8 * DAY), &mut events)?;
    narrate(&world, events);

    let money_now: i64 = world
        .ledger()
        .accounts()
        .map(|account| account.balance.0)
        .sum();
    println!("\nAfter the week:");
    println!(
        "  stone in town, owned by the townsfolk: {} kg",
        world
            .things()
            .quantity(Holder::Place(town), townsfolk, stone)
    );
    println!(
        "  stone left in the ground:              {} kg",
        world.deposit(face)?.remaining
    );
    println!(
        "  the haulier's treasury:                {} coin",
        world.funds(haulier)?
    );
    println!(
        "  the townsfolk's treasury:              {} coin",
        world.funds(townsfolk)?
    );
    println!(
        "  the quarry hands' savings:             {} coin",
        world.funds(hands)?
    );
    println!(
        "  all money in the world:                {money_now} coin (it started with {supply})"
    );
    println!(
        "  records for every physical thing:      {}",
        world.things().len()
    );
    println!(
        "  consistency check:                     {}",
        if world.check().is_ok() {
            "passed"
        } else {
            "FAILED"
        }
    );
    println!(
        "  fingerprint of this exact world:       {:016x}",
        world.digest()?
    );
    Ok(())
}
