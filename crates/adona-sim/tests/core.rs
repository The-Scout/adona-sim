//! The core's promises, proven on a small made-up world.
//!
//! Nothing here touches a disk: every world, snapshot and store in these
//! tests lives in memory.

mod common;

use adona_sim::catalog::{CommoditySpec, Grade, GradeRule, Input, Mass, Output, RecipeSpec};
use adona_sim::check::Rule;
use adona_sim::deposits::DepositSpec;
use adona_sim::events::{Ending, Event, EventKind};
use adona_sim::ids::*;
use adona_sim::industry::{JobEnd, Repeat, Shortage};
use adona_sim::ledger::Money;
use adona_sim::snapshot::Snapshot;
use adona_sim::storage::{MemoryStore, Moment, Session, SessionError};
use adona_sim::things::{Body, Holder, Origin};
use adona_sim::time::{Calendar, SimTime, Span};
use adona_sim::{Action, SimError, World, WorldBuilder};
use common::*;

// ----- Money ---------------------------------------------------------------

#[test]
fn money_only_ever_moves_between_accounts() {
    let (mut world, toy) = toy_world();
    let supply = total_money(&world);

    world
        .apply(&by(
            toy.north,
            Action::Pay {
                to: toy.south,
                amount: Money(4_000),
            },
        ))
        .unwrap();
    assert_eq!(world.funds(toy.north).unwrap(), Money(6_000));
    assert_eq!(world.funds(toy.south).unwrap(), Money(6_500));
    assert_eq!(total_money(&world), supply);
    world.check().unwrap();
}

#[test]
fn nobody_can_spend_what_they_do_not_have() {
    let (mut world, toy) = toy_world();
    let treasury = world.actor(toy.south).unwrap().treasury;

    assert_refused(
        &mut world,
        by(
            toy.south,
            Action::Pay {
                to: toy.north,
                amount: Money(2_501),
            },
        ),
        SimError::InsufficientFunds {
            account: treasury,
            wanted: Money(2_501),
            available: Money(2_500),
        },
    );
    for pointless in [Money(0), Money(-5)] {
        assert_refused(
            &mut world,
            by(
                toy.south,
                Action::Pay {
                    to: toy.north,
                    amount: pointless,
                },
            ),
            SimError::NothingToDo,
        );
    }
    assert_refused(
        &mut world,
        by(
            toy.south,
            Action::Pay {
                to: toy.south,
                amount: Money(10),
            },
        ),
        SimError::NothingToDo,
    );
}

// ----- Things ---------------------------------------------------------------

#[test]
fn identical_goods_in_the_same_hands_are_one_pile() {
    let (mut builder, toy) = toy_builder();
    let at_mine = Holder::Place(toy.mine);

    let again = builder
        .bulk(toy.north, at_mine, toy.ore, Grade(2), 500)
        .unwrap();
    assert_eq!(
        again, toy.north_ore,
        "the same goods should join the pile already there"
    );

    let finer = builder
        .bulk(toy.north, at_mine, toy.ore, Grade(3), 500)
        .unwrap();
    assert_ne!(finer, toy.north_ore, "a different grade is different goods");

    let world = builder.build().unwrap();
    assert_eq!(world.things().get(toy.north_ore).unwrap().quantity(), 3_500);
    assert_eq!(world.things().quantity(at_mine, toy.north, toy.ore), 4_000);
    assert_eq!(world.things().piles(at_mine, toy.north, toy.ore).count(), 2);
}

#[test]
fn giving_part_of_a_pile_splits_it_and_giving_it_back_merges_it() {
    let (mut world, toy) = toy_world();
    let at_mine = Holder::Place(toy.mine);

    let given = thing_of(
        world
            .apply(&by(
                toy.north,
                Action::Give {
                    thing: toy.north_ore,
                    quantity: Some(1_200),
                    to: toy.south,
                },
            ))
            .unwrap(),
    );
    assert_ne!(given, toy.north_ore);
    assert_eq!(world.things().get(toy.north_ore).unwrap().quantity(), 1_800);
    let record = world.things().get(given).unwrap();
    assert_eq!(
        (record.owner, record.holder, record.quantity()),
        (toy.south, at_mine, 1_200)
    );
    assert_eq!(
        record.origin,
        Origin::Seeded,
        "changing hands must not rewrite where goods came from"
    );
    world.check().unwrap();

    // A second gift of the same goods joins South's pile rather than adding
    // another record.
    let more = thing_of(
        world
            .apply(&by(
                toy.north,
                Action::Give {
                    thing: toy.north_ore,
                    quantity: Some(300),
                    to: toy.south,
                },
            ))
            .unwrap(),
    );
    assert_eq!(more, given);
    assert_eq!(world.things().get(given).unwrap().quantity(), 1_500);

    // Giving it all back merges into North's pile and ends South's record.
    world.take_events();
    let back = thing_of(
        world
            .apply(&by(
                toy.south,
                Action::Give {
                    thing: given,
                    quantity: None,
                    to: toy.north,
                },
            ))
            .unwrap(),
    );
    assert_eq!(back, toy.north_ore);
    assert_eq!(world.things().get(toy.north_ore).unwrap().quantity(), 3_000);
    assert_eq!(
        world.things().get(given),
        Err(SimError::UnknownThing(given))
    );
    let retired = world
        .take_events()
        .into_iter()
        .find_map(|event| match event.kind {
            EventKind::ThingRetired { thing, cause } => Some((thing, cause)),
            _ => None,
        });
    let (record, cause) = retired.expect("the merged record should leave as an event");
    assert_eq!((record.id, record.quantity()), (given, 1_500));
    assert_eq!(
        cause,
        Ending::Joined {
            pile: toy.north_ore
        }
    );
    world.check().unwrap();
}

