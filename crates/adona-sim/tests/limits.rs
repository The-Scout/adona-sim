//! Limits: a world stops cleanly before it can outgrow the machine.
//!
//! Like the other tests, everything here stays in memory.

mod common;

use adona_sim::catalog::Grade;
use adona_sim::events::Event;
use adona_sim::industry::Repeat;
use adona_sim::ledger::Money;
use adona_sim::limits::{Limits, Resource};
use adona_sim::places::{PlaceSpec, Position};
use adona_sim::routes::Step;
use adona_sim::storage::{Keep, MemoryStore, Moment, Session, SessionError};
use adona_sim::things::{Holder, Origin};
use adona_sim::time::SimTime;
use adona_sim::{Action, SimError, World};
use common::*;

fn day(n: u64) -> SimTime {
    SimTime(n * DAY)
}

fn stopped_at(what: Resource, count: u64, limit: u64) -> SimError {
    SimError::LimitReached { what, count, limit }
}

fn pay_one(toy: &Toy) -> adona_sim::Command {
    by(
        toy.north,
        Action::Pay {
            to: toy.south,
            amount: Money(1),
        },
    )
}

/// The toy world with North working the seam, so every day has a wake due.
fn working_world() -> (World, Toy) {
    let (mut world, toy) = toy_world();
    world.apply(&dig_order(&toy)).unwrap();
    world.take_events();
    (world, toy)
}

// ----- How large a world may be ---------------------------------------------

#[test]
fn a_scenario_too_large_for_its_limits_is_refused_as_it_loads() {
    let (mut b, toy) = toy_builder();
    let places = b.world().count(Resource::Places);
    let things = b.world().count(Resource::Things);
    b.limits(Limits {
        places,
        things,
        ..Limits::default()
    });

    let one_more_place = b.place(PlaceSpec {
        key: "outpost".into(),
        name: "Outpost".into(),
        position: Position { x: 1, y: 1 },
        controller: None,
        people: None,
        taxes: Default::default(),
        tags: tags(&[]),
    });
    assert_eq!(
        one_more_place,
        Err(stopped_at(Resource::Places, places, places))
    );
    assert_eq!(
        b.serial(toy.north, Holder::Place(toy.mine), toy.truck, Grade(1)),
        Err(stopped_at(Resource::Things, things, things))
    );

    // What was refused left no trace, and the rest still builds.
    assert_eq!(b.world().count(Resource::Places), places);
    assert_eq!(b.world().count(Resource::Things), things);
    let world = b.build().unwrap();
    world.check().unwrap();
}

#[test]
fn a_full_world_refuses_only_what_would_grow_it() {
    let (mut world, toy) = toy_world();
    world.take_events();
    let things = world.count(Resource::Things);
    world.set_limits(Limits {
        things,
        ..Limits::default()
    });

    // Splitting a pile would leave one more record behind.
    assert_refused(
        &mut world,
        by(
            toy.north,
            Action::Give {
                thing: toy.north_ore,
                quantity: Some(10),
                to: toy.south,
            },
        ),
        stopped_at(Resource::Things, things, things),
    );

    // Everything that does not add a record carries on as usual.
    world.apply(&pay_one(&toy)).unwrap();
    world
        .apply(&by(
            toy.north,
            Action::Give {
                thing: toy.north_barrel,
                quantity: None,
                to: toy.south,
            },
        ))
        .unwrap();
    world
        .apply(&by(
            toy.north,
            Action::FormParty {
                members: vec![toy.north_truck],
            },
        ))
        .unwrap();

    // Making room is enough to be allowed to grow again.
    world
        .apply(&by(
            toy.north,
            Action::Destroy {
                thing: toy.north_gun,
                quantity: None,
            },
        ))
        .unwrap();
    world
        .apply(&by(
            toy.north,
            Action::Give {
                thing: toy.north_ore,
                quantity: Some(10),
                to: toy.south,
            },
        ))
        .unwrap();
    assert_eq!(world.count(Resource::Things), things);
    world.check().unwrap();
}

#[test]
fn a_journey_order_has_a_bounded_length() {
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
    world.take_events();
    world.set_limits(Limits {
        journey_steps: 2,
        ..Limits::default()
    });
    let out = Step {
        route: toy.mine_town,
        to: toy.town,
    };
    let on = Step {
        route: toy.town_port,
        to: toy.port,
    };
    let back = Step {
        route: toy.town_port,
        to: toy.town,
    };

    assert_refused(
        &mut world,
        by(
            toy.north,
            Action::Travel {
                party,
                steps: vec![out, on, back],
            },
        ),
        stopped_at(Resource::JourneySteps, 3, 2),
    );
    world
        .apply(&by(
            toy.north,
            Action::Travel {
                party,
                steps: vec![out, on],
            },
        ))
        .unwrap();
    world.check().unwrap();
}

