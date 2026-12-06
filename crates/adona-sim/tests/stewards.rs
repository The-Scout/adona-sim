//! Stewards: standing instructions that keep works going, sell what they
//! make and keep them supplied, by the same rules as anyone giving the
//! orders by hand.

mod common;

use adona_sim::actors::ActorSpec;
use adona_sim::catalog::{
    CommoditySpec, DesignSpec, Grade, GradeRule, Input, Mass, MethodSpec, Output, RecipeSpec,
};
use adona_sim::events::{Event, EventKind};
use adona_sim::ids::*;
use adona_sim::industry::{JobEnd, Shortage};
use adona_sim::ledger::{Money, Share};
use adona_sim::limits::{Limits, Resource};
use adona_sim::market::{Side, Ware};
use adona_sim::places::{PeopleSpec, PlaceSpec, Position, Taxes};
use adona_sim::stewards::Duty;
use adona_sim::storage::{MemoryStore, Session};
use adona_sim::things::Holder;
use adona_sim::time::{Calendar, SimTime, Span};
use adona_sim::{Action, Receipt, SimError, World, WorldBuilder};
use common::{assert_refused, by, tags, total_money, DAY, YEAR_DAYS};

const KG: u64 = 1_000;

/// A yard with a mill in it. The maker owns the mill, which grinds 100 kg
/// of grain into 90 kg of flour in a day with two of the yard's hands, at
/// five coin a hand. The buyer has money and the supplier has grain.
struct Yard {
    maker: ActorId,
    buyer: ActorId,
    supplier: ActorId,
    yard: PlaceId,
    elsewhere: PlaceId,
    grain: CommodityId,
    flour: CommodityId,
    grind: RecipeId,
    /// A recipe by a method the mill cannot do.
    bake: RecipeId,
    mill: ThingId,
    /// The buyer's own mill, at the yard.
    other_mill: ThingId,
    /// The maker's second mill, standing elsewhere.
    far_mill: ThingId,
    /// The supplier's 1,000 kg of grain at the yard.
    supplier_grain: ThingId,
}

/// The yard, with the maker starting on `grain` kilograms of grain.
fn yard_with(grain_at_start: u64, limits: Limits) -> (World, Yard) {
    let mut b = WorldBuilder::new(5, Calendar::new(DAY, YEAR_DAYS).unwrap());
    b.limits(limits);
    let coin = b.currency("coin").unwrap();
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
    let maker = actor(&mut b, "maker", 1_000);
    let buyer = actor(&mut b, "buyer", 10_000);
    let supplier = actor(&mut b, "supplier", 0);
    let hands = actor(&mut b, "hands", 0);

    let goods = |b: &mut WorldBuilder, key: &str| {
        b.commodity(CommoditySpec {
            key: key.into(),
            name: key.into(),
            unit: "kg".into(),
            unit_mass: Mass(KG),
            tags: tags(&[]),
        })
        .unwrap()
    };
    let grain = goods(&mut b, "grain");
    let flour = goods(&mut b, "flour");

    let place = |b: &mut WorldBuilder, key: &str, people: Option<PeopleSpec>| {
        b.place(PlaceSpec {
            key: key.into(),
            name: key.into(),
            position: Position::default(),
            controller: None,
            people,
            taxes: Taxes::default(),
            tags: tags(&[]),
        })
        .unwrap()
    };
    let workforce = PeopleSpec {
        households: hands,
        workers: 10,
        wage: Money(5),
        living: None,
    };
    let yard = place(&mut b, "yard", Some(workforce));
    let elsewhere = place(&mut b, "elsewhere", None);

    let method = |b: &mut WorldBuilder, key: &str| {
        b.method(MethodSpec {
            key: key.into(),
            name: key.into(),
        })
        .unwrap()
    };
    let milling = method(&mut b, "milling");
    let baking = method(&mut b, "baking");
    let recipe = |b: &mut WorldBuilder, key: &str, method: MethodId| {
        b.recipe(RecipeSpec {
            key: key.into(),
            name: key.into(),
            method,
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
            workers: 2,
            tags: tags(&[]),
        })
        .unwrap()
    };
    let grind = recipe(&mut b, "grind", milling);
    let bake = recipe(&mut b, "bake", baking);
    let design = b
        .design(DesignSpec {
            key: "mill".into(),
            name: "Mill".into(),
            mass: Mass(1_000 * KG),
            capacity: [(milling, 1)].into(),
            ..DesignSpec::default()
        })
        .unwrap();
    let mill = b
        .serial(maker, Holder::Place(yard), design, Grade(1))
        .unwrap();
    let other_mill = b
        .serial(buyer, Holder::Place(yard), design, Grade(1))
        .unwrap();
    let far_mill = b
        .serial(maker, Holder::Place(elsewhere), design, Grade(1))
        .unwrap();
    if grain_at_start > 0 {
        b.bulk(maker, Holder::Place(yard), grain, Grade(1), grain_at_start)
            .unwrap();
    }
    let supplier_grain = b
        .bulk(supplier, Holder::Place(yard), grain, Grade(1), 1_000)
        .unwrap();

    let mut world = b.build().unwrap();
    world.take_events();
    let yard = Yard {
        maker,
        buyer,
        supplier,
        yard,
        elsewhere,
        grain,
        flour,
        grind,
        bake,
        mill,
        other_mill,
        far_mill,
        supplier_grain,
    };
    (world, yard)
}

