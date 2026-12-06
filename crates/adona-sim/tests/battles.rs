//! Battles: enemies holding the same ground fight for it, round by round,
//! and what falls is gone. A host can take one in hand and say how it went
//! instead.

mod common;

use adona_sim::actors::ActorSpec;
use adona_sim::battles::{Member, Side};
use adona_sim::catalog::{CommoditySpec, DesignSpec, Grade, Mass, ModeSpec, SlotSpec, Speed};
use adona_sim::events::{Ending, Event, EventKind};
use adona_sim::ids::*;
use adona_sim::ledger::{Money, Share};
use adona_sim::places::{PeopleSpec, PlaceSpec, Position, Taxes};
use adona_sim::routes::{Distance, RouteSpec};
use adona_sim::rules::{Fighting, Rules};
use adona_sim::storage::{Input, MemoryStore, Session, SessionError};
use adona_sim::things::Holder;
use adona_sim::time::{Calendar, SimTime, Span};
use adona_sim::{Action, Ruling, SimError, World, WorldBuilder};
use common::{by, party_of, tags, DAY, YEAR_DAYS};
use std::collections::BTreeMap;

/// A hill that is nobody's and, 30 km down the road, a keep that is
/// Blue's and has a hundred workers living at it. Red is at war with
/// Blue and with Green; Blue and Green are at peace.
///
/// A spear does 10 harm a round and takes 40. A levy is a spear that
/// takes twenty people to work it. A ram does 25 and takes 100. A cart
/// does none and takes none.
struct Field {
    red: ActorId,
    blue: ActorId,
    green: ActorId,
    hill: PlaceId,
    keep: PlaceId,
    ore: CommodityId,
    /// At the hill.
    red_spear: ThingId,
    red_ram: ThingId,
    blue_spear: ThingId,
    blue_cart: ThingId,
    green_spear: ThingId,
    /// At the keep. Red's levy carries half a tonne of Red's ore and has
    /// a banner fitted.
    red_levy: ThingId,
    red_banner: ThingId,
    red_second: ThingId,
    red_second_ram: ThingId,
    blue_second: ThingId,
    blue_third: ThingId,
}

/// A round a day; the side on its own ground is half as strong again;
/// a quarter of a lost thing's crew die with it; claims take three days.
fn at_war() -> Rules {
    Rules {
        claim_after: Some(Span(3 * DAY)),
        fighting: Some(Fighting {
            every: Span(DAY),
            home_edge: Share(5_000),
            crew_lost: Share(2_500),
        }),
        ..Rules::default()
    }
}

fn field_with(rules: Rules) -> (World, Field) {
    let mut b = WorldBuilder::new(7, Calendar::new(DAY, YEAR_DAYS).unwrap());
    b.rules(rules).unwrap();
    let coin = b.currency("coin").unwrap();
    let road = b
        .mode(ModeSpec {
            key: "road".into(),
            name: "Road".into(),
        })
        .unwrap();
    let actor = |b: &mut WorldBuilder, key: &str| {
        let id = b
            .actor(ActorSpec {
                key: key.into(),
                name: key.into(),
                currency: coin,
                tags: tags(&[]),
            })
            .unwrap();
        b.issue(id, Money(1_000)).unwrap();
        id
    };
    let red = actor(&mut b, "red");
    let blue = actor(&mut b, "blue");
    let green = actor(&mut b, "green");
    let folk = actor(&mut b, "folk");
    b.hostile(red, blue).unwrap();
    b.hostile(red, green).unwrap();

    let hill = b
        .place(PlaceSpec {
            key: "hill".into(),
            name: "hill".into(),
            position: Position { x: 0, y: 0 },
            controller: None,
            people: None,
            taxes: Taxes::default(),
            tags: tags(&[]),
        })
        .unwrap();
    let keep = b
        .place(PlaceSpec {
            key: "keep".into(),
            name: "keep".into(),
            position: Position { x: 30_000, y: 0 },
            controller: Some(blue),
            people: Some(PeopleSpec {
                households: folk,
                workers: 100,
                wage: Money(5),
                living: None,
            }),
            taxes: Taxes::default(),
            tags: tags(&[]),
        })
        .unwrap();
    b.route(RouteSpec {
        key: "road".into(),
        a: hill,
        b: keep,
        mode: road,
        length: Distance(30_000),
    })
    .unwrap();
    let ore = b
        .commodity(CommoditySpec {
            key: "ore".into(),
            name: "ore".into(),
            unit: "kg".into(),
            unit_mass: Mass(1_000),
            tags: tags(&[]),
        })
        .unwrap();

    let banner = b
        .design(DesignSpec {
            key: "banner".into(),
            name: "banner".into(),
            mass: Mass(1_000),
            ..DesignSpec::default()
        })
        .unwrap();
    let fighter = |b: &mut WorldBuilder, key: &str, strength: u64, toughness: u64, crew: u64| {
        b.design(DesignSpec {
            key: key.into(),
            name: key.into(),
            mass: Mass(1_000_000),
            carries: Mass(1_000_000),
            speeds: [(road, Speed(2_000))].into(),
            slots: vec![SlotSpec {
                key: "banner".into(),
                accepts: [banner].into(),
            }],
            crew,
            strength,
            toughness,
            ..DesignSpec::default()
        })
        .unwrap()
    };
    let spear = fighter(&mut b, "spear", 10, 40, 0);
    let levy = fighter(&mut b, "levy", 10, 40, 20);
    let ram = fighter(&mut b, "ram", 25, 100, 0);
    let cart = fighter(&mut b, "cart", 0, 0, 0);

    let mut put = |owner: ActorId, place: PlaceId, design: DesignId| {
        b.serial(owner, Holder::Place(place), design, Grade(1))
            .unwrap()
    };
    let red_spear = put(red, hill, spear);
    let red_ram = put(red, hill, ram);
    let blue_spear = put(blue, hill, spear);
    let blue_cart = put(blue, hill, cart);
    let green_spear = put(green, hill, spear);
    let red_levy = put(red, keep, levy);
    let red_second = put(red, keep, spear);
    let red_second_ram = put(red, keep, ram);
    let blue_second = put(blue, keep, spear);
    let blue_third = put(blue, keep, spear);
    b.bulk(red, Holder::Inside(red_levy), ore, Grade(1), 500)
        .unwrap();
    let red_banner = b
        .serial(
            red,
            Holder::Fitted {
                host: red_levy,
                slot: 0,
            },
            banner,
            Grade(1),
        )
        .unwrap();

    let mut world = b.build().unwrap();
    world.take_events();
    let field = Field {
        red,
        blue,
        green,
        hill,
        keep,
        ore,
        red_spear,
        red_ram,
        blue_spear,
        blue_cart,
        green_spear,
        red_levy,
        red_banner,
        red_second,
        red_second_ram,
        blue_second,
        blue_third,
    };
    (world, field)
}