#[test]
fn a_pile_cannot_give_more_than_it_holds() {
    let (mut world, toy) = toy_world();
    assert_refused(
        &mut world,
        by(
            toy.north,
            Action::Give {
                thing: toy.north_ore,
                quantity: Some(3_001),
                to: toy.south,
            },
        ),
        SimError::InsufficientQuantity {
            thing: toy.north_ore,
            wanted: 3_001,
            available: 3_000,
        },
    );
    assert_refused(
        &mut world,
        by(
            toy.north,
            Action::Give {
                thing: toy.north_ore,
                quantity: Some(0),
                to: toy.south,
            },
        ),
        SimError::NothingToDo,
    );
    assert_refused(
        &mut world,
        by(
            toy.north,
            Action::Give {
                thing: toy.north_gun,
                quantity: Some(1),
                to: toy.south,
            },
        ),
        SimError::NotBulk(toy.north_gun),
    );
}

#[test]
fn only_the_owner_can_dispose_of_a_thing() {
    let (mut world, toy) = toy_world();
    for action in [
        Action::Give {
            thing: toy.north_ore,
            quantity: None,
            to: toy.south,
        },
        Action::Destroy {
            thing: toy.north_ore,
            quantity: None,
        },
        Action::Stow {
            thing: toy.north_ore,
            quantity: Some(10),
            into: toy.north_truck,
        },
        Action::Fit {
            part: toy.north_barrel,
            host: toy.north_gun,
            slot: 0,
        },
    ] {
        let thing = match action {
            Action::Give { thing, .. }
            | Action::Destroy { thing, .. }
            | Action::Stow { thing, .. } => thing,
            Action::Fit { part, .. } => part,
            _ => unreachable!(),
        };
        assert_refused(
            &mut world,
            by(toy.south, action),
            SimError::NotOwner {
                actor: toy.south,
                thing,
            },
        );
    }
}

#[test]
fn parts_go_only_where_the_design_says_they_fit() {
    let (mut world, toy) = toy_world();
    let gun = toy.north_gun;
    let barrel = toy.north_barrel;

    assert_refused(
        &mut world,
        by(
            toy.north,
            Action::Fit {
                part: barrel,
                host: gun,
                slot: 1,
            },
        ),
        SimError::SlotRejects {
            host: gun,
            slot: 1,
            design: toy.barrel,
        },
    );
    assert_refused(
        &mut world,
        by(
            toy.north,
            Action::Fit {
                part: barrel,
                host: gun,
                slot: 2,
            },
        ),
        SimError::NoSuchSlot { host: gun, slot: 2 },
    );
    assert_refused(
        &mut world,
        by(
            toy.north,
            Action::Fit {
                part: toy.north_ore,
                host: gun,
                slot: 0,
            },
        ),
        SimError::InvalidDefinition("a pile cannot be fitted to a slot"),
    );

    world
        .apply(&by(
            toy.north,
            Action::Fit {
                part: barrel,
                host: gun,
                slot: 0,
            },
        ))
        .unwrap();
    assert_eq!(
        world.things().in_slot(gun, 0).map(|part| part.id),
        Some(barrel)
    );
    assert_eq!(
        world.mass_of(gun).unwrap(),
        Mass(10_000),
        "a gun weighs itself plus its barrel"
    );
    world.check().unwrap();

    // A thing cannot be fitted to itself, and the slot is taken now.
    assert_refused(
        &mut world,
        by(
            toy.north,
            Action::Fit {
                part: gun,
                host: gun,
                slot: 0,
            },
        ),
        SimError::WouldContainItself(gun),
    );
    let spare = {
        let (mut builder, toy) = toy_builder();
        let spare = builder
            .serial(toy.north, Holder::Place(toy.mine), toy.barrel, Grade(2))
            .unwrap();
        let mut world = builder.build().unwrap();
        world
            .apply(&by(
                toy.north,
                Action::Fit {
                    part: toy.north_barrel,
                    host: toy.north_gun,
                    slot: 0,
                },
            ))
            .unwrap();
        (world, toy, spare)
    };
    let (mut world, toy, spare) = spare;
    assert_refused(
        &mut world,
        by(
            toy.north,
            Action::Fit {
                part: spare,
                host: toy.north_gun,
                slot: 0,
            },
        ),
        SimError::SlotOccupied {
            host: toy.north_gun,
            slot: 0,
        },
    );
}