#[test]
fn a_host_that_never_collects_events_cannot_pile_them_up() {
    let (mut world, toy) = toy_world();
    world.take_events();
    world.set_limits(Limits {
        pending_events: 3,
        ..Limits::default()
    });

    for _ in 0..3 {
        world.apply(&pay_one(&toy)).unwrap();
    }
    assert_refused(
        &mut world,
        pay_one(&toy),
        stopped_at(Resource::PendingEvents, 3, 3),
    );

    assert_eq!(world.take_events().len(), 3);
    world.apply(&pay_one(&toy)).unwrap();
}

// ----- How much one call may do ----------------------------------------------

#[test]
fn advancing_hands_control_back_after_its_budget_and_loses_nothing() {
    let (mut free, _) = working_world();
    let mut free_events: Vec<Event> = Vec::new();
    assert_eq!(free.advance(day(100), &mut free_events), Ok(100));

    let (mut world, _) = working_world();
    world.set_limits(Limits {
        wakes_per_advance: 7,
        ..Limits::default()
    });
    let mut events: Vec<Event> = Vec::new();
    let mut stops = 0u64;
    let ran_last = loop {
        match world.advance(day(100), &mut events) {
            Ok(ran) => break ran,
            Err(error) => {
                assert_eq!(error, stopped_at(Resource::WakesPerAdvance, 7, 7));
                stops += 1;
                // Stopped means stopped at a finished instant, with a world
                // that is whole and that commands may safely be given to.
                assert_eq!(world.now(), day(stops * 7));
                world.check().unwrap();
            }
        }
    };

    assert_eq!(stops, 14, "98 of the 100 wakes, seven at a time");
    assert_eq!(ran_last, 2);
    assert_eq!(world.now(), day(100));
    assert_eq!(events, free_events, "the same history, in slices");
    assert_eq!(world.digest().unwrap(), free.digest().unwrap());
}

#[test]
fn a_stop_never_splits_what_happens_at_one_instant() {
    let (mut b, toy) = toy_builder();
    let second_pit = b
        .serial(toy.north, Holder::Place(toy.mine), toy.pit, Grade(2))
        .unwrap();
    let mut world = b.build().unwrap();
    for facility in [toy.north_pit, second_pit] {
        world
            .apply(&by(
                toy.north,
                Action::StartJob {
                    facility,
                    recipe: toy.dig,
                    repeat: Repeat::WhileSupplied,
                },
            ))
            .unwrap();
    }
    world.take_events();
    world.set_limits(Limits {
        wakes_per_advance: 1,
        ..Limits::default()
    });

    // Two runs end at each day's end. A budget of one cannot be met
    // exactly, and the world must not stop with only one of them finished.
    for n in 1..=5u64 {
        let stop = world.advance_to(day(10));
        assert_eq!(stop, Err(stopped_at(Resource::WakesPerAdvance, 2, 1)));
        assert_eq!(world.now(), day(n));
        let dug: u64 = world
            .things()
            .piles(Holder::Place(toy.mine), toy.north, toy.ore)
            .filter(|pile| pile.origin == Origin::Extracted { deposit: toy.seam })
            .map(|pile| pile.quantity())
            .sum();
        assert_eq!(dug, 60 * n, "both pits' ore for the day, or neither's");
        world.check().unwrap();
    }
}

#[test]
fn a_world_that_outgrows_a_limit_stops_and_goes_on_once_allowed() {
    let (mut world, toy) = working_world();
    let things = world.count(Resource::Things);
    let tight = Limits {
        things,
        ..Limits::default()
    };
    world.set_limits(tight);

    // The first day's ore is a new pile, which takes the world one record
    // over. The day that did it is allowed to finish; the next one is not
    // started.
    assert_eq!(
        world.advance_to(day(5)),
        Err(stopped_at(Resource::Things, things + 1, things))
    );
    assert_eq!(world.now(), day(1));
    world.check().unwrap();
    // Asking again changes nothing: it is still over.
    let before = world.digest().unwrap();
    assert!(world.advance_to(day(5)).is_err());
    assert_eq!(world.digest().unwrap(), before);
    // A stopped world still takes commands that do not grow it.
    world.apply(&pay_one(&toy)).unwrap();

    // Allowed to, it carries on. Compare against a world that made the same
    // payment on the same day and was never limited.
    let (mut twin, _) = working_world();
    twin.advance_to(day(1)).unwrap();
    twin.apply(&pay_one(&toy)).unwrap();
    twin.advance_to(day(5)).unwrap();

    world.set_limits(Limits::default());
    world.advance_to(day(5)).unwrap();
    assert_eq!(world.digest().unwrap(), twin.digest().unwrap());
}

