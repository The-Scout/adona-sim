//! Tempers: actors that keep the peace until they are crossed.

mod common;

use adona_sim::events::EventKind;
use adona_sim::holding::ClaimEnd;
use adona_sim::ids::*;
use adona_sim::rules::Rules;
use adona_sim::tempers::{Provocation, Temper};
use adona_sim::time::{SimTime, Span};
use adona_sim::{Action, SimError, World};
use common::field::{field_with, hold, order, until, Field};
use common::{assert_refused, by, party_of, DAY};

/// From the hill to the keep: 30 km at two metres a second.
const MARCH: u64 = 15_000;

/// Claims take three days and nobody fights, so that two sides can both
/// hold a place and stay there.
fn no_fighting() -> Rules {
    Rules {
        claim_after: Some(Span(3 * DAY)),
        ..Rules::default()
    }
}

fn minds_nothing() -> Temper {
    Temper {
        war: false,
        holding: false,
        trespass: None,
        lasts: None,
    }
}

/// Forms a party of `members` at the hill and marches it to the keep.
fn march(world: &mut World, f: &Field, actor: ActorId, members: &[ThingId]) -> PartyId {
    let members = members.to_vec();
    let party = party_of(
        world
            .apply(&by(actor, Action::FormParty { members }))
            .unwrap(),
    );
    let speeds = world.party_speeds(party).unwrap();
    let steps = world
        .fastest_way(&speeds, f.hill, f.keep)
        .unwrap()
        .expect("a road joins them");
    order(world, actor, Action::Travel { party, steps });
    party
}

fn grudges(world: &World) -> Vec<(ActorId, ActorId)> {
    world.grudges().collect()
}

#[test]
fn holding_its_ground_provokes_an_actor_that_minds() {
    let (mut world, f) = field_with(no_fighting());
    let (blue, green) = (f.blue, f.green);
    let temper = Temper {
        holding: true,
        lasts: Some(Span(5 * DAY)),
        ..minds_nothing()
    };
    let said = order(
        &mut world,
        blue,
        Action::Temper {
            temper: Some(temper),
        },
    );
    assert_eq!(
        said,
        vec![EventKind::TemperSet {
            actor: blue,
            temper: Some(temper)
        }]
    );
    assert_eq!(world.temper_of(blue), Some(&temper));
    // Blue's own spear holds the keep, so that nobody can take it.
    hold(&mut world, blue, &[f.blue_second]);

    // Green is at peace with Blue. Its spear walks to the keep and
    // stands there, which Blue does not mind.
    let spear = march(&mut world, &f, green, &[f.green_spear]);
    let events = until(&mut world, MARCH);
    assert!(!events
        .iter()
        .any(|event| matches!(event, EventKind::Provoked { .. })));
    assert!(!world.at_war(blue, green));

    // Told to hold, it is on Blue's ground against Blue's will, and
    // Blue is at war with Green from that moment by its own doing.
    let events = order(&mut world, green, Action::Hold { party: spear });
    assert_eq!(
        events,
        vec![
            EventKind::PartyHolding {
                party: spear,
                place: f.keep
            },
            EventKind::Provoked {
                actor: blue,
                by: green,
                why: Provocation::Holding {
                    place: f.keep,
                    party: spear
                }
            },
            EventKind::StanceSet {
                actor: blue,
                toward: green,
                hostile: true
            },
            EventKind::WarBegan {
                by: blue,
                on: green
            },
        ]
    );
    assert!(world.is_hostile(blue, green));
    assert!(!world.is_hostile(green, blue));
    assert_eq!(grudges(&world), vec![(blue, green)]);
    // Blue's spear is holding too, so no claim runs.
    assert_eq!(world.claims().count(), 0);

    // Five days on the grudge is due to end, but Green is still there,
    // so it runs five days more.
    let events = until(&mut world, MARCH + 5 * DAY);
    assert_eq!(events, vec![]);
    assert!(world.at_war(blue, green));

    // Green stands down on the seventh day. On the tenth Blue stops
    // being hostile, and since Green never was, that is peace.
    until(&mut world, MARCH + 7 * DAY);
    order(&mut world, green, Action::StandDown { party: spear });
    let events = until(&mut world, MARCH + 10 * DAY - 1);
    assert_eq!(events, vec![]);
    let events = until(&mut world, MARCH + 10 * DAY);
    assert_eq!(
        events,
        vec![
            EventKind::StanceSet {
                actor: blue,
                toward: green,
                hostile: false
            },
            EventKind::PeaceMade {
                by: blue,
                with: green
            },
        ]
    );
    assert_eq!(grudges(&world), vec![]);
    assert!(!world.at_war(blue, green));
}

