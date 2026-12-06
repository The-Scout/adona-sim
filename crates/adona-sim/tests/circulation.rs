//! Circulation: money goes round, and nobody ends up with all of it.
//!
//! One town over ten years. The council holds the land and works it for
//! wheat and flax. Two firms buy those, make bread and cloth, and sell
//! them to the people. The people work for all three and are taxed on
//! what they earn, and the firms on what they sell. Money is never made:
//! every coin anyone has was paid to them by someone else.
//!
//! Nothing in the core decides what an actor does. Here the council and
//! the firms are run by three plain rules written in this file, standing
//! in for whatever will run them in a real scenario. The rules are
//! deliberately simple; the point is the plumbing.
//!
//! Like the other tests, everything here stays in memory.

mod common;

use adona_sim::actors::ActorSpec;
use adona_sim::catalog::{
    CommoditySpec, DesignSpec, Grade, GradeRule, Input, LivingSpec, Mass, MethodSpec, Need, Output,
    RecipeSpec,
};
use adona_sim::deposits::DepositSpec;
use adona_sim::events::{Event, EventKind, EventSink, Reason};
use adona_sim::ids::*;
use adona_sim::industry::{Repeat, Shortage};
use adona_sim::ledger::{Money, Share};
use adona_sim::limits::Resource;
use adona_sim::market::{Side, Stand, Ware};
use adona_sim::places::{PeopleSpec, PlaceSpec, Position, Taxes};
use adona_sim::stewards::Duty;
use adona_sim::things::{Body, Holder};
use adona_sim::time::{Calendar, SimTime, Span};
use adona_sim::{Action, Receipt, SimError, World, WorldBuilder};
use common::{by, tags, total_money, DAY, YEAR_DAYS};

const HOUR: u64 = 3_600;
const KG: u64 = 1_000;

/// What one worker is paid for a day.
const WAGE: i64 = 60;
/// Everyone who can work in the town.
const WORKERS: u64 = 600;

/// Someone who makes one kind of goods at one facility, and what they go
/// by in deciding when.
#[derive(Clone, Copy)]
struct Maker {
    actor: ActorId,
    facility: ThingId,
    recipe: RecipeId,
    product: CommodityId,
    /// What one run makes.
    makes: u64,
    /// What one run uses up and has to be bought, if anything.
    uses: Option<(CommodityId, u64)>,
}

impl Maker {
    /// Stop making more once this much is unsold.
    fn enough(&self) -> u64 {
        5 * self.makes
    }

    /// Start again once unsold stock is down to this.
    fn low(&self) -> u64 {
        2 * self.makes
    }
}

struct Realm {
    coin: CurrencyId,
    council: ActorId,
    growers: ActorId,
    weavers: ActorId,
    townsfolk: ActorId,
    town: PlaceId,
    /// The council's wheat estate, the council's flax estate, the
    /// growers' bakery and the weavers' loom, in that order.
    makers: [Maker; 4],
}

impl Realm {
    fn stand(&self, commodity: CommodityId) -> Stand {
        Stand {
            ware: Ware::Goods(commodity),
            place: self.town,
            currency: self.coin,
        }
    }
}