#[test]
fn a_fitted_part_follows_its_host_until_it_is_removed() {
    let (mut world, toy) = toy_world();
    let (gun, barrel) = (toy.north_gun, toy.north_barrel);
    world
        .apply(&by(
            toy.north,
            Action::Fit {
                part: barrel,
                host: gun,
                slot: 0,
            },
        ))
        .unwrap();

    // A part on a host cannot be sold or destroyed out from under it.
    assert_refused(
        &mut world,
        by(
            toy.north,
            Action::Give {
                thing: barrel,
                quantity: None,
                to: toy.south,
            },
        ),
        SimError::Fitted(barrel),
    );
    assert_refused(
        &mut world,
        by(
            toy.north,
            Action::Destroy {
                thing: barrel,
                quantity: None,
            },
        ),
        SimError::Fitted(barrel),
    );
    // Nor can the host be destroyed while it still holds the part.
    assert_refused(
        &mut world,
        by(
            toy.north,
            Action::Destroy {
                thing: gun,
                quantity: None,
            },
        ),
        SimError::NotEmpty(gun),
    );

    // Giving the gun gives the barrel with it.
    world
        .apply(&by(
            toy.north,
            Action::Give {
                thing: gun,
                quantity: None,
                to: toy.south,
            },
        ))
        .unwrap();
    assert_eq!(world.things().get(barrel).unwrap().owner, toy.south);
    world.check().unwrap();

    // The new owner can take it off; it lands where the gun is.
    assert_refused(
        &mut world,
        by(toy.north, Action::Unfit { part: barrel }),
        SimError::NotOwner {
            actor: toy.north,
            thing: barrel,
        },
    );
    world
        .apply(&by(toy.south, Action::Unfit { part: barrel }))
        .unwrap();
    assert_eq!(
        world.things().get(barrel).unwrap().holder,
        Holder::Place(toy.mine)
    );
    assert!(world.things().in_slot(gun, 0).is_none());
    assert_refused(
        &mut world,
        by(toy.south, Action::Unfit { part: barrel }),
        SimError::NotHeldByThing(barrel),
    );
    world.check().unwrap();
}

#[test]
fn cargo_needs_a_container_with_room() {
    let (mut world, toy) = toy_world();
    let truck = toy.north_truck;
    let at_mine = Holder::Place(toy.mine);

    // Five tonnes of capacity at a kilogram a unit: 3,000 fit.
    let loaded = thing_of(
        world
            .apply(&by(
                toy.north,
                Action::Stow {
                    thing: toy.north_ore,
                    quantity: None,
                    into: truck,
                },
            ))
            .unwrap(),
    );
    assert_eq!(
        loaded, toy.north_ore,
        "moving a whole pile keeps its record"
    );
    assert_eq!(world.load_of(truck).unwrap(), Mass(3_000_000));
    assert_eq!(world.mass_of(truck).unwrap(), Mass(11_000_000));
    assert_eq!(world.things().site(Holder::Inside(truck)).unwrap(), at_mine);
    world.check().unwrap();

    // The gun (6 kg) still fits; then nothing over the limit does.
    world
        .apply(&by(
            toy.north,
            Action::Stow {
                thing: toy.north_gun,
                quantity: None,
                into: truck,
            },
        ))
        .unwrap();
    world
        .apply(&by(
            toy.north,
            Action::Unstow {
                thing: toy.north_ore,
                quantity: Some(1_000),
            },
        ))
        .unwrap();
    assert_eq!(world.things().quantity(at_mine, toy.north, toy.ore), 1_000);
    assert_eq!(
        world
            .things()
            .quantity(Holder::Inside(truck), toy.north, toy.ore),
        2_000
    );
    world.check().unwrap();

    let on_ground = world
        .things()
        .piles(at_mine, toy.north, toy.ore)
        .next()
        .unwrap()
        .id;
    world
        .apply(&by(
            toy.north,
            Action::Stow {
                thing: on_ground,
                quantity: None,
                into: truck,
            },
        ))
        .unwrap();
    assert_eq!(world.things().get(toy.north_ore).unwrap().quantity(), 3_000);

    // A second truck's worth of ore does not fit.
    let mut world_with_more = {
        let (mut builder, toy) = toy_builder();
        builder
            .bulk(toy.north, Holder::Place(toy.mine), toy.ore, Grade(2), 5_000)
            .unwrap();
        (builder.build().unwrap(), toy)
    };
    let (ref mut bigger, ref toy2) = world_with_more;
    assert_refused(
        bigger,
        by(
            toy2.north,
            Action::Stow {
                thing: toy2.north_ore,
                quantity: None,
                into: toy2.north_truck,
            },
        ),
        SimError::OverCapacity {
            container: toy2.north_truck,
        },
    );
    bigger
        .apply(&by(
            toy2.north,
            Action::Stow {
                thing: toy2.north_ore,
                quantity: Some(5_000),
                into: toy2.north_truck,
            },
        ))
        .unwrap();
    assert_refused(
        bigger,
        by(
            toy2.north,
            Action::Stow {
                thing: toy2.north_ore,
                quantity: Some(1),
                into: toy2.north_truck,
            },
        ),
        SimError::OverCapacity {
            container: toy2.north_truck,
        },
    );
}