fn yard(grain_at_start: u64) -> (World, Yard) {
    yard_with(grain_at_start, Limits::default())
}

fn instruct(yard: &Yard, duties: Vec<Duty>) -> adona_sim::Command {
    let instructions = Action::Instruct {
        place: yard.yard,
        every: Span(DAY),
        duties,
    };
    by(yard.maker, instructions)
}

fn make(yard: &Yard, upto: u64, from: u64) -> Duty {
    Duty::Make {
        facility: yard.mill,
        recipe: yard.grind,
        upto,
        from,
    }
}

fn buy(yard: &Yard, upto: u64, spends: u16) -> Duty {
    Duty::Buy {
        commodity: yard.grain,
        at_least: Grade(0),
        upto,
        spends: Share(spends),
        at_most: None,
    }
}

fn has(world: &World, yard: &Yard, actor: ActorId, commodity: CommodityId) -> u64 {
    world
        .things()
        .quantity(Holder::Place(yard.yard), actor, commodity)
}

fn funds(world: &World, actor: ActorId) -> i64 {
    world.funds(actor).unwrap().0
}

/// The maker's standing bids: units open and price, oldest first.
fn bids(world: &World, yard: &Yard) -> Vec<(u64, i64)> {
    world
        .orders_of(yard.maker)
        .filter(|order| order.side == Side::Buy)
        .map(|order| (order.open, order.price.0))
        .collect()
}

/// Runs the world to the end of a day and returns what happened as time
/// passed. What the commands given beforehand did is left out.
fn day(world: &mut World, number: u64) -> Vec<EventKind> {
    world.take_events();
    let mut events: Vec<Event> = Vec::new();
    world.advance(SimTime(number * DAY), &mut events).unwrap();
    world.check().unwrap();
    events.into_iter().map(|event| event.kind).collect()
}

