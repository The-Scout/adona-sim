//! Marshals: standing orders that keep a guard on what an actor controls
//! and send what can be spared against the enemies it knows of.

mod common;

use adona_sim::actors::ActorSpec;
use adona_sim::catalog::{CommoditySpec, DesignSpec, Grade, Keep, Mass, ModeSpec, Speed};
use adona_sim::crews::CrewEnd;
use adona_sim::events::{Event, EventKind};
use adona_sim::ids::*;
use adona_sim::knowledge::{Force, Presence};
use adona_sim::ledger::{Money, Share};
use adona_sim::limits::{Limits, Resource};
use adona_sim::marshals::{Errand, Orders, Strike};
use adona_sim::parties::Whereabouts;
use adona_sim::places::{PeopleSpec, PlaceSpec, Position, Taxes};
use adona_sim::routes::{Distance, RouteSpec};
use adona_sim::rules::{Fighting, Rules};
use adona_sim::tempers::Temper;
use adona_sim::things::Holder;
use adona_sim::time::{Calendar, SimTime, Span};
use adona_sim::{Action, SimError, World, WorldBuilder};
use common::{assert_refused, by, party_of, tags, DAY, YEAR_DAYS};

const WEEK: u64 = 7 * DAY;
/// The fort is 20 km from the ford and the ford 30 km from the town; a
/// pike marches at 2 m/s.
const TO_FORD: u64 = 10_000;
const TO_TOWN: u64 = 25_000;

/// Red's fort, a ford that is nobody's down the road, and Blue's town
/// beyond it. The fort and the town have a hundred workers each, paid
/// five coin a day. Red and Blue are at war; Green is at peace with both.
///
/// A pike does 10 harm a round and takes 40. It takes ten people to work
/// one, it carries a hundred kilos, and where there are supply periods
/// it eats two loaves in each. A wall cannot move.
struct March {
    red: ActorId,
    blue: ActorId,
    green: ActorId,
    fort: PlaceId,
    ford: PlaceId,
    town: PlaceId,
    bread: CommodityId,
    pike: DesignId,
    wall: DesignId,
    /// At the fort, in the order they were made.
    red_pikes: Vec<ThingId>,
    /// Green's, standing loose at the fort.
    green_pikes: Vec<ThingId>,
    /// The first is manned from the town and holds the place it starts
    /// at; the rest stand loose at the town.
    blue_pikes: Vec<ThingId>,
    /// Green's loaves at the fort, if it has any.
    green_bread: Option<ThingId>,
}

/// What a world of marches is made with.
struct Making {
    rules: Rules,
    reds: usize,
    blues: usize,
    red_funds: i64,
    /// Whether Red starts out knowing the ford and the town.
    charted: bool,
    /// Loaves each of them has lying at the fort.
    red_bread: u64,
    green_bread: u64,
    /// Whether Blue's first pike starts out holding Red's fort and not
    /// its own town.
    raid: bool,
    /// Whether the ford is Red's from the start and not nobody's.
    ford_is_reds: bool,
    /// Whether the ford is Green's from the start.
    ford_is_greens: bool,
}

impl Default for Making {
    fn default() -> Making {
        Making {
            rules: fighting(),
            reds: 5,
            blues: 1,
            red_funds: 1_000,
            charted: true,
            red_bread: 0,
            green_bread: 0,
            raid: false,
            ford_is_reds: false,
            ford_is_greens: false,
        }
    }
}