#[test]
fn a_provoked_actor_defends_its_ground_from_the_claim_that_provoked_it() {
    // Nobody of Blue's holds the keep this time.
    let (mut world, f) = field_with(no_fighting());
    let (blue, green) = (f.blue, f.green);
    let temper = Temper {
        holding: true,
        ..minds_nothing()
    };
    order(
        &mut world,
        blue,
        Action::Temper {
            temper: Some(temper),
        },
    );
    let spear = march(&mut world, &f, green, &[f.green_spear]);
    until(&mut world, MARCH);

    // Green holds the keep. Until then it was at peace with Blue and no
    // claim could run; being provoked is what puts Blue at war, and so
    // what lets Green's claim start. A temper is no shield.
    let events = order(&mut world, green, Action::Hold { party: spear });
    assert!(events.contains(&EventKind::WarBegan {
        by: blue,
        on: green
    }));
    assert!(matches!(
        events.last(),
        Some(EventKind::ClaimBegun { place, by, .. }) if *place == f.keep && *by == green
    ));

    // Blue answers by holding the keep itself, which ends the claim.
    let guard = party_of(
        world
            .apply(&by(
                blue,
                Action::FormParty {
                    members: vec![f.blue_second],
                },
            ))
            .unwrap(),
    );
    let events = order(&mut world, blue, Action::Hold { party: guard });
    assert!(events.contains(&EventKind::ClaimLapsed {
        place: f.keep,
        by: green,
        why: ClaimEnd::Opposed
    }));
    assert_eq!(world.claims().count(), 0);
    // The grudge has no end set, so it lasts until Blue says otherwise.
    until(&mut world, MARCH + 400 * DAY);
    assert_eq!(grudges(&world), vec![(blue, green)]);
    let events = order(
        &mut world,
        blue,
        Action::SetStance {
            toward: green,
            hostile: false,
        },
    );
    assert!(events.contains(&EventKind::PeaceMade {
        by: blue,
        with: green
    }));
    assert_eq!(grudges(&world), vec![]);
}

#[test]
fn trespass_is_minded_by_strength() {
    let (mut world, f) = field_with(no_fighting());
    let (red, blue, green) = (f.red, f.blue, f.green);
    // A spear is 10 strong and a ram 25. Blue minds 20 and over.
    let temper = Temper {
        trespass: Some(20),
        ..minds_nothing()
    };
    order(
        &mut world,
        blue,
        Action::Temper {
            temper: Some(temper),
        },
    );

    // Green's spear may come and go.
    march(&mut world, &f, green, &[f.green_spear]);
    let events = until(&mut world, MARCH);
    assert!(!events
        .iter()
        .any(|event| matches!(event, EventKind::Provoked { .. })));
    assert_eq!(grudges(&world), vec![]);

    // Red's ram may not. Red was hostile to Blue already, so they were
    // at war, but Blue had not chosen to be: now it has, and peace would
    // take Blue's leave as well as Red's.
    assert!(world.at_war(red, blue));
    assert!(!world.is_hostile(blue, red));
    let ram = march(&mut world, &f, red, &[f.red_ram]);
    let events = until(&mut world, 2 * MARCH);
    assert_eq!(
        events
            .iter()
            .filter(|event| !matches!(event, EventKind::PartyArrived { .. }))
            .cloned()
            .collect::<Vec<_>>(),
        vec![
            EventKind::Provoked {
                actor: blue,
                by: red,
                why: Provocation::Trespass {
                    place: f.keep,
                    party: ram
                }
            },
            EventKind::StanceSet {
                actor: blue,
                toward: red,
                hostile: true
            },
        ]
    );
    assert_eq!(grudges(&world), vec![(blue, red)]);
    order(
        &mut world,
        red,
        Action::SetStance {
            toward: blue,
            hostile: false,
        },
    );
    assert!(world.at_war(red, blue));
}