#[test]
fn a_steward_makes_to_stock_and_sells_to_whoever_is_bidding() {
    let (mut world, yard) = yard(250);
    let supply = total_money(&world);
    // The buyer wants 400 kg of flour at up to 3 coin and leaves a bid.
    let wanted = Action::Bid {
        place: yard.yard,
        ware: Ware::Goods(yard.flour),
        at_least: Grade(0),
        quantity: 400,
        price: Money(3),
    };
    world.apply(&by(yard.buyer, wanted)).unwrap();
    let duties = vec![
        Duty::Sell {
            commodity: yard.flour,
            keep: 50,
            floor: Money(2),
        },
        make(&yard, 180, 90),
    ];
    let receipt = world.apply(&instruct(&yard, duties)).unwrap();
    let Receipt::Steward(steward) = receipt else {
        panic!("expected a steward, got {receipt:?}");
    };
    world.check().unwrap();
    // Nothing happens until the first review.
    assert_eq!(world.jobs().count(), 0);

    // Day 1: nothing to sell yet. The mill is set going: 100 kg of grain
    // in, two hands paid five coin each.
    day(&mut world, 1);
    assert_eq!(world.jobs_at(yard.mill).count(), 1);
    assert_eq!(has(&world, &yard, yard.maker, yard.grain), 150);
    assert_eq!(funds(&world, yard.maker), 990);

    // Day 2: the first 90 kg are made and the next run starts. All but
    // the 50 kg to be kept is sold to the bid, at the bidder's 3 coin.
    day(&mut world, 2);
    assert_eq!(has(&world, &yard, yard.maker, yard.flour), 50);
    assert_eq!(has(&world, &yard, yard.buyer, yard.flour), 40);
    assert_eq!(funds(&world, yard.maker), 990 - 10 + 120);

    // Day 3: another 90 kg, all sold. The grain left is half a run, so
    // the mill stops and the steward says why, once.
    let events = day(&mut world, 3);
    assert_eq!(has(&world, &yard, yard.maker, yard.flour), 50);
    assert_eq!(has(&world, &yard, yard.buyer, yard.flour), 130);
    assert_eq!(funds(&world, yard.maker), 1_100 + 270);
    assert_eq!(world.jobs().count(), 0);
    let idle = EventKind::WorksIdle {
        steward,
        facility: yard.mill,
        why: Shortage::Input { input: 0 },
    };
    assert!(events.contains(&idle));

    // Days 4 to 9: nothing to sell, nothing to mill, and nothing said.
    let events = day(&mut world, 9);
    assert_eq!(events, vec![]);
    assert_eq!(funds(&world, yard.maker), 1_370);
    // The steward never left anything standing on the market: the only
    // order is what is left of the buyer's bid.
    assert_eq!(world.orders().count(), 1);
    assert_eq!(world.held(yard.buyer).unwrap(), Money(270 * 3));
    assert_eq!(total_money(&world), supply);

    // Grain comes in, and the next review sets the mill going again.
    let gift = Action::Give {
        thing: yard.supplier_grain,
        quantity: Some(100),
        to: yard.maker,
    };
    world.apply(&by(yard.supplier, gift)).unwrap();
    let events = day(&mut world, 10);
    assert_eq!(world.jobs_at(yard.mill).count(), 1);
    assert!(events
        .iter()
        .any(|event| matches!(event, EventKind::JobStarted { .. })));
}

#[test]
fn a_floor_keeps_goods_back_from_bids_that_are_too_low() {
    let (mut world, yard) = yard(0);
    let stock = Action::Give {
        thing: yard.supplier_grain,
        quantity: Some(300),
        to: yard.maker,
    };
    world.apply(&by(yard.supplier, stock)).unwrap();
    let bid = |price: i64| Action::Bid {
        place: yard.yard,
        ware: Ware::Goods(yard.grain),
        at_least: Grade(0),
        quantity: 100,
        price: Money(price),
    };
    world.apply(&by(yard.buyer, bid(4))).unwrap();
    let selling = vec![Duty::Sell {
        commodity: yard.grain,
        keep: 0,
        floor: Money(5),
    }];
    world.apply(&instruct(&yard, selling)).unwrap();

    // The bid is under the floor: nothing sells, and nothing is put on a
    // stall to wait.
    day(&mut world, 3);
    assert_eq!(has(&world, &yard, yard.maker, yard.grain), 300);
    assert_eq!(world.orders().count(), 1);

    // A better bid is taken at its own price at the next review, for as
    // much as it wants and no more.
    world.apply(&by(yard.buyer, bid(7))).unwrap();
    day(&mut world, 4);
    assert_eq!(has(&world, &yard, yard.maker, yard.grain), 200);
    assert_eq!(funds(&world, yard.maker), 1_700);
}

