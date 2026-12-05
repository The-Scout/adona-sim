//! Routes and parties: things that travel are always somewhere.
//!
//! Like the core tests, everything here stays in memory.

mod common;

use adona_sim::catalog::{Grade, Mass, Speed};
use adona_sim::events::{Event, EventKind};
use adona_sim::ids::*;
use adona_sim::parties::{OnRoute, Whereabouts};
use adona_sim::places::Position;
use adona_sim::routes::{Distance, Step};
use adona_sim::storage::{MemoryStore, Moment, Session};
use adona_sim::things::Holder;
use adona_sim::time::SimTime;
use adona_sim::{Action, SimError, World};
use common::*;
use std::collections::BTreeMap;

/// The toy world with one of North's trucks formed into a party at the mine.
fn with_convoy() -> (World, Toy, PartyId) {
    let (mut world, toy) = toy_world();
    let party = party_of(
        world
            .apply(&by(
                toy.north,
                Action::FormParty {
                    members: vec![toy.north_truck],
                },
            ))
            .unwrap(),
    );
    (world, toy, party)
}

fn to_town(toy: &Toy) -> Vec<Step> {
    vec![Step {
        route: toy.mine_town,
        to: toy.town,
    }]
}

fn total_ore(world: &World, toy: &Toy) -> u64 {
    world
        .things()
        .iter()
        .filter(|thing| matches!(thing.body, adona_sim::things::Body::Bulk { commodity, .. } if commodity == toy.ore))
        .map(|thing| thing.quantity())
        .sum()
}

#[test]
fn a_convoy_carries_real_cargo_and_can_be_found_on_the_road() {
    let (mut world, toy, party) = with_convoy();
    let ore_before = total_ore(&world, &toy);

    // Load from the ground into the truck now that it is a party member.
    world
        .apply(&by(
            toy.north,
            Action::Stow {
                thing: toy.north_ore,
                quantity: Some(2_000),
                into: toy.north_truck,
            },
        ))
        .unwrap();
    let cargo = world
        .things()
        .at(Holder::Inside(toy.north_truck))
        .next()
        .unwrap()
        .id;

    let mut events: Vec<Event> = world.take_events();
    world
        .apply(&by(
            toy.north,
            Action::Travel {
                party,
                steps: to_town(&toy),
            },
        ))
        .unwrap();

    // 40 km at 15 m/s is 2,666.7 seconds. A thousand seconds in, it is
    // fifteen kilometres down the road and nowhere else.
    world.advance(SimTime(1_000), &mut events).unwrap();
    assert_eq!(
        world.on_route(party).unwrap(),
        Some(OnRoute {
            route: toy.mine_town,
            from: toy.mine,
            to: toy.town,
            travelled: Distance(15_000),
            length: Distance(40_000),
            moving: true,
        })
    );
    assert_eq!(
        world.coordinates(party).unwrap(),
        Position { x: 15_000, y: 0 }
    );
    let on_the_road: Vec<PartyId> = world
        .parties_on(toy.mine_town)
        .map(|party| party.id)
        .collect();
    assert_eq!(on_the_road, [party]);
    assert_eq!(world.parties_at(toy.mine).count(), 0);
    assert_eq!(world.parties_at(toy.town).count(), 0);
    // The cargo is with the party, not at either end.
    assert_eq!(
        world
            .things()
            .site(Holder::Inside(toy.north_truck))
            .unwrap(),
        Holder::Party(party)
    );
    assert_eq!(
        world
            .things()
            .quantity(Holder::Place(toy.mine), toy.north, toy.ore),
        1_000
    );
    world.check().unwrap();

    // Nothing can be set down between places.
    assert_refused(
        &mut world,
        by(
            toy.north,
            Action::Unstow {
                thing: cargo,
                quantity: None,
            },
        ),
        SimError::NotAtAPlace,
    );

    // It is not there one second early, and is there on time.
    world.advance(SimTime(2_666), &mut events).unwrap();
    assert!(world.on_route(party).unwrap().is_some());
    world.advance(SimTime(2_667), &mut events).unwrap();
    assert_eq!(
        world.party(party).unwrap().whereabouts,
        Whereabouts::At(toy.town)
    );
    assert_eq!(
        world
            .parties_at(toy.town)
            .map(|party| party.id)
            .collect::<Vec<_>>(),
        [party]
    );
    assert_eq!(world.parties_on(toy.mine_town).count(), 0);
    assert!(world.agenda().is_empty());

    world
        .apply(&by(
            toy.north,
            Action::Unstow {
                thing: cargo,
                quantity: None,
            },
        ))
        .unwrap();
    assert_eq!(
        world
            .things()
            .quantity(Holder::Place(toy.town), toy.north, toy.ore),
        2_000
    );
    assert_eq!(
        total_ore(&world, &toy),
        ore_before,
        "moving goods must not make or lose any"
    );
    world.check().unwrap();

    events.append(&mut world.take_events());
    let journey: Vec<&EventKind> = events
        .iter()
        .map(|event| &event.kind)
        .filter(|kind| {
            matches!(
                kind,
                EventKind::PartyMoving { .. } | EventKind::PartyArrived { .. }
            )
        })
        .collect();
    assert_eq!(
        journey,
        [
            &EventKind::PartyMoving {
                party,
                route: toy.mine_town,
                from: toy.mine,
                to: toy.town,
                travelled: Distance(0),
                speed: Speed(15_000),
                arrives: SimTime(2_667),
            },
            &EventKind::PartyArrived {
                party,
                place: toy.town
            },
        ]
    );
}

