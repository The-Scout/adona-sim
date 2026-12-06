//! Relations and holding ground: who is at war with whom, and how a place
//! comes to be someone's by being held.

mod common;

use adona_sim::actors::ActorSpec;
use adona_sim::catalog::Grade;
use adona_sim::deposits::DepositSpec;
use adona_sim::events::{Event, EventKind};
use adona_sim::holding::ClaimEnd;
use adona_sim::ids::*;
use adona_sim::industry::{JobEnd, Repeat, Shortage};
use adona_sim::limits::{Limits, Resource};
use adona_sim::rules::Rules;
use adona_sim::things::Holder;
use adona_sim::time::{SimTime, Span};
use adona_sim::{Action, SimError, World};
use common::{assert_refused, by, dig_order, party_of, tags, toy_builder, Toy};

const DAY: u64 = 86_400;
/// How long a claim takes in these tests.
const CLAIM: u64 = 3 * DAY;
/// A truck does 15 m/s: the 40 km from the mine to the town take 2,667
/// seconds and the 30 km on to the port 2,000.
const MINE_TO_TOWN: u64 = 2_667;
const TOWN_TO_PORT: u64 = 2_000;

/// The toy world with a third actor, East, and a truck each formed into
/// a party: North's at the mine it controls, South's at the town it
/// controls, East's at the port, which is nobody's.
struct Field {
    toy: Toy,
    east: ActorId,
    north_party: PartyId,
    south_party: PartyId,
    east_party: PartyId,
}

fn field_with(claim_after: Option<u64>, limits: Limits) -> (World, Field) {
    let (mut b, toy) = toy_builder();
    b.limits(limits);
    b.rules(Rules {
        claim_after: claim_after.map(Span),
        ..Rules::default()
    })
    .unwrap();
    let coin = b.world().ledger().currency_by_key("coin").unwrap();
    let east = b
        .actor(ActorSpec {
            key: "east".into(),
            name: "East".into(),
            currency: coin,
            tags: tags(&[]),
        })
        .unwrap();
    let south_truck = b
        .serial(toy.south, Holder::Place(toy.town), toy.truck, Grade(1))
        .unwrap();
    let east_truck = b
        .serial(east, Holder::Place(toy.port), toy.truck, Grade(1))
        .unwrap();
    let mut world = b.build().unwrap();
    let mut form = |actor: ActorId, truck: ThingId| {
        let formed = Action::FormParty {
            members: vec![truck],
        };
        party_of(world.apply(&by(actor, formed)).unwrap())
    };
    let north_party = form(toy.north, toy.north_truck);
    let south_party = form(toy.south, south_truck);
    let east_party = form(east, east_truck);
    world.take_events();
    let field = Field {
        toy,
        east,
        north_party,
        south_party,
        east_party,
    };
    (world, field)
}

fn field() -> (World, Field) {
    field_with(Some(CLAIM), Limits::default())
}

/// Gives a command and returns what it did.
fn order(world: &mut World, actor: ActorId, action: Action) -> Vec<EventKind> {
    world.take_events();
    world.apply(&by(actor, action)).unwrap();
    world.check().unwrap();
    world
        .take_events()
        .into_iter()
        .map(|event| event.kind)
        .collect()
}

/// Runs the world on and returns what happened as time passed.
fn until(world: &mut World, seconds: u64) -> Vec<EventKind> {
    world.take_events();
    let mut events: Vec<Event> = Vec::new();
    world.advance(SimTime(seconds), &mut events).unwrap();
    world.check().unwrap();
    events.into_iter().map(|event| event.kind).collect()
}

/// Sends a party to a place by the fastest way and waits `seconds` for it
/// to get there.
fn march(world: &mut World, actor: ActorId, party: PartyId, to: PlaceId, seconds: u64) {
    let speeds = world.party_speeds(party).unwrap();
    let from = match world.party(party).unwrap().whereabouts {
        adona_sim::parties::Whereabouts::At(place) => place,
        other => panic!("the party is on the road: {other:?}"),
    };
    let steps = world
        .fastest_way(&speeds, from, to)
        .unwrap()
        .expect("there is a way");
    world
        .apply(&by(actor, Action::Travel { party, steps }))
        .unwrap();
    let arrives = world.now().seconds() + seconds;
    until(world, arrives);
    assert_eq!(
        world.party(party).unwrap().whereabouts,
        adona_sim::parties::Whereabouts::At(to)
    );
}