fn realm() -> (World, Realm) {
    let mut b = WorldBuilder::new(31, Calendar::new(DAY, YEAR_DAYS).unwrap());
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
        b.issue(id, Money(funds)).unwrap();
        id
    };
    let council = actor(&mut b, "council", 100_000);
    let growers = actor(&mut b, "growers", 200_000);
    let weavers = actor(&mut b, "weavers", 100_000);
    let townsfolk = actor(&mut b, "townsfolk", 30_000);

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
    let wheat = goods(&mut b, "wheat");
    let bread = goods(&mut b, "bread");
    let flax = goods(&mut b, "flax");
    let cloth = goods(&mut b, "cloth");

    // The people eat 240 loaves a day and wear out 30 m of cloth, and put
    // two coins towards bread for every one towards cloth.
    let living = b
        .living(LivingSpec {
            key: "town".into(),
            name: "Town living".into(),
            needs: vec![
                Need {
                    commodity: bread,
                    at_least: Grade(0),
                    per_thousand: 400,
                    weight: 2,
                },
                Need {
                    commodity: cloth,
                    at_least: Grade(0),
                    per_thousand: 50,
                    weight: 1,
                },
            ],
            every: Span(DAY),
            spends: Share(5_000),
            grows: 0,
            shrinks: 0,
        })
        .unwrap();

    let town = b
        .place(PlaceSpec {
            key: "town".into(),
            name: "Town".into(),
            position: Position { x: 0, y: 0 },
            controller: Some(council),
            people: Some(PeopleSpec {
                households: townsfolk,
                workers: WORKERS,
                wage: Money(WAGE),
                living: Some(living),
            }),
            taxes: Taxes {
                on_sales: Share(1_000),
                on_wages: Share(500),
            },
            tags: tags(&[]),
        })
        .unwrap();

    // Each trade is a method, a recipe that takes a day, and one facility
    // that can do it.
    let trade = |b: &mut WorldBuilder,
                 key: &str,
                 owner: ActorId,
                 input: Input,
                 product: CommodityId,
                 makes: u64,
                 workers: u64| {
        let method = b
            .method(MethodSpec {
                key: key.into(),
                name: key.into(),
            })
            .unwrap();
        let recipe = b
            .recipe(RecipeSpec {
                key: key.into(),
                name: key.into(),
                method,
                inputs: vec![input],
                outputs: vec![Output::Goods {
                    commodity: product,
                    quantity: makes,
                }],
                grade: GradeRule::Fixed(Grade(1)),
                takes: Span(DAY),
                workers,
                tags: tags(&[]),
            })
            .unwrap();
        let design = b
            .design(DesignSpec {
                key: key.into(),
                name: key.into(),
                mass: Mass(1_000 * KG),
                capacity: [(method, 1)].into(),
                ..DesignSpec::default()
            })
            .unwrap();
        let facility = b
            .serial(owner, Holder::Place(town), design, Grade(1))
            .unwrap();
        let uses = match input {
            Input::Goods {
                commodity,
                quantity,
                ..
            } => Some((commodity, quantity)),
            _ => None,
        };
        Maker {
            actor: owner,
            facility,
            recipe,
            product,
            makes,
            uses,
        }
    };
    // Far more in the ground than ten years will take.
    for crop in [wheat, flax] {
        b.deposit(DepositSpec {
            place: town,
            commodity: crop,
            grade: Grade(1),
            quantity: 4_000_000,
        })
        .unwrap();
    }
    let from_the_ground = |commodity, quantity| Input::Ground {
        commodity,
        quantity,
    };
    let bought = |commodity, quantity| Input::Goods {
        commodity,
        at_least: Grade(0),
        quantity,
    };
    let makers = [
        trade(
            &mut b,
            "reaping",
            council,
            from_the_ground(wheat, 300),
            wheat,
            300,
            90,
        ),
        trade(
            &mut b,
            "pulling",
            council,
            from_the_ground(flax, 40),
            flax,
            40,
            30,
        ),
        trade(
            &mut b,
            "baking",
            growers,
            bought(wheat, 300),
            bread,
            270,
            160,
        ),
        trade(&mut b, "weaving", weavers, bought(flax, 40), cloth, 36, 80),
    ];

    let mut world = b.build().unwrap();
    world.take_events();
    let realm = Realm {
        coin,
        council,
        growers,
        weavers,
        townsfolk,
        town,
        makers,
    };
    (world, realm)
}

/// How much of something an actor has lying at the town.
fn stock(world: &World, realm: &Realm, actor: ActorId, commodity: CommodityId) -> u64 {
    world
        .things()
        .quantity(Holder::Place(realm.town), actor, commodity)
}