#[test]
fn a_party_moves_at_the_pace_of_its_slowest_member() {
    let (mut builder, toy) = toy_builder();
    let cart = builder
        .serial(toy.north, Holder::Place(toy.mine), toy.cart, Grade(1))
        .unwrap();
    let party = builder
        .party(toy.north, toy.mine, &[toy.north_truck, cart])
        .unwrap();
    let mut world = builder.build().unwrap();

    assert_eq!(
        world.party_speeds(party).unwrap(),
        BTreeMap::from([(toy.road, Speed(2_000))])
    );
    world
        .apply(&by(
            toy.north,
            Action::Travel {
                party,
                steps: to_town(&toy),
            },
        ))
        .unwrap();
    // 40 km at the cart's 2 m/s.
    world.advance_to(SimTime(19_999)).unwrap();
    assert!(world.on_route(party).unwrap().is_some());
    world.advance_to(SimTime(20_000)).unwrap();
    assert_eq!(
        world.party(party).unwrap().whereabouts,
        Whereabouts::At(toy.town)
    );
}

#[test]
fn a_party_cannot_take_a_route_a_member_cannot_travel() {
    let (mut builder, toy) = toy_builder();
    let railcar = builder
        .serial(toy.north, Holder::Place(toy.mine), toy.railcar, Grade(1))
        .unwrap();
    let train = builder.party(toy.north, toy.mine, &[railcar]).unwrap();
    let mut world = builder.build().unwrap();
    let by_rail = vec![Step {
        route: toy.mine_port_rail,
        to: toy.port,
    }];

    assert_refused(
        &mut world,
        by(
            toy.north,
            Action::Travel {
                party: train,
                steps: to_town(&toy),
            },
        ),
        SimError::CannotTravel {
            party: train,
            route: toy.mine_town,
        },
    );
    // A truck coupled to a train shares no mode with it: the party has
    // nowhere it can go until one of them leaves.
    world
        .apply(&by(
            toy.north,
            Action::JoinParty {
                party: train,
                thing: toy.north_truck,
            },
        ))
        .unwrap();
    assert!(world.party_speeds(train).unwrap().is_empty());
    assert_refused(
        &mut world,
        by(
            toy.north,
            Action::Travel {
                party: train,
                steps: by_rail.clone(),
            },
        ),
        SimError::CannotTravel {
            party: train,
            route: toy.mine_port_rail,
        },
    );
    world
        .apply(&by(
            toy.north,
            Action::LeaveParty {
                thing: toy.north_truck,
            },
        ))
        .unwrap();
    world
        .apply(&by(
            toy.north,
            Action::Travel {
                party: train,
                steps: by_rail,
            },
        ))
        .unwrap();
    // 100 km at 20 m/s.
    world.advance_to(SimTime(5_000)).unwrap();
    assert_eq!(
        world.party(train).unwrap().whereabouts,
        Whereabouts::At(toy.port)
    );
    world.check().unwrap();
}