// ----- How large a save may be ----------------------------------------------

#[test]
fn a_snapshot_larger_than_allowed_is_refused_before_it_is_built() {
    let (mut world, _) = working_world();
    let size = world.snapshot().unwrap().bytes.len() as u64;

    world.set_limits(Limits {
        snapshot_bytes: size - 1,
        ..Limits::default()
    });
    assert_eq!(
        world.snapshot().map(|snapshot| snapshot.bytes.len()),
        Err(stopped_at(Resource::SnapshotBytes, size, size - 1))
    );

    // Exactly at the limit is allowed, and a session reports the refusal
    // rather than saving.
    world.set_limits(Limits {
        snapshot_bytes: size,
        ..Limits::default()
    });
    let mut session = Session::begin(world, MemoryStore::default()).unwrap();
    // Ten days on there is a pile of ore that was not there before, so
    // the same world no longer fits.
    session.advance(day(10)).unwrap();
    match session.checkpoint() {
        Err(SessionError::Sim(SimError::LimitReached { what, .. })) => {
            assert_eq!(what, Resource::SnapshotBytes)
        }
        other => panic!("expected the checkpoint to be refused, got {other:?}"),
    }
    assert_eq!(session.store().snapshots().len(), 1);
}

#[test]
fn a_save_too_big_for_this_machine_is_refused_on_the_way_in() {
    let (mut world, _) = working_world();
    world.advance_to(day(3)).unwrap();
    let snapshot = world.snapshot().unwrap();
    let size = snapshot.bytes.len() as u64;

    let small_file = Limits {
        snapshot_bytes: size - 1,
        ..Limits::default()
    };
    assert_eq!(
        World::restore_within(&snapshot, small_file).map(|world| world.now()),
        Err(stopped_at(Resource::SnapshotBytes, size, size - 1))
    );

    let things = world.count(Resource::Things);
    let small_world = Limits {
        things: things - 1,
        ..Limits::default()
    };
    assert_eq!(
        World::restore_within(&snapshot, small_world).map(|world| world.now()),
        Err(stopped_at(Resource::Things, things, things - 1))
    );

    // With room, it loads and takes on the limits it was given.
    let roomy = Limits {
        things: things + 10,
        ..Limits::default()
    };
    let back = World::restore_within(&snapshot, roomy).unwrap();
    assert_eq!(back.limits(), roomy);
    assert_eq!(back.digest().unwrap(), world.digest().unwrap());
}

#[test]
fn limits_belong_to_the_machine_and_not_to_the_world() {
    let (mut tight, _) = working_world();
    let (mut loose, _) = working_world();
    tight.set_limits(Limits {
        wakes_per_advance: 1_000,
        things: 50,
        ..Limits::default()
    });
    loose.set_limits(Limits::unlimited());
    tight.advance_to(day(30)).unwrap();
    loose.advance_to(day(30)).unwrap();

    // Same state, same fingerprint, same bytes on disk.
    assert_eq!(tight.digest().unwrap(), loose.digest().unwrap());
    assert_eq!(
        tight.snapshot().unwrap().bytes,
        loose.snapshot().unwrap().bytes
    );
    // A save does not carry the limits of the machine that made it.
    let moved = World::restore(&tight.snapshot().unwrap()).unwrap();
    assert_eq!(moved.limits(), Limits::default());
}

