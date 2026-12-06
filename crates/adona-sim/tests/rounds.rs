//! Rounds: a party carrying goods between stops on a timetable, under the
//! same rules as one driven by hand.

mod common;

use adona_sim::catalog::Grade;
use adona_sim::events::{Event, EventKind};
use adona_sim::ids::*;
use adona_sim::limits::{Limits, Resource};
use adona_sim::parties::Whereabouts;
use adona_sim::rounds::{Load, RoundEnd, Stop};
use adona_sim::things::Holder;
use adona_sim::time::{SimTime, Span};
use adona_sim::{Action, Receipt, SimError, World};
use common::{assert_refused, by, party_of, toy_builder, Toy};

const HOUR: u64 = 3_600;
/// The truck does 15 m/s, so the 40 km from the mine to the town take
/// 2,667 seconds, rounded up.
const MINE_TO_TOWN: u64 = 2_667;

/// The toy world with North's truck formed into a party at the mine, and
/// a cart of North's standing loose beside it.
fn haulage(limits: Limits) -> (World, Toy, PartyId, ThingId) {
    let (mut b, toy) = toy_builder();
    b.limits(limits);
    let cart = b
        .serial(toy.north, Holder::Place(toy.mine), toy.cart, Grade(1))
        .unwrap();
    let mut world = b.build().unwrap();
    let formed = Action::FormParty {
        members: vec![toy.north_truck],
    };
    let party = party_of(world.apply(&by(toy.north, formed)).unwrap());
    world.take_events();
    (world, toy, party, cart)
}

fn stop(place: PlaceId, hours: u64, loads: &[(CommodityId, u64)]) -> Stop {
    Stop {
        place,
        rest: Span(hours * HOUR),
        loads: loads
            .iter()
            .map(|(commodity, keep)| Load {
                commodity: *commodity,
                keep: *keep,
                fill: None,
            })
            .collect(),
    }
}

/// Ore out from the mine, leaving 500 kg behind, and nothing back.
fn ore_run(toy: &Toy) -> Vec<Stop> {
    vec![stop(toy.mine, 1, &[(toy.ore, 500)]), stop(toy.town, 2, &[])]
}

fn set_round(toy: &Toy, party: PartyId, stops: Vec<Stop>) -> adona_sim::Command {
    by(toy.north, Action::SetRound { party, stops })
}

fn ore_at(world: &World, toy: &Toy, place: PlaceId) -> u64 {
    world
        .things()
        .quantity(Holder::Place(place), toy.north, toy.ore)
}

fn at(world: &World, party: PartyId) -> Option<PlaceId> {
    match world.party(party).unwrap().whereabouts {
        Whereabouts::At(place) => Some(place),
        Whereabouts::Between { .. } => None,
    }
}

/// Runs the world on and returns what happened as time passed.
fn until(world: &mut World, seconds: u64) -> Vec<EventKind> {
    world.take_events();
    let mut events: Vec<Event> = Vec::new();
    world.advance(SimTime(seconds), &mut events).unwrap();
    world.check().unwrap();
    events.into_iter().map(|event| event.kind).collect()
}