#[test]
fn a_journey_of_several_legs_runs_on_without_new_orders() {
    let (mut world, toy, party) = with_convoy();
    let steps = vec![
        Step {
            route: toy.mine_town,
            to: toy.town,
        },
        Step {
            route: toy.town_port,
            to: toy.port,
        },
    ];
    world
        .apply(&by(toy.north, Action::Travel { party, steps }))
        .unwrap();
    let mut events = world.take_events();

    // In the town at 2,667 s and straight out again: at 3,000 s it is
    // 333 s, so 4,995 m, along the second road.
    world.advance(SimTime(3_000), &mut events).unwrap();
    let on = world.on_route(party).unwrap().unwrap();
    assert_eq!(
        (on.route, on.from, on.to, on.travelled),
        (toy.town_port, toy.town, toy.port, Distance(4_995))
    );
    assert_eq!(
        world.coordinates(party).unwrap(),
        Position {
            x: 40_000,
            y: 4_995
        }
    );
    world.check().unwrap();

    // The second leg is 30 km: 2,000 s more.
    world.advance(SimTime(4_667), &mut events).unwrap();
    assert_eq!(
        world.party(party).unwrap().whereabouts,
        Whereabouts::At(toy.port)
    );
    assert!(world.party(party).unwrap().plan.is_empty());
    let arrivals: Vec<(SimTime, PlaceId)> = events
        .iter()
        .filter_map(|event| match event.kind {
            EventKind::PartyArrived { place, .. } => Some((event.at, place)),
            _ => None,
        })
        .collect();
    assert_eq!(
        arrivals,
        [(SimTime(2_667), toy.town), (SimTime(4_667), toy.port)]
    );
    world.check().unwrap();
}

#[test]
fn a_party_can_halt_wait_and_carry_on() {
    let (mut world, toy, party) = with_convoy();
    world
        .apply(&by(
            toy.north,
            Action::Travel {
                party,
                steps: to_town(&toy),
            },
        ))
        .unwrap();
    world.advance_to(SimTime(1_000)).unwrap();

    world.apply(&by(toy.north, Action::Halt { party })).unwrap();
    assert!(world.agenda().is_empty(), "a halted party books no arrival");
    assert_refused(
        &mut world,
        by(toy.north, Action::Halt { party }),
        SimError::NothingToDo,
    );

    // A day passes and it has not moved.
    world.advance_to(SimTime(1_000 + DAY)).unwrap();
    let on = world.on_route(party).unwrap().unwrap();
    assert_eq!((on.travelled, on.moving), (Distance(15_000), false));
    world.check().unwrap();

    // Carrying on covers the 25 km left: 1,666.7 s.
    world
        .apply(&by(
            toy.north,
            Action::Travel {
                party,
                steps: to_town(&toy),
            },
        ))
        .unwrap();
    world.advance_to(SimTime(1_000 + DAY + 1_666)).unwrap();
    assert!(world.on_route(party).unwrap().is_some());
    world.advance_to(SimTime(1_000 + DAY + 1_667)).unwrap();
    assert_eq!(
        world.party(party).unwrap().whereabouts,
        Whereabouts::At(toy.town)
    );
}