#[test]
fn things_cannot_be_stowed_in_what_cannot_hold_them() {
    let (mut world, toy) = toy_world();
    assert_refused(
        &mut world,
        by(
            toy.north,
            Action::Stow {
                thing: toy.north_barrel,
                quantity: None,
                into: toy.north_gun,
            },
        ),
        SimError::NotAContainer(toy.north_gun),
    );
    assert_refused(
        &mut world,
        by(
            toy.north,
            Action::Stow {
                thing: toy.north_gun,
                quantity: None,
                into: toy.north_ore,
            },
        ),
        SimError::NotAContainer(toy.north_ore),
    );
    assert_refused(
        &mut world,
        by(
            toy.north,
            Action::Stow {
                thing: toy.north_truck,
                quantity: None,
                into: toy.north_truck,
            },
        ),
        SimError::WouldContainItself(toy.north_truck),
    );
    assert_refused(
        &mut world,
        by(
            toy.north,
            Action::Unstow {
                thing: toy.north_gun,
                quantity: None,
            },
        ),
        SimError::NotHeldByThing(toy.north_gun),
    );
}

#[test]
fn loading_needs_the_cargo_and_the_container_in_the_same_place() {
    let (mut builder, toy) = toy_builder();
    let far_truck = builder
        .serial(toy.north, Holder::Place(toy.town), toy.truck, Grade(2))
        .unwrap();
    let far_gun = builder
        .serial(toy.north, Holder::Place(toy.town), toy.gun, Grade(2))
        .unwrap();
    let mut world = builder.build().unwrap();

    assert_refused(
        &mut world,
        by(
            toy.north,
            Action::Stow {
                thing: toy.north_ore,
                quantity: Some(10),
                into: far_truck,
            },
        ),
        SimError::NotTogether,
    );
    assert_refused(
        &mut world,
        by(
            toy.north,
            Action::Fit {
                part: toy.north_barrel,
                host: far_gun,
                slot: 0,
            },
        ),
        SimError::NotTogether,
    );
}

#[test]
fn cargo_can_belong_to_someone_other_than_the_carrier() {
    let (mut world, toy) = toy_world();
    let truck = toy.north_truck;
    world
        .apply(&by(
            toy.north,
            Action::Stow {
                thing: toy.north_ore,
                quantity: Some(500),
                into: truck,
            },
        ))
        .unwrap();
    let cargo = world.things().at(Holder::Inside(truck)).next().unwrap().id;

    // Sold while aboard: ownership changes, location does not.
    world
        .apply(&by(
            toy.north,
            Action::Give {
                thing: cargo,
                quantity: None,
                to: toy.south,
            },
        ))
        .unwrap();
    let record = world.things().get(cargo).unwrap();
    assert_eq!(
        (record.owner, record.holder),
        (toy.south, Holder::Inside(truck))
    );
    world.check().unwrap();

    // Either the cargo's owner or the truck's owner may unload it, and it
    // stays the cargo owner's property on the ground.
    world
        .apply(&by(
            toy.north,
            Action::Unstow {
                thing: cargo,
                quantity: Some(200),
            },
        ))
        .unwrap();
    world
        .apply(&by(
            toy.south,
            Action::Unstow {
                thing: cargo,
                quantity: None,
            },
        ))
        .unwrap();
    assert_eq!(
        world
            .things()
            .quantity(Holder::Place(toy.mine), toy.south, toy.ore),
        500
    );
    assert_eq!(world.load_of(truck).unwrap(), Mass::ZERO);
    world.check().unwrap();
}

#[test]
fn destroyed_goods_leave_play_and_leave_a_record() {
    let (mut world, toy) = toy_world();
    world.take_events();

    world
        .apply(&by(
            toy.north,
            Action::Destroy {
                thing: toy.north_ore,
                quantity: Some(1_000),
            },
        ))
        .unwrap();
    assert_eq!(world.things().get(toy.north_ore).unwrap().quantity(), 2_000);
    world
        .apply(&by(
            toy.north,
            Action::Destroy {
                thing: toy.north_ore,
                quantity: None,
            },
        ))
        .unwrap();
    assert_eq!(
        world.things().get(toy.north_ore),
        Err(SimError::UnknownThing(toy.north_ore))
    );
    world.check().unwrap();

    let kinds: Vec<EventKind> = world
        .take_events()
        .into_iter()
        .map(|event| event.kind)
        .collect();
    assert!(matches!(
        kinds[0],
        EventKind::PileReduced { thing, quantity: 1_000, cause: Ending::Destroyed } if thing == toy.north_ore
    ));
    match &kinds[1] {
        EventKind::ThingRetired {
            thing,
            cause: Ending::Destroyed,
        } => {
            assert_eq!(thing.id, toy.north_ore);
            assert_eq!(
                thing.quantity(),
                2_000,
                "the record leaves as it was at the end"
            );
        }
        other => panic!("expected the pile's retirement, got {other:?}"),
    }
}