fn hostile(toward: ActorId) -> Action {
    Action::SetStance {
        toward,
        hostile: true,
    }
}

fn friendly(toward: ActorId) -> Action {
    Action::SetStance {
        toward,
        hostile: false,
    }
}

fn controller(world: &World, place: PlaceId) -> Option<ActorId> {
    world.place(place).unwrap().controller
}

#[test]
fn it_takes_one_to_make_a_war_and_both_to_end_it() {
    let (mut world, f) = field();
    let (north, south) = (f.toy.north, f.toy.south);
    assert!(!world.at_war(north, south));

    let events = order(&mut world, north, hostile(south));
    assert_eq!(
        events,
        vec![
            EventKind::StanceSet {
                actor: north,
                toward: south,
                hostile: true
            },
            EventKind::WarBegan {
                by: north,
                on: south
            },
        ]
    );
    assert!(world.at_war(north, south) && world.at_war(south, north));
    assert!(world.is_hostile(north, south) && !world.is_hostile(south, north));
    // East is no part of it.
    assert!(!world.at_war(north, f.east) && !world.at_war(south, f.east));

    // South answering in kind changes South's mind and not the war.
    let events = order(&mut world, south, hostile(north));
    assert_eq!(
        events,
        vec![EventKind::StanceSet {
            actor: south,
            toward: north,
            hostile: true
        }]
    );
    assert_eq!(world.count(Resource::Hostilities), 2);

    // North stops, and is still at war because South has not.
    let events = order(&mut world, north, friendly(south));
    assert_eq!(events.len(), 1);
    assert!(world.at_war(north, south));

    // When South stops too there is peace.
    let events = order(&mut world, south, friendly(north));
    assert_eq!(
        events[1],
        EventKind::PeaceMade {
            by: south,
            with: north
        }
    );
    assert!(!world.at_war(north, south));
    assert_eq!(world.count(Resource::Hostilities), 0);
}

#[test]
fn ground_that_is_nobodys_goes_to_the_first_to_hold_it() {
    let (mut world, f) = field();
    let (north, east, port) = (f.toy.north, f.east, f.toy.port);

    // North drives to the port. Being there takes nothing.
    march(
        &mut world,
        north,
        f.north_party,
        port,
        MINE_TO_TOWN + TOWN_TO_PORT,
    );
    assert_eq!(controller(&world, port), None);
    assert!(!world.is_holding(f.north_party));

    // Holding it does, at once.
    let party = f.north_party;
    let events = order(&mut world, north, Action::Hold { party });
    assert_eq!(
        events,
        vec![
            EventKind::PartyHolding { party, place: port },
            EventKind::PlaceTaken {
                place: port,
                from: None,
                by: north
            },
        ]
    );
    assert_eq!(controller(&world, port), Some(north));
    assert!(world.is_holding(party));
    assert_eq!(world.claims().count(), 0);

    // East was standing there all along and is too late. Holding the
    // port as well gets it nothing, at peace or at war, while North's
    // party holds it.
    let theirs = f.east_party;
    order(&mut world, east, Action::Hold { party: theirs });
    order(&mut world, east, hostile(north));
    assert_eq!(controller(&world, port), Some(north));
    assert_eq!(world.claims().count(), 0);
    assert_eq!(world.holders_at(port), [north, east].into_iter().collect());

    // North drives off. From that moment East holds the port unopposed,
    // and three days later it is East's.
    let left = world.now().seconds();
    march(&mut world, north, party, f.toy.town, TOWN_TO_PORT);
    assert!(!world.is_holding(party));
    let claim = *world.claim_at(port).expect("East's claim is running");
    assert_eq!((claim.by, claim.since), (east, SimTime(left)));
    until(&mut world, left + CLAIM - 1);
    assert_eq!(controller(&world, port), Some(north));
    let events = until(&mut world, left + CLAIM);
    // North went on knowing its own port after its party left. Losing
    // the port is the last it sees of it.
    assert_eq!(
        events,
        vec![
            EventKind::PlaceTaken {
                place: port,
                from: Some(north),
                by: east
            },
            EventKind::LostSight {
                actor: north,
                place: port
            },
        ]
    );
    assert_eq!(controller(&world, port), Some(east));
    assert_eq!(world.claims().count(), 0);
}