#[test]
fn a_party_can_turn_back_on_the_road() {
    let (mut world, toy, party) = with_convoy();
    world
        .apply(&by(
            toy.north,
            Action::Travel {
                party,
                steps: to_town(&toy),
            },
        ))
        .unwrap();
    world.advance_to(SimTime(1_000)).unwrap();

    // Turning back needs no halt first. It has the 15 km it came to cover.
    let back = vec![Step {
        route: toy.mine_town,
        to: toy.mine,
    }];
    world
        .apply(&by(toy.north, Action::Travel { party, steps: back }))
        .unwrap();
    let on = world.on_route(party).unwrap().unwrap();
    assert_eq!(
        (on.from, on.to, on.travelled),
        (toy.town, toy.mine, Distance(25_000))
    );
    assert_eq!(
        world.agenda().len(),
        1,
        "the old arrival must be cancelled, not left to fire"
    );
    world.check().unwrap();

    world.advance_to(SimTime(1_999)).unwrap();
    assert!(world.on_route(party).unwrap().is_some());
    world.advance_to(SimTime(2_000)).unwrap();
    assert_eq!(
        world.party(party).unwrap().whereabouts,
        Whereabouts::At(toy.mine)
    );
    // The arrival that was booked for the town never happens.
    assert_eq!(world.advance_to(SimTime(10_000)).unwrap(), 0);
    world.check().unwrap();
}

#[test]
fn orders_have_to_follow_the_map() {
    let (mut world, toy, party) = with_convoy();

    assert_refused(
        &mut world,
        by(
            toy.north,
            Action::Travel {
                party,
                steps: vec![],
            },
        ),
        SimError::NothingToDo,
    );
    // The town-port road does not start at the mine.
    assert_refused(
        &mut world,
        by(
            toy.north,
            Action::Travel {
                party,
                steps: vec![Step {
                    route: toy.town_port,
                    to: toy.port,
                }],
            },
        ),
        SimError::NotConnected {
            route: toy.town_port,
            to: toy.port,
        },
    );
    // A second leg has to start where the first one ends.
    assert_refused(
        &mut world,
        by(
            toy.north,
            Action::Travel {
                party,
                steps: vec![
                    Step {
                        route: toy.mine_town,
                        to: toy.town,
                    },
                    Step {
                        route: toy.mine_town,
                        to: toy.town,
                    },
                ],
            },
        ),
        SimError::NotConnected {
            route: toy.mine_town,
            to: toy.town,
        },
    );
    assert_refused(
        &mut world,
        by(
            toy.south,
            Action::Travel {
                party,
                steps: to_town(&toy),
            },
        ),
        SimError::NotYourParty {
            actor: toy.south,
            party,
        },
    );

    // Out on a road, the first step has to be that road.
    world
        .apply(&by(
            toy.north,
            Action::Travel {
                party,
                steps: to_town(&toy),
            },
        ))
        .unwrap();
    world.advance_to(SimTime(500)).unwrap();
    assert_refused(
        &mut world,
        by(
            toy.north,
            Action::Travel {
                party,
                steps: vec![Step {
                    route: toy.town_port,
                    to: toy.port,
                }],
            },
        ),
        SimError::NotConnected {
            route: toy.town_port,
            to: toy.port,
        },
    );
}