#[test]
fn being_made_war_on_provokes_an_actor_that_minds() {
    let (mut world, f) = field_with(no_fighting());
    let (blue, green) = (f.blue, f.green);
    let temper = Temper {
        war: true,
        ..minds_nothing()
    };
    order(
        &mut world,
        blue,
        Action::Temper {
            temper: Some(temper),
        },
    );
    let declare = Action::SetStance {
        toward: blue,
        hostile: true,
    };
    let events = order(&mut world, green, declare);
    assert_eq!(
        events,
        vec![
            EventKind::StanceSet {
                actor: green,
                toward: blue,
                hostile: true
            },
            EventKind::WarBegan {
                by: green,
                on: blue
            },
            EventKind::Provoked {
                actor: blue,
                by: green,
                why: Provocation::War
            },
            EventKind::StanceSet {
                actor: blue,
                toward: green,
                hostile: true
            },
        ]
    );

    // Green thinking better of it is no longer enough.
    let relent = Action::SetStance {
        toward: blue,
        hostile: false,
    };
    let events = order(&mut world, green, relent);
    assert_eq!(
        events,
        vec![EventKind::StanceSet {
            actor: green,
            toward: blue,
            hostile: false
        }]
    );
    assert!(world.at_war(blue, green));

    // Taking the temper back ends the grudge as a grudge. Blue is still
    // hostile, as its own choice now.
    let events = order(&mut world, blue, Action::Temper { temper: None });
    assert_eq!(
        events,
        vec![EventKind::TemperSet {
            actor: blue,
            temper: None
        }]
    );
    assert_eq!(grudges(&world), vec![]);
    assert!(world.is_hostile(blue, green));
}

#[test]
fn tempers_that_make_no_sense_are_refused() {
    let (mut world, f) = field_with(no_fighting());
    let blue = f.blue;
    let say = |temper| by(blue, Action::Temper { temper });
    assert_refused(&mut world, say(None), SimError::NothingToDo);
    assert_refused(
        &mut world,
        say(Some(minds_nothing())),
        SimError::InvalidDefinition("a temper must name something that provokes"),
    );
    let forgets_at_once = Temper {
        war: true,
        lasts: Some(Span(0)),
        ..minds_nothing()
    };
    assert_refused(
        &mut world,
        say(Some(forgets_at_once)),
        SimError::InvalidDefinition("a grudge must last a positive time, or be left to last"),
    );
    let temper = Temper {
        war: true,
        ..minds_nothing()
    };
    world.apply(&say(Some(temper))).unwrap();
    assert_refused(&mut world, say(Some(temper)), SimError::NothingToDo);
}

#[test]
fn a_grudge_and_the_day_it_ends_are_saved() {
    let (mut world, f) = field_with(no_fighting());
    let (blue, green) = (f.blue, f.green);
    let temper = Temper {
        war: true,
        lasts: Some(Span(2 * DAY)),
        ..minds_nothing()
    };
    order(
        &mut world,
        blue,
        Action::Temper {
            temper: Some(temper),
        },
    );
    for hostile in [true, false] {
        let stance = Action::SetStance {
            toward: blue,
            hostile,
        };
        order(&mut world, green, stance);
    }
    until(&mut world, DAY);

    let mut restored = World::restore(&world.snapshot().unwrap()).unwrap();
    restored.check().unwrap();
    assert_eq!(restored.digest().unwrap(), world.digest().unwrap());
    assert_eq!(restored.temper_of(blue), Some(&temper));
    assert_eq!(grudges(&restored), vec![(blue, green)]);
    for copy in [&mut world, &mut restored] {
        copy.advance_to(SimTime(2 * DAY)).unwrap();
        copy.check().unwrap();
        assert!(!copy.at_war(blue, green));
        assert_eq!(grudges(copy), vec![]);
    }
    assert_eq!(restored.digest().unwrap(), world.digest().unwrap());
}
