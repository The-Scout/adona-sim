//! Spoils: taking what an enemy has on ground one controls.

mod common;

use adona_sim::actors::ActorSpec;
use adona_sim::catalog::Grade;
use adona_sim::events::{Event, EventKind};
use adona_sim::ids::*;
use adona_sim::industry::{JobEnd, Repeat};
use adona_sim::ledger::{Money, Share};
use adona_sim::market::Closing;
use adona_sim::rules::Rules;
use adona_sim::stewards::Duty;
use adona_sim::things::Holder;
use adona_sim::time::{SimTime, Span};
use adona_sim::{Action, SimError, World};
use common::{assert_refused, by, dig_order, party_of, tags, total_money, toy_builder, Toy};

const DAY: u64 = 86_400;
/// How long a claim takes in these tests.
const CLAIM: u64 = 3 * DAY;

/// The toy world, with South at war with North and standing at North's
/// mine with a truck, ready to hold it. North has there what the toy
/// world gives it, arranged to cover every case:
///
/// - the pit, digging;
/// - a gun with its barrel fitted;
/// - a truck, standing loose, with 200 kg of ore inside it;
/// - 100 kg of ore set out for sale at a price nobody will pay;
/// - the other 2,700 kg lying loose.
///
/// East, at war with nobody, has 50 kg of ore lying there too.
struct Raid {
    toy: Toy,
    east: ActorId,
    east_ore: ThingId,
    /// South's truck, formed into a party at the mine.
    raiders: PartyId,
}