#[test]
fn an_enemys_ground_is_taken_by_holding_it_unopposed_for_the_time() {
    let (mut world, f) = field();
    let (north, south, town) = (f.toy.north, f.toy.south, f.toy.town);
    let party = f.north_party;

    // South's own truck is in the town, and is not holding it.
    march(&mut world, north, party, town, MINE_TO_TOWN);
    // At peace, holding a neighbour's town claims nothing.
    let events = order(&mut world, north, Action::Hold { party });
    assert_eq!(events, vec![EventKind::PartyHolding { party, place: town }]);
    assert_eq!(world.claims().count(), 0);

    // War makes the same party a claimant.
    let declared = world.now().seconds();
    let events = order(&mut world, north, hostile(south));
    assert_eq!(
        events[2],
        EventKind::ClaimBegun {
            place: town,
            by: north,
            due: SimTime(declared + CLAIM)
        }
    );
    until(&mut world, declared + CLAIM - 1);
    assert_eq!(controller(&world, town), Some(south));
    until(&mut world, declared + CLAIM);
    assert_eq!(controller(&world, town), Some(north));
    // Only the town changed hands. South's truck is still South's.
    assert_eq!(world.party(f.south_party).unwrap().owner, south);
    assert_eq!(controller(&world, f.toy.mine), Some(north));
}

#[test]
fn a_garrison_stops_a_claim_and_every_new_claim_starts_from_nothing() {
    let (mut world, f) = field();
    let (north, south, town) = (f.toy.north, f.toy.south, f.toy.town);
    let (ours, theirs) = (f.north_party, f.south_party);
    order(&mut world, north, hostile(south));
    order(&mut world, south, Action::Hold { party: theirs });

    // North arrives and holds, and gets nowhere while the garrison is
    // holding too.
    march(&mut world, north, ours, town, MINE_TO_TOWN);
    order(&mut world, north, Action::Hold { party: ours });
    assert_eq!(world.claims().count(), 0);
    until(&mut world, 10 * DAY);
    assert_eq!(controller(&world, town), Some(south));

    // The garrison stands down and the clock starts.
    let events = order(&mut world, south, Action::StandDown { party: theirs });
    assert_eq!(
        events,
        vec![
            EventKind::PartyStoodDown {
                party: theirs,
                place: town
            },
            EventKind::ClaimBegun {
                place: town,
                by: north,
                due: SimTime(10 * DAY + CLAIM)
            },
        ]
    );

    // Two days in it holds again: the claim is over, and the two days
    // count for nothing.
    until(&mut world, 12 * DAY);
    let events = order(&mut world, south, Action::Hold { party: theirs });
    assert_eq!(
        events[1],
        EventKind::ClaimLapsed {
            place: town,
            by: north,
            why: ClaimEnd::Opposed
        }
    );
    until(&mut world, 20 * DAY);
    assert_eq!(controller(&world, town), Some(south));

    // The garrison drives off to the port, which lifts its hold, and a
    // fresh claim starts from that moment.
    march(&mut world, south, theirs, f.toy.port, TOWN_TO_PORT);
    let claim = *world.claim_at(town).unwrap();
    assert_eq!(claim.since, SimTime(20 * DAY));

    // North stands down a day short, and that claim is over too.
    until(&mut world, 20 * DAY + CLAIM - DAY);
    let events = order(&mut world, north, Action::StandDown { party: ours });
    assert_eq!(
        events[1],
        EventKind::ClaimLapsed {
            place: town,
            by: north,
            why: ClaimEnd::Withdrawn
        }
    );

    // It holds again, and this time peace ends the claim.
    order(&mut world, north, Action::Hold { party: ours });
    assert!(world.claim_at(town).is_some());
    let events = order(&mut world, north, friendly(south));
    assert_eq!(
        events[2],
        EventKind::ClaimLapsed {
            place: town,
            by: north,
            why: ClaimEnd::Peace
        }
    );
    until(&mut world, 40 * DAY);
    assert_eq!(controller(&world, town), Some(south));
    assert_eq!(world.count(Resource::BookedWakes), 0);
}