#[test]
fn a_buying_duty_keeps_one_bid_sized_to_the_treasury() {
    let (mut world, yard) = yard(0);
    world
        .apply(&instruct(&yard, vec![buy(&yard, 300, 3_000)]))
        .unwrap();

    // Day 1: 300 kg lacking and 30% of 1,000 coin to spend: 1 coin a kilo.
    day(&mut world, 1);
    assert_eq!(bids(&world, &yard), vec![(300, 1)]);
    assert_eq!(world.held(yard.maker).unwrap(), Money(300));

    // The supplier sells 100 kg to the bid.
    let sale = Action::Sell {
        thing: yard.supplier_grain,
        quantity: Some(100),
        price: Money(1),
    };
    world.apply(&by(yard.supplier, sale)).unwrap();
    assert_eq!(has(&world, &yard, yard.maker, yard.grain), 100);
    let standing = world.orders_of(yard.maker).next().unwrap().id;

    // Day 2: 200 kg lacking, 900 coin in all, 270 to spend: still 1 coin
    // a kilo, which is what the bid already says. It is left alone.
    let events = day(&mut world, 2);
    assert_eq!(events, vec![]);
    assert_eq!(world.orders_of(yard.maker).next().unwrap().id, standing);

    // The maker comes into money, and the next review bids more.
    let windfall = Action::Pay {
        to: yard.maker,
        amount: Money(2_100),
    };
    world.apply(&by(yard.buyer, windfall)).unwrap();
    day(&mut world, 3);
    assert_eq!(bids(&world, &yard), vec![(200, 4)]);
    assert_eq!(world.held(yard.maker).unwrap(), Money(800));
    assert_eq!(funds(&world, yard.maker), 2_200);

    // Once the grain is in hand some other way, the bid is taken back.
    let gift = Action::Give {
        thing: yard.supplier_grain,
        quantity: Some(200),
        to: yard.maker,
    };
    world.apply(&by(yard.supplier, gift)).unwrap();
    day(&mut world, 4);
    assert_eq!(bids(&world, &yard), vec![]);
    assert_eq!(world.held(yard.maker).unwrap(), Money(0));
    assert_eq!(funds(&world, yard.maker), 3_000);
}

#[test]
fn a_ceiling_keeps_a_buyer_with_money_from_bidding_a_fortune() {
    let (mut world, yard) = yard(0);
    let capped = |at_most: i64| Duty::Buy {
        commodity: yard.grain,
        at_least: Grade(0),
        upto: 20,
        spends: Share(3_000),
        at_most: Some(Money(at_most)),
    };

    // 20 kg lacking and 300 coin to spend would come to 15 coin a kilo.
    // The ceiling holds the bid to 4, and only that much is set aside.
    world.apply(&instruct(&yard, vec![capped(4)])).unwrap();
    day(&mut world, 1);
    assert_eq!(bids(&world, &yard), vec![(20, 4)]);
    assert_eq!(world.held(yard.maker).unwrap(), Money(80));

    // A ceiling above what can be afforded changes nothing.
    world.apply(&instruct(&yard, vec![capped(40)])).unwrap();
    day(&mut world, 2);
    assert_eq!(bids(&world, &yard), vec![(20, 15)]);
    assert_eq!(world.held(yard.maker).unwrap(), Money(300));

    // A ceiling of nothing is no price at all.
    assert_refused(
        &mut world,
        instruct(&yard, vec![capped(0)]),
        SimError::NoPrice,
    );
}

#[test]
fn works_stop_when_there_is_enough_and_start_again_when_it_runs_down() {
    let (mut world, yard) = yard(1_000);
    world
        .apply(&instruct(&yard, vec![make(&yard, 180, 90)]))
        .unwrap();

    // Started on day 1; 90 kg on day 2 and 180 on day 3, by which time a
    // third run is under way. The steward orders a stop, and that run is
    // let finish.
    day(&mut world, 3);
    assert_eq!(has(&world, &yard, yard.maker, yard.flour), 180);
    assert!(world.jobs_at(yard.mill).all(|job| job.stopping));
    let events = day(&mut world, 4);
    assert_eq!(has(&world, &yard, yard.maker, yard.flour), 270);
    assert!(events.iter().any(|event| matches!(
        event,
        EventKind::JobEnded {
            why: JobEnd::Stopped,
            ..
        }
    )));

    // With plenty in store the mill stays idle, grain or no grain.
    day(&mut world, 8);
    assert_eq!(world.jobs().count(), 0);
    assert_eq!(has(&world, &yard, yard.maker, yard.grain), 700);

    // Stock runs down to the restart level and the mill goes again.
    let pile = world
        .things()
        .piles(Holder::Place(yard.yard), yard.maker, yard.flour)
        .next()
        .unwrap()
        .id;
    let used = Action::Destroy {
        thing: pile,
        quantity: Some(180),
    };
    world.apply(&by(yard.maker, used)).unwrap();
    day(&mut world, 9);
    assert_eq!(world.jobs_at(yard.mill).count(), 1);
}