#[test]
fn a_build_that_breaks_the_rules_is_refused() {
    let (mut builder, toy) = toy_builder();
    // A barrel may start fitted to a gun, but not to a slot that takes stocks.
    builder
        .serial(
            toy.north,
            Holder::Fitted {
                host: toy.north_gun,
                slot: 0,
            },
            toy.barrel,
            Grade(1),
        )
        .unwrap();
    assert_eq!(
        builder.serial(
            toy.north,
            Holder::Fitted {
                host: toy.north_gun,
                slot: 1
            },
            toy.barrel,
            Grade(1)
        ),
        Err(SimError::SlotRejects {
            host: toy.north_gun,
            slot: 1,
            design: toy.barrel
        })
    );
    assert_eq!(
        builder.serial(
            toy.north,
            Holder::Fitted {
                host: toy.north_gun,
                slot: 0
            },
            toy.barrel,
            Grade(1)
        ),
        Err(SimError::SlotOccupied {
            host: toy.north_gun,
            slot: 0
        })
    );
    // Parts belong to the owner of what they are fitted to.
    assert_eq!(
        builder.serial(
            toy.south,
            Holder::Fitted {
                host: toy.north_gun,
                slot: 1
            },
            toy.stock,
            Grade(1)
        ),
        Err(SimError::NotOwner {
            actor: toy.south,
            thing: toy.north_gun
        })
    );
    assert_eq!(
        builder.commodity(CommoditySpec {
            key: "ore".into(),
            name: "Other Ore".into(),
            unit: "kg".into(),
            unit_mass: Mass(1),
            tags: tags(&[]),
        }),
        Err(SimError::DuplicateKey("ore".into()))
    );
    builder.build().unwrap();
}

// ----- Time, the agenda and extraction ----------------------------------------

#[test]
fn a_deposit_gives_up_exactly_what_is_dug_and_no_more() {
    let (mut world, toy) = toy_world();
    let at_mine = Holder::Place(toy.mine);
    let job = job_of(world.apply(&dig_order(&toy)).unwrap());
    // The pit has one line, and it is taken.
    assert_refused(
        &mut world,
        dig_order(&toy),
        SimError::NoCapacity {
            facility: toy.north_pit,
            method: toy.digging,
        },
    );

    // A run takes what it needs from the ground when it starts, and what
    // it makes comes up when it ends.
    assert_eq!(world.deposit(toy.seam).unwrap().remaining, 10_000 - 30);
    world.advance_to(SimTime(DAY - 1)).unwrap();
    assert_eq!(
        world.things().quantity(at_mine, toy.north, toy.ore),
        3_000,
        "only the ore North started with"
    );

    world.advance_to(SimTime(10 * DAY)).unwrap();
    assert_eq!(world.deposit(toy.seam).unwrap().remaining, 10_000 - 330);
    let mined: Vec<_> = world
        .things()
        .piles(at_mine, toy.north, toy.ore)
        .filter(|pile| pile.origin == Origin::Extracted { deposit: toy.seam })
        .collect();
    assert_eq!(
        mined.len(),
        1,
        "ten days of work should be one pile, not ten"
    );
    assert_eq!(
        mined[0].body,
        Body::Bulk {
            commodity: toy.ore,
            quantity: 300,
            grade: Grade(2)
        }
    );
    world.check().unwrap();

    // 10,000 at 30 a run is 333 runs, with 10 left that no run can use.
    let mut events: Vec<Event> = Vec::new();
    world
        .advance(SimTime(2 * YEAR_DAYS * DAY), &mut events)
        .unwrap();
    assert_eq!(world.deposit(toy.seam).unwrap().remaining, 10);
    assert_eq!(
        world
            .things()
            .get(mined_id(&world, &toy))
            .unwrap()
            .quantity(),
        9_990
    );
    assert!(
        world.agenda().is_empty(),
        "a job that cannot go on must not keep waking"
    );
    assert!(
        world.job(job).is_err(),
        "and it does not linger as a record"
    );
    let last = events.iter().rev().find_map(|event| match event.kind {
        EventKind::Made { quantity, .. } => Some((event.at, quantity)),
        _ => None,
    });
    assert_eq!(last, Some((SimTime(333 * DAY), 30)));
    assert_eq!(
        events.last().map(|event| &event.kind),
        Some(&EventKind::JobEnded {
            job,
            facility: toy.north_pit,
            why: JobEnd::Stalled(Shortage::Ground { input: 0 }),
        })
    );
    world.check().unwrap();

    assert_refused(
        &mut world,
        dig_order(&toy),
        SimError::CannotRun {
            recipe: toy.dig,
            shortage: Shortage::Ground { input: 0 },
        },
    );
}

fn mined_id(world: &World, toy: &Toy) -> ThingId {
    world
        .things()
        .piles(Holder::Place(toy.mine), toy.north, toy.ore)
        .find(|pile| pile.origin == Origin::Extracted { deposit: toy.seam })
        .expect("ore from the seam should be at the mine")
        .id
}