#[test]
fn two_enemies_holding_the_same_place_take_nothing() {
    let (mut world, f) = field();
    let (north, south, east, town) = (f.toy.north, f.toy.south, f.east, f.toy.town);
    order(&mut world, north, hostile(south));
    order(&mut world, east, hostile(south));

    march(&mut world, north, f.north_party, town, MINE_TO_TOWN);
    order(
        &mut world,
        north,
        Action::Hold {
            party: f.north_party,
        },
    );
    assert_eq!(world.claim_at(town).unwrap().by, north);

    // East comes up from the port and holds as well.
    march(&mut world, east, f.east_party, town, TOWN_TO_PORT);
    let events = order(
        &mut world,
        east,
        Action::Hold {
            party: f.east_party,
        },
    );
    assert_eq!(
        events[1],
        EventKind::ClaimLapsed {
            place: town,
            by: north,
            why: ClaimEnd::Contested
        }
    );
    until(&mut world, 30 * DAY);
    assert_eq!(controller(&world, town), Some(south));

    // When one of them gives up, the other's claim starts.
    order(
        &mut world,
        north,
        Action::StandDown {
            party: f.north_party,
        },
    );
    assert_eq!(world.claim_at(town).unwrap().by, east);
    until(&mut world, 30 * DAY + CLAIM);
    assert_eq!(controller(&world, town), Some(east));
}

#[test]
fn a_garrison_that_ceases_to_exist_holds_nothing() {
    let (mut world, f) = field();
    let (north, south, town) = (f.toy.north, f.toy.south, f.toy.town);
    order(&mut world, north, hostile(south));
    order(
        &mut world,
        south,
        Action::Hold {
            party: f.south_party,
        },
    );
    march(&mut world, north, f.north_party, town, MINE_TO_TOWN);
    order(
        &mut world,
        north,
        Action::Hold {
            party: f.north_party,
        },
    );
    assert_eq!(world.claims().count(), 0);

    // South takes the truck out of its party, which was all there was
    // to it.
    let truck = world
        .things()
        .at(Holder::Party(f.south_party))
        .next()
        .unwrap()
        .id;
    let events = order(&mut world, south, Action::LeaveParty { thing: truck });
    assert!(events.contains(&EventKind::PartyStoodDown {
        party: f.south_party,
        place: town
    }));
    assert_eq!(world.claim_at(town).unwrap().by, north);
}

#[test]
fn losing_a_place_stops_the_digging_there() {
    let (mut world, f) = field();
    let (north, south, mine) = (f.toy.north, f.toy.south, f.toy.mine);
    world.apply(&dig_order(&f.toy)).unwrap();
    let ore = |world: &World| {
        world
            .things()
            .quantity(Holder::Place(mine), north, f.toy.ore)
    };

    // South's truck comes to the mine, which North's truck has just left
    // to look at the port, and holds it through a war.
    march(
        &mut world,
        north,
        f.north_party,
        f.toy.port,
        MINE_TO_TOWN + TOWN_TO_PORT,
    );
    march(&mut world, south, f.south_party, mine, MINE_TO_TOWN);
    order(&mut world, south, hostile(north));
    let held = world.now().seconds();
    order(
        &mut world,
        south,
        Action::Hold {
            party: f.south_party,
        },
    );

    // While the claim runs the pit digs on: thirty kilos a day.
    until(&mut world, held + CLAIM - 1);
    assert_eq!(world.jobs().count(), 1);

    // Once the mine is South's, the run in hand finishes and the next
    // cannot start: the ground is no longer North's to dig.
    until(&mut world, held + CLAIM);
    assert_eq!(controller(&world, mine), Some(south));
    let events = until(&mut world, held + CLAIM + DAY);
    assert!(events.iter().any(|event| matches!(
        event,
        EventKind::JobEnded {
            why: JobEnd::Stalled(Shortage::NotInControl),
            ..
        }
    )));
    assert_eq!(world.jobs().count(), 0);
    let dug = ore(&world);
    until(&mut world, held + CLAIM + 10 * DAY);
    assert_eq!(ore(&world), dug);
    // What North dug is still North's, and so is the pit.
    assert!(dug > 3_000);
    assert_eq!(world.things().get(f.toy.north_pit).unwrap().owner, north);
}