fn field() -> (World, Field) {
    field_with(at_war())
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

/// Forms a party of `members` and has it hold where it stands.
fn hold(world: &mut World, actor: ActorId, members: &[ThingId]) -> PartyId {
    let members = members.to_vec();
    let party = party_of(
        world
            .apply(&by(actor, Action::FormParty { members }))
            .unwrap(),
    );
    order(world, actor, Action::Hold { party });
    party
}

/// Runs the world on and returns what happened as time passed.
fn until(world: &mut World, seconds: u64) -> Vec<EventKind> {
    world.take_events();
    let mut events: Vec<Event> = Vec::new();
    world.advance(SimTime(seconds), &mut events).unwrap();
    world.check().unwrap();
    events.into_iter().map(|event| event.kind).collect()
}

/// Gives a ruling and returns what it did.
fn rule(world: &mut World, ruling: Ruling) -> Vec<EventKind> {
    world.take_events();
    world.rule(&ruling).unwrap();
    world.check().unwrap();
    world
        .take_events()
        .into_iter()
        .map(|event| event.kind)
        .collect()
}

/// Asserts a ruling is refused with `expected`, changes nothing at all
/// and is not counted.
fn ruled_out(world: &mut World, ruling: Ruling, expected: SimError) {
    let before = (world.digest().unwrap(), world.inputs_applied());
    assert_eq!(world.rule(&ruling), Err(expected));
    assert_eq!(
        (world.digest().unwrap(), world.inputs_applied()),
        before,
        "a refused ruling changed the world"
    );
    world.check().unwrap();
}

/// What a host says was done in the battle at `place`.
fn fought(place: PlaceId, harm: &[(ThingId, u64)]) -> Ruling {
    Ruling::Fought {
        place,
        harm: harm.iter().copied().collect(),
    }
}

fn fell(events: &[EventKind], thing: ThingId, at: PlaceId) -> bool {
    events.iter().any(|event| {
        matches!(
            event,
            EventKind::ThingRetired { thing: gone, cause: Ending::Fell { place } }
                if gone.id == thing && *place == at
        )
    })
}

#[test]
fn enemies_holding_the_same_ground_fight_round_by_round() {
    let (mut world, f) = field();
    let reds = hold(&mut world, f.red, &[f.red_spear]);
    // Red alone on ground that is nobody's has it at once, so Red fights
    // on its own ground from here on.
    assert_eq!(world.place(f.hill).unwrap().controller, Some(f.red));
    assert!(world.battle_at(f.hill).is_none());

    let blues = world
        .apply(&by(
            f.blue,
            Action::FormParty {
                members: vec![f.blue_spear],
            },
        ))
        .map(party_of)
        .unwrap();
    let began = order(&mut world, f.blue, Action::Hold { party: blues });
    assert_eq!(
        began,
        vec![
            EventKind::PartyHolding {
                party: blues,
                place: f.hill
            },
            EventKind::BattleBegun { place: f.hill },
        ]
    );
    let battle = *world.battle_at(f.hill).unwrap();
    assert_eq!(battle.since, SimTime(0));
    assert_eq!(world.strength_of(reds).unwrap(), 15);
    assert_eq!(world.strength_of(blues).unwrap(), 10);

    // Nothing happens until a round has passed. Then each does the other
    // its strength in harm, at the same moment.
    assert_eq!(until(&mut world, DAY - 1), vec![]);
    assert_eq!(
        until(&mut world, DAY),
        vec![
            EventKind::ThingHarmed {
                thing: f.red_spear,
                harm: 10,
                total: 10
            },
            EventKind::ThingHarmed {
                thing: f.blue_spear,
                harm: 15,
                total: 15
            },
        ]
    );
    until(&mut world, 2 * DAY);
    assert_eq!(world.harm_of(f.red_spear), 20);
    assert_eq!(world.harm_of(f.blue_spear), 30);

    // The third round takes Blue's spear past the 40 it can take. It
    // still strikes in that round: Red's is hit a third time.
    let third = until(&mut world, 3 * DAY);
    assert!(fell(&third, f.blue_spear, f.hill));
    assert!(third.contains(&EventKind::PartyDisbanded {
        party: blues,
        place: f.hill
    }));
    assert_eq!(
        third.last(),
        Some(&EventKind::BattleEnded { place: f.hill })
    );
    assert!(world.things().get(f.blue_spear).is_err());
    assert!(world.party(blues).is_err());
    assert_eq!(world.harm_of(f.red_spear), 30);
    assert!(world.battle_at(f.hill).is_none());
    assert!(world.is_holding(reds));

    // With nobody to fight, nothing more happens, and the harm stays.
    assert_eq!(until(&mut world, 10 * DAY), vec![]);
    assert_eq!(world.harm_of(f.red_spear), 30);
}

#[test]
fn sides_that_destroy_each_other_in_the_same_round_both_fall() {
    // On ground that belongs to neither, two spears are an even match:
    // each takes its fortieth harm in the fourth round.
    let (mut world, f) = field();
    let form = |world: &mut World, actor: ActorId, thing: ThingId| {
        world
            .apply(&by(
                actor,
                Action::FormParty {
                    members: vec![thing],
                },
            ))
            .map(party_of)
            .unwrap()
    };
    let greens = form(&mut world, f.green, f.green_spear);
    let reds = form(&mut world, f.red, f.red_spear);
    // Green holds first and has the hill, then stands down, which leaves
    // the hill Green's but unheld. Blue goes to war with Green as Red
    // already is, so both are after the same ground and neither's claim
    // can run while the other is there.
    order(&mut world, f.green, Action::Hold { party: greens });
    assert_eq!(world.place(f.hill).unwrap().controller, Some(f.green));
    order(&mut world, f.green, Action::StandDown { party: greens });
    order(
        &mut world,
        f.blue,
        Action::SetStance {
            toward: f.green,
            hostile: true,
        },
    );
    let blues = form(&mut world, f.blue, f.blue_spear);
    order(&mut world, f.blue, Action::Hold { party: blues });
    order(&mut world, f.red, Action::Hold { party: reds });
    assert!(world.battle_at(f.hill).is_some());
    assert_eq!(world.claims().count(), 0);
    assert_eq!(world.strength_of(reds).unwrap(), 10);
    assert_eq!(world.strength_of(blues).unwrap(), 10);

    until(&mut world, 3 * DAY);
    assert_eq!(world.harm_of(f.red_spear), 30);
    assert_eq!(world.harm_of(f.blue_spear), 30);
    let last = until(&mut world, 4 * DAY);
    assert!(fell(&last, f.red_spear, f.hill));
    assert!(fell(&last, f.blue_spear, f.hill));
    assert!(world.party(reds).is_err());
    assert!(world.party(blues).is_err());
    assert!(world.battle_at(f.hill).is_none());
    // Neither was left holding the hill alone for the instant between:
    // no claim began, and it is still Green's.
    assert!(!last
        .iter()
        .any(|event| matches!(event, EventKind::ClaimBegun { .. })));
    assert_eq!(world.claims().count(), 0);
    assert_eq!(world.place(f.hill).unwrap().controller, Some(f.green));
}

#[test]
fn a_place_is_taken_by_beating_its_garrison() {
    let (mut world, f) = field();
    let garrison = hold(&mut world, f.blue, &[f.blue_second]);
    let siege = hold(&mut world, f.red, &[f.red_second_ram]);
    // Blue is on its own ground: 10 and half as much again.
    assert_eq!(world.strength_of(garrison).unwrap(), 15);
    assert_eq!(world.strength_of(siege).unwrap(), 25);
    // While the garrison stands, Red's claim cannot run.
    assert_eq!(world.claims().count(), 0);

    until(&mut world, DAY);
    assert_eq!(world.harm_of(f.blue_second), 25);
    assert_eq!(world.harm_of(f.red_second_ram), 15);
    let second = until(&mut world, 2 * DAY);
    assert!(fell(&second, f.blue_second, f.keep));
    assert_eq!(world.harm_of(f.red_second_ram), 30);
    // The garrison gone, Red holds the keep unopposed and its claim
    // starts from that moment.
    let claim = *world.claim_at(f.keep).expect("the claim is running");
    assert_eq!((claim.by, claim.since), (f.red, SimTime(2 * DAY)));
    until(&mut world, 5 * DAY - 1);
    assert_eq!(world.place(f.keep).unwrap().controller, Some(f.blue));
    let taken = until(&mut world, 5 * DAY);
    assert_eq!(
        taken,
        vec![EventKind::PlaceTaken {
            place: f.keep,
            from: Some(f.blue),
            by: f.red
        }]
    );
    // It is Red's ground now, and Red is the one with the edge there.
    assert_eq!(world.strength_of(siege).unwrap(), 37);
}

#[test]
fn what_falls_leaves_what_it_carried_and_some_of_its_crew_do_not_come_home() {
    let (mut world, f) = field();
    hold(&mut world, f.blue, &[f.blue_second, f.blue_third]);
    let levy = world
        .apply(&by(
            f.red,
            Action::FormParty {
                members: vec![f.red_levy],
            },
        ))
        .map(party_of)
        .unwrap();
    order(&mut world, f.red, Action::Muster { party: levy });
    let people = |world: &World| world.place(f.keep).unwrap().people.unwrap();
    assert_eq!((people(&world).workers, people(&world).serving), (100, 20));
    order(&mut world, f.red, Action::Hold { party: levy });

    // Two spears on their own ground do 30 a round. Red's 10 falls on
    // one of them: the harm is not spread about.
    until(&mut world, DAY);
    assert_eq!(world.harm_of(f.red_levy), 30);
    assert_eq!(world.harm_of(f.blue_second), 10);
    assert_eq!(world.harm_of(f.blue_third), 0);

    let second = until(&mut world, 2 * DAY);
    assert!(fell(&second, f.red_levy, f.keep));
    assert!(second.contains(&EventKind::CrewFell {
        party: levy,
        home: f.keep,
        dead: 5,
        spared: 15,
    }));
    // Five of the twenty are dead: the keep has 95 workers, none of them
    // serving.
    assert_eq!((people(&world).workers, people(&world).serving), (95, 0));
    assert_eq!(people(&world).free(), 95);
    // The ore it carried and the banner fitted to it lie where it fell,
    // still Red's.
    assert_eq!(
        world.things().quantity(Holder::Place(f.keep), f.red, f.ore),
        500
    );
    let banner = world.things().get(f.red_banner).unwrap();
    assert_eq!(
        (banner.holder, banner.owner),
        (Holder::Place(f.keep), f.red)
    );
    // The harm the fallen thing carried is not left behind as a record.
    assert_eq!(world.harm_of(f.red_levy), 0);
    assert_eq!(world.harm_of(f.blue_second), 20);
    assert!(world.battle_at(f.keep).is_none());

    // The keep is Blue's, and with nobody of Red's holding it Blue can
    // take what Red has lying there: the ore, the banner, and the spear
    // and the ram that stood by and took no part.
    let did = order(
        &mut world,
        f.blue,
        Action::Seize {
            place: f.keep,
            from: f.red,
        },
    );
    assert_eq!(
        did.last(),
        Some(&EventKind::Seized {
            place: f.keep,
            from: f.red,
            by: f.blue,
            things: 4
        })
    );
    assert_eq!(
        world
            .things()
            .quantity(Holder::Place(f.keep), f.blue, f.ore),
        500
    );
    for thing in [f.red_banner, f.red_second, f.red_second_ram] {
        assert_eq!(world.things().get(thing).unwrap().owner, f.blue);
    }
}

#[test]
fn harm_falls_first_on_what_can_take_least_and_a_cart_falls_at_once() {
    let (mut world, f) = field();
    // Blue first, so the hill is Blue's; then Blue is beaten off it.
    let blues = hold(&mut world, f.blue, &[f.blue_cart, f.blue_spear]);
    assert_eq!(world.strength_of(blues).unwrap(), 15);
    let reds = hold(&mut world, f.red, &[f.red_ram]);

    // The ram's 25: the cart takes none of it to destroy, and all of it
    // goes on to the spear.
    let first = until(&mut world, DAY);
    assert!(fell(&first, f.blue_cart, f.hill));
    assert_eq!(world.harm_of(f.blue_spear), 25);
    assert_eq!(world.harm_of(f.red_ram), 15);
    assert!(world.party(blues).is_ok());

    // The second 25 is more than the spear has left; what is over is
    // wasted, there being nothing else of Blue's to hit.
    let second = until(&mut world, 2 * DAY);
    assert!(fell(&second, f.blue_spear, f.hill));
    assert!(world.party(blues).is_err());
    assert_eq!(world.harm_of(f.red_ram), 30);
    assert!(world.is_holding(reds));
    assert_eq!(world.claim_at(f.hill).map(|claim| claim.by), Some(f.red));
}

#[test]
fn a_side_with_two_enemies_shares_its_harm_between_them() {
    // Green holds first and so has the hill and the edge on it.
    let three = |all_at_war: bool| {
        let (mut world, f) = field();
        if all_at_war {
            order(
                &mut world,
                f.blue,
                Action::SetStance {
                    toward: f.green,
                    hostile: true,
                },
            );
        }
        hold(&mut world, f.green, &[f.green_spear]);
        hold(&mut world, f.red, &[f.red_ram]);
        hold(&mut world, f.blue, &[f.blue_spear]);
        until(&mut world, DAY);
        (world, f)
    };

    // Blue and Green at peace: both put everything into Red, Green with
    // 15 on its own ground and Blue with 10. Red's 25 is split, and the
    // odd one goes to the first of them.
    let (world, f) = three(false);
    assert_eq!(world.harm_of(f.red_ram), 25);
    assert_eq!(world.harm_of(f.blue_spear), 13);
    assert_eq!(world.harm_of(f.green_spear), 12);

    // All three at war: Blue's 10 goes 5 and 5, Green's 15 goes 8 to Red
    // and 7 to Blue.
    let (world, f) = three(true);
    assert_eq!(world.harm_of(f.red_ram), 5 + 8);
    assert_eq!(world.harm_of(f.blue_spear), 13 + 7);
    assert_eq!(world.harm_of(f.green_spear), 12 + 5);
}

#[test]
fn standing_down_or_leaving_ends_a_battle_and_passing_through_is_no_part_of_one() {
    let (mut world, f) = field();
    let reds = hold(&mut world, f.red, &[f.red_spear]);
    let blues = hold(&mut world, f.blue, &[f.blue_spear]);
    // Blue's cart is there too, in a party of its own with no orders to
    // hold.
    let cart = world
        .apply(&by(
            f.blue,
            Action::FormParty {
                members: vec![f.blue_cart],
            },
        ))
        .map(party_of)
        .unwrap();
    until(&mut world, DAY);
    assert_eq!(world.harm_of(f.blue_spear), 15);

    let stood = order(&mut world, f.blue, Action::StandDown { party: blues });
    assert!(stood.contains(&EventKind::BattleEnded { place: f.hill }));
    assert_eq!(until(&mut world, 5 * DAY), vec![]);
    assert_eq!(world.harm_of(f.blue_spear), 15);
    assert_eq!(world.harm_of(f.red_spear), 10);
    // The cart, which would have fallen to the first harm to reach it,
    // was never in the fight.
    assert!(world.party(cart).is_ok());
    assert!(world.things().get(f.blue_cart).is_ok());

    // Coming back mends nothing: the next round starts from the harm
    // already taken. Blue's spear has 25 left and Red does 15 a round.
    let again = order(&mut world, f.blue, Action::Hold { party: blues });
    assert!(again.contains(&EventKind::BattleBegun { place: f.hill }));
    until(&mut world, 6 * DAY);
    assert_eq!(world.harm_of(f.blue_spear), 30);

    // Marching off ends it as standing down does.
    let speeds = world.party_speeds(blues).unwrap();
    let steps = world
        .fastest_way(&speeds, f.hill, f.keep)
        .unwrap()
        .expect("there is a road");
    let left = order(
        &mut world,
        f.blue,
        Action::Travel {
            party: blues,
            steps,
        },
    );
    assert!(left.contains(&EventKind::BattleEnded { place: f.hill }));
    assert!(world.battle_at(f.hill).is_none());
    assert!(world.is_holding(reds));
}

#[test]
fn peace_ends_a_battle_and_war_starts_one_between_parties_already_holding() {
    let (mut world, f) = field();
    hold(&mut world, f.green, &[f.green_spear]);
    hold(&mut world, f.blue, &[f.blue_spear]);
    // Blue and Green are at peace: both hold the hill and nothing comes
    // of it.
    assert!(world.battle_at(f.hill).is_none());
    assert_eq!(until(&mut world, 3 * DAY), vec![]);

    let war = order(
        &mut world,
        f.green,
        Action::SetStance {
            toward: f.blue,
            hostile: true,
        },
    );
    assert!(war.contains(&EventKind::BattleBegun { place: f.hill }));
    until(&mut world, 4 * DAY);
    assert_eq!(world.harm_of(f.blue_spear), 15);
    assert_eq!(world.harm_of(f.green_spear), 10);

    let peace = order(
        &mut world,
        f.green,
        Action::SetStance {
            toward: f.blue,
            hostile: false,
        },
    );
    assert!(peace.contains(&EventKind::BattleEnded { place: f.hill }));
    assert_eq!(until(&mut world, 10 * DAY), vec![]);
}

#[test]
fn with_no_fighting_rule_nobody_fights() {
    let (mut world, f) = field_with(Rules {
        claim_after: Some(Span(3 * DAY)),
        ..Rules::default()
    });
    let reds = hold(&mut world, f.red, &[f.red_spear]);
    let blues = hold(&mut world, f.blue, &[f.blue_spear]);
    assert_eq!(until(&mut world, 30 * DAY), vec![]);
    assert_eq!(world.battles().count(), 0);
    assert_eq!(world.harm_of(f.red_spear), 0);
    assert!(world.is_holding(reds) && world.is_holding(blues));
    // Strength is still what the designs say, with no edge for anyone.
    assert_eq!(world.strength_of(reds).unwrap(), 10);
}

#[test]
fn rules_no_world_could_run_by_are_refused() {
    let refused = |rules: Rules| {
        let mut b = WorldBuilder::new(7, Calendar::new(DAY, YEAR_DAYS).unwrap());
        b.rules(rules).unwrap_err()
    };
    let fighting = Fighting {
        every: Span(DAY),
        home_edge: Share(0),
        crew_lost: Share(0),
    };
    let no_time = SimError::InvalidDefinition("a rule's period must be a positive time");
    let too_much = SimError::InvalidDefinition("a share cannot be more than the whole");
    for rules in [
        Rules {
            fighting: Some(Fighting {
                every: Span(0),
                ..fighting
            }),
            ..Rules::default()
        },
        Rules {
            pay_every: Some(Span(0)),
            ..Rules::default()
        },
        Rules {
            supply_every: Some(Span(0)),
            ..Rules::default()
        },
    ] {
        assert_eq!(refused(rules), no_time);
    }
    for fighting in [
        Fighting {
            home_edge: Share(10_001),
            ..fighting
        },
        Fighting {
            crew_lost: Share(10_001),
            ..fighting
        },
    ] {
        let rules = Rules {
            fighting: Some(fighting),
            ..Rules::default()
        };
        assert_eq!(refused(rules), too_much);
    }
}

#[test]
fn a_battle_picks_up_where_it_was_saved() {
    let going = || {
        let (mut world, f) = field();
        hold(&mut world, f.blue, &[f.blue_second, f.blue_third]);
        hold(&mut world, f.red, &[f.red_second, f.red_second_ram]);
        (world, f)
    };
    let (mut straight, f) = going();
    straight.advance_to(SimTime(20 * DAY)).unwrap();
    straight.check().unwrap();

    let (mut saved, _) = going();
    saved.advance_to(SimTime(DAY)).unwrap();
    assert!(saved.battle_at(f.keep).is_some());
    let mut restored = World::restore(&saved.snapshot().unwrap()).unwrap();
    restored.check().unwrap();
    assert_eq!(restored.digest().unwrap(), saved.digest().unwrap());
    assert_eq!(restored.battle_at(f.keep), saved.battle_at(f.keep));
    assert_eq!(
        restored.harm_of(f.blue_second),
        saved.harm_of(f.blue_second)
    );
    assert!(restored.harm_of(f.blue_second) > 0);
    restored.advance_to(SimTime(20 * DAY)).unwrap();
    assert_eq!(restored.digest().unwrap(), straight.digest().unwrap());
    // And it came to an end: one side or the other is gone.
    assert!(straight.battle_at(f.keep).is_none());
}

#[test]
fn a_host_can_take_a_battle_in_hand_and_say_how_it_went() {
    let (mut world, f) = field();
    let reds = hold(&mut world, f.red, &[f.red_spear]);
    let blues = hold(&mut world, f.blue, &[f.blue_spear]);
    assert!(!world.battle_at(f.hill).unwrap().in_hand());

    // The sides as the world measures them, which is where a host starts.
    // Red had the hill first, so it fights on its own ground.
    let sides = world.sides_at(f.hill).unwrap();
    assert_eq!(sides.len(), 2);
    assert_eq!(
        sides[&f.red],
        Side {
            strength: 15,
            members: vec![Member {
                left: 40,
                thing: f.red_spear,
                party: reds
            }],
        }
    );
    assert_eq!(
        sides[&f.blue],
        Side {
            strength: 10,
            members: vec![Member {
                left: 40,
                thing: f.blue_spear,
                party: blues
            }],
        }
    );

    // While the world is fighting the battle, nobody else says how it goes.
    ruled_out(
        &mut world,
        fought(f.hill, &[(f.blue_spear, 5)]),
        SimError::NotInHand(f.hill),
    );
    let took = rule(&mut world, Ruling::TakeOver { place: f.hill });
    assert_eq!(took, vec![EventKind::BattleTakenOver { place: f.hill }]);
    assert!(world.battle_at(f.hill).unwrap().in_hand());
    ruled_out(
        &mut world,
        Ruling::TakeOver { place: f.hill },
        SimError::NothingToDo,
    );

    // In hand, the world fights none of it. Left to itself, Blue's spear
    // would have fallen on the third day.
    assert_eq!(until(&mut world, 3 * DAY), vec![]);
    assert_eq!(world.harm_of(f.red_spear), 0);
    assert_eq!(world.harm_of(f.blue_spear), 0);
    assert!(world.battle_at(f.hill).unwrap().in_hand());

    // A battle in hand is saved and comes back in hand.
    let restored = World::restore(&world.snapshot().unwrap()).unwrap();
    restored.check().unwrap();
    assert_eq!(restored.digest().unwrap(), world.digest().unwrap());
    assert!(restored.battle_at(f.hill).unwrap().in_hand());

    // The host says what was done, and may say it against the odds: here
    // the weaker side has much the better of it.
    let first = rule(
        &mut world,
        fought(f.hill, &[(f.red_spear, 39), (f.blue_spear, 5)]),
    );
    assert_eq!(
        first,
        vec![
            EventKind::ThingHarmed {
                thing: f.red_spear,
                harm: 39,
                total: 39
            },
            EventKind::ThingHarmed {
                thing: f.blue_spear,
                harm: 5,
                total: 5
            },
        ]
    );
    assert_eq!(world.sides_at(f.hill).unwrap()[&f.red].members[0].left, 1);

    // One more and Red's spear has taken all it could. It falls as it
    // would in a round of the world's own, and the battle is over.
    let last = rule(&mut world, fought(f.hill, &[(f.red_spear, 1)]));
    assert!(fell(&last, f.red_spear, f.hill));
    assert!(last.contains(&EventKind::PartyDisbanded {
        party: reds,
        place: f.hill
    }));
    assert!(last.contains(&EventKind::BattleEnded { place: f.hill }));
    assert!(world.battle_at(f.hill).is_none());
    assert!(world.party(reds).is_err());
    assert!(world.is_holding(blues));
    assert_eq!(world.harm_of(f.blue_spear), 5);
    // Blue is left holding Red's hill unopposed, and its claim runs from
    // that moment like any other.
    let claim = world.claim_at(f.hill).unwrap();
    assert_eq!((claim.by, claim.since), (f.blue, SimTime(3 * DAY)));
    until(&mut world, 6 * DAY);
    assert_eq!(world.place(f.hill).unwrap().controller, Some(f.blue));

    // Four commands and three rulings were accepted; the refused were not.
    assert_eq!(world.inputs_applied(), 7);
    // Nothing is left in hand to give back.
    ruled_out(
        &mut world,
        Ruling::HandBack { place: f.hill },
        SimError::NoBattle(f.hill),
    );
}

#[test]
fn a_battle_handed_back_goes_on_a_whole_round_later() {
    let (mut world, f) = field();
    hold(&mut world, f.red, &[f.red_spear]);
    hold(&mut world, f.blue, &[f.blue_spear]);
    // Half a day in, with the first round half a day off, the host takes
    // the battle, plays what comes to one round of it, and gives it back.
    until(&mut world, DAY / 2);
    ruled_out(
        &mut world,
        Ruling::HandBack { place: f.hill },
        SimError::NothingToDo,
    );
    rule(&mut world, Ruling::TakeOver { place: f.hill });
    rule(
        &mut world,
        fought(f.hill, &[(f.red_spear, 10), (f.blue_spear, 15)]),
    );
    let back = rule(&mut world, Ruling::HandBack { place: f.hill });
    assert_eq!(back, vec![EventKind::BattleHandedBack { place: f.hill }]);
    assert!(!world.battle_at(f.hill).unwrap().in_hand());
    ruled_out(
        &mut world,
        Ruling::HandBack { place: f.hill },
        SimError::NothingToDo,
    );
    ruled_out(
        &mut world,
        fought(f.hill, &[(f.blue_spear, 5)]),
        SimError::NotInHand(f.hill),
    );

    // The round that was coming at the end of the first day was called
    // off. The next is a whole day after the handing back, so what the
    // host played is not fought over again.
    assert_eq!(until(&mut world, DAY + DAY / 2 - 1), vec![]);
    assert_eq!(
        until(&mut world, DAY + DAY / 2),
        vec![
            EventKind::ThingHarmed {
                thing: f.red_spear,
                harm: 10,
                total: 20
            },
            EventKind::ThingHarmed {
                thing: f.blue_spear,
                harm: 15,
                total: 30
            },
        ]
    );
}

#[test]
fn a_ruling_is_held_to_what_is_really_there() {
    let (mut world, f) = field();
    hold(&mut world, f.red, &[f.red_spear]);
    hold(&mut world, f.blue, &[f.blue_spear]);
    // Green holds the hill too. Blue has a spear holding the keep, where
    // nobody is fighting, and a cart at the hill in a party that is not
    // holding. Red's ram stands loose at the hill.
    hold(&mut world, f.green, &[f.green_spear]);
    hold(&mut world, f.blue, &[f.blue_second]);
    world
        .apply(&by(
            f.blue,
            Action::FormParty {
                members: vec![f.blue_cart],
            },
        ))
        .unwrap();
    // Red makes its peace with Green, which leaves Green holding the hill
    // with no enemy on it while Red and Blue fight on.
    order(
        &mut world,
        f.red,
        Action::SetStance {
            toward: f.green,
            hostile: false,
        },
    );
    assert!(world.battle_at(f.hill).is_some());
    assert!(world.battle_at(f.keep).is_none());

    // Where there is no battle there is nothing to take, say or give back.
    for ruling in [
        Ruling::TakeOver { place: f.keep },
        fought(f.keep, &[(f.blue_second, 5)]),
        Ruling::HandBack { place: f.keep },
    ] {
        ruled_out(&mut world, ruling, SimError::NoBattle(f.keep));
    }

    rule(&mut world, Ruling::TakeOver { place: f.hill });
    // Saying nothing, or that something took no harm, changes nothing.
    ruled_out(&mut world, fought(f.hill, &[]), SimError::NothingToDo);
    ruled_out(
        &mut world,
        fought(f.hill, &[(f.blue_spear, 0)]),
        SimError::NothingToDo,
    );
    // Only what stands in the battle can be harmed in it: not a thing
    // standing loose, nor one in a party that is not holding, nor one
    // holding somewhere else, nor one with no enemy there.
    for thing in [f.red_ram, f.blue_cart, f.blue_second, f.green_spear] {
        ruled_out(
            &mut world,
            fought(f.hill, &[(thing, 5)]),
            SimError::NotInBattle {
                thing,
                place: f.hill,
            },
        );
    }
    let nothing = ThingId(999_999);
    ruled_out(
        &mut world,
        fought(f.hill, &[(nothing, 5)]),
        SimError::UnknownThing(nothing),
    );
    // One thing wrong and none of it happens.
    ruled_out(
        &mut world,
        fought(f.hill, &[(f.blue_spear, 5), (f.red_ram, 5)]),
        SimError::NotInBattle {
            thing: f.red_ram,
            place: f.hill,
        },
    );
    assert_eq!(world.harm_of(f.blue_spear), 0);
}

#[test]
fn what_a_host_says_fell_falls_as_in_a_round_of_the_worlds_own() {
    let (mut world, f) = field();
    let garrison = hold(&mut world, f.blue, &[f.blue_second]);
    let levy = world
        .apply(&by(
            f.red,
            Action::FormParty {
                members: vec![f.red_levy],
            },
        ))
        .map(party_of)
        .unwrap();
    order(&mut world, f.red, Action::Muster { party: levy });
    order(&mut world, f.red, Action::Hold { party: levy });
    let people = |world: &World| world.place(f.keep).unwrap().people.unwrap();
    assert_eq!((people(&world).workers, people(&world).serving), (100, 20));

    rule(&mut world, Ruling::TakeOver { place: f.keep });
    // Both are said to have fallen at once, the levy to far more than it
    // could take.
    let end = rule(
        &mut world,
        fought(f.keep, &[(f.red_levy, 1_000), (f.blue_second, 40)]),
    );
    assert!(fell(&end, f.red_levy, f.keep));
    assert!(fell(&end, f.blue_second, f.keep));
    assert!(!end
        .iter()
        .any(|event| matches!(event, EventKind::ThingHarmed { .. })));
    assert_eq!(world.harm_of(f.red_levy), 0);
    assert_eq!(world.harm_of(f.blue_second), 0);
    assert!(world.party(levy).is_err());
    assert!(world.party(garrison).is_err());
    assert_eq!(end.last(), Some(&EventKind::BattleEnded { place: f.keep }));

    // A quarter of the levy's twenty died with it, as the rules say, and
    // the rest went home.
    assert!(end.contains(&EventKind::CrewFell {
        party: levy,
        home: f.keep,
        dead: 5,
        spared: 15,
    }));
    assert_eq!((people(&world).workers, people(&world).serving), (95, 0));
    // What it carried and what was fitted to it lie where it fell.
    assert_eq!(
        world.things().quantity(Holder::Place(f.keep), f.red, f.ore),
        500
    );
    let banner = world.things().get(f.red_banner).unwrap();
    assert_eq!(
        (banner.holder, banner.owner),
        (Holder::Place(f.keep), f.red)
    );
    // The garrison fell too, but Red was not left holding the keep alone
    // for the instant between: no claim began, and it is still Blue's.
    assert!(!end
        .iter()
        .any(|event| matches!(event, EventKind::ClaimBegun { .. })));
    assert_eq!(world.claims().count(), 0);
    assert_eq!(world.place(f.keep).unwrap().controller, Some(f.blue));
}

#[test]
fn a_battle_that_was_played_replays_exactly() {
    let (world, f) = field();
    let mut session = Session::begin(world, MemoryStore::default()).unwrap();
    for (actor, thing) in [(f.red, f.red_spear), (f.blue, f.blue_spear)] {
        let members = vec![thing];
        let party = session
            .apply(by(actor, Action::FormParty { members }))
            .map(party_of)
            .unwrap();
        session.apply(by(actor, Action::Hold { party })).unwrap();
    }
    // The world fights the first round: 10 to Red's spear, 15 to Blue's.
    // Then the host takes the battle, and a day later says what it did.
    session.advance(SimTime(DAY)).unwrap();
    session.rule(Ruling::TakeOver { place: f.hill }).unwrap();
    session.advance(SimTime(2 * DAY)).unwrap();
    session
        .rule(fought(f.hill, &[(f.red_spear, 7), (f.blue_spear, 3)]))
        .unwrap();
    let then = session.world().moment();
    let digest_then = session.world().digest().unwrap();

    // A refused ruling is not recorded.
    let logged = session.store().inputs().len();
    assert!(matches!(
        session.rule(Ruling::Fought {
            place: f.hill,
            harm: BTreeMap::new()
        }),
        Err(SessionError::Sim(SimError::NothingToDo))
    ));
    assert_eq!(session.store().inputs().len(), logged);

    // Handed back at the end of the second day, the world fights on: 27
    // and 33 after the third day, and on the fourth Blue's spear falls.
    session.rule(Ruling::HandBack { place: f.hill }).unwrap();
    session.advance(SimTime(5 * DAY)).unwrap();
    assert_eq!(session.world().harm_of(f.red_spear), 37);
    assert!(session.world().things().get(f.blue_spear).is_err());
    assert!(session.world().battle_at(f.hill).is_none());
    let digest_end = session.world().digest().unwrap();

    // The rulings were recorded in among the commands.
    let rulings = |session: &Session<MemoryStore>| {
        session
            .store()
            .inputs()
            .iter()
            .filter(|entry| matches!(entry.input, Input::Ruling(_)))
            .count()
    };
    assert_eq!((session.store().inputs().len(), rulings(&session)), (7, 3));

    // Back to just after the host had its say. No snapshot was taken
    // since the start, so the world is rebuilt from there by going
    // through the commands and the rulings again.
    session.rewind(then).unwrap();
    assert_eq!(session.world().moment(), then);
    assert_eq!(session.world().digest().unwrap(), digest_then);
    session.world().check().unwrap();
    assert_eq!(session.world().harm_of(f.red_spear), 17);
    assert_eq!(session.world().harm_of(f.blue_spear), 18);
    assert!(session.world().battle_at(f.hill).unwrap().in_hand());
    assert_eq!((session.store().inputs().len(), rulings(&session)), (6, 2));

    // And the same again from there comes to the same end.
    session.rule(Ruling::HandBack { place: f.hill }).unwrap();
    session.advance(SimTime(5 * DAY)).unwrap();
    assert_eq!(session.world().digest().unwrap(), digest_end);
}