#[test]
fn only_whoever_controls_a_place_may_dig_there() {
    let (mut b, toy) = toy_builder();
    // South has a pit of its own standing on North's ground.
    let south_pit = b
        .serial(toy.south, Holder::Place(toy.mine), toy.pit, Grade(1))
        .unwrap();
    let mut world = b.build().unwrap();
    let south_digs = by(
        toy.south,
        Action::StartJob {
            facility: south_pit,
            recipe: toy.dig,
            repeat: Repeat::WhileSupplied,
        },
    );
    assert_refused(
        &mut world,
        south_digs,
        SimError::NotController {
            actor: toy.south,
            place: toy.mine,
        },
    );
    // Nor can South give orders to North's pit, or to North's job.
    assert_refused(
        &mut world,
        by(
            toy.south,
            Action::StartJob {
                facility: toy.north_pit,
                recipe: toy.dig,
                repeat: Repeat::Times(1),
            },
        ),
        SimError::NotOwner {
            actor: toy.south,
            thing: toy.north_pit,
        },
    );
    let job = job_of(world.apply(&dig_order(&toy)).unwrap());
    assert_refused(
        &mut world,
        by(toy.south, Action::StopJob { job }),
        SimError::NotYourJob {
            actor: toy.south,
            job,
        },
    );

    // A stopped job finishes the run it has paid for and starts no other.
    world.advance_to(SimTime(3 * DAY)).unwrap();
    world
        .apply(&by(toy.north, Action::StopJob { job }))
        .unwrap();
    assert_refused(
        &mut world,
        by(toy.north, Action::StopJob { job }),
        SimError::NothingToDo,
    );
    assert_eq!(world.advance_to(SimTime(30 * DAY)).unwrap(), 1);
    assert!(world.agenda().is_empty());
    assert_eq!(world.deposit(toy.seam).unwrap().remaining, 10_000 - 120);
    assert_eq!(
        world
            .things()
            .get(mined_id(&world, &toy))
            .unwrap()
            .quantity(),
        120
    );
    world.check().unwrap();
}

#[test]
fn time_with_nothing_due_costs_nothing() {
    let (mut world, _) = toy_world();
    let thousand_years = world.calendar().years(1_000).unwrap();
    let wakes = world
        .advance_to(SimTime::START.after(thousand_years).unwrap())
        .unwrap();
    assert_eq!(wakes, 0);
    assert_eq!(world.calendar().date(world.now()).year, 1_000);
    assert_eq!(world.advance_to(SimTime(5)), Err(SimError::TimeRunsForward));
}

#[test]
fn one_long_stretch_and_many_short_ones_reach_the_same_world() {
    let (mut at_once, toy) = toy_world();
    let (mut in_steps, _) = toy_world();
    let start = dig_order(&toy);
    at_once.apply(&start).unwrap();
    in_steps.apply(&start).unwrap();

    let end = 90 * DAY;
    at_once.advance_to(SimTime(end)).unwrap();
    // Steps of 7,001 seconds never line up with the daily cycle.
    let mut clock = 0;
    while clock < end {
        clock = (clock + 7_001).min(end);
        in_steps.advance_to(SimTime(clock)).unwrap();
    }
    assert_eq!(at_once.digest().unwrap(), in_steps.digest().unwrap());
}

// ----- Determinism, snapshots and rewinding -------------------------------------

/// A scripted few months: mining, payments, gifts and loading, spread over
/// time. Returns every event produced.
fn play(world: &mut World, toy: &Toy, days: u64) -> Vec<Event> {
    let mut events = world.take_events();
    world.apply(&dig_order(toy)).unwrap();
    for day in 1..=days {
        world
            .advance(SimTime(day * DAY + 3_600), &mut events)
            .unwrap();
        // Chance comes from the world's own dice, so the script itself is
        // part of what must repeat exactly.
        let roll = world.dice().below("script", &[day], 4);
        let mined = mined_id(world, toy);
        let command = match roll {
            0 => by(
                toy.north,
                Action::Give {
                    thing: mined,
                    quantity: Some(7),
                    to: toy.south,
                },
            ),
            1 => by(
                toy.south,
                Action::Pay {
                    to: toy.north,
                    amount: Money(3),
                },
            ),
            2 => by(
                toy.north,
                Action::Stow {
                    thing: mined,
                    quantity: Some(5),
                    into: toy.north_truck,
                },
            ),
            _ => by(
                toy.north,
                Action::Pay {
                    to: toy.south,
                    amount: Money(2),
                },
            ),
        };
        world.apply(&command).unwrap();
        events.append(&mut world.take_events());
    }
    events
}

#[test]
fn the_same_start_and_the_same_commands_give_the_same_history() {
    let (mut first, toy) = toy_world();
    let (mut second, _) = toy_world();
    let first_events = play(&mut first, &toy, 120);
    let second_events = play(&mut second, &toy, 120);

    assert_eq!(first.digest().unwrap(), second.digest().unwrap());
    assert_eq!(first_events, second_events);
    assert!(
        first_events.len() > 200,
        "the script should actually have done things"
    );
    for (position, event) in first_events.iter().enumerate() {
        assert_eq!(
            event.seq, position as u64,
            "events are numbered in order with no gaps"
        );
    }
    first.check().unwrap();

    // One extra command anywhere makes a different world.
    second
        .apply(&by(
            toy.north,
            Action::Pay {
                to: toy.south,
                amount: Money(1),
            },
        ))
        .unwrap();
    assert_ne!(first.digest().unwrap(), second.digest().unwrap());
}

