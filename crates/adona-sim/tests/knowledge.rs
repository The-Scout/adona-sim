//! Knowledge: an actor knows a place as it is while it has someone there,
//! as it was when it last did, and can tell another what it knows.

mod common;

use adona_sim::events::EventKind;
use adona_sim::ids::*;
use adona_sim::knowledge::{Force, Known, Presence};
use adona_sim::limits::{Limits, Resource};
use adona_sim::routes::Step;
use adona_sim::time::SimTime;
use adona_sim::{Action, Ruling, SimError, World};
use common::field::{field, hold, order, until};
use common::{assert_refused, by, party_of, DAY};

/// A journey along the one road of the field, to the place at its other
/// end.
fn road(world: &World, to: PlaceId) -> Vec<Step> {
    let route = world.route_by_key("road").expect("the field has a road");
    vec![Step { route, to }]
}

fn force(strength: u64, can_take: u64) -> Force {
    Force { strength, can_take }
}

#[test]
fn an_actor_knows_only_where_it_has_someone() {
    let (mut world, f) = field();
    // Blue controls the keep, so it watches it. Nobody has a party
    // anywhere yet, and the hill is nobody's.
    assert!(world.watches(f.blue, f.keep));
    assert!(!world.watches(f.red, f.keep));
    assert_eq!(world.knows(f.red, f.keep).unwrap(), None);
    assert_eq!(world.knows(f.blue, f.hill).unwrap(), None);
    assert_eq!(world.known_to(f.red).count(), 0);

    // A party is its owner's eyes where it stands, holding or not.
    let reds = world
        .apply(&by(
            f.red,
            Action::FormParty {
                members: vec![f.red_second, f.red_second_ram],
            },
        ))
        .map(party_of)
        .unwrap();
    world.check().unwrap();
    assert!(world.watches(f.red, f.keep));
    hold(&mut world, f.blue, &[f.blue_second]);

    // Watching, it knows the place as it is: Blue's garrison holding,
    // half as strong again on its own ground, and its own party standing
    // by. A spear takes 40 and a ram 100.
    let seen = world.knows(f.red, f.keep).unwrap().unwrap();
    assert!(seen.watching);
    assert_eq!((seen.at, seen.from), (SimTime(0), None));
    assert_eq!(seen.controller, Some(f.blue));
    assert_eq!(
        seen.forces,
        [
            (
                f.red,
                Presence {
                    holding: Force::default(),
                    standing: force(35, 140),
                }
            ),
            (
                f.blue,
                Presence {
                    holding: force(15, 40),
                    standing: Force::default(),
                }
            ),
        ]
        .into()
    );
    assert_eq!(world.forces_at(f.keep).unwrap(), seen.forces);

    // Two days on Red marches for the hill. The moment it is off, what
    // Red knows of the keep is how the keep stood then.
    until(&mut world, 2 * DAY);
    let steps = road(&world, f.hill);
    let left = order(&mut world, f.red, Action::Travel { party: reds, steps });
    assert!(left.contains(&EventKind::LostSight {
        actor: f.red,
        place: f.keep
    }));
    assert!(!world.watches(f.red, f.keep));
    let memory = world.knows(f.red, f.keep).unwrap().unwrap();
    assert!(!memory.watching);
    assert_eq!((memory.at, memory.from), (SimTime(2 * DAY), None));
    assert_eq!(memory.controller, Some(f.blue));
    assert_eq!(
        memory.forces,
        [(
            f.blue,
            Presence {
                holding: force(15, 40),
                standing: Force::default(),
            }
        )]
        .into()
    );

    // The keep changes behind Red's back: Blue doubles the garrison. Red
    // goes on knowing what it saw.
    hold(&mut world, f.blue, &[f.blue_third]);
    assert_eq!(
        world.forces_at(f.keep).unwrap()[&f.blue].holding,
        force(30, 80)
    );
    assert_eq!(world.knows(f.red, f.keep).unwrap().unwrap(), memory);

    // On the road it sees neither place. At the hill it sees the hill.
    assert_eq!(world.knows(f.red, f.hill).unwrap(), None);
    until(&mut world, 3 * DAY);
    assert!(world.watches(f.red, f.hill));
    assert_eq!(world.knows(f.red, f.keep).unwrap().unwrap(), memory);

    // Back at the keep, it sees for itself again, and the memory is gone.
    let steps = road(&world, f.keep);
    order(&mut world, f.red, Action::Travel { party: reds, steps });
    until(&mut world, 4 * DAY);
    let back = world.knows(f.red, f.keep).unwrap().unwrap();
    assert!(back.watching);
    assert_eq!(back.forces[&f.blue].holding, force(30, 80));
    assert_eq!(world.known_to(f.red).count(), 2);
    assert!(matches!(
        world.known_to(f.red).find(|(place, _)| *place == f.hill),
        Some((_, Known::Remembered(_)))
    ));
}