#[test]
fn members_join_and_leave_only_at_a_place() {
    let (mut builder, toy) = toy_builder();
    let cart = builder
        .serial(toy.north, Holder::Place(toy.mine), toy.cart, Grade(1))
        .unwrap();
    let far_cart = builder
        .serial(toy.north, Holder::Place(toy.town), toy.cart, Grade(1))
        .unwrap();
    let southern_cart = builder
        .serial(toy.south, Holder::Place(toy.mine), toy.cart, Grade(1))
        .unwrap();
    let mut world = builder.build().unwrap();

    // What cannot move itself cannot be a member; it has to be carried.
    for immobile in [toy.north_gun, toy.north_ore] {
        assert_refused(
            &mut world,
            by(
                toy.north,
                Action::FormParty {
                    members: vec![toy.north_truck, immobile],
                },
            ),
            SimError::CannotMove(immobile),
        );
    }
    assert_refused(
        &mut world,
        by(
            toy.north,
            Action::FormParty {
                members: vec![toy.north_truck, far_cart],
            },
        ),
        SimError::NotTogether,
    );
    assert_refused(
        &mut world,
        by(
            toy.north,
            Action::FormParty {
                members: vec![toy.north_truck, southern_cart],
            },
        ),
        SimError::NotOwner {
            actor: toy.north,
            thing: southern_cart,
        },
    );
    assert_refused(
        &mut world,
        by(toy.north, Action::FormParty { members: vec![] }),
        SimError::NothingToDo,
    );

    let party = party_of(
        world
            .apply(&by(
                toy.north,
                Action::FormParty {
                    members: vec![toy.north_truck],
                },
            ))
            .unwrap(),
    );
    world
        .apply(&by(toy.north, Action::JoinParty { party, thing: cart }))
        .unwrap();
    assert_eq!(world.things().at(Holder::Party(party)).count(), 2);
    world.check().unwrap();

    // A member is under the party's orders until it leaves.
    assert_refused(
        &mut world,
        by(
            toy.north,
            Action::Give {
                thing: cart,
                quantity: None,
                to: toy.south,
            },
        ),
        SimError::InParty(cart),
    );
    assert_refused(
        &mut world,
        by(
            toy.north,
            Action::Destroy {
                thing: cart,
                quantity: None,
            },
        ),
        SimError::InParty(cart),
    );
    assert_refused(
        &mut world,
        by(
            toy.north,
            Action::LeaveParty {
                thing: toy.north_gun,
            },
        ),
        SimError::NotInParty(toy.north_gun),
    );

    // On the road nobody joins or leaves.
    world
        .apply(&by(
            toy.north,
            Action::Travel {
                party,
                steps: to_town(&toy),
            },
        ))
        .unwrap();
    world.advance_to(SimTime(100)).unwrap();
    assert_refused(
        &mut world,
        by(toy.north, Action::LeaveParty { thing: cart }),
        SimError::NotAtAPlace,
    );

    // At the town both leave; with the last one the party is gone.
    world.advance_to(SimTime(20_000)).unwrap();
    world
        .apply(&by(toy.north, Action::LeaveParty { thing: cart }))
        .unwrap();
    assert_eq!(
        world.things().get(cart).unwrap().holder,
        Holder::Place(toy.town)
    );
    world.take_events();
    world
        .apply(&by(
            toy.north,
            Action::LeaveParty {
                thing: toy.north_truck,
            },
        ))
        .unwrap();
    assert_eq!(world.party(party), Err(SimError::UnknownParty(party)));
    assert_eq!(world.parties_at(toy.town).count(), 0);
    assert!(world.take_events().iter().any(|event| event.kind
        == EventKind::PartyDisbanded {
            party,
            place: toy.town
        }));
    world.check().unwrap();
}

#[test]
fn cargo_can_change_vehicles_within_a_party_on_the_road() {
    let (mut builder, toy) = toy_builder();
    let second = builder
        .serial(toy.north, Holder::Place(toy.mine), toy.truck, Grade(1))
        .unwrap();
    let outsider = builder
        .serial(toy.north, Holder::Place(toy.mine), toy.truck, Grade(1))
        .unwrap();
    let cargo = builder
        .bulk(
            toy.north,
            Holder::Inside(toy.north_truck),
            toy.ore,
            Grade(2),
            800,
        )
        .unwrap();
    let party = builder
        .party(toy.north, toy.mine, &[toy.north_truck, second])
        .unwrap();
    let mut world = builder.build().unwrap();
    world
        .apply(&by(
            toy.north,
            Action::Travel {
                party,
                steps: to_town(&toy),
            },
        ))
        .unwrap();
    world.advance_to(SimTime(600)).unwrap();

    world
        .apply(&by(
            toy.north,
            Action::Stow {
                thing: cargo,
                quantity: Some(300),
                into: second,
            },
        ))
        .unwrap();
    assert_eq!(world.load_of(second).unwrap(), Mass(300_000));
    assert_eq!(world.load_of(toy.north_truck).unwrap(), Mass(500_000));
    // A truck left behind at the mine is not "together" with one on the road.
    assert_refused(
        &mut world,
        by(
            toy.north,
            Action::Stow {
                thing: cargo,
                quantity: Some(10),
                into: outsider,
            },
        ),
        SimError::NotTogether,
    );
    world.check().unwrap();
}