/// The first rule, for selling: take whatever is bid for what you make,
/// for as much as you have, and leave nothing standing.
fn sell_to_the_bids(world: &mut World, realm: &Realm, maker: &Maker) {
    let Some(pile) = world
        .things()
        .piles(Holder::Place(realm.town), maker.actor, maker.product)
        .next()
        .copied()
    else {
        return;
    };
    let Body::Bulk { grade, .. } = pile.body else {
        return;
    };
    let bid_for: u64 = world.book_at(realm.stand(maker.product)).map_or(0, |book| {
        book.bids(grade)
            .filter_map(|id| world.order(id).ok())
            .map(|order| order.open)
            .sum()
    });
    let selling = bid_for.min(pile.quantity());
    if selling == 0 {
        return;
    }
    let receipt = world
        .apply(&by(
            maker.actor,
            Action::Offer {
                thing: pile.id,
                quantity: Some(selling),
                price: Money(1),
            },
        ))
        .unwrap();
    match receipt {
        Receipt::Order(placed) => assert_eq!(placed.standing, None, "all of it was bid for"),
        other => panic!("expected an order, got {other:?}"),
    }
}

/// The second rule, for buying: while less than two runs' worth of what
/// you use is in store, bid for one run's worth, putting a twentieth of
/// what you have in the bank behind it. Yesterday's bid, if it was not
/// met, is taken back first.
fn bid_for_supplies(world: &mut World, realm: &Realm, maker: &Maker) {
    let Some((input, a_run)) = maker.uses else {
        return;
    };
    let stale: Vec<OrderId> = world
        .orders_of(maker.actor)
        .filter(|order| order.side == Side::Buy && order.stand == realm.stand(input))
        .map(|order| order.id)
        .collect();
    for order in stale {
        world
            .apply(&by(maker.actor, Action::Withdraw { order }))
            .unwrap();
    }
    if stock(world, realm, maker.actor, input) >= 2 * a_run {
        return;
    }
    let budget = Share(500).of(world.funds(maker.actor).unwrap());
    let price = Money(budget.0 / i64::try_from(a_run).unwrap());
    if !price.is_positive() {
        return;
    }
    world
        .apply(&by(
            maker.actor,
            Action::Bid {
                place: realm.town,
                ware: Ware::Goods(input),
                at_least: Grade(0),
                quantity: a_run,
                price,
            },
        ))
        .unwrap();
}

/// The third rule, for making: stop when enough is unsold, and start
/// again when stock runs low, if the crew can be paid and the supplies
/// are in. Being short of either is an ordinary day, not a failure.
fn mind_the_stock(world: &mut World, realm: &Realm, maker: &Maker) {
    let unsold = stock(world, realm, maker.actor, maker.product);
    let job = world.jobs_at(maker.facility).next().copied();
    match job {
        Some(job) if unsold >= maker.enough() && !job.stopping => {
            world
                .apply(&by(maker.actor, Action::StopJob { job: job.id }))
                .unwrap();
        }
        None if unsold <= maker.low() => {
            let order = by(
                maker.actor,
                Action::StartJob {
                    facility: maker.facility,
                    recipe: maker.recipe,
                    repeat: Repeat::WhileSupplied,
                },
            );
            match world.apply(&order) {
                Ok(_)
                | Err(SimError::CannotRun {
                    shortage: Shortage::Wages { .. } | Shortage::Input { .. },
                    ..
                }) => {}
                Err(other) => panic!("the works could not start: {other}"),
            }
        }
        _ => {}
    }
}

/// What happened in a stretch of time, added up as it goes by. The
/// events themselves are not kept.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Tally {
    wages: i64,
    purchases: i64,
    taxes: i64,
    /// Units the people needed and did not have.
    went_without: u64,
    trades: u64,
}

impl EventSink for Tally {
    fn event(&mut self, event: Event) {
        match event.kind {
            EventKind::MoneyMoved { amount, reason, .. } => match reason {
                Reason::Wages { .. } => self.wages += amount.0,
                Reason::Purchase { .. } => self.purchases += amount.0,
                Reason::Tax { .. } => self.taxes += amount.0,
                _ => {}
            },
            EventKind::WentShort { wanted, got, .. } => self.went_without += wanted - got,
            EventKind::Traded { .. } => self.trades += 1,
            _ => {}
        }
    }
}