/// A round a day; the side on its own ground is half as strong again; a
/// quarter of a lost thing's crew die with it; claims take three days.
/// Crews serve unpaid and nothing is used up.
fn fighting() -> Rules {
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

fn march(making: Making) -> (World, March) {
    let mut b = WorldBuilder::new(13, Calendar::new(DAY, YEAR_DAYS).unwrap());
    b.rules(making.rules).unwrap();
    let coin = b.currency("coin").unwrap();
    let road = b
        .mode(ModeSpec {
            key: "road".into(),
            name: "Road".into(),
        })
        .unwrap();
    let actor = |b: &mut WorldBuilder, key: &str, funds: i64| {
        let id = b
            .actor(ActorSpec {
                key: key.into(),
                name: key.into(),
                currency: coin,
                tags: tags(&[]),
            })
            .unwrap();
        if funds > 0 {
            b.issue(id, Money(funds)).unwrap();
        }
        id
    };
    let red = actor(&mut b, "red", making.red_funds);
    let blue = actor(&mut b, "blue", 1_000);
    let green = actor(&mut b, "green", 5_000);
    let fort_folk = actor(&mut b, "fort folk", 0);
    let town_folk = actor(&mut b, "town folk", 0);
    b.hostile(red, blue).unwrap();

    let place = |b: &mut WorldBuilder,
                 key: &str,
                 x: i64,
                 controller: Option<ActorId>,
                 folk: Option<ActorId>| {
        b.place(PlaceSpec {
            key: key.into(),
            name: key.into(),
            position: Position { x, y: 0 },
            controller,
            people: folk.map(|households| PeopleSpec {
                households,
                workers: 100,
                wage: Money(5),
                living: None,
            }),
            taxes: Taxes::default(),
            tags: tags(&[]),
        })
        .unwrap()
    };
    let fort = place(&mut b, "fort", 0, Some(red), Some(fort_folk));
    let ford = place(
        &mut b,
        "ford",
        20_000,
        making
            .ford_is_reds
            .then_some(red)
            .or(making.ford_is_greens.then_some(green)),
        None,
    );
    let town = place(&mut b, "town", 50_000, Some(blue), Some(town_folk));
    let mut route = |key: &str, a: PlaceId, b_end: PlaceId, metres: u64| {
        b.route(RouteSpec {
            key: key.into(),
            a,
            b: b_end,
            mode: road,
            length: Distance(metres),
        })
        .unwrap();
    };
    route("fort-ford", fort, ford, 20_000);
    route("ford-town", ford, town, 30_000);

    let bread = b
        .commodity(CommoditySpec {
            key: "bread".into(),
            name: "bread".into(),
            unit: "kg".into(),
            unit_mass: Mass(1_000),
            tags: tags(&[]),
        })
        .unwrap();
    let pike = b
        .design(DesignSpec {
            key: "pike".into(),
            name: "pike".into(),
            mass: Mass(1_000_000),
            carries: Mass(100_000),
            speeds: [(road, Speed(2_000))].into(),
            crew: 10,
            upkeep: vec![Keep {
                commodity: bread,
                quantity: 2,
            }],
            strength: 10,
            toughness: 40,
            ..DesignSpec::default()
        })
        .unwrap();
    let wall = b
        .design(DesignSpec {
            key: "wall".into(),
            name: "wall".into(),
            mass: Mass(9_000_000),
            strength: 5,
            toughness: 500,
            ..DesignSpec::default()
        })
        .unwrap();

    let put = |b: &mut WorldBuilder, owner: ActorId, place: PlaceId, count: usize| {
        (0..count)
            .map(|_| {
                b.serial(owner, Holder::Place(place), pike, Grade(1))
                    .unwrap()
            })
            .collect::<Vec<ThingId>>()
    };
    let red_pikes = put(&mut b, red, fort, making.reds);
    let green_pikes = put(&mut b, green, fort, 3);
    let post = if making.raid { fort } else { town };
    let mut blue_pikes = put(&mut b, blue, post, making.blues.min(1));
    blue_pikes.extend(put(&mut b, blue, town, making.blues.saturating_sub(1)));
    if let Some(first) = blue_pikes.first() {
        let party = b.party(blue, post, &[*first]).unwrap();
        b.muster(party, town).unwrap();
        b.hold(party).unwrap();
    }
    let loaves = |b: &mut WorldBuilder, owner: ActorId, count: u64| {
        (count > 0).then(|| {
            b.bulk(owner, Holder::Place(fort), bread, Grade(1), count)
                .unwrap()
        })
    };
    loaves(&mut b, red, making.red_bread);
    let green_bread = loaves(&mut b, green, making.green_bread);
    // Green has been everywhere; Red only if the test says so. Asked
    // last, so that what they know is how things stand at the start.
    for place in [fort, ford, town] {
        b.acquaint(green, place).unwrap();
        if making.charted {
            b.acquaint(red, place).unwrap();
        }
    }

    let mut world = b.build().unwrap();
    world.take_events();
    let march = March {
        red,
        blue,
        green,
        fort,
        ford,
        town,
        bread,
        pike,
        wall,
        red_pikes,
        green_pikes,
        blue_pikes,
        green_bread,
    };
    (world, march)
}

/// Orders to keep two pikes on every place and no more.
fn guard_only(m: &March) -> Orders {
    Orders {
        design: m.pike,
        guard: 2,
        most: None,
        strike: None,
    }
}

/// Orders to keep two pikes on every place and march the rest on any
/// enemy place they are at least a match for.
fn guard_and_strike(m: &March) -> Orders {
    Orders {
        design: m.pike,
        guard: 2,
        most: None,
        strike: Some(Strike {
            odds: 100,
            packs: 0,
            free_ground: false,
        }),
    }
}

/// Leaves Red's forces standing orders, looked over once a day.
fn appoint(world: &mut World, m: &March, orders: Orders) {
    give(
        world,
        m.red,
        Action::Marshal {
            every: Span(DAY),
            orders: Some(orders),
        },
    );
}

/// Gives a command and returns what it did.
fn give(world: &mut World, actor: ActorId, action: Action) -> Vec<EventKind> {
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

/// The columns a marshal sent in some stretch of time: which party, from
/// where, to where.
fn sent(events: &[EventKind]) -> Vec<(PartyId, PlaceId, PlaceId)> {
    events
        .iter()
        .filter_map(|event| match event {
            EventKind::ColumnSent { party, from, to } => Some((*party, *from, *to)),
            _ => None,
        })
        .collect()
}

/// The parties formed in some stretch of time, in order.
fn formed(events: &[EventKind]) -> Vec<PartyId> {
    events
        .iter()
        .filter_map(|event| match event {
            EventKind::PartyFormed { party, .. } => Some(*party),
            _ => None,
        })
        .collect()
}

/// The things that are members of a party, in the order they were made.
fn members(world: &World, party: PartyId) -> Vec<ThingId> {
    world
        .things()
        .at(Holder::Party(party))
        .map(|thing| thing.id)
        .collect()
}

fn serving(world: &World, place: PlaceId) -> u64 {
    world.place(place).unwrap().people.unwrap().serving
}

#[test]
fn a_marshal_keeps_a_guard_on_what_its_actor_controls() {
    // Crews are paid by the week here, in advance.
    let (mut world, m) = march(Making {
        rules: Rules {
            pay_every: Some(Span(WEEK)),
            ..fighting()
        },
        reds: 3,
        blues: 0,
        ..Making::default()
    });
    assert_eq!(
        give(
            &mut world,
            m.red,
            Action::Marshal {
                every: Span(DAY),
                orders: Some(guard_only(&m)),
            },
        ),
        vec![EventKind::MarshalAppointed { actor: m.red }]
    );
    assert_eq!(world.marshal_of(m.red).unwrap().orders, guard_only(&m));
    // Nothing happens until its first review, a day on.
    assert_eq!(until(&mut world, DAY - 1), vec![]);

    // Then two of the three pikes at the fort are formed up, manned by
    // twenty of its people, and told to hold. Twenty people at five coin
    // a day for a week is 700 of Red's 1,000.
    let events = until(&mut world, DAY);
    let guard = match formed(&events).as_slice() {
        [guard] => *guard,
        other => panic!("expected one party to be formed, got {other:?}"),
    };
    assert_eq!(members(&world, guard), m.red_pikes[..2]);
    assert!(events.contains(&EventKind::CrewMustered {
        party: guard,
        home: m.fort,
        count: 20,
    }));
    assert!(events.contains(&EventKind::PartyHolding {
        party: guard,
        place: m.fort,
    }));
    assert!(world.is_holding(guard));
    assert_eq!(serving(&world, m.fort), 20);
    assert_eq!(world.funds(m.red).unwrap(), Money(300));
    // The third is not wanted and stays where it was.
    assert_eq!(
        world.things().get(m.red_pikes[2]).unwrap().holder,
        Holder::Place(m.fort)
    );
    // It guards what Red has and goes nowhere, though Red knows the
    // town to be undefended.
    assert_eq!(sent(&events), vec![]);

    // A guard that is in place needs nothing done: the reviews of the
    // next six days change nothing at all.
    assert_eq!(until(&mut world, 8 * DAY - 1), vec![]);

    // On the eighth day the week's pay falls due and Red has 300 of the
    // 700. The crew goes home, and the review that follows cannot raise
    // another for the same want of money.
    let events = until(&mut world, 8 * DAY);
    assert!(events.contains(&EventKind::CrewReleased {
        party: guard,
        home: m.fort,
        count: 20,
        why: CrewEnd::Unpaid,
    }));
    assert!(!world.is_holding(guard));
    assert_eq!(serving(&world, m.fort), 0);
    assert_eq!(world.funds(m.red).unwrap(), Money(300));

    // With money in hand again the next review mans the same party and
    // has it hold, without forming another.
    give(
        &mut world,
        m.green,
        Action::Pay {
            to: m.red,
            amount: Money(1_000),
        },
    );
    let events = until(&mut world, 9 * DAY);
    assert_eq!(formed(&events), vec![]);
    assert!(world.is_holding(guard));
    assert_eq!(serving(&world, m.fort), 20);
    assert_eq!(world.funds(m.red).unwrap(), Money(600));
}

#[test]
fn a_marshal_sends_what_it_can_spare_against_an_enemy_it_can_beat() {
    let (mut world, m) = march(Making::default());
    let orders = guard_and_strike(&m);
    appoint(&mut world, &m, orders);

    // The first review puts all five pikes under arms: two as the guard
    // and the other three as a party of their own, fifty of the fort's
    // people between them. The three are more than the guard needs, and
    // Red remembers one pike holding the town: 15 strength on its own
    // ground and 40 to take, which is 600 against their 30 times 120.
    // They march.
    let events = until(&mut world, DAY);
    let (guard, column) = match formed(&events).as_slice() {
        [guard, column] => (*guard, *column),
        other => panic!("expected two parties to be formed, got {other:?}"),
    };
    assert_eq!(members(&world, guard), m.red_pikes[..2]);
    assert_eq!(members(&world, column), m.red_pikes[2..]);
    assert_eq!(serving(&world, m.fort), 50);
    assert_eq!(sent(&events), vec![(column, m.fort, m.town)]);
    assert!(world.is_holding(guard));
    assert_eq!(
        world.marshal_of(m.red).unwrap().columns,
        [(
            column,
            Errand {
                from: m.fort,
                to: m.town,
                back: false,
            }
        )]
        .into()
    );

    // It passes the ford without stopping and holds the town the moment
    // it gets there, which starts the fight for it.
    let events = until(&mut world, DAY + TO_TOWN);
    assert_eq!(
        world.party(column).unwrap().whereabouts,
        Whereabouts::At(m.town)
    );
    assert!(events.contains(&EventKind::PartyHolding {
        party: column,
        place: m.town,
    }));
    assert!(events.contains(&EventKind::BattleBegun { place: m.town }));
    assert_eq!(world.place(m.ford).unwrap().controller, None);

    // A round a day: 30 harm to Blue's pike and 15 to the first of
    // Red's, then the 10 Blue's pike had left, while Red's takes another
    // 15. With nobody left to hold the town against it, the column's
    // claim runs three days from then.
    let fell = DAY + TO_TOWN + 2 * DAY;
    let events = until(&mut world, fell);
    assert!(events.contains(&EventKind::BattleEnded { place: m.town }));
    assert_eq!(world.harm_of(m.red_pikes[2]), 30);
    assert!(world.things().get(m.blue_pikes[0]).is_err());
    assert_eq!(world.place(m.town).unwrap().controller, Some(m.blue));
    let events = until(&mut world, fell + 3 * DAY);
    assert!(events.contains(&EventKind::PlaceTaken {
        place: m.town,
        from: Some(m.blue),
        by: m.red,
    }));

    // At the next review the column is a column no longer: it is the
    // guard of the town, three where two are asked for, and since it
    // cannot leave two behind it stays whole. Its crew are still the
    // fort's people.
    let events = until(&mut world, 10 * DAY);
    assert_eq!(sent(&events), vec![]);
    assert_eq!(formed(&events), vec![]);
    assert!(world.marshal_of(m.red).unwrap().columns.is_empty());
    assert!(world.is_holding(column));
    assert!(world.is_holding(guard));
    assert_eq!(serving(&world, m.fort), 50);
}

#[test]
fn a_marshal_goes_by_what_its_actor_knows() {
    // Red has never seen the town or heard of it.
    let (mut world, m) = march(Making {
        charted: false,
        ..Making::default()
    });
    appoint(&mut world, &m, guard_and_strike(&m));

    // So everything is put under arms and nothing marches, however weak
    // the town's defence is.
    let events = until(&mut world, 3 * DAY);
    assert_eq!(formed(&events).len(), 2);
    assert_eq!(sent(&events), vec![]);
    assert!(world.marshal_of(m.red).unwrap().columns.is_empty());

    // Green tells Red how the town stood when Green last knew, and the
    // next review sends for it.
    give(
        &mut world,
        m.green,
        Action::Tell {
            to: m.red,
            place: m.town,
        },
    );
    let events = until(&mut world, 4 * DAY);
    match sent(&events).as_slice() {
        [(_, from, to)] => assert_eq!((*from, *to), (m.fort, m.town)),
        other => panic!("expected one column to be sent, got {other:?}"),
    }
}

#[test]
fn a_column_looks_before_it_commits_and_what_it_saw_is_news() {
    // Blue has four pikes at the town, but only one of them was under
    // arms when Red last knew.
    let (mut world, m) = march(Making {
        blues: 4,
        ..Making::default()
    });
    appoint(&mut world, &m, guard_and_strike(&m));
    let events = until(&mut world, DAY);
    let column = match sent(&events).as_slice() {
        [(column, _, to)] if *to == m.town => *column,
        other => panic!("expected one column for the town, got {other:?}"),
    };

    // While it is on the road Blue forms up the other three.
    let rest = m.blue_pikes[1..].to_vec();
    let reserve = party_of(
        world
            .apply(&by(m.blue, Action::FormParty { members: rest }))
            .unwrap(),
    );
    give(&mut world, m.blue, Action::Muster { party: reserve });
    give(&mut world, m.blue, Action::Hold { party: reserve });

    // The column was sent to beat one pike and finds four on their own
    // ground: 60 strength and 160 to take against its 30 and 120. It
    // does not hold. It turns round, and what Red knows of the town is
    // what the column saw before it left.
    let events = until(&mut world, DAY + TO_TOWN);
    assert!(events.contains(&EventKind::ColumnTurnedBack {
        party: column,
        at: m.town,
        to: m.fort,
    }));
    assert!(!events.contains(&EventKind::BattleBegun { place: m.town }));
    // It is one of Red's columns until it is home, so that it goes on
    // being counted among those Red has under arms.
    assert_eq!(
        world.marshal_of(m.red).unwrap().columns,
        [(
            column,
            Errand {
                from: m.town,
                to: m.fort,
                back: true,
            }
        )]
        .into()
    );
    let seen = world.knows(m.red, m.town).unwrap().unwrap();
    assert_eq!((seen.at, seen.watching), (SimTime(DAY + TO_TOWN), false));
    assert_eq!(
        seen.forces,
        [(
            m.blue,
            Presence {
                holding: Force {
                    strength: 60,
                    can_take: 160,
                },
                standing: Force::default(),
            }
        )]
        .into()
    );

    // Home again, unharmed, it is put back on guard, and stays there:
    // 30 times 120 is no match for 60 times 160.
    let events = until(&mut world, 2 * DAY);
    assert_eq!(
        world.party(column).unwrap().whereabouts,
        Whereabouts::At(m.fort)
    );
    assert!(world.is_holding(column));
    assert!(world.marshal_of(m.red).unwrap().columns.is_empty());
    assert_eq!(sent(&events), vec![]);

    // Green makes Red a present of three more pikes at the fort. Six
    // pikes are 60 times 240, which is a match, and the next review
    // sends both parties together.
    for pike in m.green_pikes.clone() {
        give(
            &mut world,
            m.green,
            Action::Give {
                thing: pike,
                quantity: None,
                to: m.red,
            },
        );
    }
    let events = until(&mut world, 3 * DAY);
    let fresh = match formed(&events).as_slice() {
        [fresh] => *fresh,
        other => panic!("expected one party to be formed, got {other:?}"),
    };
    assert_eq!(members(&world, fresh), m.green_pikes);
    assert_eq!(
        sent(&events),
        vec![(fresh, m.fort, m.town), (column, m.fort, m.town)]
    );

    // This time they hold, both of them, and four rounds see the last
    // of Blue's pikes fall. Blue's 60, 45, 30 and 15 harm fell the three
    // that came the first time and put 30 on one of the new ones.
    let events = until(&mut world, 3 * DAY + TO_TOWN);
    assert!(events.contains(&EventKind::BattleBegun { place: m.town }));
    assert!(world.is_holding(fresh) && world.is_holding(column));
    let events = until(&mut world, 3 * DAY + TO_TOWN + 4 * DAY);
    assert!(events.contains(&EventKind::BattleEnded { place: m.town }));
    assert!(world.party(column).is_err());
    assert_eq!(members(&world, fresh), m.green_pikes);
    assert_eq!(world.harm_of(m.green_pikes[0]), 30);
    assert!(m
        .blue_pikes
        .iter()
        .all(|pike| world.things().get(*pike).is_err()));

    // Three days unopposed, and the town is Red's.
    until(&mut world, 3 * DAY + TO_TOWN + 7 * DAY);
    assert_eq!(world.place(m.town).unwrap().controller, Some(m.red));
}

#[test]
fn a_column_packs_what_it_was_told_to_or_does_not_go() {
    // A supply period is a day here and a pike eats two loaves in each.
    // The town is undefended. Red has ten loaves at the fort and Green
    // sixty.
    let (mut world, m) = march(Making {
        rules: Rules {
            supply_every: Some(Span(DAY)),
            ..fighting()
        },
        blues: 0,
        red_bread: 10,
        green_bread: 60,
        ..Making::default()
    });
    let on_the_shelf = |world: &World| {
        world
            .things()
            .quantity(Holder::Place(m.fort), m.red, m.bread)
    };

    // The column is to take three days' bread with it: three pikes at
    // two loaves a day is eighteen.
    let mut orders = guard_and_strike(&m);
    orders.strike = Some(Strike {
        odds: 100,
        packs: 3,
        free_ground: false,
    });
    appoint(&mut world, &m, orders);

    // Ten loaves are not eighteen, so it stays, and takes none of them.
    let events = until(&mut world, DAY);
    let column = match formed(&events).as_slice() {
        [_, column] => *column,
        other => panic!("expected two parties to be formed, got {other:?}"),
    };
    assert_eq!(sent(&events), vec![]);
    assert_eq!(on_the_shelf(&world), 10);
    assert!(world.is_holding(column));

    // Green hands over its sixty. On the second day the guard eats four
    // and the three eat six, which leaves sixty, and then the review
    // packs eighteen into the first pike of the column and sends it on
    // its way.
    give(
        &mut world,
        m.green,
        Action::Give {
            thing: m.green_bread.unwrap(),
            quantity: None,
            to: m.red,
        },
    );
    assert_eq!(on_the_shelf(&world), 70);
    let events = until(&mut world, 2 * DAY);
    assert_eq!(sent(&events), vec![(column, m.fort, m.town)]);
    assert_eq!(on_the_shelf(&world), 42);
    assert_eq!(
        world
            .things()
            .quantity(Holder::Inside(m.red_pikes[2]), m.red, m.bread),
        18
    );

    // It holds the undefended town as soon as it is there and has it
    // three days later, having eaten what it brought and no more.
    until(&mut world, 2 * DAY + TO_TOWN + 3 * DAY);
    assert_eq!(world.place(m.town).unwrap().controller, Some(m.red));
    assert!(world.is_supplied(column));
    assert_eq!(
        world
            .things()
            .quantity(Holder::Inside(m.red_pikes[2]), m.red, m.bread),
        0
    );
}

#[test]
fn a_marshal_takes_free_ground_when_its_orders_say_so() {
    let (mut world, m) = march(Making::default());
    let mut orders = guard_and_strike(&m);
    orders.strike = Some(Strike {
        odds: 100,
        packs: 0,
        free_ground: true,
    });
    appoint(&mut world, &m, orders);

    // The ford is nobody's and nearer than the town, so that is where
    // the three go, and free ground is taken by the first to hold it.
    let events = until(&mut world, DAY);
    let column = match sent(&events).as_slice() {
        [(column, from, to)] if (*from, *to) == (m.fort, m.ford) => *column,
        other => panic!("expected one column for the ford, got {other:?}"),
    };
    let events = until(&mut world, DAY + TO_FORD);
    assert!(events.contains(&EventKind::PlaceTaken {
        place: m.ford,
        from: None,
        by: m.red,
    }));

    // From then on it is the ford's guard, and with nothing to spare at
    // either place nobody marches on the town.
    let events = until(&mut world, 6 * DAY);
    assert_eq!(sent(&events), vec![]);
    assert!(world.marshal_of(m.red).unwrap().columns.is_empty());
    assert!(world.is_holding(column));
    assert_eq!(world.place(m.town).unwrap().controller, Some(m.blue));
}

#[test]
fn what_can_be_spared_goes_first_where_the_actors_own_guard_is_short() {
    // The ford is Red's too, and nothing of Red's stands there.
    let (mut world, m) = march(Making {
        ford_is_reds: true,
        ..Making::default()
    });
    appoint(&mut world, &m, guard_and_strike(&m));

    // The three that the fort can spare could beat the town's one pike,
    // and go to the ford all the same: it should have a guard of two
    // and has none.
    let events = until(&mut world, DAY);
    let column = match sent(&events).as_slice() {
        [(column, from, to)] if (*from, *to) == (m.fort, m.ford) => *column,
        other => panic!("expected one column for the ford, got {other:?}"),
    };
    // They hold it the moment they are there, and are its guard from
    // the next review on. Nobody is left over to march on the town.
    until(&mut world, DAY + TO_FORD);
    assert!(world.is_holding(column));
    let events = until(&mut world, 6 * DAY);
    assert_eq!(sent(&events), vec![]);
    assert!(world.marshal_of(m.red).unwrap().columns.is_empty());
    assert!(world.is_holding(column));
}

#[test]
fn a_garrison_that_cannot_be_fed_falls_back_and_goes_out_again() {
    // A supply period is a day and a pike eats two loaves in each. The
    // ford is Red's too, with nothing of Red's there. Red has a hundred
    // loaves at the fort.
    let (mut world, m) = march(Making {
        rules: Rules {
            supply_every: Some(Span(DAY)),
            ..fighting()
        },
        blues: 0,
        red_bread: 100,
        ford_is_reds: true,
        ..Making::default()
    });
    let on_the_shelf = |world: &World| {
        world
            .things()
            .quantity(Holder::Place(m.fort), m.red, m.bread)
    };
    let aboard = |world: &World| {
        world
            .things()
            .quantity(Holder::Inside(m.red_pikes[2]), m.red, m.bread)
    };
    let mut orders = guard_and_strike(&m);
    orders.strike = Some(Strike {
        odds: 100,
        packs: 3,
        free_ground: false,
    });
    appoint(&mut world, &m, orders);

    // The three the fort can spare go to guard the ford with three
    // days' bread, which is eighteen loaves.
    let events = until(&mut world, DAY);
    let garrison = match sent(&events).as_slice() {
        [(column, from, to)] if (*from, *to) == (m.fort, m.ford) => *column,
        other => panic!("expected one column for the ford, got {other:?}"),
    };
    assert_eq!((on_the_shelf(&world), aboard(&world)), (82, 18));

    // They eat it on the second, third and fourth days and hold the
    // ford all the while.
    until(&mut world, 5 * DAY - 1);
    assert_eq!(aboard(&world), 0);
    assert!(world.is_supplied(garrison));
    assert!(world.is_holding(garrison));
    assert!(world.marshal_of(m.red).unwrap().columns.is_empty());

    // The fifth day finds them nothing, at a place where Red has
    // nothing lying. That day's review sends them back to the fort,
    // where the guard's four loaves a day have left sixty-six.
    let events = until(&mut world, 5 * DAY);
    assert!(events.contains(&EventKind::PartyOutOfSupply {
        party: garrison,
        commodity: m.bread,
        wanted: 6,
        had: 0,
    }));
    assert!(events.contains(&EventKind::FellBack {
        party: garrison,
        at: m.ford,
        to: m.fort,
    }));
    assert_eq!(sent(&events), vec![]);
    assert!(!world.is_holding(garrison));
    assert_eq!(on_the_shelf(&world), 66);
    // On the road they are still one of Red's columns, and so still
    // counted among those Red has under arms.
    assert_eq!(
        world.marshal_of(m.red).unwrap().columns,
        [(
            garrison,
            Errand {
                from: m.ford,
                to: m.fort,
                back: true,
            }
        )]
        .into()
    );

    // Back at the fort they are a column no longer. The sixth day feeds
    // the guard four loaves and them six, and the ford, which has
    // nobody, is where that day's review sends them: with eighteen
    // loaves again, which leaves thirty-eight.
    until(&mut world, 5 * DAY + TO_FORD);
    assert_eq!(
        world.party(garrison).unwrap().whereabouts,
        Whereabouts::At(m.fort)
    );
    assert!(world.marshal_of(m.red).unwrap().columns.is_empty());
    let events = until(&mut world, 6 * DAY);
    assert!(events.contains(&EventKind::PartyResupplied { party: garrison }));
    assert_eq!(sent(&events), vec![(garrison, m.fort, m.ford)]);
    assert_eq!((on_the_shelf(&world), aboard(&world)), (38, 18));
    until(&mut world, 6 * DAY + TO_FORD);
    assert!(world.is_holding(garrison));
    assert_eq!(world.place(m.ford).unwrap().controller, Some(m.red));
}

#[test]
fn a_marshal_keeps_off_the_ground_of_a_neighbour_who_would_mind() {
    // The ford, which the road to the town goes through, is Green's.
    // Red and Green are at peace, and Green minds a party thirty strong
    // or more coming to anything of its.
    let (mut world, m) = march(Making {
        ford_is_greens: true,
        ..Making::default()
    });
    let minds = |trespass| Action::Temper {
        temper: Some(Temper {
            war: false,
            holding: false,
            trespass: Some(trespass),
            lasts: None,
        }),
    };
    give(&mut world, m.green, minds(30));
    appoint(&mut world, &m, guard_and_strike(&m));

    // The three pikes the fort can spare are thirty strong and could
    // beat the town's one. They stay at home, and Green has nothing to
    // resent.
    let events = until(&mut world, 3 * DAY);
    assert_eq!(formed(&events).len(), 2);
    assert_eq!(sent(&events), vec![]);
    assert!(!world.at_war(m.red, m.green));

    // Green lets it be known that it minds thirty-one and over. The
    // next review sends them, they pass the ford, and Green is still at
    // peace with Red when they are holding the town.
    give(&mut world, m.green, minds(31));
    let events = until(&mut world, 4 * DAY);
    let column = match sent(&events).as_slice() {
        [(column, from, to)] if (*from, *to) == (m.fort, m.town) => *column,
        other => panic!("expected one column for the town, got {other:?}"),
    };
    let events = until(&mut world, 4 * DAY + TO_TOWN);
    assert!(world.is_holding(column));
    assert!(!events
        .iter()
        .any(|event| matches!(event, EventKind::Provoked { .. })));
    assert!(!world.at_war(m.red, m.green));
}

#[test]
fn a_column_turns_back_from_ground_that_has_passed_to_a_friend() {
    // Red's orders are to take free ground, and the ford is nobody's as
    // far as Red knows. Green, at peace with everyone, minds anybody
    // else's party holding what is its.
    let (mut world, m) = march(Making::default());
    let mut orders = guard_and_strike(&m);
    orders.strike = Some(Strike {
        odds: 100,
        packs: 0,
        free_ground: true,
    });
    appoint(&mut world, &m, orders);
    give(
        &mut world,
        m.green,
        Action::Temper {
            temper: Some(Temper {
                war: false,
                holding: true,
                trespass: None,
                lasts: None,
            }),
        },
    );

    // Green gets to the ford first, with one pike, and so the ford is
    // Green's before Red's marshal has looked at anything.
    let first = vec![m.green_pikes[0]];
    let greens = party_of(
        world
            .apply(&by(m.green, Action::FormParty { members: first }))
            .unwrap(),
    );
    give(&mut world, m.green, Action::Muster { party: greens });
    let speeds = world.party_speeds(greens).unwrap();
    let steps = world
        .fastest_way(&speeds, m.fort, m.ford)
        .unwrap()
        .expect("a road joins them");
    give(
        &mut world,
        m.green,
        Action::Travel {
            party: greens,
            steps,
        },
    );
    until(&mut world, TO_FORD);
    give(&mut world, m.green, Action::Hold { party: greens });
    assert_eq!(world.place(m.ford).unwrap().controller, Some(m.green));

    // Red has nobody there to see it, and sends its three all the same.
    let events = until(&mut world, DAY);
    let column = match sent(&events).as_slice() {
        [(column, from, to)] if (*from, *to) == (m.fort, m.ford) => *column,
        other => panic!("expected one column for the ford, got {other:?}"),
    };

    // Standing at the ford they can see whose it is. There is nobody
    // there to fight and nothing to take, so they do not hold: they go
    // home, and Green has nothing to resent.
    let events = until(&mut world, DAY + TO_FORD);
    assert!(events.contains(&EventKind::ColumnTurnedBack {
        party: column,
        at: m.ford,
        to: m.fort,
    }));
    assert!(!world.is_holding(column));
    assert!(!events
        .iter()
        .any(|event| matches!(event, EventKind::Provoked { .. })));
    assert!(!world.at_war(m.red, m.green));
    assert_eq!(world.place(m.ford).unwrap().controller, Some(m.green));

    // And Red knows now whose the ford is, so it is not sent for again.
    let seen = world.knows(m.red, m.ford).unwrap().unwrap();
    assert_eq!(seen.controller, Some(m.green));
    let events = until(&mut world, 2 * DAY + TO_FORD);
    assert!(sent(&events).iter().all(|(_, _, to)| *to != m.ford));
}

#[test]
fn a_marshal_stops_at_the_most_its_orders_allow() {
    let (mut world, m) = march(Making::default());
    // No more than three under arms, of Red's five.
    let few = Orders {
        most: Some(3),
        ..guard_and_strike(&m)
    };
    appoint(&mut world, &m, few);
    let loose = |world: &World| {
        world
            .things()
            .serials(Holder::Place(m.fort), m.red, m.pike)
            .count()
    };

    // So the guard of two is formed and one more, which is no match
    // for the town's pike on its own ground: 10 times 40 against 15
    // times 40. It stays, and the other two are left as they were.
    let events = until(&mut world, 3 * DAY);
    let (guard, third) = match formed(&events).as_slice() {
        [guard, third] => (*guard, *third),
        other => panic!("expected two parties to be formed, got {other:?}"),
    };
    assert_eq!(members(&world, guard).len(), 2);
    assert_eq!(members(&world, third), m.red_pikes[2..3]);
    assert_eq!(sent(&events), vec![]);
    assert_eq!(loose(&world), 2);

    // Allowed five, it forms up the last two, and the three that are
    // then beyond the guard march together, newest first.
    appoint(
        &mut world,
        &m,
        Orders {
            most: Some(5),
            ..few
        },
    );
    let events = until(&mut world, 4 * DAY);
    let last = match formed(&events).as_slice() {
        [last] => *last,
        other => panic!("expected one party to be formed, got {other:?}"),
    };
    assert_eq!(
        sent(&events),
        vec![(last, m.fort, m.town), (third, m.fort, m.town)]
    );
    assert_eq!(loose(&world), 0);

    // Those on the march still count. Green's present of three more
    // pikes is left standing: five are under arms already.
    for pike in m.green_pikes.clone() {
        give(
            &mut world,
            m.green,
            Action::Give {
                thing: pike,
                quantity: None,
                to: m.red,
            },
        );
    }
    let events = until(&mut world, 5 * DAY);
    assert_eq!(formed(&events), vec![]);
    assert_eq!(loose(&world), 3);
}

#[test]
fn nothing_marches_from_a_place_that_is_being_fought_over() {
    // Blue's one pike starts out holding Red's fort. The town it came
    // from is undefended, and Red knows it.
    let (mut world, m) = march(Making {
        raid: true,
        ..Making::default()
    });
    appoint(&mut world, &m, guard_and_strike(&m));

    // The first review puts Red's five under arms and has them hold,
    // which starts a fight for the fort. The three that could be spared
    // stay for it, though the town is there for the taking.
    let events = until(&mut world, DAY);
    assert!(events.contains(&EventKind::BattleBegun { place: m.fort }));
    assert_eq!(sent(&events), vec![]);

    // Five pikes on their own ground do 75 harm a round, and one round
    // is the end of the raider. The review that comes after it at the
    // same moment sends the three on their way.
    let events = until(&mut world, 2 * DAY);
    assert!(events.contains(&EventKind::BattleEnded { place: m.fort }));
    assert!(world.things().get(m.blue_pikes[0]).is_err());
    match sent(&events).as_slice() {
        [(_, from, to)] => assert_eq!((*from, *to), (m.fort, m.town)),
        other => panic!("expected one column to be sent, got {other:?}"),
    }
}

#[test]
fn standing_orders_are_given_changed_and_ended_by_command() {
    let (mut world, m) = march(Making::default());
    let orders = guard_only(&m);
    let marshal = |every: u64, orders: Option<Orders>| {
        by(
            m.red,
            Action::Marshal {
                every: Span(every),
                orders,
            },
        )
    };

    // Orders that could never be carried out are refused.
    assert_refused(
        &mut world,
        marshal(0, Some(orders)),
        SimError::InvalidDefinition("a marshal must wait a positive time between reviews"),
    );
    assert_refused(
        &mut world,
        marshal(
            DAY,
            Some(Orders {
                design: m.wall,
                ..orders
            }),
        ),
        SimError::InvalidDefinition(
            "a marshal's design must be able to move, or it could not be formed into parties",
        ),
    );
    assert_refused(
        &mut world,
        marshal(
            DAY,
            Some(Orders {
                strike: Some(Strike {
                    odds: 0,
                    packs: 0,
                    free_ground: false,
                }),
                ..orders
            }),
        ),
        SimError::InvalidDefinition("the odds a column wants must be more than nothing"),
    );
    // There are none to end yet.
    assert_refused(&mut world, marshal(DAY, None), SimError::NothingToDo);
    // And none may be left in a world with no room for them.
    world.set_limits(Limits {
        marshals: 0,
        ..Limits::default()
    });
    assert_refused(
        &mut world,
        marshal(DAY, Some(orders)),
        SimError::LimitReached {
            what: Resource::Marshals,
            count: 0,
            limit: 0,
        },
    );
    world.set_limits(Limits::default());

    // Given, they are there to read and have one review booked.
    let booked = world.count(Resource::BookedWakes);
    appoint(&mut world, &m, orders);
    assert_eq!(world.count(Resource::Marshals), 1);
    assert_eq!(world.count(Resource::BookedWakes), booked + 1);
    assert_eq!(world.marshals().len(), 1);
    // The same again is nothing to do.
    assert_refused(
        &mut world,
        marshal(DAY, Some(orders)),
        SimError::NothingToDo,
    );

    // Changed, they take the place of the old ones: still one marshal
    // and one review.
    let bolder = guard_and_strike(&m);
    assert_eq!(
        give(
            &mut world,
            m.red,
            Action::Marshal {
                every: Span(2 * DAY),
                orders: Some(bolder),
            },
        ),
        vec![EventKind::MarshalAppointed { actor: m.red }]
    );
    assert_eq!(world.marshal_of(m.red).unwrap().orders, bolder);
    assert_eq!(world.marshal_of(m.red).unwrap().every, Span(2 * DAY));
    assert_eq!(world.count(Resource::Marshals), 1);
    assert_eq!(world.count(Resource::BookedWakes), booked + 1);

    // Ended, the review is gone with them and nothing more is done.
    assert_eq!(
        give(
            &mut world,
            m.red,
            Action::Marshal {
                every: Span(DAY),
                orders: None,
            },
        ),
        vec![EventKind::MarshalDismissed { actor: m.red }]
    );
    assert_eq!(world.marshal_of(m.red), None);
    assert_eq!(world.count(Resource::BookedWakes), booked);
    assert_eq!(until(&mut world, 5 * DAY), vec![]);
}

#[test]
fn standing_orders_and_columns_on_the_road_are_saved() {
    let (mut world, m) = march(Making::default());
    appoint(&mut world, &m, guard_and_strike(&m));
    // Stopped with the column between the ford and the town.
    until(&mut world, DAY + TO_FORD + 1);
    assert_eq!(world.marshal_of(m.red).unwrap().columns.len(), 1);

    let mut restored = World::restore(&world.snapshot().unwrap()).unwrap();
    restored.check().unwrap();
    assert_eq!(restored.digest().unwrap(), world.digest().unwrap());
    assert_eq!(restored.marshal_of(m.red), world.marshal_of(m.red));

    // Both go on to the same end: the town taken and held.
    for copy in [&mut world, &mut restored] {
        until(copy, 10 * DAY);
        assert_eq!(copy.place(m.town).unwrap().controller, Some(m.red));
    }
    assert_eq!(restored.digest().unwrap(), world.digest().unwrap());
}