#[test]
fn a_different_seed_is_a_different_world() {
    let calendar = Calendar::new(DAY, YEAR_DAYS).unwrap();
    let one = WorldBuilder::new(1, calendar).build().unwrap();
    let two = WorldBuilder::new(2, calendar).build().unwrap();
    assert_ne!(one.digest().unwrap(), two.digest().unwrap());
}

#[test]
fn a_restored_snapshot_carries_on_exactly_as_the_original_would() {
    let (mut original, toy) = toy_world();
    play(&mut original, &toy, 60);
    let snapshot = original.snapshot().unwrap();
    assert_eq!(snapshot.digest, original.digest().unwrap());

    let mut restored = World::restore(&snapshot).unwrap();
    assert_eq!(restored.digest().unwrap(), original.digest().unwrap());
    restored.check().unwrap();

    // Both carry on for another year, with a command on the way.
    for world in [&mut original, &mut restored] {
        world.advance_to(SimTime(200 * DAY)).unwrap();
        world
            .apply(&by(
                toy.north,
                Action::Pay {
                    to: toy.south,
                    amount: Money(50),
                },
            ))
            .unwrap();
        world.advance_to(SimTime(425 * DAY)).unwrap();
    }
    assert_eq!(restored.digest().unwrap(), original.digest().unwrap());
    assert_eq!(restored.events_emitted(), original.events_emitted());
}

/// The same fingerprint the crate uses, so a test can forge a snapshot whose
/// digest matches its doctored bytes.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[test]
fn a_damaged_or_doctored_snapshot_is_refused() {
    let (mut world, toy) = toy_world();
    play(&mut world, &toy, 10);
    let good = world.snapshot().unwrap();

    let mut damaged = good.clone();
    let middle = damaged.bytes.len() / 2;
    damaged.bytes[middle] ^= 0x01;
    assert!(matches!(
        World::restore(&damaged),
        Err(SimError::BadSnapshot(_))
    ));

    let wrong_format = Snapshot {
        format: good.format + 1,
        ..good.clone()
    };
    assert!(matches!(
        World::restore(&wrong_format),
        Err(SimError::BadSnapshot(_))
    ));

    // Someone edits their treasury in the save and fixes up the digest. The
    // books no longer balance, so the world refuses to load.
    let text = String::from_utf8(good.bytes.clone()).unwrap();
    let honest = format!("\"balance\":{}", world.funds(toy.north).unwrap().0);
    assert!(
        text.contains(&honest),
        "the test needs to find the balance it doctors"
    );
    let doctored_text = text.replacen(&honest, "\"balance\":999999999", 1);
    let forged = Snapshot {
        digest: fnv1a(doctored_text.as_bytes()),
        bytes: doctored_text.into_bytes(),
        ..good
    };
    match World::restore(&forged) {
        Err(SimError::Broken(violations)) => {
            assert!(violations
                .iter()
                .any(|violation| violation.rule == Rule::MoneyConserved));
        }
        other => panic!("a forged treasury should fail the consistency check, got {other:?}"),
    }
}

#[test]
fn rewinding_returns_exactly_the_earlier_world_and_forgets_what_came_after() {
    let (world, toy) = toy_world();
    let mut session = Session::begin(world, MemoryStore::default()).unwrap();
    let mut seen: Vec<(Moment, u64)> = Vec::new();

    let job = job_of(session.apply(dig_order(&toy)).unwrap());
    for day in 1..=40u64 {
        session.advance(SimTime(day * DAY + 600)).unwrap();
        if day % 3 == 0 {
            session
                .apply(by(
                    toy.north,
                    Action::Pay {
                        to: toy.south,
                        amount: Money(11),
                    },
                ))
                .unwrap();
        }
        if day % 5 == 0 {
            let mined = mined_id(session.world(), &toy);
            session
                .apply(by(
                    toy.north,
                    Action::Give {
                        thing: mined,
                        quantity: Some(20),
                        to: toy.south,
                    },
                ))
                .unwrap();
        }
        if day == 12 || day == 25 {
            session.checkpoint().unwrap();
        }
        seen.push((session.world().moment(), session.world().digest().unwrap()));
    }
    assert_eq!(
        session.store().snapshots().len(),
        3,
        "the start plus two checkpoints"
    );
    let events_at_end = session.store().events().len() as u64;
    assert_eq!(events_at_end, session.world().events_emitted());

    // A refused command is not recorded.
    let logged = session.store().commands().len();
    assert!(matches!(
        session.apply(by(toy.south, Action::StopJob { job })),
        Err(SessionError::Sim(SimError::NotYourJob { .. }))
    ));
    assert_eq!(session.store().commands().len(), logged);

    // Back to day 31: between checkpoints, so it takes a snapshot and a replay.
    let (then, digest_then) = seen[30];
    session.rewind(then).unwrap();
    assert_eq!(session.world().moment(), then);
    assert_eq!(session.world().digest().unwrap(), digest_then);
    session.world().check().unwrap();
    let store = session.store();
    assert_eq!(
        store.events().len() as u64,
        session.world().events_emitted()
    );
    assert!(store.events().iter().all(|event| event.at <= then.at));
    assert_eq!(
        store.commands().len() as u64,
        session.world().commands_applied()
    );
    assert!(store
        .events()
        .iter()
        .enumerate()
        .all(|(position, event)| event.seq == position as u64));

    // Back before the first checkpoint, then forward along a different path.
    let (early, digest_early) = seen[4];
    session.rewind(early).unwrap();
    assert_eq!(session.world().digest().unwrap(), digest_early);
    assert_eq!(
        session.store().snapshots().len(),
        1,
        "later checkpoints belong to a future that is gone"
    );
    session
        .apply(by(toy.north, Action::StopJob { job }))
        .unwrap();
    session.advance(seen[30].0.at).unwrap();
    assert_ne!(
        session.world().digest().unwrap(),
        digest_then,
        "a different choice makes a different day 31"
    );
    session.world().check().unwrap();
}