/// Runs the realm for a year, a day at a time. The people shop at
/// midnight. At noon everyone who makes something sells what is bid for,
/// then bids for what they use themselves, then whoever supplies that
/// sells to those bids, and last each decides whether to go on making.
fn run_year(world: &mut World, realm: &Realm, year: u64) -> Tally {
    let mut tally = Tally::default();
    for day in (year - 1) * YEAR_DAYS..year * YEAR_DAYS {
        world
            .advance(SimTime(day * DAY + 12 * HOUR), &mut tally)
            .unwrap();
        for maker in &realm.makers {
            sell_to_the_bids(world, realm, maker);
        }
        for maker in &realm.makers {
            bid_for_supplies(world, realm, maker);
        }
        for maker in &realm.makers {
            sell_to_the_bids(world, realm, maker);
            mind_the_stock(world, realm, maker);
        }
        for event in world.take_events() {
            tally.event(event);
        }
    }
    world
        .advance(SimTime(year * YEAR_DAYS * DAY), &mut tally)
        .unwrap();
    tally
}

#[test]
fn ten_years_of_trade_conserve_money_and_keep_it_moving() {
    let (mut world, realm) = realm();
    let supply = total_money(&world);
    let everyone = [
        ("council", realm.council),
        ("growers", realm.growers),
        ("weavers", realm.weavers),
        ("townsfolk", realm.townsfolk),
    ];

    let mut tallies: Vec<Tally> = Vec::new();
    // What each actor had, in the bank and behind its bids, as each year
    // ended.
    let mut wealth: Vec<Vec<i64>> = Vec::new();
    let mut records_after_first_year = 0;
    for year in 1..=10 {
        let tally = run_year(&mut world, &realm, year);
        world
            .check()
            .unwrap_or_else(|violations| panic!("year {year}: {violations:?}"));
        assert_eq!(
            total_money(&world),
            supply,
            "year {year}: money appeared or vanished"
        );
        tallies.push(tally);
        wealth.push(
            everyone
                .iter()
                .map(|(_, actor)| world.funds(*actor).unwrap().0 + world.held(*actor).unwrap().0)
                .collect(),
        );

        // Nothing piles up with age: the same few piles and facilities,
        // the people's two bids, and one wake each for the shopping day
        // and the works that are running.
        if year == 1 {
            records_after_first_year = world.things().len();
        }
        assert_eq!(world.things().len(), records_after_first_year);
        assert!(world.count(Resource::Orders) <= 4);
        assert!(world.agenda().len() <= 5);
    }

    // The people went short only while the first harvest was coming in.
    assert!(tallies[0].went_without > 0);
    for (index, tally) in tallies.iter().enumerate().skip(1) {
        assert_eq!(tally.went_without, 0, "year {}", index + 1);
    }

    // Money keeps moving, at the same pace year after year: what is
    // spent on goods in a year is many times all the money there is.
    let settled = tallies[1];
    let near = |amount: i64, to: i64| (amount - to).abs() * 100 <= to * 3;
    for (index, tally) in tallies.iter().enumerate().skip(1) {
        let year = index + 1;
        assert!(tally.purchases > 10 * supply, "year {year}: {tally:?}");
        assert!(near(tally.wages, settled.wages), "year {year}: {tally:?}");
        assert!(
            near(tally.purchases, settled.purchases),
            "year {year}: {tally:?}"
        );
        assert!(near(tally.taxes, settled.taxes), "year {year}: {tally:?}");
    }

    // And nobody ends up with all of it. Everyone still has money to work
    // with at the end of every year, and nobody's best year in the second
    // five is meaningfully better than their best in the first five.
    for (who, (name, _)) in everyone.iter().enumerate() {
        let held: Vec<i64> = wealth.iter().map(|year| year[who]).collect();
        assert!(
            held.iter().all(|amount| *amount > supply / 50),
            "{name} ran dry: {held:?}"
        );
        let early = held[..5].iter().max().unwrap();
        let late = held[5..].iter().max().unwrap();
        assert!(
            late * 100 <= early * 105,
            "{name} keeps getting richer: {held:?}"
        );
    }
}