#[test]
fn limits_are_plain_data_with_safe_defaults() {
    // A scenario file names only the limits it wants to change.
    let limits: Limits = serde_json::from_str(r#"{ "things": 5000 }"#).unwrap();
    assert_eq!(
        limits,
        Limits {
            things: 5_000,
            ..Limits::default()
        }
    );
    let keep: Keep = serde_json::from_str(r#"{ "events": 10 }"#).unwrap();
    assert_eq!(
        keep,
        Keep {
            events: 10,
            ..Keep::default()
        }
    );

    // The message a person sees says what ran out and what to do about it.
    let message = stopped_at(Resource::Things, 1_000_001, 1_000_000).to_string();
    assert_eq!(
        message,
        "stopped at a safety limit: 1000001 things, and the limit is 1000000. \
         Nothing is lost; raise the limit or make the world smaller to go on"
    );
    let pause = stopped_at(Resource::WakesPerAdvance, 250_000, 250_000).to_string();
    assert!(pause.ends_with("Nothing is lost; advance again to carry on"));
}

// ----- How much history is kept ------------------------------------------------

#[test]
fn the_memory_store_keeps_recent_events_and_lets_the_oldest_go() {
    let (world, _) = working_world();
    let keep = Keep {
        events: 100,
        ..Keep::default()
    };
    let mut session = Session::begin(world, MemoryStore::keeping(keep)).unwrap();
    // Run in stretches, as a host would, so events arrive in many batches.
    for n in 1..=30u64 {
        session.advance(day(n * 10)).unwrap();
    }

    let emitted = session.world().events_emitted();
    assert!(emitted >= 300, "one extraction a day for 300 days");
    let kept = session.store().events();
    assert!(
        (100..=125).contains(&kept.len()),
        "kept {} events",
        kept.len()
    );
    // What is kept is the unbroken tail of the history.
    assert_eq!(kept.last().unwrap().seq, emitted - 1);
    for pair in kept.windows(2) {
        assert_eq!(pair[1].seq, pair[0].seq + 1);
    }
}

#[test]
fn the_memory_store_lets_old_snapshots_go_and_says_so_when_asked_for_them() {
    let (world, _) = working_world();
    let one = world.snapshot().unwrap().bytes.len();
    let keep = Keep {
        // Room for two snapshots and a bit, never three.
        snapshot_bytes: one * 5 / 2,
        ..Keep::default()
    };
    let mut session = Session::begin(world, MemoryStore::keeping(keep)).unwrap();
    let mut marks: Vec<(Moment, u64)> = Vec::new();
    for n in 1..=6u64 {
        session.advance(day(n * 10)).unwrap();
        session.checkpoint().unwrap();
        marks.push((session.world().moment(), session.world().digest().unwrap()));
    }

    let kept = session.store().snapshots();
    assert_eq!(kept.len(), 2);
    assert_eq!(kept[0].at, day(50));
    assert_eq!(kept[1].at, day(60));

    // Day 20 is further back than anything kept reaches.
    match session.rewind(marks[1].0) {
        Err(SessionError::Sim(SimError::HistoryGone(at))) => assert_eq!(at, day(20)),
        other => panic!("expected the rewind to be refused, got {other:?}"),
    }
    // The refusal left the session where it was.
    assert_eq!(session.world().digest().unwrap(), marks[5].1);

    // Day 55 is within reach: back to the day 50 snapshot and forward.
    session.rewind(Moment::end_of(day(55))).unwrap();
    assert_eq!(session.world().now(), day(55));
    session.rewind(marks[4].0).unwrap();
    assert_eq!(session.world().digest().unwrap(), marks[4].1);
    session.world().check().unwrap();
}

#[test]
fn a_session_that_never_checkpoints_loses_rewinding_and_not_its_memory() {
    let (world, toy) = working_world();
    let keep = Keep {
        commands: 8,
        ..Keep::default()
    };
    let mut session = Session::begin(world, MemoryStore::keeping(keep)).unwrap();
    let start = session.world().moment();
    for n in 1..=40u64 {
        session.advance(day(n)).unwrap();
        session.apply(pay_one(&toy)).unwrap();
    }

    assert!(session.store().commands().len() <= 10);
    assert!(
        session.store().snapshots().is_empty(),
        "the opening snapshot is no use without the commands that followed it"
    );
    match session.rewind(start) {
        Err(SessionError::Sim(SimError::HistoryGone(_))) => {}
        other => panic!("expected the rewind to be refused, got {other:?}"),
    }
    assert_eq!(session.world().now(), day(40));

    // One checkpoint and rewinding works again from there on.
    session.checkpoint().unwrap();
    let mark = session.world().moment();
    let digest = session.world().digest().unwrap();
    session.advance(day(45)).unwrap();
    session.apply(pay_one(&toy)).unwrap();
    session.rewind(mark).unwrap();
    assert_eq!(session.world().digest().unwrap(), digest);
}

#[test]
fn rewinding_works_through_the_work_budget_and_keeps_the_limits() {
    let (mut world, toy) = working_world();
    let limits = Limits {
        wakes_per_advance: 5,
        ..Limits::default()
    };
    world.set_limits(limits);
    let mut session = Session::begin(world, MemoryStore::default()).unwrap();

    // A host with a small budget advances in slices.
    let reach = |session: &mut Session<MemoryStore>, until: SimTime| loop {
        match session.advance(until) {
            Ok(_) => break,
            Err(SessionError::Sim(SimError::LimitReached {
                what: Resource::WakesPerAdvance,
                ..
            })) => continue,
            Err(other) => panic!("unexpected stop: {other:?}"),
        }
    };
    reach(&mut session, day(60));
    session.apply(pay_one(&toy)).unwrap();
    let mark = session.world().moment();
    let digest = session.world().digest().unwrap();
    reach(&mut session, day(90));

    // Sixty days of replay is twelve budgets' worth; the rewind sees it
    // through instead of giving up at the first.
    session.rewind(mark).unwrap();
    assert_eq!(session.world().digest().unwrap(), digest);
    assert_eq!(session.world().limits(), limits);
}
