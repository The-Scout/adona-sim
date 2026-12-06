//! Crews: the people who serve with a party, where they come from and
//! what they cost.

mod common;

use adona_sim::actors::ActorSpec;
use adona_sim::catalog::{
    CommoditySpec, DesignSpec, Grade, GradeRule, Input, Mass, MethodSpec, ModeSpec, Output,
    RecipeSpec, Speed,
};
use adona_sim::crews::CrewEnd;
use adona_sim::events::{Event, EventKind, Reason};
use adona_sim::ids::*;
use adona_sim::industry::{Repeat, Shortage};
use adona_sim::ledger::{Money, Share};
use adona_sim::limits::Resource;
use adona_sim::parties::Whereabouts;
use adona_sim::places::{PeopleSpec, PlaceSpec, Position, Taxes};
use adona_sim::rounds::Stop;
use adona_sim::routes::{Distance, RouteSpec};
use adona_sim::rules::Rules;
use adona_sim::things::Holder;
use adona_sim::time::{Calendar, SimTime, Span};
use adona_sim::{Action, SimError, World, WorldBuilder};
use common::{assert_refused, by, party_of, tags, total_money, DAY, YEAR_DAYS};

const WEEK: u64 = 7 * DAY;
/// Twenty people at five coin a day for a week.
const WEEKS_PAY: i64 = 700;
/// The lord takes a tenth of what the people of the village are paid.
const TAX: i64 = 70;
/// The fort is 30 km from the village and a company marches at 2 m/s.
const MARCH: u64 = 15_000;

/// A village of a hundred workers, held by the lord, and an empty fort
/// down the road that is nobody's. The lord and a poor rival each have a
/// company at the village, which takes twenty people. The lord also has
/// a cart, which takes none, and a mill that takes ninety hands a run.
struct Land {
    lord: ActorId,
    rival: ActorId,
    folk: ActorId,
    village: PlaceId,
    fort: PlaceId,
    grind: RecipeId,
    mill: ThingId,
    cart: ThingId,
    /// The lord's company, formed into a party.
    company: PartyId,
    /// The rival's company, formed into a party.
    band: PartyId,
}