#[test]
fn instructions_can_be_changed_and_ended() {
    let (mut world, yard) = yard(0);
    let first = world
        .apply(&instruct(&yard, vec![buy(&yard, 300, 3_000)]))
        .unwrap();
    day(&mut world, 1);
    assert_eq!(bids(&world, &yard), vec![(300, 1)]);

    // New instructions replace the old: the same steward, the old bid
    // taken back, and the next review a full interval away.
    world.advance_to(SimTime(DAY + DAY / 2)).unwrap();
    let second = world
        .apply(&instruct(&yard, vec![buy(&yard, 100, 5_000)]))
        .unwrap();
    assert_eq!(first, second);
    assert_eq!(world.count(Resource::Stewards), 1);
    assert_eq!(bids(&world, &yard), vec![]);
    assert_eq!(funds(&world, yard.maker), 1_000);
    world.check().unwrap();
    day(&mut world, 2);
    assert_eq!(bids(&world, &yard), vec![]);
    world.advance_to(SimTime(2 * DAY + DAY / 2)).unwrap();
    assert_eq!(bids(&world, &yard), vec![(100, 5)]);

    // An empty list ends them: the bid comes back and no review is left
    // booked.
    assert_eq!(world.apply(&instruct(&yard, vec![])), Ok(Receipt::Done));
    assert_eq!(world.count(Resource::Stewards), 0);
    assert_eq!(bids(&world, &yard), vec![]);
    assert!(world.agenda().is_empty());
    assert!(world.steward_at(yard.maker, yard.yard).is_none());
    world.check().unwrap();
    assert_refused(&mut world, instruct(&yard, vec![]), SimError::NothingToDo);
}

#[test]
fn instructions_that_could_never_be_carried_out_are_refused() {
    let (mut world, yard) = yard(0);
    let sell = |floor: i64| Duty::Sell {
        commodity: yard.flour,
        keep: 0,
        floor: Money(floor),
    };
    let making = |facility: ThingId, recipe: RecipeId, upto: u64, from: u64| Duty::Make {
        facility,
        recipe,
        upto,
        from,
    };
    let invalid = |world: &mut World, duty: Duty| {
        let before = world.digest().unwrap();
        let refused = world.apply(&instruct(&yard, vec![duty]));
        assert!(
            matches!(refused, Err(SimError::InvalidDefinition(_))),
            "{duty:?}: {refused:?}"
        );
        assert_eq!(world.digest().unwrap(), before);
    };
    invalid(&mut world, buy(&yard, 0, 1_000));
    invalid(&mut world, buy(&yard, 100, 0));
    invalid(&mut world, buy(&yard, 100, 10_001));
    invalid(&mut world, making(yard.mill, yard.grind, 90, 90));

    assert_refused(
        &mut world,
        instruct(&yard, vec![sell(0)]),
        SimError::NoPrice,
    );
    assert_refused(
        &mut world,
        instruct(&yard, vec![making(yard.other_mill, yard.grind, 90, 0)]),
        SimError::NotOwner {
            actor: yard.maker,
            thing: yard.other_mill,
        },
    );
    assert_refused(
        &mut world,
        instruct(&yard, vec![making(yard.far_mill, yard.grind, 90, 0)]),
        SimError::NotTogether,
    );
    let refused = world.apply(&instruct(&yard, vec![making(yard.mill, yard.bake, 90, 0)]));
    assert!(matches!(refused, Err(SimError::NoCapacity { .. })));

    // One bad duty refuses the whole list.
    let mixed = vec![sell(2), buy(&yard, 100, 0)];
    assert!(world.apply(&instruct(&yard, mixed)).is_err());
    assert_eq!(world.count(Resource::Stewards), 0);

    let hurried = Action::Instruct {
        place: yard.yard,
        every: Span(0),
        duties: vec![sell(2)],
    };
    let refused = world.apply(&by(yard.maker, hurried));
    assert!(matches!(refused, Err(SimError::InvalidDefinition(_))));

    // The far mill can be given duties where it stands.
    let far = Action::Instruct {
        place: yard.elsewhere,
        every: Span(DAY),
        duties: vec![making(yard.far_mill, yard.grind, 90, 0)],
    };
    assert!(world.apply(&by(yard.maker, far)).is_ok());
    world.check().unwrap();
}