// ----- Long runs -----------------------------------------------------------------

#[test]
fn a_busy_world_stays_consistent_and_small_over_decades() {
    let (mut builder, toy) = toy_builder();
    // Enough in the ground for the whole run, and four more pits digging
    // it four times a day each, so piles are topped up for decades.
    let deep = builder
        .deposit(DepositSpec {
            place: toy.mine,
            commodity: toy.ore,
            grade: Grade(1),
            quantity: 200_000_000,
        })
        .unwrap();
    let seams = vec![toy.seam, deep];
    let dig_fast = builder
        .recipe(RecipeSpec {
            key: "dig-fast".into(),
            name: "Dig ore fast".into(),
            method: toy.digging,
            inputs: vec![Input::Ground {
                commodity: toy.ore,
                quantity: 1_000,
            }],
            outputs: vec![Output::Goods {
                commodity: toy.ore,
                quantity: 1_000,
            }],
            grade: GradeRule::LowestInput,
            takes: Span(DAY / 4),
            workers: 0,
            tags: tags(&[]),
        })
        .unwrap();
    for _ in 0..4 {
        let pit = builder
            .serial(toy.north, Holder::Place(toy.mine), toy.pit, Grade(1))
            .unwrap();
        builder.job(pit, dig_fast, Repeat::WhileSupplied).unwrap();
    }
    let mut world = builder.build().unwrap();
    let supply = total_money(&world);
    let at_mine = Holder::Place(toy.mine);

    let years = 30;
    let mut records_after_first_year = 0;
    let mut wakes: u64 = 0;
    for day in 1..=(years * YEAR_DAYS) {
        wakes += world.advance_to(SimTime(day * DAY)).unwrap();

        // Each day, by the dice: North sells some ore to South for coin,
        // South sells some back, or North burns some.
        let roll = world.dice().below("soak", &[day], 3);
        let amount = 1 + world.dice().below("soak-amount", &[day], 400);
        let seller = if roll == 1 { toy.south } else { toy.north };
        let buyer = if roll == 1 { toy.north } else { toy.south };
        let pile = world
            .things()
            .piles(at_mine, seller, toy.ore)
            .find(|pile| pile.quantity() >= amount)
            .map(|pile| pile.id);
        if let Some(pile) = pile {
            if roll == 2 {
                world
                    .apply(&by(
                        seller,
                        Action::Destroy {
                            thing: pile,
                            quantity: Some(amount),
                        },
                    ))
                    .unwrap();
            } else {
                world
                    .apply(&by(
                        seller,
                        Action::Give {
                            thing: pile,
                            quantity: Some(amount),
                            to: buyer,
                        },
                    ))
                    .unwrap();
                // Payment can be refused when the buyer is broke; that is
                // the ledger doing its job, and the run carries on.
                let _ = world.apply(&by(
                    buyer,
                    Action::Pay {
                        to: seller,
                        amount: Money(1),
                    },
                ));
            }
        }
        world.take_events();

        if day % YEAR_DAYS == 0 {
            world
                .check()
                .unwrap_or_else(|violations| panic!("year {}: {violations:?}", day / YEAR_DAYS));
            assert_eq!(total_money(&world), supply, "money appeared or vanished");
            if day == YEAR_DAYS {
                records_after_first_year = world.things().len();
            }
        }
    }

    // Four pits at four runs a day for thirty years.
    assert_eq!(wakes, 4 * 4 * years * YEAR_DAYS);
    assert_eq!(world.calendar().date(world.now()).year, years);
    assert_eq!(
        world.things().len(),
        records_after_first_year,
        "the number of records must follow what exists, not how long the world has run"
    );
    assert!(
        world.things().len() < 25,
        "{} records for two actors at one mine",
        world.things().len()
    );
    assert_eq!(
        world.agenda().len(),
        4,
        "one booked wake per working pit and no more"
    );

    // What is above ground from each seam never exceeds what left it.
    for seam in seams {
        let deposit = world.deposit(seam).unwrap();
        let above_ground: u64 = world
            .things()
            .iter()
            .filter(|thing| thing.origin == Origin::Extracted { deposit: seam })
            .map(|thing| thing.quantity())
            .sum();
        assert!(above_ground <= deposit.initial - deposit.remaining);
    }
}