#[test]
fn with_the_rule_unset_holding_decides_nothing() {
    let (mut world, f) = field_with(None, Limits::default());
    let (north, south) = (f.toy.north, f.toy.south);
    assert_eq!(world.rules().claim_after, None);

    // East holds the port it stands at, and the port stays nobody's.
    let events = order(
        &mut world,
        f.east,
        Action::Hold {
            party: f.east_party,
        },
    );
    assert_eq!(events.len(), 1);
    assert_eq!(controller(&world, f.toy.port), None);

    // North holds South's undefended town in a war, for good.
    order(&mut world, north, hostile(south));
    march(&mut world, north, f.north_party, f.toy.town, MINE_TO_TOWN);
    order(
        &mut world,
        north,
        Action::Hold {
            party: f.north_party,
        },
    );
    until(&mut world, 100 * DAY);
    assert_eq!(controller(&world, f.toy.town), Some(south));
    assert_eq!(world.claims().count(), 0);
}

#[test]
fn a_claim_that_takes_no_time_takes_the_place_at_once() {
    let (mut world, f) = field_with(Some(0), Limits::default());
    let (north, south, town) = (f.toy.north, f.toy.south, f.toy.town);
    order(&mut world, north, hostile(south));
    march(&mut world, north, f.north_party, town, MINE_TO_TOWN);
    let events = order(
        &mut world,
        north,
        Action::Hold {
            party: f.north_party,
        },
    );
    assert_eq!(
        events[1],
        EventKind::PlaceTaken {
            place: town,
            from: Some(south),
            by: north
        }
    );
    assert_eq!(world.claims().count(), 0);
    assert_eq!(world.count(Resource::BookedWakes), 0);
}

#[test]
fn orders_that_make_no_sense_are_refused() {
    let limits = Limits {
        hostilities: 2,
        ..Limits::default()
    };
    let (mut world, f) = field_with(Some(CLAIM), limits);
    let (north, south, east) = (f.toy.north, f.toy.south, f.east);
    let party = f.north_party;

    assert_refused(
        &mut world,
        by(north, Action::StandDown { party }),
        SimError::NothingToDo,
    );
    assert_refused(
        &mut world,
        by(south, Action::Hold { party }),
        SimError::NotYourParty {
            actor: south,
            party,
        },
    );
    world.apply(&by(north, Action::Hold { party })).unwrap();
    assert_refused(
        &mut world,
        by(north, Action::Hold { party }),
        SimError::NothingToDo,
    );

    assert_refused(&mut world, by(north, hostile(north)), SimError::Oneself);
    assert_refused(
        &mut world,
        by(north, friendly(south)),
        SimError::NothingToDo,
    );
    assert_refused(
        &mut world,
        by(north, hostile(ActorId(999_999))),
        SimError::UnknownActor(ActorId(999_999)),
    );
    world.apply(&by(north, hostile(south))).unwrap();
    assert_refused(&mut world, by(north, hostile(south)), SimError::NothingToDo);
    // Two hostilities are the limit here. Ending one still works.
    world.apply(&by(south, hostile(north))).unwrap();
    assert_refused(
        &mut world,
        by(east, hostile(south)),
        SimError::LimitReached {
            what: Resource::Hostilities,
            count: 2,
            limit: 2,
        },
    );
    world.apply(&by(north, friendly(south))).unwrap();
    world.apply(&by(east, hostile(south))).unwrap();

    // A party on the road is not at a place to hold.
    let speeds = world.party_speeds(party).unwrap();
    let steps = world
        .fastest_way(&speeds, f.toy.mine, f.toy.town)
        .unwrap()
        .unwrap();
    world
        .apply(&by(north, Action::Travel { party, steps }))
        .unwrap();
    until(&mut world, 60);
    assert_refused(
        &mut world,
        by(north, Action::Hold { party }),
        SimError::NotAtAPlace,
    );
    assert_refused(
        &mut world,
        by(north, Action::StandDown { party }),
        SimError::NotAtAPlace,
    );
}