fn land(rules: Rules, rival_funds: i64) -> (World, Land) {
    let mut b = WorldBuilder::new(11, Calendar::new(DAY, YEAR_DAYS).unwrap());
    b.rules(rules).unwrap();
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
    let lord = actor(&mut b, "lord", 10_000);
    let rival = actor(&mut b, "rival", rival_funds);
    let folk = actor(&mut b, "folk", 0);

    let village = b
        .place(PlaceSpec {
            key: "village".into(),
            name: "village".into(),
            position: Position { x: 0, y: 0 },
            controller: Some(lord),
            people: Some(PeopleSpec {
                households: folk,
                workers: 100,
                wage: Money(5),
                living: None,
            }),
            taxes: Taxes {
                on_sales: Share(0),
                on_wages: Share(1_000),
            },
            tags: tags(&[]),
        })
        .unwrap();
    let fort = b
        .place(PlaceSpec {
            key: "fort".into(),
            name: "fort".into(),
            position: Position { x: 30_000, y: 0 },
            controller: None,
            people: None,
            taxes: Taxes::default(),
            tags: tags(&[]),
        })
        .unwrap();
    b.route(RouteSpec {
        key: "road".into(),
        a: village,
        b: fort,
        mode: road,
        length: Distance(30_000),
    })
    .unwrap();

    let goods = |b: &mut WorldBuilder, key: &str| {
        b.commodity(CommoditySpec {
            key: key.into(),
            name: key.into(),
            unit: "kg".into(),
            unit_mass: Mass(1_000),
            tags: tags(&[]),
        })
        .unwrap()
    };
    let grain = goods(&mut b, "grain");
    let flour = goods(&mut b, "flour");
    let milling = b
        .method(MethodSpec {
            key: "milling".into(),
            name: "milling".into(),
        })
        .unwrap();
    let grind = b
        .recipe(RecipeSpec {
            key: "grind".into(),
            name: "grind".into(),
            method: milling,
            inputs: vec![Input::Goods {
                commodity: grain,
                at_least: Grade(0),
                quantity: 100,
            }],
            outputs: vec![Output::Goods {
                commodity: flour,
                quantity: 90,
            }],
            grade: GradeRule::Fixed(Grade(1)),
            takes: Span(DAY),
            workers: 90,
            tags: tags(&[]),
        })
        .unwrap();

    let mover = |b: &mut WorldBuilder, key: &str, crew: u64| {
        b.design(DesignSpec {
            key: key.into(),
            name: key.into(),
            mass: Mass(1_000_000),
            speeds: [(road, Speed(2_000))].into(),
            crew,
            ..DesignSpec::default()
        })
        .unwrap()
    };
    let company_design = mover(&mut b, "company", 20);
    let cart_design = mover(&mut b, "cart", 0);
    let mill_design = b
        .design(DesignSpec {
            key: "mill".into(),
            name: "mill".into(),
            mass: Mass(1_000_000),
            capacity: [(milling, 1)].into(),
            ..DesignSpec::default()
        })
        .unwrap();

    let here = Holder::Place(village);
    let lords = b.serial(lord, here, company_design, Grade(1)).unwrap();
    let rivals = b.serial(rival, here, company_design, Grade(1)).unwrap();
    let cart = b.serial(lord, here, cart_design, Grade(1)).unwrap();
    let mill = b.serial(lord, here, mill_design, Grade(1)).unwrap();
    b.bulk(lord, here, grain, Grade(1), 1_000).unwrap();
    let company = b.party(lord, village, &[lords]).unwrap();
    let band = b.party(rival, village, &[rivals]).unwrap();

    let mut world = b.build().unwrap();
    world.take_events();
    let land = Land {
        lord,
        rival,
        folk,
        village,
        fort,
        grind,
        mill,
        cart,
        company,
        band,
    };
    (world, land)
}

fn paid_weekly() -> Rules {
    Rules {
        pay_every: Some(Span(WEEK)),
        claim_after: Some(Span(3 * DAY)),
        ..Rules::default()
    }
}

fn funds(world: &World, actor: ActorId) -> i64 {
    world.funds(actor).unwrap().0
}