/// Leaves each maker's owner a steward in the town with the same three
/// rules as standing instructions: sell what is bid for, keep two runs
/// of supplies on order with a twentieth of the bank behind them, and
/// make to stock.
fn leave_instructions(world: &mut World, realm: &Realm) {
    let mut duties: std::collections::BTreeMap<ActorId, Vec<Duty>> = Default::default();
    for maker in &realm.makers {
        let list = duties.entry(maker.actor).or_default();
        list.push(Duty::Sell {
            commodity: maker.product,
            keep: 0,
            floor: Money(1),
        });
        if let Some((input, a_run)) = maker.uses {
            list.push(Duty::Buy {
                commodity: input,
                at_least: Grade(0),
                upto: 2 * a_run,
                spends: Share(500),
                at_most: None,
            });
        }
    }
    // Making comes last, so that a review's takings pay its wages.
    for maker in &realm.makers {
        duties.entry(maker.actor).or_default().push(Duty::Make {
            facility: maker.facility,
            recipe: maker.recipe,
            upto: maker.enough(),
            from: maker.low(),
        });
    }
    for (actor, duties) in duties {
        let instruct = Action::Instruct {
            place: realm.town,
            every: Span(DAY),
            duties,
        };
        world.apply(&by(actor, instruct)).unwrap();
    }
    world.take_events();
}

#[test]
fn the_same_town_runs_for_ten_years_on_standing_instructions() {
    let (mut world, realm) = realm();
    let supply = total_money(&world);
    leave_instructions(&mut world, &realm);
    let everyone = [
        ("council", realm.council),
        ("growers", realm.growers),
        ("weavers", realm.weavers),
        ("townsfolk", realm.townsfolk),
    ];

    // Nobody gives an order after this: the years go by on their own.
    let mut tallies: Vec<Tally> = Vec::new();
    let mut wealth: Vec<Vec<i64>> = Vec::new();
    let mut records_after_first_year = 0;
    for year in 1..=10 {
        let mut tally = Tally::default();
        world
            .advance(SimTime(year * YEAR_DAYS * DAY), &mut tally)
            .unwrap();
        world
            .check()
            .unwrap_or_else(|violations| panic!("year {year}: {violations:?}"));
        assert_eq!(total_money(&world), supply, "year {year}");
        assert_eq!(world.commands_applied(), 3);
        tallies.push(tally);
        wealth.push(
            everyone
                .iter()
                .map(|(_, actor)| world.funds(*actor).unwrap().0 + world.held(*actor).unwrap().0)
                .collect(),
        );
        if year == 1 {
            records_after_first_year = world.things().len();
        }
        assert_eq!(world.things().len(), records_after_first_year);
        // The people's two bids and one each for the firms' supplies.
        assert!(world.count(Resource::Orders) <= 4);
        // The shopping day, three reviews and four works.
        assert!(world.agenda().len() <= 8);
        assert_eq!(world.count(Resource::Stewards), 3);
    }

    assert!(tallies[0].went_without > 0);
    for (index, tally) in tallies.iter().enumerate().skip(1) {
        assert_eq!(tally.went_without, 0, "year {}", index + 1);
    }
    let settled = tallies[1];
    let near = |amount: i64, to: i64| (amount - to).abs() * 100 <= to * 3;
    for (index, tally) in tallies.iter().enumerate().skip(1) {
        let year = index + 1;
        assert!(tally.purchases > 10 * supply, "year {year}: {tally:?}");
        assert!(near(tally.wages, settled.wages), "year {year}: {tally:?}");
        assert!(
            near(tally.purchases, settled.purchases),
            "year {year}: {tally:?}"
        );
        assert!(near(tally.taxes, settled.taxes), "year {year}: {tally:?}");
    }
    for (who, (name, _)) in everyone.iter().enumerate() {
        let held: Vec<i64> = wealth.iter().map(|year| year[who]).collect();
        assert!(
            held.iter().all(|amount| *amount > supply / 50),
            "{name} ran dry: {held:?}"
        );
        let early = held[..5].iter().max().unwrap();
        let late = held[5..].iter().max().unwrap();
        assert!(
            late * 100 <= early * 105,
            "{name} keeps getting richer: {held:?}"
        );
    }
}