#[test]
fn a_claim_restores_exactly_part_way_through() {
    let going = || {
        let (mut world, f) = field();
        let (north, south) = (f.toy.north, f.toy.south);
        order(&mut world, north, hostile(south));
        order(&mut world, south, hostile(north));
        march(&mut world, north, f.north_party, f.toy.town, MINE_TO_TOWN);
        order(
            &mut world,
            north,
            Action::Hold {
                party: f.north_party,
            },
        );
        (world, f)
    };
    let (mut straight, f) = going();
    straight.advance_to(SimTime(5 * DAY)).unwrap();
    assert_eq!(controller(&straight, f.toy.town), Some(f.toy.north));

    let (mut saved, _) = going();
    saved.advance_to(SimTime(2 * DAY)).unwrap();
    let mut restored = World::restore(&saved.snapshot().unwrap()).unwrap();
    restored.check().unwrap();
    assert_eq!(restored.digest().unwrap(), saved.digest().unwrap());
    assert!(restored.at_war(f.toy.north, f.toy.south));
    assert!(restored.is_holding(f.north_party));
    assert_eq!(restored.rules(), saved.rules());
    restored.advance_to(SimTime(5 * DAY)).unwrap();
    assert_eq!(restored.digest().unwrap(), straight.digest().unwrap());
}

#[test]
fn works_set_to_work_on_ground_that_is_nobodys_take_it() {
    // The port is nobody's. South has a pit standing there, and there is
    // ore under it.
    let start = |claim_after: Option<u64>| {
        let (mut b, toy) = toy_builder();
        b.rules(Rules {
            claim_after: claim_after.map(Span),
            ..Rules::default()
        })
        .unwrap();
        b.deposit(DepositSpec {
            place: toy.port,
            commodity: toy.ore,
            grade: Grade(1),
            quantity: 1_000,
        })
        .unwrap();
        let pit = b
            .serial(toy.south, Holder::Place(toy.port), toy.pit, Grade(1))
            .unwrap();
        let mut world = b.build().unwrap();
        world.take_events();
        let dig = Action::StartJob {
            facility: pit,
            recipe: toy.dig,
            repeat: Repeat::WhileSupplied,
        };
        (world, toy, dig)
    };

    let (mut world, toy, dig) = start(Some(CLAIM));
    assert_eq!(controller(&world, toy.port), None);
    let began = order(&mut world, toy.south, dig);
    // Taking the ground comes first, so the run digs ground that is its
    // operator's already.
    assert_eq!(
        began.first(),
        Some(&EventKind::PlaceTaken {
            place: toy.port,
            from: None,
            by: toy.south
        })
    );
    assert_eq!(controller(&world, toy.port), Some(toy.south));
    until(&mut world, DAY);
    let dug = world
        .things()
        .quantity(Holder::Place(toy.port), toy.south, toy.ore);
    assert_eq!(dug, 30);

    // Where holding ground decides nothing, building on it decides
    // nothing either, and nobody's ground cannot be dug.
    let (mut world, toy, dig) = start(None);
    assert_refused(
        &mut world,
        by(toy.south, dig),
        SimError::NotController {
            actor: toy.south,
            place: toy.port,
        },
    );
    assert_eq!(controller(&world, toy.port), None);
}