#[test]
fn stewards_and_their_duties_are_limited() {
    let limits = Limits {
        stewards: 1,
        duties: 2,
        ..Limits::default()
    };
    let (mut world, yard) = yard_with(0, limits);
    let sell = Duty::Sell {
        commodity: yard.flour,
        keep: 0,
        floor: Money(1),
    };
    assert_refused(
        &mut world,
        instruct(&yard, vec![sell; 3]),
        SimError::LimitReached {
            what: Resource::Duties,
            count: 3,
            limit: 2,
        },
    );
    world.apply(&instruct(&yard, vec![sell; 2])).unwrap();

    // A second steward is over the limit; changing the first is not.
    let another = Action::Instruct {
        place: yard.elsewhere,
        every: Span(DAY),
        duties: vec![sell],
    };
    assert_refused(
        &mut world,
        by(yard.maker, another),
        SimError::LimitReached {
            what: Resource::Stewards,
            count: 1,
            limit: 1,
        },
    );
    world.apply(&instruct(&yard, vec![sell])).unwrap();
    assert_eq!(world.count(Resource::Stewards), 1);
}

#[test]
fn a_duty_lapses_when_the_works_change_hands() {
    let (mut world, yard) = yard(1_000);
    let duties = vec![make(&yard, 10_000, 0)];
    let Receipt::Steward(steward) = world.apply(&instruct(&yard, duties)).unwrap() else {
        panic!("expected a steward");
    };
    day(&mut world, 1);
    let job = world.jobs_at(yard.mill).next().unwrap().id;

    // The maker stops the mill and, once it is still, gives it away.
    world
        .apply(&by(yard.maker, Action::StopJob { job }))
        .unwrap();
    day(&mut world, 2);
    assert_eq!(world.jobs().count(), 0);
    let gift = Action::Give {
        thing: yard.mill,
        quantity: None,
        to: yard.buyer,
    };
    world.apply(&by(yard.maker, gift)).unwrap();

    // The steward finds the mill is no longer its actor's, drops the
    // duty, and having nothing else to see to is gone.
    let events = day(&mut world, 3);
    assert_eq!(
        events,
        vec![
            EventKind::DutyLapsed {
                steward,
                duty: make(&yard, 10_000, 0),
            },
            EventKind::StewardDismissed { steward },
        ]
    );
    assert_eq!(world.count(Resource::Stewards), 0);
    assert!(world.agenda().is_empty());
    assert_eq!(world.jobs().count(), 0);
}

#[test]
fn stewards_restore_and_rewind_exactly() {
    let busy = || {
        let (mut world, yard) = yard(250);
        let wanted = Action::Bid {
            place: yard.yard,
            ware: Ware::Goods(yard.flour),
            at_least: Grade(0),
            quantity: 400,
            price: Money(3),
        };
        world.apply(&by(yard.buyer, wanted)).unwrap();
        let duties = vec![
            Duty::Sell {
                commodity: yard.flour,
                keep: 0,
                floor: Money(1),
            },
            buy(&yard, 200, 2_000),
            make(&yard, 180, 90),
        ];
        world.apply(&instruct(&yard, duties)).unwrap();
        (world, yard)
    };
    let (mut straight, _) = busy();
    straight.advance_to(SimTime(12 * DAY + 99)).unwrap();
    straight.check().unwrap();

    // Saved with a bid standing and the mill running, and carried on.
    let (mut saved, _) = busy();
    saved.advance_to(SimTime(2 * DAY + 4_321)).unwrap();
    assert_eq!(saved.jobs().count(), 1);
    assert!(saved.orders().count() >= 2);
    let mut restored = World::restore(&saved.snapshot().unwrap()).unwrap();
    assert_eq!(restored.digest().unwrap(), saved.digest().unwrap());
    restored.advance_to(SimTime(12 * DAY + 99)).unwrap();
    assert_eq!(restored.digest().unwrap(), straight.digest().unwrap());

    // And a session rewinds through a change of instructions.
    let (world, yard) = busy();
    let mut session = Session::begin(world, MemoryStore::default()).unwrap();
    session.advance(SimTime(3 * DAY + 7)).unwrap();
    let mark = session.world().moment();
    let digest = session.world().digest().unwrap();
    session.apply(instruct(&yard, vec![])).unwrap();
    session.advance(SimTime(9 * DAY)).unwrap();
    assert_ne!(session.world().digest().unwrap(), digest);
    session.rewind(mark).unwrap();
    assert_eq!(session.world().digest().unwrap(), digest);
    session.world().check().unwrap();
}