#[test]
fn a_round_carries_goods_between_stops_on_a_timetable() {
    let (mut world, toy, party, _) = haulage(Limits::default());
    let receipt = world.apply(&set_round(&toy, party, ore_run(&toy))).unwrap();
    assert!(matches!(receipt, Receipt::Round(_)));
    world.check().unwrap();

    // It rests an hour at the mine before it loads.
    until(&mut world, HOUR - 1);
    assert_eq!(ore_at(&world, &toy, toy.mine), 3_000);
    assert_eq!(at(&world, party), Some(toy.mine));

    // Then takes all but the 500 kg to be kept, and is on the road.
    until(&mut world, HOUR);
    assert_eq!(ore_at(&world, &toy, toy.mine), 500);
    assert_eq!(at(&world, party), None);
    assert_eq!(world.load_of(toy.north_truck).unwrap().0, 2_500_000);

    // It reaches the town when a truck driven by hand would, and sets
    // the ore down there, still North's.
    until(&mut world, HOUR + MINE_TO_TOWN - 1);
    assert_eq!(ore_at(&world, &toy, toy.town), 0);
    until(&mut world, HOUR + MINE_TO_TOWN);
    assert_eq!(at(&world, party), Some(toy.town));
    assert_eq!(ore_at(&world, &toy, toy.town), 2_500);
    assert_eq!(world.load_of(toy.north_truck).unwrap().0, 0);

    // Two hours' rest, back to the mine empty, an hour's rest there, and
    // out again with nothing: only the 500 kg being kept is left.
    let home = HOUR + MINE_TO_TOWN + 2 * HOUR + MINE_TO_TOWN;
    until(&mut world, home);
    assert_eq!(at(&world, party), Some(toy.mine));
    until(&mut world, home + HOUR);
    assert_eq!(at(&world, party), None);
    assert_eq!(world.load_of(toy.north_truck).unwrap().0, 0);
    assert_eq!(ore_at(&world, &toy, toy.mine), 500);

    // Ore that comes in while it is away goes with the next run. The
    // truck is next at the mine after another full circuit.
    let dug = Action::StartJob {
        facility: toy.north_pit,
        recipe: toy.dig,
        repeat: adona_sim::industry::Repeat::Times(1),
    };
    world.apply(&by(toy.north, dug)).unwrap();
    until(&mut world, 3 * 86_400);
    assert_eq!(ore_at(&world, &toy, toy.mine), 500);
    assert_eq!(ore_at(&world, &toy, toy.town), 2_530);
}

#[test]
fn a_round_takes_no_more_than_fits() {
    let (mut world, toy, _, cart) = haulage(Limits::default());
    let formed = Action::FormParty {
        members: vec![cart],
    };
    let slow = party_of(world.apply(&by(toy.north, formed)).unwrap());
    let stops = vec![stop(toy.mine, 1, &[(toy.ore, 0)]), stop(toy.town, 1, &[])];
    world.apply(&set_round(&toy, slow, stops)).unwrap();

    // The cart holds a tonne. At 2 m/s the town is 20,000 seconds away.
    until(&mut world, HOUR);
    assert_eq!(world.load_of(cart).unwrap().0, 1_000_000);
    assert_eq!(ore_at(&world, &toy, toy.mine), 2_000);
    until(&mut world, HOUR + 20_000);
    assert_eq!(ore_at(&world, &toy, toy.town), 1_000);
    // A second trip brings a second tonne.
    until(&mut world, 3 * HOUR + 60_000);
    assert_eq!(ore_at(&world, &toy, toy.town), 2_000);
    assert_eq!(ore_at(&world, &toy, toy.mine), 1_000);
}

#[test]
fn a_round_tops_the_next_stop_up_and_no_further() {
    let (mut world, toy, party, _) = haulage(Limits::default());
    let topped = Load {
        commodity: toy.ore,
        keep: 0,
        fill: Some(800),
    };
    let stops = vec![
        Stop {
            place: toy.mine,
            rest: Span(HOUR),
            loads: vec![topped],
        },
        stop(toy.town, 2, &[]),
    ];
    world.apply(&set_round(&toy, party, stops)).unwrap();

    // The town has none of North's ore, so the first run brings the 800
    // kg it is to be kept at, though the truck could carry it all.
    until(&mut world, HOUR + MINE_TO_TOWN);
    assert_eq!(ore_at(&world, &toy, toy.town), 800);
    assert_eq!(ore_at(&world, &toy, toy.mine), 2_200);

    // While the town still has its 800 kg the truck goes out empty.
    let circuit = 3 * HOUR + 2 * MINE_TO_TOWN;
    until(&mut world, circuit + HOUR);
    assert_eq!(at(&world, party), None);
    assert_eq!(world.load_of(toy.north_truck).unwrap().0, 0);

    // 300 kg of it goes to someone else, and the next run makes up
    // exactly that.
    let pile = world
        .things()
        .piles(Holder::Place(toy.town), toy.north, toy.ore)
        .next()
        .unwrap()
        .id;
    let given = Action::Give {
        thing: pile,
        quantity: Some(300),
        to: toy.south,
    };
    world.apply(&by(toy.north, given)).unwrap();
    until(&mut world, 2 * circuit + HOUR + MINE_TO_TOWN);
    assert_eq!(ore_at(&world, &toy, toy.town), 800);
    assert_eq!(ore_at(&world, &toy, toy.mine), 1_900);
}