fn raid(spoils: bool) -> (World, Raid) {
    let (mut b, toy) = toy_builder();
    b.rules(Rules {
        claim_after: Some(Span(CLAIM)),
        spoils,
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
    let at_mine = Holder::Place(toy.mine);
    let east_ore = b.bulk(east, at_mine, toy.ore, Grade(2), 50).unwrap();
    let truck = b.serial(toy.south, at_mine, toy.truck, Grade(1)).unwrap();
    b.hostile(toy.south, toy.north).unwrap();
    let mut world = b.build().unwrap();

    let north = toy.north;
    let mut north_does = |action: Action| world.apply(&by(north, action)).unwrap();
    north_does(dig_order(&toy).action);
    north_does(Action::Fit {
        part: toy.north_barrel,
        host: toy.north_gun,
        slot: 0,
    });
    north_does(Action::Stow {
        thing: toy.north_ore,
        quantity: Some(200),
        into: toy.north_truck,
    });
    north_does(Action::Offer {
        thing: toy.north_ore,
        quantity: Some(100),
        price: Money(1_000),
    });
    let raiders = party_of(
        world
            .apply(&by(
                toy.south,
                Action::FormParty {
                    members: vec![truck],
                },
            ))
            .unwrap(),
    );
    world.check().unwrap();
    world.take_events();
    let raid = Raid {
        toy,
        east,
        east_ore,
        raiders,
    };
    (world, raid)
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

fn owner(world: &World, thing: ThingId) -> ActorId {
    world.things().get(thing).unwrap().owner
}

/// How much ore an actor has lying loose at the mine.
fn lying(world: &World, r: &Raid, actor: ActorId) -> u64 {
    world
        .things()
        .quantity(Holder::Place(r.toy.mine), actor, r.toy.ore)
}

/// Everything of North's at the mine is now South's, and East's is still
/// East's.
fn assert_all_taken(world: &World, r: &Raid) {
    let (north, south) = (r.toy.north, r.toy.south);
    for thing in [
        r.toy.north_pit,
        r.toy.north_gun,
        r.toy.north_barrel,
        r.toy.north_truck,
    ] {
        assert_eq!(owner(world, thing), south);
    }
    // The barrel is still in the gun and the ore still in the truck.
    assert_eq!(
        world.things().get(r.toy.north_barrel).unwrap().holder,
        Holder::Fitted {
            host: r.toy.north_gun,
            slot: 0
        }
    );
    let inside = Holder::Inside(r.toy.north_truck);
    assert_eq!(world.things().quantity(inside, south, r.toy.ore), 200);
    assert_eq!(world.things().quantity(inside, north, r.toy.ore), 0);
    // What was on offer came off the stall and was taken with the rest.
    assert_eq!(world.things().at(Holder::Stall(r.toy.mine)).count(), 0);
    assert_eq!(lying(world, r, north), 0);
    assert_eq!(owner(world, r.east_ore), r.east);
    assert_eq!(lying(world, r, r.east), 50);
    // The pit changed hands idle.
    assert_eq!(world.jobs_at(r.toy.north_pit).count(), 0);
}

#[test]
fn with_the_rule_taking_a_place_takes_what_the_enemy_has_there() {
    let (mut world, r) = raid(true);
    let money = total_money(&world);
    let (north, south, mine) = (r.toy.north, r.toy.south, r.toy.mine);
    order(&mut world, south, Action::Hold { party: r.raiders });
    // Holding takes nothing by itself: the claim has to run its time,
    // and until then the pit digs on for North.
    until(&mut world, CLAIM - 1);
    assert_eq!(owner(&world, r.toy.north_pit), north);
    assert_eq!(world.jobs_at(r.toy.north_pit).count(), 1);
    let dug = lying(&world, &r, north);
    assert_eq!(dug, 2_700 + 2 * 30);

    let taken = until(&mut world, CLAIM);
    assert_eq!(
        taken.first(),
        Some(&EventKind::PlaceTaken {
            place: mine,
            from: Some(north),
            by: south
        })
    );
    // The pit, the gun and the truck; two piles of ore, the one North
    // began with and the one the pit has dug since, which are kept
    // apart; and the ore in the truck. The barrel goes with the gun and
    // is not counted.
    assert_eq!(
        taken.last(),
        Some(&EventKind::Seized {
            place: mine,
            from: north,
            by: south,
            things: 6
        })
    );
    assert!(taken.iter().any(|event| matches!(
        event,
        EventKind::OrderClosed {
            why: Closing::Seized,
            ..
        }
    )));
    assert!(taken.iter().any(|event| matches!(
        event,
        EventKind::JobEnded {
            why: JobEnd::Aborted,
            ..
        }
    )));
    assert_all_taken(&world, &r);
    // The run that was under way is lost, and what it had taken out of
    // the ground with it: two full days' digging and the offer are all
    // South gets.
    assert_eq!(lying(&world, &r, south), dug + 100);
    assert_eq!(total_money(&world), money);

    // The pit is South's to run now, on ground South controls.
    let dig = Action::StartJob {
        facility: r.toy.north_pit,
        recipe: r.toy.dig,
        repeat: Repeat::WhileSupplied,
    };
    order(&mut world, south, dig);
    until(&mut world, CLAIM + DAY);
    assert_eq!(lying(&world, &r, south), dug + 100 + 30);
    // And North can no longer give it orders.
    assert_refused(
        &mut world,
        dig_order(&r.toy),
        SimError::NotOwner {
            actor: north,
            thing: r.toy.north_pit,
        },
    );
}

#[test]
fn without_the_rule_a_place_is_taken_bare_and_its_spoils_by_command() {
    let (mut world, r) = raid(false);
    let (north, south, mine) = (r.toy.north, r.toy.south, r.toy.mine);
    let seize = Action::Seize {
        place: mine,
        from: north,
    };
    // Not before the place is South's.
    order(&mut world, south, Action::Hold { party: r.raiders });
    assert_refused(
        &mut world,
        by(south, seize.clone()),
        SimError::NotController {
            actor: south,
            place: mine,
        },
    );
    let taken = until(&mut world, CLAIM);
    assert!(!taken
        .iter()
        .any(|event| matches!(event, EventKind::Seized { .. })));
    assert_eq!(world.place(mine).unwrap().controller, Some(south));
    // Everything is still North's, on ground that no longer is.
    for thing in [r.toy.north_pit, r.toy.north_gun, r.toy.north_truck] {
        assert_eq!(owner(&world, thing), north);
    }
    assert_eq!(world.things().at(Holder::Stall(mine)).count(), 1);

    let did = order(&mut world, south, seize.clone());
    assert_eq!(
        did.last(),
        Some(&EventKind::Seized {
            place: mine,
            from: north,
            by: south,
            things: 6
        })
    );
    assert_all_taken(&world, &r);
    // There is nothing left to take a second time.
    assert_refused(&mut world, by(south, seize), SimError::NothingToDo);
}

#[test]
fn only_an_unguarded_enemy_can_be_robbed() {
    let (mut world, r) = raid(false);
    let (north, south, mine) = (r.toy.north, r.toy.south, r.toy.mine);
    order(&mut world, south, Action::Hold { party: r.raiders });
    until(&mut world, CLAIM);

    // East is nobody's enemy.
    assert_refused(
        &mut world,
        by(
            south,
            Action::Seize {
                place: mine,
                from: r.east,
            },
        ),
        SimError::NotAtWar {
            actor: south,
            with: r.east,
        },
    );
    // Being at war is not enough: North controls nothing here now, and
    // cannot take South's truck from under it either.
    assert_refused(
        &mut world,
        by(
            north,
            Action::Seize {
                place: mine,
                from: south,
            },
        ),
        SimError::NotController {
            actor: north,
            place: mine,
        },
    );

    // North's truck is formed into a party and holds the mine against
    // South. While it does, nothing of North's there can be touched.
    let guard = party_of(
        world
            .apply(&by(
                north,
                Action::FormParty {
                    members: vec![r.toy.north_truck],
                },
            ))
            .unwrap(),
    );
    order(&mut world, north, Action::Hold { party: guard });
    let seize = Action::Seize {
        place: mine,
        from: north,
    };
    assert_refused(
        &mut world,
        by(south, seize.clone()),
        SimError::Guarded {
            place: mine,
            by: north,
        },
    );

    // Stood down, it guards nothing. But it is still a party, and a
    // party is not lying loose: the truck and the ore in it stay
    // North's while everything else goes.
    order(&mut world, north, Action::StandDown { party: guard });
    let did = order(&mut world, south, seize);
    assert_eq!(
        did.last(),
        Some(&EventKind::Seized {
            place: mine,
            from: north,
            by: south,
            things: 4
        })
    );
    assert_eq!(owner(&world, r.toy.north_truck), north);
    let inside = Holder::Inside(r.toy.north_truck);
    assert_eq!(world.things().quantity(inside, north, r.toy.ore), 200);
    assert_eq!(owner(&world, r.toy.north_pit), south);
    assert_eq!(owner(&world, r.toy.north_gun), south);
}

/// What North tells a steward at the mine in the tests below: keep
/// 3,000 kg of ore on hand by bidding up to 2 a kg with a tenth of the
/// treasury, and keep the pit digging.
fn mine_duties(r: &Raid) -> Vec<Duty> {
    vec![
        Duty::Buy {
            commodity: r.toy.ore,
            at_least: Grade(0),
            upto: 3_000,
            spends: Share(1_000),
            at_most: Some(Money(2)),
        },
        Duty::Make {
            facility: r.toy.north_pit,
            recipe: r.toy.dig,
            upto: 10_000,
            from: 5_000,
        },
    ]
}

fn funds(world: &World, actor: ActorId) -> i64 {
    world.funds(actor).unwrap().0
}

#[test]
fn the_instructions_left_at_a_place_go_with_what_is_taken_there() {
    let (mut world, r) = raid(true);
    let money = total_money(&world);
    let (north, south, mine) = (r.toy.north, r.toy.south, r.toy.mine);
    let duties = mine_duties(&r);
    let instruct = Action::Instruct {
        place: mine,
        every: Span(DAY),
        duties: duties.clone(),
    };
    order(&mut world, north, instruct);
    order(&mut world, south, Action::Hold { party: r.raiders });

    // Two reviews pass while the claim runs. By the second North has
    // 2,760 kg loose, lacks 240, and has a bid standing for them at 2 a
    // kg, with the 480 it would cost set aside.
    until(&mut world, CLAIM - 1);
    let steward = world.steward_at(north, mine).expect("North has one").id;
    assert_eq!(lying(&world, &r, north), 2_760);
    assert_eq!(funds(&world, north), 10_000 - 480);
    assert_eq!(funds(&world, south), 2_500);

    let taken = until(&mut world, CLAIM);
    let at = |wanted: &dyn Fn(&EventKind) -> bool| {
        taken
            .iter()
            .position(wanted)
            .expect("the taking did all it should")
    };
    let seized = at(&|event| matches!(event, EventKind::Seized { .. }));
    let handed = at(&|event| {
        *event
            == EventKind::StewardHandedOver {
                steward,
                place: mine,
                from: north,
                to: south,
            }
    });
    assert!(seized < handed);
    // North's bid came down first, and its money is its own again.
    let withdrawn = at(&|event| {
        matches!(
            event,
            EventKind::OrderClosed {
                why: Closing::Withdrawn,
                ..
            }
        )
    });
    assert!(seized < withdrawn && withdrawn < handed);
    assert_eq!(funds(&world, north), 10_000);
    assert!(world.steward_at(north, mine).is_none());

    // The steward is South's, with the duties North gave it, and its
    // review that same morning was its first for South. South has the
    // 2,860 kg it took and lacks 140. A tenth of its 2,500 is 250, which
    // is 1 a kg for 140 and no more, so that is its bid.
    let mine_steward = world.steward_at(south, mine).expect("South has it");
    assert_eq!(mine_steward.id, steward);
    let kept: Vec<Duty> = mine_steward.tasks.iter().map(|task| task.duty).collect();
    assert_eq!(kept, duties);
    assert!(mine_steward.tasks[0].bid.is_some());
    assert_eq!(lying(&world, &r, south), 2_860);
    assert_eq!(funds(&world, south), 2_500 - 140);
    // The pit, which changed hands with a run under way and lost it, was
    // set digging again for South.
    assert!(taken.iter().any(|event| matches!(
        event,
        EventKind::JobStarted { facility, operator, .. }
            if *facility == r.toy.north_pit && *operator == south
    )));
    assert_eq!(world.jobs_at(r.toy.north_pit).count(), 1);
    until(&mut world, CLAIM + DAY);
    assert_eq!(lying(&world, &r, south), 2_860 + 30);
    // With 110 lacking, the same 250 comes to 2 a kg.
    assert_eq!(funds(&world, south), 2_500 - 220);
    assert_eq!(total_money(&world), money);
}

#[test]
fn a_taker_with_instructions_of_its_own_keeps_them() {
    let (mut world, r) = raid(true);
    let (north, south, mine) = (r.toy.north, r.toy.south, r.toy.mine);
    let instruct = Action::Instruct {
        place: mine,
        every: Span(DAY),
        duties: mine_duties(&r),
    };
    order(&mut world, north, instruct);
    // South has left word at the mine already: buy ore there, cheaply.
    let own = vec![Duty::Buy {
        commodity: r.toy.ore,
        at_least: Grade(0),
        upto: 5_000,
        spends: Share(100),
        at_most: Some(Money(1)),
    }];
    let instruct = Action::Instruct {
        place: mine,
        every: Span(DAY),
        duties: own.clone(),
    };
    order(&mut world, south, instruct);
    order(&mut world, south, Action::Hold { party: r.raiders });

    let taken = until(&mut world, CLAIM);
    assert!(taken
        .iter()
        .any(|event| matches!(event, EventKind::Seized { .. })));
    assert!(!taken
        .iter()
        .any(|event| matches!(event, EventKind::StewardHandedOver { .. })));
    let souths = world.steward_at(south, mine).expect("South has its own");
    let kept: Vec<Duty> = souths.tasks.iter().map(|task| task.duty).collect();
    assert_eq!(kept, own);
    // Nobody is running the pit: South never said to.
    assert_eq!(owner(&world, r.toy.north_pit), south);
    assert_eq!(world.jobs_at(r.toy.north_pit).count(), 0);

    // North's steward is still North's. It may go on buying ore here
    // like anyone, but the pit is not North's to run any more, so that
    // duty lapsed at its next review.
    assert!(taken.iter().any(|event| matches!(
        event,
        EventKind::DutyLapsed {
            duty: Duty::Make { .. },
            ..
        }
    )));
    let norths = world.steward_at(north, mine).expect("North still has one");
    assert_eq!(norths.tasks.len(), 1);
    assert!(matches!(norths.tasks[0].duty, Duty::Buy { .. }));
}