#[test]
fn the_fastest_way_is_found_and_is_the_same_every_time() {
    let (world, toy) = toy_world();
    let by_road = BTreeMap::from([(toy.road, Speed(15_000))]);
    let by_rail = BTreeMap::from([(toy.rail, Speed(20_000))]);
    let either = BTreeMap::from([(toy.road, Speed(15_000)), (toy.rail, Speed(20_000))]);
    let slow_rail = BTreeMap::from([(toy.road, Speed(15_000)), (toy.rail, Speed(10_000))]);

    let through_town = vec![
        Step {
            route: toy.mine_town,
            to: toy.town,
        },
        Step {
            route: toy.town_port,
            to: toy.port,
        },
    ];
    let direct = vec![Step {
        route: toy.mine_port_rail,
        to: toy.port,
    }];

    assert_eq!(
        world.fastest_way(&by_road, toy.mine, toy.port).unwrap(),
        Some(through_town.clone())
    );
    assert_eq!(
        world.fastest_way(&by_rail, toy.mine, toy.port).unwrap(),
        Some(direct.clone())
    );
    // 70 km of road at 15 m/s is 4,667 s; 100 km of rail at 20 m/s is
    // 5,000 s. With both to hand the road wins, until the rail is quicker.
    assert_eq!(
        world.fastest_way(&either, toy.mine, toy.port).unwrap(),
        Some(through_town.clone())
    );
    let fast_rail = BTreeMap::from([(toy.road, Speed(15_000)), (toy.rail, Speed(30_000))]);
    assert_eq!(
        world.fastest_way(&fast_rail, toy.mine, toy.port).unwrap(),
        Some(direct)
    );
    assert_eq!(
        world.fastest_way(&slow_rail, toy.mine, toy.port).unwrap(),
        Some(through_town)
    );

    assert_eq!(
        world.fastest_way(&by_rail, toy.mine, toy.town).unwrap(),
        None
    );
    assert_eq!(
        world.fastest_way(&either, toy.mine, toy.island).unwrap(),
        None
    );
    assert_eq!(
        world.fastest_way(&either, toy.mine, toy.mine).unwrap(),
        Some(vec![])
    );
    assert_eq!(
        world
            .fastest_way(&BTreeMap::new(), toy.mine, toy.town)
            .unwrap(),
        None
    );
}

#[test]
fn a_way_the_world_offers_is_a_way_a_party_can_take() {
    let (mut world, toy, party) = with_convoy();
    let speeds = world.party_speeds(party).unwrap();
    let steps = world
        .fastest_way(&speeds, toy.mine, toy.port)
        .unwrap()
        .unwrap();
    world
        .apply(&by(toy.north, Action::Travel { party, steps }))
        .unwrap();
    world.advance_to(SimTime(4_667)).unwrap();
    assert_eq!(
        world.party(party).unwrap().whereabouts,
        Whereabouts::At(toy.port)
    );
}

#[test]
fn a_journey_survives_a_snapshot_and_rewinds_exactly() {
    let (world, toy, party) = with_convoy();
    let mut session = Session::begin(world, MemoryStore::default()).unwrap();
    let steps = vec![
        Step {
            route: toy.mine_town,
            to: toy.town,
        },
        Step {
            route: toy.town_port,
            to: toy.port,
        },
    ];
    session
        .apply(by(toy.north, Action::Travel { party, steps }))
        .unwrap();

    session.advance(SimTime(1_200)).unwrap();
    let on_first_road = (
        session.world().on_route(party).unwrap(),
        session.world().digest().unwrap(),
    );
    session.checkpoint().unwrap();

    session.advance(SimTime(3_500)).unwrap();
    let on_second_road = (
        session.world().on_route(party).unwrap(),
        session.world().digest().unwrap(),
    );
    let before_the_halt = session.world().moment();
    session
        .apply(by(toy.north, Action::Halt { party }))
        .unwrap();
    let after_the_halt = session.world().moment();
    assert_eq!(before_the_halt.at, after_the_halt.at);
    session.advance(SimTime(9_000)).unwrap();
    assert_eq!(
        session.world().on_route(party).unwrap().unwrap().route,
        toy.town_port
    );

    // The halt and the moment before it share a time, and are still
    // different points in history. First to just after the halt:
    session.rewind(after_the_halt).unwrap();
    let on = session.world().on_route(party).unwrap().unwrap();
    assert_eq!((on.travelled, on.moving), (Distance(12_495), false));

    // Then to just before it: the party is where it was, still moving,
    // and this time it is left to arrive.
    session.rewind(before_the_halt).unwrap();
    assert_eq!(
        (
            session.world().on_route(party).unwrap(),
            session.world().digest().unwrap()
        ),
        on_second_road
    );
    session.world().check().unwrap();
    session.advance(SimTime(4_667)).unwrap();
    assert_eq!(
        session.world().party(party).unwrap().whereabouts,
        Whereabouts::At(toy.port)
    );

    // Back to the checkpoint itself, mid-road.
    session.rewind(Moment::end_of(SimTime(1_200))).unwrap();
    assert_eq!(
        (
            session.world().on_route(party).unwrap(),
            session.world().digest().unwrap()
        ),
        on_first_road
    );
    session.world().check().unwrap();
}