#[test]
fn a_round_with_no_way_on_waits_and_says_so_once() {
    let (mut world, toy, party, _) = haulage(Limits::default());
    // Nothing leads to the island.
    let stops = vec![stop(toy.mine, 1, &[(toy.ore, 0)]), stop(toy.island, 1, &[])];
    let Receipt::Round(round) = world.apply(&set_round(&toy, party, stops)).unwrap() else {
        panic!("expected a round");
    };
    let events = until(&mut world, 10 * HOUR);
    let blocked = EventKind::RoundBlocked {
        round,
        at: toy.mine,
        making_for: toy.island,
    };
    assert_eq!(events.iter().filter(|event| **event == blocked).count(), 1);
    assert_eq!(at(&world, party), Some(toy.mine));
    assert!(world.round(round).unwrap().blocked);
    // It loaded once and has kept what it loaded; it looks again every
    // rest and nothing piles up while it waits.
    assert_eq!(world.load_of(toy.north_truck).unwrap().0, 3_000_000);
    assert_eq!(world.agenda().len(), 1);

    // Put on a round it can make, it is no longer held up, and what it
    // had loaded is set down at the first stop it reaches.
    world.apply(&set_round(&toy, party, ore_run(&toy))).unwrap();
    until(&mut world, 12 * HOUR);
    assert!(!world.round(round).unwrap().blocked);
    assert_eq!(ore_at(&world, &toy, toy.town), 3_000);
}

#[test]
fn an_order_by_hand_is_obeyed_and_the_round_takes_up_again_after() {
    let (mut world, toy, party, _) = haulage(Limits::default());
    world.apply(&set_round(&toy, party, ore_run(&toy))).unwrap();

    // While it rests at the mine its owner sends it to the port.
    until(&mut world, HOUR / 2);
    let speeds = world.party_speeds(party).unwrap();
    let steps = world
        .fastest_way(&speeds, toy.mine, toy.port)
        .unwrap()
        .expect("the port is on the road");
    world
        .apply(&by(toy.north, Action::Travel { party, steps }))
        .unwrap();

    // The rest it was on runs out while it is away, and nothing comes of
    // that: no ore has moved, and the truck drives on to the port, which
    // is 70 km and 4,667 seconds from where it set off.
    until(&mut world, HOUR / 2 + 4_666);
    assert_eq!(at(&world, party), None);
    assert_eq!(ore_at(&world, &toy, toy.mine), 3_000);
    assert_eq!(world.load_of(toy.north_truck).unwrap().0, 0);

    // The moment that journey ends the round has the truck again, and
    // turns it straight round for the mine. From there the round goes on
    // as before and the ore reaches the town.
    let events = until(&mut world, HOUR / 2 + 4_667);
    assert!(events
        .iter()
        .any(|event| matches!(event, EventKind::PartyArrived { place, .. } if *place == toy.port)));
    assert_eq!(at(&world, party), None);
    until(&mut world, 86_400);
    assert_eq!(ore_at(&world, &toy, toy.town), 2_500);
    assert_eq!(ore_at(&world, &toy, toy.mine), 500);
}

#[test]
fn a_round_ends_when_it_is_cancelled_or_its_party_is_gone() {
    let (mut world, toy, party, _) = haulage(Limits::default());
    let Receipt::Round(round) = world.apply(&set_round(&toy, party, ore_run(&toy))).unwrap() else {
        panic!("expected a round");
    };
    assert_eq!(world.round_of(party).map(|round| round.id), Some(round));

    // An empty list of stops ends it. The party is still there.
    world.take_events();
    assert_eq!(
        world.apply(&set_round(&toy, party, vec![])),
        Ok(Receipt::Done)
    );
    let ended = EventKind::RoundEnded {
        round,
        why: RoundEnd::Cancelled,
    };
    assert_eq!(world.take_events()[0].kind, ended);
    assert_eq!(world.count(Resource::Rounds), 0);
    assert!(world.agenda().is_empty());
    assert!(world.party(party).is_ok());
    world.check().unwrap();
    assert_refused(
        &mut world,
        set_round(&toy, party, vec![]),
        SimError::NothingToDo,
    );

    // A party that is broken up takes its round with it.
    let Receipt::Round(again) = world.apply(&set_round(&toy, party, ore_run(&toy))).unwrap() else {
        panic!("expected a round");
    };
    world.take_events();
    let left = Action::LeaveParty {
        thing: toy.north_truck,
    };
    world.apply(&by(toy.north, left)).unwrap();
    let kinds: Vec<EventKind> = world.take_events().into_iter().map(|e| e.kind).collect();
    assert!(kinds.contains(&EventKind::RoundEnded {
        round: again,
        why: RoundEnd::PartyGone,
    }));
    assert_eq!(world.count(Resource::Rounds), 0);
    assert!(world.agenda().is_empty());
    world.check().unwrap();
}