fn serving(world: &World, land: &Land) -> u64 {
    world.place(land.village).unwrap().people.unwrap().serving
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

fn to_the_fort(world: &World, land: &Land, party: PartyId) -> Action {
    let speeds = world.party_speeds(party).unwrap();
    let steps = world
        .fastest_way(&speeds, land.village, land.fort)
        .unwrap()
        .expect("the road leads there");
    Action::Travel { party, steps }
}

#[test]
fn a_party_that_takes_people_does_nothing_until_it_is_manned() {
    let (mut world, land) = land(paid_weekly(), 5_000);
    let party = land.company;
    let supply = total_money(&world);
    assert_eq!(world.crew_needed(party).unwrap(), 20);

    let march = to_the_fort(&world, &land, party);
    assert_refused(
        &mut world,
        by(land.lord, march.clone()),
        SimError::Unmanned(party),
    );
    assert_refused(
        &mut world,
        by(land.lord, Action::Hold { party }),
        SimError::Unmanned(party),
    );

    // Twenty of the village's hundred workers join it. A week's pay goes
    // to the households on the spot, and the lord, who holds the
    // village, takes his tenth of it straight back.
    let events = order(&mut world, land.lord, Action::Muster { party });
    assert!(events.contains(&EventKind::CrewMustered {
        party,
        home: land.village,
        count: 20
    }));
    assert!(events.iter().any(|event| matches!(
        event,
        EventKind::MoneyMoved {
            amount: Money(WEEKS_PAY),
            reason: Reason::CrewPay { party: paid },
            ..
        } if *paid == party
    )));
    assert_eq!(serving(&world, &land), 20);
    assert_eq!(
        world.place(land.village).unwrap().people.unwrap().free(),
        80
    );
    assert_eq!(funds(&world, land.lord), 10_000 - WEEKS_PAY + TAX);
    assert_eq!(funds(&world, land.folk), WEEKS_PAY - TAX);
    assert_eq!(total_money(&world), supply);

    // Now it marches, and holds the fort when it gets there, which makes
    // the fort the lord's.
    world.apply(&by(land.lord, march)).unwrap();
    until(&mut world, MARCH);
    order(&mut world, land.lord, Action::Hold { party });
    assert_eq!(world.place(land.fort).unwrap().controller, Some(land.lord));
    // The people are still the village's, wherever the company stands.
    assert_eq!(world.party(party).unwrap().crew.unwrap().home, land.village);

    // A cart takes nobody and needs nobody.
    let formed = Action::FormParty {
        members: vec![land.cart],
    };
    let cart = party_of(world.apply(&by(land.lord, formed)).unwrap());
    assert_eq!(world.crew_needed(cart).unwrap(), 0);
    let off = to_the_fort(&world, &land, cart);
    world.apply(&by(land.lord, off)).unwrap();
}

#[test]
fn a_crew_is_paid_every_period_at_the_wage_of_its_home() {
    let (mut world, land) = land(paid_weekly(), 5_000);
    let supply = total_money(&world);
    order(
        &mut world,
        land.lord,
        Action::Muster {
            party: land.company,
        },
    );

    // Nothing more until the week is out, then the same again.
    let events = until(&mut world, WEEK - 1);
    assert_eq!(events, vec![]);
    let events = until(&mut world, WEEK);
    assert_eq!(events.len(), 2);
    assert_eq!(funds(&world, land.lord), 10_000 - 2 * (WEEKS_PAY - TAX));
    assert_eq!(funds(&world, land.folk), 2 * (WEEKS_PAY - TAX));

    // Ten weeks on, eleven pay days have gone by in all.
    until(&mut world, 10 * WEEK);
    assert_eq!(funds(&world, land.folk), 11 * (WEEKS_PAY - TAX));
    assert_eq!(total_money(&world), supply);
    // One wake is all a serving crew keeps booked.
    assert_eq!(world.count(Resource::BookedWakes), 1);
}

#[test]
fn an_owner_who_cannot_pay_loses_the_crew_and_the_ground_it_held() {
    // The rival can meet the first week and not the second.
    let (mut world, land) = land(paid_weekly(), 1_000);
    let party = land.band;
    order(&mut world, land.rival, Action::Muster { party });
    // The rival does not hold the village, so the tax goes to the lord.
    assert_eq!(funds(&world, land.rival), 1_000 - WEEKS_PAY);
    assert_eq!(funds(&world, land.lord), 10_000 + TAX);

    world
        .apply(&by(land.rival, to_the_fort(&world, &land, party)))
        .unwrap();
    until(&mut world, MARCH);
    order(&mut world, land.rival, Action::Hold { party });
    assert_eq!(world.place(land.fort).unwrap().controller, Some(land.rival));

    let events = until(&mut world, WEEK);
    assert_eq!(
        events,
        vec![
            EventKind::CrewReleased {
                party,
                home: land.village,
                count: 20,
                why: CrewEnd::Unpaid
            },
            EventKind::PartyStoodDown {
                party,
                place: land.fort
            },
        ]
    );
    assert_eq!(serving(&world, &land), 0);
    assert!(!world.is_holding(party));
    assert_eq!(funds(&world, land.rival), 300);
    assert_eq!(world.count(Resource::BookedWakes), 0);
    // The fort stays the rival's until someone else holds it, and the
    // company stands there, the rival's still, going nowhere.
    assert_eq!(world.place(land.fort).unwrap().controller, Some(land.rival));
    assert_eq!(
        world.party(party).unwrap().whereabouts,
        Whereabouts::At(land.fort)
    );
}

#[test]
fn a_crew_that_goes_unpaid_on_the_road_stops_there() {
    // Paid by the hour: twenty people at five coin a day come to four
    // coin an hour, rounded down. The rival has enough for one hour.
    let hourly = Rules {
        pay_every: Some(Span(3_600)),
        ..Rules::default()
    };
    let (mut world, land) = land(hourly, 5);
    let party = land.band;
    order(&mut world, land.rival, Action::Muster { party });
    assert_eq!(funds(&world, land.rival), 1);
    world
        .apply(&by(land.rival, to_the_fort(&world, &land, party)))
        .unwrap();

    let events = until(&mut world, 3_600);
    assert!(events.contains(&EventKind::CrewReleased {
        party,
        home: land.village,
        count: 20,
        why: CrewEnd::Unpaid
    }));
    assert!(events
        .iter()
        .any(|event| matches!(event, EventKind::PartyHalted { .. })));
    // An hour at 2 m/s is 7.2 km, and there it stays.
    let on = world.on_route(party).unwrap().unwrap();
    assert_eq!((on.travelled, on.moving), (Distance(7_200), false));
    until(&mut world, 10 * DAY);
    assert_eq!(world.on_route(party).unwrap().unwrap().travelled.0, 7_200);
    assert_eq!(serving(&world, &land), 0);
}

#[test]
fn people_serving_are_not_there_to_be_hired() {
    let (mut world, land) = land(paid_weekly(), 5_000);
    let party = land.company;
    let milling = Action::StartJob {
        facility: land.mill,
        recipe: land.grind,
        repeat: Repeat::Times(1),
    };

    // With twenty away the mill cannot find its ninety hands.
    order(&mut world, land.lord, Action::Muster { party });
    let refused = world.apply(&by(land.lord, milling.clone()));
    assert_eq!(
        refused,
        Err(SimError::CannotRun {
            recipe: land.grind,
            shortage: Shortage::Workers {
                needed: 90,
                free: 80
            }
        })
    );

    // Sent home, they are there to be hired again at once.
    let events = order(&mut world, land.lord, Action::Discharge { party });
    assert_eq!(
        events,
        vec![EventKind::CrewReleased {
            party,
            home: land.village,
            count: 20,
            why: CrewEnd::Discharged
        }]
    );
    world.apply(&by(land.lord, milling)).unwrap();

    // And with ninety at the mill there are not twenty left to serve.
    assert_refused(
        &mut world,
        by(land.lord, Action::Muster { party }),
        SimError::TooFewPeople {
            place: land.village,
            wanted: 20,
            free: 10,
        },
    );
    // When the run is over there are.
    until(&mut world, DAY);
    world
        .apply(&by(land.lord, Action::Muster { party }))
        .unwrap();
    world.check().unwrap();
}

#[test]
fn orders_that_make_no_sense_are_refused() {
    let (mut world, land) = land(paid_weekly(), 100);
    let party = land.company;

    assert_refused(
        &mut world,
        by(land.lord, Action::Discharge { party }),
        SimError::NothingToDo,
    );
    assert_refused(
        &mut world,
        by(land.rival, Action::Muster { party }),
        SimError::NotYourParty {
            actor: land.rival,
            party,
        },
    );
    // The rival cannot find a week's pay, and nobody joins on a promise.
    let refused = world.apply(&by(land.rival, Action::Muster { party: land.band }));
    assert!(
        matches!(refused, Err(SimError::InsufficientFunds { .. })),
        "{refused:?}"
    );
    assert_eq!(serving(&world, &land), 0);
    world.check().unwrap();

    // A party of carts takes nobody.
    let formed = Action::FormParty {
        members: vec![land.cart],
    };
    let cart = party_of(world.apply(&by(land.lord, formed)).unwrap());
    assert_refused(
        &mut world,
        by(land.lord, Action::Muster { party: cart }),
        SimError::NothingToDo,
    );

    world
        .apply(&by(land.lord, Action::Muster { party }))
        .unwrap();
    assert_refused(
        &mut world,
        by(land.lord, Action::Muster { party }),
        SimError::NothingToDo,
    );
    // While it serves, the party's members stay as they are.
    let company = world.things().at(Holder::Party(party)).next().unwrap().id;
    assert_refused(
        &mut world,
        by(land.lord, Action::LeaveParty { thing: company }),
        SimError::Manned(party),
    );

    // Nobody lives at the fort to be raised there.
    let other = Action::FormParty {
        members: vec![land.mill],
    };
    assert!(world.apply(&by(land.lord, other)).is_err());
    world
        .apply(&by(land.lord, to_the_fort(&world, &land, party)))
        .unwrap();
    until(&mut world, MARCH);
    world
        .apply(&by(land.lord, Action::Discharge { party }))
        .unwrap();
    assert_refused(
        &mut world,
        by(land.lord, Action::Muster { party }),
        SimError::NobodyLivesThere(land.fort),
    );
}

#[test]
fn with_the_rule_unset_crews_serve_unpaid() {
    let (mut world, land) = land(Rules::default(), 0);
    let party = land.band;
    let events = order(&mut world, land.rival, Action::Muster { party });
    assert_eq!(
        events,
        vec![EventKind::CrewMustered {
            party,
            home: land.village,
            count: 20
        }]
    );
    assert_eq!(world.party(party).unwrap().crew.unwrap().pay, None);
    assert_eq!(world.count(Resource::BookedWakes), 0);
    until(&mut world, 100 * DAY);
    assert_eq!(serving(&world, &land), 20);
    assert_eq!(funds(&world, land.folk), 0);
}

#[test]
fn a_round_waits_for_a_crew_and_goes_on_when_it_has_one() {
    let (mut world, land) = land(paid_weekly(), 5_000);
    let party = land.company;
    let stop = |place: PlaceId| Stop {
        place,
        rest: Span(3_600),
        loads: vec![],
    };
    let round = Action::SetRound {
        party,
        stops: vec![stop(land.village), stop(land.fort)],
    };
    world.apply(&by(land.lord, round)).unwrap();

    // Its rest over, it cannot leave, says so once, and looks again
    // every rest.
    let events = until(&mut world, 5 * 3_600);
    let blocked = events
        .iter()
        .filter(|event| matches!(event, EventKind::RoundBlocked { .. }))
        .count();
    assert_eq!(blocked, 1);
    assert_eq!(
        world.party(party).unwrap().whereabouts,
        Whereabouts::At(land.village)
    );

    order(&mut world, land.lord, Action::Muster { party });
    until(&mut world, 6 * 3_600 + MARCH);
    assert_eq!(
        world.party(party).unwrap().whereabouts,
        Whereabouts::At(land.fort)
    );
}

#[test]
fn crews_restore_exactly() {
    let going = || {
        let (mut world, land) = land(paid_weekly(), 1_000);
        order(
            &mut world,
            land.lord,
            Action::Muster {
                party: land.company,
            },
        );
        order(&mut world, land.rival, Action::Muster { party: land.band });
        (world, land)
    };
    let (mut straight, land) = going();
    straight.advance_to(SimTime(3 * WEEK)).unwrap();
    straight.check().unwrap();
    // The rival's crew went home after a week; the lord's serves on.
    assert_eq!(serving(&straight, &land), 20);

    let (mut saved, _) = going();
    saved.advance_to(SimTime(3 * DAY)).unwrap();
    let mut restored = World::restore(&saved.snapshot().unwrap()).unwrap();
    restored.check().unwrap();
    assert_eq!(restored.digest().unwrap(), saved.digest().unwrap());
    assert_eq!(serving(&restored, &land), 40);
    restored.advance_to(SimTime(3 * WEEK)).unwrap();
    assert_eq!(restored.digest().unwrap(), straight.digest().unwrap());
}