#[test]
fn losing_a_place_or_a_battle_leaves_a_memory_of_how_it_went() {
    let (mut world, f) = field();
    // Red besieges the keep with a spear and a ram: 35 a round against
    // the 15 of Blue's one spear on its own ground.
    hold(&mut world, f.blue, &[f.blue_second]);
    hold(&mut world, f.red, &[f.red_second, f.red_second_ram]);
    // Blue's spear falls in the second round, and three days after that
    // the keep is Red's. Blue had nobody left there but was still its
    // controller, so it went on seeing the place until it lost it.
    until(&mut world, 2 * DAY);
    assert!(world.battle_at(f.keep).is_none());
    assert!(world.watches(f.blue, f.keep));
    let taken = until(&mut world, 5 * DAY);
    assert!(taken.contains(&EventKind::LostSight {
        actor: f.blue,
        place: f.keep
    }));
    assert_eq!(world.place(f.keep).unwrap().controller, Some(f.red));
    // What Blue remembers is the place as it was lost: Red's, with Red's
    // force holding it. Red's spear took the 30 that Blue's did in two
    // rounds, and Red now has the edge of its own ground: 35 and half
    // as much again, less the half lost to rounding down.
    let memory = world.knows(f.blue, f.keep).unwrap().unwrap();
    assert_eq!((memory.at, memory.watching), (SimTime(5 * DAY), false));
    assert_eq!(memory.controller, Some(f.red));
    assert_eq!(
        memory.forces,
        [(
            f.red,
            Presence {
                holding: force(52, 110),
                standing: Force::default(),
            }
        )]
        .into()
    );

    // A host that plays a battle to the death of one side leaves that
    // side knowing what it last saw. Blue comes back with its last spear
    // and the host has it fall at once.
    let blues = hold(&mut world, f.blue, &[f.blue_third]);
    assert!(world.watches(f.blue, f.keep));
    world.rule(&Ruling::TakeOver { place: f.keep }).unwrap();
    world.take_events();
    world
        .rule(&Ruling::Fought {
            place: f.keep,
            harm: [(f.blue_third, 40)].into(),
        })
        .unwrap();
    world.check().unwrap();
    assert!(world.party(blues).is_err());
    assert!(!world.watches(f.blue, f.keep));
    assert_eq!(
        world.knows(f.blue, f.keep).unwrap().unwrap().forces[&f.red].holding,
        force(52, 110)
    );
}

#[test]
fn what_is_known_can_be_told() {
    let (mut world, f) = field();
    hold(&mut world, f.blue, &[f.blue_second]);
    // Green knows nothing of the keep and has nothing to tell.
    assert_refused(
        &mut world,
        by(
            f.green,
            Action::Tell {
                to: f.red,
                place: f.keep,
            },
        ),
        SimError::KnowsNothing {
            actor: f.green,
            place: f.keep,
        },
    );
    assert_refused(
        &mut world,
        by(
            f.blue,
            Action::Tell {
                to: f.blue,
                place: f.keep,
            },
        ),
        SimError::Oneself,
    );

    // Blue, who is watching it, tells Green on the third day. Green then
    // knows the keep as it stood that day, and who said so.
    until(&mut world, 3 * DAY);
    let told = order(
        &mut world,
        f.blue,
        Action::Tell {
            to: f.green,
            place: f.keep,
        },
    );
    assert_eq!(
        told,
        vec![EventKind::Told {
            by: f.blue,
            to: f.green,
            place: f.keep,
            as_of: SimTime(3 * DAY),
        }]
    );
    let heard = world.knows(f.green, f.keep).unwrap().unwrap();
    assert!(!heard.watching);
    assert_eq!((heard.at, heard.from), (SimTime(3 * DAY), Some(f.blue)));
    assert_eq!(heard.controller, Some(f.blue));
    assert_eq!(heard.forces[&f.blue].holding, force(15, 40));

    // Green passes it on to Red two days later. It is no fresher for the
    // passing: Red knows the keep as of the third day, from Green.
    until(&mut world, 5 * DAY);
    order(
        &mut world,
        f.green,
        Action::Tell {
            to: f.red,
            place: f.keep,
        },
    );
    let second_hand = world.knows(f.red, f.keep).unwrap().unwrap();
    assert_eq!(
        (second_hand.at, second_hand.from),
        (SimTime(3 * DAY), Some(f.green))
    );
    assert_eq!(second_hand.forces, heard.forces);

    // Nobody can be told what they know as well already: not the same
    // account again, and not anything about a place they are watching.
    for (teller, to) in [(f.green, f.red), (f.red, f.green), (f.green, f.blue)] {
        assert_refused(
            &mut world,
            by(teller, Action::Tell { to, place: f.keep }),
            SimError::NothingToDo,
        );
    }
    // A fresher account replaces a staler one.
    order(
        &mut world,
        f.blue,
        Action::Tell {
            to: f.red,
            place: f.keep,
        },
    );
    let fresh = world.knows(f.red, f.keep).unwrap().unwrap();
    assert_eq!((fresh.at, fresh.from), (SimTime(5 * DAY), Some(f.blue)));
}

#[test]
fn what_is_known_is_saved_and_counted() {
    let (mut world, f) = field();
    hold(&mut world, f.blue, &[f.blue_second]);
    let reds = hold(&mut world, f.red, &[f.red_spear]);
    order(
        &mut world,
        f.blue,
        Action::Tell {
            to: f.green,
            place: f.keep,
        },
    );
    // Blue watches the keep and Red the hill, which it took by holding
    // it; Green remembers the keep and the one force it was told of.
    assert_eq!(world.count(Resource::Sightings), 4);

    let restored = World::restore(&world.snapshot().unwrap()).unwrap();
    restored.check().unwrap();
    assert_eq!(restored.digest().unwrap(), world.digest().unwrap());
    assert_eq!(
        restored.knows(f.green, f.keep).unwrap(),
        world.knows(f.green, f.keep).unwrap()
    );
    assert!(restored.watches(f.red, f.hill));

    // With no room for another record, nothing that could add one is
    // accepted, and the world is as it was.
    world.set_limits(Limits {
        sightings: 4,
        ..Limits::default()
    });
    let steps = road(&world, f.keep);
    assert_refused(
        &mut world,
        by(f.red, Action::Travel { party: reds, steps }),
        SimError::LimitReached {
            what: Resource::Sightings,
            count: 4,
            limit: 4,
        },
    );
}