#[test]
fn a_convoy_hauling_for_years_loses_nothing_and_leaves_no_clutter() {
    let (mut world, toy, party) = with_convoy();
    world
        .apply(&by(toy.north, Action::StartWorks { deposit: toy.seam }))
        .unwrap();
    let supply = total_money(&world);
    let ore_at_start = total_ore(&world, &toy);

    // One round trip a day for three years: load what the seam brought up,
    // drive to the town, unload, drive back.
    let mut hauled = 0u64;
    let days = 3 * YEAR_DAYS;
    for day in 1..=days {
        let morning = day * DAY + 1;
        world.advance_to(SimTime(morning)).unwrap();
        let fresh = world
            .things()
            .piles(Holder::Place(toy.mine), toy.north, toy.ore)
            .find(|pile| pile.origin == adona_sim::things::Origin::Extracted { deposit: toy.seam })
            .map(|pile| (pile.id, pile.quantity()));
        if let Some((pile, quantity)) = fresh {
            world
                .apply(&by(
                    toy.north,
                    Action::Stow {
                        thing: pile,
                        quantity: None,
                        into: toy.north_truck,
                    },
                ))
                .unwrap();
            hauled += quantity;
        }
        world
            .apply(&by(
                toy.north,
                Action::Travel {
                    party,
                    steps: to_town(&toy),
                },
            ))
            .unwrap();
        world.advance_to(SimTime(morning + 3_000)).unwrap();
        let aboard: Vec<ThingId> = world
            .things()
            .at(Holder::Inside(toy.north_truck))
            .map(|cargo| cargo.id)
            .collect();
        for cargo in aboard {
            world
                .apply(&by(
                    toy.north,
                    Action::Unstow {
                        thing: cargo,
                        quantity: None,
                    },
                ))
                .unwrap();
        }
        let home = vec![Step {
            route: toy.mine_town,
            to: toy.mine,
        }];
        world
            .apply(&by(toy.north, Action::Travel { party, steps: home }))
            .unwrap();
        world.take_events();

        if day % YEAR_DAYS == 0 {
            world
                .check()
                .unwrap_or_else(|violations| panic!("day {day}: {violations:?}"));
        }
    }
    world.advance_to(SimTime((days + 1) * DAY)).unwrap();

    // The seam held 10,000 and gives 30 a day, so it ran dry on the way.
    assert_eq!(world.deposit(toy.seam).unwrap().remaining, 0);
    assert_eq!(hauled, 10_000);
    assert_eq!(
        world
            .things()
            .quantity(Holder::Place(toy.town), toy.north, toy.ore),
        10_000
    );
    assert_eq!(total_ore(&world, &toy), ore_at_start + 10_000);
    assert_eq!(total_money(&world), supply);
    assert_eq!(world.load_of(toy.north_truck).unwrap(), Mass::ZERO);
    assert!(
        world.things().len() < 10,
        "three years of hauling left {} records",
        world.things().len()
    );
    assert!(world.agenda().is_empty());
    assert_eq!(
        world.party(party).unwrap().whereabouts,
        Whereabouts::At(toy.mine)
    );
    world.check().unwrap();
}