#[test]
fn rounds_that_could_never_be_made_are_refused() {
    let limits = Limits {
        rounds: 1,
        round_stops: 3,
        ..Limits::default()
    };
    let (mut world, toy, party, cart) = haulage(limits);
    let invalid = |world: &mut World, stops: Vec<Stop>| {
        let before = world.digest().unwrap();
        let refused = world.apply(&set_round(&toy, party, stops.clone()));
        assert!(
            matches!(refused, Err(SimError::InvalidDefinition(_))),
            "{stops:?}: {refused:?}"
        );
        assert_eq!(world.digest().unwrap(), before);
    };
    invalid(&mut world, vec![stop(toy.mine, 1, &[])]);
    invalid(
        &mut world,
        vec![stop(toy.mine, 1, &[]), stop(toy.mine, 1, &[])],
    );
    invalid(
        &mut world,
        vec![stop(toy.mine, 1, &[]), stop(toy.town, 0, &[])],
    );
    // The last stop leads back to the first, so those two must differ too.
    invalid(
        &mut world,
        vec![
            stop(toy.mine, 1, &[]),
            stop(toy.town, 1, &[]),
            stop(toy.mine, 1, &[]),
        ],
    );

    let long = vec![
        stop(toy.mine, 1, &[]),
        stop(toy.town, 1, &[]),
        stop(toy.port, 1, &[]),
        stop(toy.town, 1, &[]),
    ];
    assert_refused(
        &mut world,
        set_round(&toy, party, long),
        SimError::LimitReached {
            what: Resource::RoundStops,
            count: 4,
            limit: 3,
        },
    );
    assert_refused(
        &mut world,
        by(
            toy.south,
            Action::SetRound {
                party,
                stops: ore_run(&toy),
            },
        ),
        SimError::NotYourParty {
            actor: toy.south,
            party,
        },
    );

    // One round is the limit here; changing it is not a second.
    world.apply(&set_round(&toy, party, ore_run(&toy))).unwrap();
    world.apply(&set_round(&toy, party, ore_run(&toy))).unwrap();
    let formed = Action::FormParty {
        members: vec![cart],
    };
    let second = party_of(world.apply(&by(toy.north, formed)).unwrap());
    assert_refused(
        &mut world,
        set_round(&toy, second, ore_run(&toy)),
        SimError::LimitReached {
            what: Resource::Rounds,
            count: 1,
            limit: 1,
        },
    );

    // A party out on the road cannot be put on a round.
    until(&mut world, HOUR + 60);
    assert_eq!(at(&world, party), None);
    assert_refused(
        &mut world,
        set_round(&toy, party, ore_run(&toy)),
        SimError::NotAtAPlace,
    );
}

#[test]
fn rounds_restore_exactly_in_mid_journey() {
    let going = || {
        let (mut world, toy, party, _) = haulage(Limits::default());
        world.apply(&set_round(&toy, party, ore_run(&toy))).unwrap();
        world
    };
    let mut straight = going();
    straight.advance_to(SimTime(2 * 86_400 + 17)).unwrap();
    straight.check().unwrap();

    // Saved on the road with ore aboard, and again while resting.
    for moment in [HOUR + 1_000, HOUR + MINE_TO_TOWN + 60] {
        let mut saved = going();
        saved.advance_to(SimTime(moment)).unwrap();
        let mut restored = World::restore(&saved.snapshot().unwrap()).unwrap();
        assert_eq!(restored.digest().unwrap(), saved.digest().unwrap());
        restored.advance_to(SimTime(2 * 86_400 + 17)).unwrap();
        assert_eq!(restored.digest().unwrap(), straight.digest().unwrap());
    }
}
