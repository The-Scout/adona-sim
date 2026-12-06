//! The shipped seven-faction scenario, built and left to run.
//!
//! Everything about the setting is in `scenarios/adona.json`. These tests
//! only say what must stay true of it however its numbers are tuned.

use adona_sim::events::{Event, EventKind};
use adona_sim::ids::{ActorId, PlaceId};
use adona_sim::time::SimTime;
use adona_sim::{Action, Command, Scenario, World};

const ADONA: &str = include_str!("../../../scenarios/adona.json");
const DAY: u64 = 86_400;

/// The six that are at war with one another from the start.
const AT_WAR: [&str; 6] = [
    "axiom",
    "athenian",
    "hanseatic",
    "pirates",
    "techno_primitives",
    "scavengers",
];
const DORMANT: &str = "drone_remnant";

fn adona() -> World {
    Scenario::from_json(ADONA)
        .expect("the scenario reads")
        .build()
        .expect("the scenario builds")
}

fn actor(world: &World, key: &str) -> ActorId {
    world.actor_by_key(key).expect("the faction is defined")
}

fn held_by(world: &World, actor: ActorId) -> Vec<PlaceId> {
    world
        .places()
        .filter(|place| place.controller == Some(actor))
        .map(|place| place.id)
        .collect()
}

fn total_money(world: &World) -> i64 {
    world
        .ledger()
        .accounts()
        .map(|account| account.balance.0)
        .sum()
}

#[test]
fn the_seven_start_as_the_setting_has_them() {
    let world = adona();
    world.check().unwrap();
    let remnant = actor(&world, DORMANT);

    // Six powers each at war with the other five, which is fifteen wars.
    for one in AT_WAR {
        for other in AT_WAR {
            if one != other {
                assert!(world.at_war(actor(&world, one), actor(&world, other)));
            }
        }
        // None of them is at war with the seventh.
        assert!(!world.at_war(actor(&world, one), remnant));
    }
    assert_eq!(world.hostilities().count(), 30);

    // The seventh keeps the peace, minds being crossed, and has forces
    // that would do something about it.
    let temper = world.temper_of(remnant).expect("it has a temper");
    assert!(temper.war && temper.holding && temper.trespass.is_some());
    assert!(world
        .marshal_of(remnant)
        .is_some_and(|marshal| marshal.orders.strike.is_some()));
    assert_eq!(world.grudges().count(), 0);

    // It sits in the middle of the map, and each of the others has a
    // seat and at least the three mines its seat's works draw on.
    let named = |name: &str| {
        world
            .places()
            .find(|place| place.name == name)
            .unwrap_or_else(|| panic!("{name} is on the map"))
    };
    assert_eq!(named("The Cradle of Conflict").controller, Some(remnant));
    assert!(held_by(&world, remnant).len() >= 5);
    for (key, seat) in [
        ("axiom", "Axiom Freehold"),
        ("athenian", "Athenian Polis"),
        ("hanseatic", "Hanseport"),
        ("pirates", "The Baroness's Hold"),
        ("techno_primitives", "Shrouded Relay Station"),
        ("scavengers", "Scrapfield Camp"),
    ] {
        let faction = actor(&world, key);
        assert_eq!(named(seat).controller, Some(faction));
        assert!(held_by(&world, faction).len() >= 4, "{key}");
        assert!(world.marshal_of(faction).is_some(), "{key}");
    }
}

#[test]
fn the_war_runs_itself_and_the_remnant_is_left_alone() {
    let mut world = adona();
    let supply = total_money(&world);
    let remnant = actor(&world, DORMANT);
    let its_ground = held_by(&world, remnant);

    let mut events: Vec<Event> = Vec::new();
    world.advance(SimTime(540 * DAY), &mut events).unwrap();
    world.check().unwrap();
    // Nobody gave an order, and no money was made or lost.
    assert_eq!(world.inputs_applied(), 0);
    assert_eq!(total_money(&world), supply);

    // The six fought, and ground changed hands between them.
    let battles = events
        .iter()
        .filter(|event| matches!(event.kind, EventKind::BattleBegun { .. }))
        .count();
    let conquests = events
        .iter()
        .filter(|event| matches!(event.kind, EventKind::PlaceTaken { from: Some(_), .. }))
        .count();
    assert!(battles > 0);
    assert!(conquests > 0);

    // Nobody crossed the seventh, and it took no part.
    assert!(!events
        .iter()
        .any(|event| matches!(event.kind, EventKind::Provoked { .. })));
    assert_eq!(world.grudges().count(), 0);
    for key in AT_WAR {
        assert!(!world.at_war(actor(&world, key), remnant), "{key}");
    }
    assert_eq!(held_by(&world, remnant), its_ground);
}

#[test]
fn crossing_the_remnant_brings_it_out() {
    let mut world = adona();
    let supply = total_money(&world);
    let remnant = actor(&world, DORMANT);
    let axiom = actor(&world, "axiom");
    world.advance_to(SimTime(120 * DAY)).unwrap();

    // One of the six makes war on it.
    let theirs = held_by(&world, axiom);
    let declare = Command {
        actor: axiom,
        action: Action::SetStance {
            toward: remnant,
            hostile: true,
        },
    };
    world.apply(&declare).unwrap();
    assert!(world.is_hostile(remnant, axiom));
    assert_eq!(world.grudges().collect::<Vec<_>>(), vec![(remnant, axiom)]);

    // What the seventh can spare comes out against that one, takes ground
    // from it, and from nobody else.
    let mut events: Vec<Event> = Vec::new();
    world.advance(SimTime(300 * DAY), &mut events).unwrap();
    world.check().unwrap();
    let taken: Vec<(PlaceId, ActorId)> = events
        .iter()
        .filter_map(|event| match event.kind {
            EventKind::PlaceTaken {
                place,
                from: Some(from),
                by,
            } if by == remnant => Some((place, from)),
            _ => None,
        })
        .collect();
    assert!(!taken.is_empty());
    assert!(taken.iter().all(|(_, from)| *from == axiom), "{taken:?}");
    assert!(
        taken.iter().any(|(place, _)| theirs.contains(place)),
        "{taken:?}"
    );
    for key in AT_WAR {
        assert_eq!(world.at_war(actor(&world, key), remnant), key == "axiom");
    }
    assert_eq!(total_money(&world), supply);
}
