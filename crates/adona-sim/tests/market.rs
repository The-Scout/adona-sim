//! Markets: what is on offer is really there, what is bid is really held,
//! and prices are whatever the people with goods and money make them.
//!
//! Like the other tests, everything here stays in memory.

mod common;

use adona_sim::actors::ActorSpec;
use adona_sim::catalog::{
    CommoditySpec, DesignSpec, Grade, GradeRule, Input, LivingSpec, Mass, MethodSpec, Need, Output,
    RecipeSpec, SlotSpec,
};
use adona_sim::events::{Event, EventKind, Reason};
use adona_sim::ids::*;
use adona_sim::industry::Repeat;
use adona_sim::ledger::{Money, Share};
use adona_sim::limits::{Limits, Resource};
use adona_sim::market::{Closing, Placed, Side, Stand, Ware};
use adona_sim::places::{PeopleSpec, PlaceSpec, Position, Taxes};
use adona_sim::storage::{MemoryStore, Session};
use adona_sim::things::{Body, Holder, Origin};
use adona_sim::time::{Calendar, SimTime, Span};
use adona_sim::{Action, Command, Receipt, SimError, World, WorldBuilder};
use common::{assert_refused, by, tags, total_money, DAY, YEAR_DAYS};

const HOUR: u64 = 3_600;
const KG: u64 = 1_000;
/// What every trader starts with.
const PURSE: i64 = 10_000;

/// Ids of everything at a small fair, so tests can refer to it by name.
struct Fair {
    coin: CurrencyId,
    miller: ActorId,
    baker: ActorId,
    merchant: ActorId,
    /// Controls the town.
    council: ActorId,
    /// The households of the town.
    townsfolk: ActorId,
    town: PlaceId,
    /// Nobody controls it and nobody lives there.
    hamlet: PlaceId,
    grain: CommodityId,
    cloth: CommodityId,
    wagon: DesignId,
    grind: RecipeId,
    /// 10,000 kg of grade 2, the miller's, at the town.
    miller_grain: ThingId,
    /// 500 kg of grade 4, the baker's, at the town.
    baker_grain: ThingId,
    /// 300 kg of grade 4, the baker's, at the hamlet.
    hamlet_grain: ThingId,
    /// 100 kg of grade 1, the council's own, at the town.
    council_grain: ThingId,
    /// 60 m of grade 1, the merchant's, at the town.
    merchant_cloth: ThingId,
    /// The miller's, at the town, with a wheel fitted.
    miller_wagon: ThingId,
    wagon_wheel: ThingId,
    /// The baker's, at the town, with 50 kg of grain stowed in it.
    baker_wagon: ThingId,
    /// The miller's, at the town: grinds 100 kg of grain into 90 kg of
    /// flour in a day, with five workers.
    mill: ThingId,
}

impl Fair {
    fn grain_at(&self, place: PlaceId) -> Stand {
        Stand {
            ware: Ware::Goods(self.grain),
            place,
            currency: self.coin,
        }
    }
}

/// How the people of the town live, for the tests that are about that.
struct Folk {
    workers: u64,
    savings: i64,
    /// Kilograms of grain a thousand people eat in a day.
    grain: u64,
    /// Metres of cloth a thousand people wear out in a day.
    cloth: u64,
    /// Parts in a million their number grows by on a day of plenty.
    grows: u32,
    /// Parts in a million it shrinks by on a day with none of something.
    shrinks: u32,
}

/// A thousand people who eat 300 kg of grain a day and wear out 20 m of
/// cloth, put three quarters of their shopping money towards the grain,
/// and will part with half their savings on any one day.
const THOUSAND: Folk = Folk {
    workers: 1_000,
    savings: 8_000,
    grain: 300,
    cloth: 20,
    grows: 0,
    shrinks: 0,
};

/// The same thousand, whose number follows how they live: up a fifth of
/// one per cent on a day of plenty, down a tenth on a day with none at
/// all of something they need.
const MORTAL: Folk = Folk {
    grows: 2_000,
    shrinks: 100_000,
    ..THOUSAND
};

fn fair_builder(taxes: Taxes, folk: Option<Folk>) -> (WorldBuilder, Fair) {
    let mut b = WorldBuilder::new(23, Calendar::new(DAY, YEAR_DAYS).unwrap());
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
    let miller = actor(&mut b, "miller", PURSE);
    let baker = actor(&mut b, "baker", PURSE);
    let merchant = actor(&mut b, "merchant", PURSE);
    let council = actor(&mut b, "council", 1_000);
    let savings = folk.as_ref().map_or(0, |folk| folk.savings);
    let townsfolk = actor(&mut b, "townsfolk", savings);

    let goods = |b: &mut WorldBuilder, key: &str, unit: &str| {
        b.commodity(CommoditySpec {
            key: key.into(),
            name: key.into(),
            unit: unit.into(),
            unit_mass: Mass(KG),
            tags: tags(&[]),
        })
        .unwrap()
    };
    let grain = goods(&mut b, "grain", "kg");
    let flour = goods(&mut b, "flour", "kg");
    let cloth = goods(&mut b, "cloth", "m");

    let living = folk.as_ref().map(|folk| {
        b.living(LivingSpec {
            key: "townsfolk".into(),
            name: "Town living".into(),
            needs: vec![
                Need {
                    commodity: grain,
                    at_least: Grade(0),
                    per_thousand: folk.grain,
                    weight: 3,
                },
                Need {
                    commodity: cloth,
                    at_least: Grade(0),
                    per_thousand: folk.cloth,
                    weight: 1,
                },
            ],
            every: Span(DAY),
            spends: Share(5_000),
            grows: folk.grows,
            shrinks: folk.shrinks,
        })
        .unwrap()
    });

    let milling = b
        .method(MethodSpec {
            key: "milling".into(),
            name: "Milling".into(),
        })
        .unwrap();
    let grind = b
        .recipe(RecipeSpec {
            key: "grind".into(),
            name: "Grind grain".into(),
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
            grade: GradeRule::LowestInput,
            takes: Span(DAY),
            workers: 5,
            tags: tags(&[]),
        })
        .unwrap();
    let wheel = b
        .design(DesignSpec {
            key: "wheel".into(),
            name: "Wheel".into(),
            mass: Mass(20 * KG),
            ..DesignSpec::default()
        })
        .unwrap();
    let wagon = b
        .design(DesignSpec {
            key: "wagon".into(),
            name: "Wagon".into(),
            mass: Mass(300 * KG),
            slots: vec![SlotSpec {
                key: "wheel".into(),
                accepts: [wheel].into(),
            }],
            carries: Mass(2_000 * KG),
            ..DesignSpec::default()
        })
        .unwrap();
    let mill_design = b
        .design(DesignSpec {
            key: "mill".into(),
            name: "Mill".into(),
            mass: Mass(5_000 * KG),
            capacity: [(milling, 1)].into(),
            ..DesignSpec::default()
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
                workers: folk.as_ref().map_or(50, |folk| folk.workers),
                wage: Money(4),
                living,
            }),
            taxes,
            tags: tags(&[]),
        })
        .unwrap();
    let hamlet = b
        .place(PlaceSpec {
            key: "hamlet".into(),
            name: "Hamlet".into(),
            position: Position { x: 9_000, y: 0 },
            ..PlaceSpec::default()
        })
        .unwrap();

    let in_town = Holder::Place(town);
    let miller_grain = b.bulk(miller, in_town, grain, Grade(2), 10_000).unwrap();
    let baker_grain = b.bulk(baker, in_town, grain, Grade(4), 500).unwrap();
    let hamlet_grain = b
        .bulk(baker, Holder::Place(hamlet), grain, Grade(4), 300)
        .unwrap();
    let council_grain = b.bulk(council, in_town, grain, Grade(1), 100).unwrap();
    let merchant_cloth = b.bulk(merchant, in_town, cloth, Grade(1), 60).unwrap();
    let miller_wagon = b.serial(miller, in_town, wagon, Grade(3)).unwrap();
    let wagon_wheel = b
        .serial(
            miller,
            Holder::Fitted {
                host: miller_wagon,
                slot: 0,
            },
            wheel,
            Grade(3),
        )
        .unwrap();
    let baker_wagon = b.serial(baker, in_town, wagon, Grade(1)).unwrap();
    b.bulk(baker, Holder::Inside(baker_wagon), grain, Grade(4), 50)
        .unwrap();
    let mill = b.serial(miller, in_town, mill_design, Grade(1)).unwrap();

    let fair = Fair {
        coin,
        miller,
        baker,
        merchant,
        council,
        townsfolk,
        town,
        hamlet,
        grain,
        cloth,
        wagon,
        grind,
        miller_grain,
        baker_grain,
        hamlet_grain,
        council_grain,
        merchant_cloth,
        miller_wagon,
        wagon_wheel,
        baker_wagon,
        mill,
    };
    (b, fair)
}

/// A fair with no taxes and people who need nothing.
fn plain_fair() -> (World, Fair) {
    fair_with(Taxes::default(), None)
}

fn fair_with(taxes: Taxes, folk: Option<Folk>) -> (World, Fair) {
    let (builder, fair) = fair_builder(taxes, folk);
    let mut world = builder.build().unwrap();
    world.take_events();
    (world, fair)
}

fn offer(actor: ActorId, thing: ThingId, quantity: Option<u64>, price: i64) -> Command {
    by(
        actor,
        Action::Offer {
            thing,
            quantity,
            price: Money(price),
        },
    )
}

fn bid(fair: &Fair, actor: ActorId, at_least: u8, quantity: u64, price: i64) -> Command {
    by(
        actor,
        Action::Bid {
            place: fair.town,
            ware: Ware::Goods(fair.grain),
            at_least: Grade(at_least),
            quantity,
            price: Money(price),
        },
    )
}

fn placed(receipt: Receipt) -> Placed {
    match receipt {
        Receipt::Order(placed) => placed,
        other => panic!("expected the command to report an order, got {other:?}"),
    }
}

/// An order that was left standing.
fn standing(receipt: Receipt) -> OrderId {
    placed(receipt)
        .standing
        .expect("expected the order to be left standing")
}

/// How much grain an actor has lying loose at a place.
fn loose(world: &World, fair: &Fair, actor: ActorId, place: PlaceId) -> u64 {
    world
        .things()
        .quantity(Holder::Place(place), actor, fair.grain)
}

/// How much grain an actor has set out on the stalls of a place.
fn on_stall(world: &World, fair: &Fair, actor: ActorId, place: PlaceId) -> u64 {
    world
        .things()
        .quantity(Holder::Stall(place), actor, fair.grain)
}

fn funds(world: &World, actor: ActorId) -> i64 {
    world.funds(actor).unwrap().0
}

/// Everything paid in tax at the town, in order.
fn taxes_paid(events: &[Event], fair: &Fair) -> Vec<i64> {
    events
        .iter()
        .filter_map(|event| match event.kind {
            EventKind::MoneyMoved {
                amount,
                reason: Reason::Tax { place },
                ..
            } if place == fair.town => Some(amount.0),
            _ => None,
        })
        .collect()
}

// ----- Offers and bids ------------------------------------------------------------------

#[test]
fn goods_set_out_for_sale_wait_where_they_are_for_a_buyer() {
    let (mut world, fair) = plain_fair();
    let supply = total_money(&world);
    let stand = fair.grain_at(fair.town);

    // Nothing sells with nobody bidding, so the offer stands and the
    // grain is set aside for it.
    let first = standing(
        world
            .apply(&offer(fair.miller, fair.miller_grain, Some(600), 5))
            .unwrap(),
    );
    assert_eq!(loose(&world, &fair, fair.miller, fair.town), 9_400);
    assert_eq!(on_stall(&world, &fair, fair.miller, fair.town), 600);
    assert_eq!(world.on_offer(fair.miller, stand), 600);
    assert_eq!(world.best_offer(stand, Grade(0)).unwrap().id, first);
    assert_eq!(world.stands_for(Ware::Goods(fair.grain)).count(), 1);
    world.check().unwrap();

    // What is on offer is spoken for: its owner cannot give it away, burn
    // it, or sell it a second time.
    let set_out = world
        .things()
        .piles(Holder::Stall(fair.town), fair.miller, fair.grain)
        .next()
        .unwrap()
        .id;
    assert_refused(
        &mut world,
        by(
            fair.miller,
            Action::Give {
                thing: set_out,
                quantity: None,
                to: fair.baker,
            },
        ),
        SimError::OnOffer(set_out),
    );
    assert_refused(
        &mut world,
        by(
            fair.miller,
            Action::Destroy {
                thing: set_out,
                quantity: None,
            },
        ),
        SimError::OnOffer(set_out),
    );
    assert_refused(
        &mut world,
        offer(fair.miller, set_out, None, 4),
        SimError::OnOffer(set_out),
    );
    assert_refused(
        &mut world,
        offer(fair.miller, fair.miller_grain, Some(9_401), 5),
        SimError::InsufficientQuantity {
            thing: fair.miller_grain,
            wanted: 9_401,
            available: 9_400,
        },
    );

    // A buyer willing to pay more still pays what was asked.
    world.take_events();
    let bought = placed(world.apply(&bid(&fair, fair.merchant, 0, 250, 6)).unwrap());
    assert_eq!(
        bought,
        Placed {
            standing: None,
            traded: 250
        }
    );
    assert_eq!(funds(&world, fair.merchant), PURSE - 1_250);
    assert_eq!(funds(&world, fair.miller), PURSE + 1_250);
    assert_eq!(world.held(fair.merchant).unwrap(), Money::ZERO);
    assert_eq!(world.order(first).unwrap().open, 350);
    assert!(world.take_events().iter().any(|event| event.kind
        == EventKind::Traded {
            place: fair.town,
            ware: Ware::Goods(fair.grain),
            grade: Grade(2),
            quantity: 250,
            price: Money(5),
            seller: fair.miller,
            buyer: fair.merchant,
            resting: first,
        }));

    // The grain is the merchant's now and has not moved: the same grain,
    // from the same origin, at the place where it was sold.
    let pile = *world
        .things()
        .piles(Holder::Place(fair.town), fair.merchant, fair.grain)
        .next()
        .unwrap();
    assert_eq!(pile.owner, fair.merchant);
    assert_eq!(pile.origin, Origin::Seeded);
    assert_eq!(
        pile.body,
        Body::Bulk {
            commodity: fair.grain,
            quantity: 250,
            grade: Grade(2)
        }
    );

    // A bid for more than is on offer takes what there is and stands for
    // the rest, with the money for the rest set aside.
    let rest = placed(world.apply(&bid(&fair, fair.merchant, 0, 400, 5)).unwrap());
    assert_eq!(rest.traded, 350);
    let waiting = rest.standing.unwrap();
    assert_eq!(world.order(first), Err(SimError::UnknownOrder(first)));
    assert_eq!(on_stall(&world, &fair, fair.miller, fair.town), 0);
    assert_eq!(loose(&world, &fair, fair.merchant, fair.town), 600);
    assert_eq!(funds(&world, fair.miller), PURSE + 3_000);
    assert_eq!(funds(&world, fair.merchant), PURSE - 3_000 - 250);
    assert_eq!(world.held(fair.merchant).unwrap(), Money(250));
    assert!(world.best_offer(stand, Grade(0)).is_none());
    assert_eq!(world.best_bid(stand, Grade(2)).unwrap().id, waiting);

    assert_eq!(total_money(&world), supply);
    world.check().unwrap();
}

#[test]
fn a_standing_bid_is_paid_in_full_by_whoever_brings_the_goods() {
    let (mut world, fair) = plain_fair();
    let supply = total_money(&world);

    // Nothing good enough is on offer, so the bid stands and its money
    // is out of reach.
    let wanted = standing(world.apply(&bid(&fair, fair.merchant, 3, 300, 8)).unwrap());
    assert_eq!(world.held(fair.merchant).unwrap(), Money(2_400));
    assert_eq!(funds(&world, fair.merchant), PURSE - 2_400);
    let treasury = world.actor(fair.merchant).unwrap().treasury;
    assert_refused(
        &mut world,
        by(
            fair.merchant,
            Action::Pay {
                to: fair.miller,
                amount: Money(PURSE - 2_399),
            },
        ),
        SimError::InsufficientFunds {
            account: treasury,
            wanted: Money(PURSE - 2_399),
            available: Money(PURSE - 2_400),
        },
    );

    // Cheap grain that is not good enough does not satisfy it. Both stand
    // side by side.
    let poor = standing(
        world
            .apply(&offer(fair.miller, fair.miller_grain, Some(100), 1))
            .unwrap(),
    );
    assert_eq!(world.order(wanted).unwrap().open, 300);
    world.check().unwrap();

    // Grain that is good enough, offered for less, is paid what was bid.
    let sold = placed(
        world
            .apply(&offer(fair.baker, fair.baker_grain, Some(200), 6))
            .unwrap(),
    );
    assert_eq!(
        sold,
        Placed {
            standing: None,
            traded: 200
        }
    );
    assert_eq!(funds(&world, fair.baker), PURSE + 1_600);
    assert_eq!(world.held(fair.merchant).unwrap(), Money(800));
    assert_eq!(world.order(wanted).unwrap().open, 100);
    assert_eq!(loose(&world, &fair, fair.merchant, fair.town), 200);

    // Only whoever placed an order can take it back.
    assert_refused(
        &mut world,
        by(fair.merchant, Action::Withdraw { order: poor }),
        SimError::NotYourOrder {
            actor: fair.merchant,
            order: poor,
        },
    );

    // Taking a bid back frees the money that was behind it.
    world.take_events();
    world
        .apply(&by(fair.merchant, Action::Withdraw { order: wanted }))
        .unwrap();
    assert_eq!(world.held(fair.merchant).unwrap(), Money::ZERO);
    assert_eq!(funds(&world, fair.merchant), PURSE - 1_600);
    assert!(world.take_events().iter().any(|event| event.kind
        == EventKind::OrderClosed {
            order: wanted,
            why: Closing::Withdrawn
        }));

    // Taking an offer back puts the goods back in the pile they came from.
    world
        .apply(&by(fair.miller, Action::Withdraw { order: poor }))
        .unwrap();
    assert_eq!(on_stall(&world, &fair, fair.miller, fair.town), 0);
    assert_eq!(
        world.things().get(fair.miller_grain).unwrap().quantity(),
        10_000
    );
    assert_eq!(world.orders().count(), 0);
    assert_eq!(world.stands_for(Ware::Goods(fair.grain)).count(), 0);

    assert_eq!(total_money(&world), supply);
    world.check().unwrap();
}

#[test]
fn the_cheapest_sells_first_and_the_oldest_among_equals() {
    let (mut world, fair) = plain_fair();
    let supply = total_money(&world);

    let dear = standing(
        world
            .apply(&offer(fair.miller, fair.miller_grain, Some(100), 7))
            .unwrap(),
    );
    let early = standing(
        world
            .apply(&offer(fair.baker, fair.baker_grain, Some(100), 5))
            .unwrap(),
    );
    let late = standing(
        world
            .apply(&offer(fair.miller, fair.miller_grain, Some(100), 5))
            .unwrap(),
    );

    // The two offers at five go before the one at seven, and of those two
    // the one that was there first.
    let bought = placed(world.apply(&bid(&fair, fair.merchant, 0, 150, 6)).unwrap());
    assert_eq!(bought.traded, 150);
    assert_eq!(world.order(early), Err(SimError::UnknownOrder(early)));
    assert_eq!(world.order(late).unwrap().open, 50);
    assert_eq!(world.order(dear).unwrap().open, 100);
    assert_eq!(funds(&world, fair.merchant), PURSE - 750);
    assert_eq!(funds(&world, fair.baker), PURSE + 500);
    assert_eq!(funds(&world, fair.miller), PURSE + 250);

    // A bid that insists on better grain does not take cheaper, poorer
    // grain, however much cheaper.
    let picky = standing(world.apply(&bid(&fair, fair.merchant, 3, 100, 10)).unwrap());
    world.check().unwrap();

    // Nobody trades with themselves: the miller's bid passes over the
    // miller's own offers and stands beside them.
    let own = standing(world.apply(&bid(&fair, fair.miller, 0, 40, 9)).unwrap());
    assert_eq!(world.order(late).unwrap().open, 50);
    world.check().unwrap();

    // Goods that satisfy several bids go to the dearest first.
    let sold = placed(
        world
            .apply(&offer(fair.baker, fair.baker_grain, Some(400), 2))
            .unwrap(),
    );
    assert_eq!(sold.traded, 140);
    assert_eq!(world.order(picky), Err(SimError::UnknownOrder(picky)));
    assert_eq!(world.order(own), Err(SimError::UnknownOrder(own)));
    assert_eq!(funds(&world, fair.baker), PURSE + 500 + 1_000 + 360);
    // What was left of the baker's grain stands at its own price, cheaper
    // than anything else there.
    let cheapest = world
        .best_offer(fair.grain_at(fair.town), Grade(0))
        .unwrap();
    assert_eq!(Some(cheapest.id), sold.standing);
    assert_eq!((cheapest.price, cheapest.open), (Money(2), 260));
    assert_eq!(cheapest.side, Side::Sell);

    assert_eq!(total_money(&world), supply);
    world.check().unwrap();
}

#[test]
fn an_object_is_sold_whole_with_its_parts() {
    let (mut world, fair) = plain_fair();
    let wagons = Ware::Object(fair.wagon);

    let listed = standing(
        world
            .apply(&offer(fair.miller, fair.miller_wagon, None, 400))
            .unwrap(),
    );
    assert_eq!(
        world.things().get(fair.miller_wagon).unwrap().holder,
        Holder::Stall(fair.town)
    );
    assert_eq!(world.order(listed).unwrap().thing, Some(fair.miller_wagon));
    world.check().unwrap();

    // It is on offer as it stands: nothing comes off it, nothing goes
    // into it, and it goes nowhere.
    assert_refused(
        &mut world,
        by(
            fair.miller,
            Action::Unfit {
                part: fair.wagon_wheel,
            },
        ),
        SimError::OnOffer(fair.wagon_wheel),
    );
    assert_refused(
        &mut world,
        by(
            fair.miller,
            Action::Stow {
                thing: fair.miller_grain,
                quantity: Some(10),
                into: fair.miller_wagon,
            },
        ),
        SimError::OnOffer(fair.miller_wagon),
    );
    assert_refused(
        &mut world,
        by(
            fair.miller,
            Action::Give {
                thing: fair.miller_wagon,
                quantity: None,
                to: fair.baker,
            },
        ),
        SimError::OnOffer(fair.miller_wagon),
    );

    // Something with cargo aboard cannot be offered: the cargo is not
    // part of it. And one object is one object.
    assert_refused(
        &mut world,
        offer(fair.baker, fair.baker_wagon, None, 300),
        SimError::NotEmpty(fair.baker_wagon),
    );
    assert_refused(
        &mut world,
        offer(fair.miller, fair.mill, Some(1), 300),
        SimError::NotBulk(fair.mill),
    );

    let bought = placed(
        world
            .apply(&by(
                fair.merchant,
                Action::Bid {
                    place: fair.town,
                    ware: wagons,
                    at_least: Grade(2),
                    quantity: 2,
                    price: Money(450),
                },
            ))
            .unwrap(),
    );
    assert_eq!(bought.traded, 1);
    let wagon = *world.things().get(fair.miller_wagon).unwrap();
    assert_eq!(wagon.owner, fair.merchant);
    assert_eq!(wagon.holder, Holder::Place(fair.town));
    let wheel = *world.things().get(fair.wagon_wheel).unwrap();
    assert_eq!(wheel.owner, fair.merchant);
    assert_eq!(
        wheel.holder,
        Holder::Fitted {
            host: fair.miller_wagon,
            slot: 0
        }
    );
    assert_eq!(funds(&world, fair.miller), PURSE + 400);
    // The bid for a second wagon stands, with its money behind it.
    assert_eq!(world.held(fair.merchant).unwrap(), Money(450));
    assert_eq!(funds(&world, fair.merchant), PURSE - 850);
    world.check().unwrap();
}

#[test]
fn what_cannot_be_backed_is_refused() {
    let (mut world, fair) = plain_fair();
    let treasury = world.actor(fair.merchant).unwrap().treasury;

    assert_refused(
        &mut world,
        offer(fair.miller, fair.miller_grain, Some(10), 0),
        SimError::NoPrice,
    );
    assert_refused(
        &mut world,
        bid(&fair, fair.merchant, 0, 10, 0),
        SimError::NoPrice,
    );
    assert_refused(
        &mut world,
        bid(&fair, fair.merchant, 0, 0, 5),
        SimError::NothingToDo,
    );
    assert_refused(
        &mut world,
        offer(fair.miller, fair.miller_grain, Some(0), 5),
        SimError::NothingToDo,
    );
    // Somebody else's goods.
    assert_refused(
        &mut world,
        offer(fair.merchant, fair.miller_grain, Some(10), 5),
        SimError::NotOwner {
            actor: fair.merchant,
            thing: fair.miller_grain,
        },
    );
    // Goods still loaded on a wagon are not lying at the place.
    let loaded = world
        .things()
        .at(Holder::Inside(fair.baker_wagon))
        .next()
        .unwrap()
        .id;
    assert_refused(
        &mut world,
        offer(fair.baker, loaded, None, 5),
        SimError::NotAtAPlace,
    );
    // More than the bidder could pay if all of it came at once.
    assert_refused(
        &mut world,
        bid(&fair, fair.merchant, 0, 2_001, 5),
        SimError::InsufficientFunds {
            account: treasury,
            wanted: Money(10_005),
            available: Money(PURSE),
        },
    );
    // Things that do not exist.
    assert_refused(
        &mut world,
        by(
            fair.merchant,
            Action::Bid {
                place: PlaceId(999_999),
                ware: Ware::Goods(fair.grain),
                at_least: Grade(0),
                quantity: 1,
                price: Money(1),
            },
        ),
        SimError::UnknownPlace(PlaceId(999_999)),
    );
    assert_refused(
        &mut world,
        by(
            fair.merchant,
            Action::Bid {
                place: fair.town,
                ware: Ware::Goods(CommodityId(999_999)),
                at_least: Grade(0),
                quantity: 1,
                price: Money(1),
            },
        ),
        SimError::UnknownCommodity(CommodityId(999_999)),
    );
    assert_refused(
        &mut world,
        by(
            fair.merchant,
            Action::Withdraw {
                order: OrderId(999_999),
            },
        ),
        SimError::UnknownOrder(OrderId(999_999)),
    );

    // A facility at work is not for sale until its work is done.
    world
        .apply(&by(
            fair.miller,
            Action::StartJob {
                facility: fair.mill,
                recipe: fair.grind,
                repeat: Repeat::Times(1),
            },
        ))
        .unwrap();
    assert_refused(
        &mut world,
        offer(fair.miller, fair.mill, None, 900),
        SimError::Busy(fair.mill),
    );
    world.advance_to(SimTime(DAY)).unwrap();
    standing(
        world
            .apply(&offer(fair.miller, fair.mill, None, 900))
            .unwrap(),
    );
    // And once it is for sale it is not put to work.
    assert_refused(
        &mut world,
        by(
            fair.miller,
            Action::StartJob {
                facility: fair.mill,
                recipe: fair.grind,
                repeat: Repeat::Times(1),
            },
        ),
        SimError::OnOffer(fair.mill),
    );
    world.check().unwrap();
}

#[test]
fn open_orders_are_capped_like_everything_else_that_can_grow() {
    let (mut world, fair) = plain_fair();
    let resting = standing(
        world
            .apply(&offer(fair.miller, fair.miller_grain, Some(100), 9))
            .unwrap(),
    );
    world.take_events();
    world.set_limits(Limits {
        orders: 1,
        ..Limits::default()
    });
    assert_eq!(world.count(Resource::Orders), 1);

    let full = SimError::LimitReached {
        what: Resource::Orders,
        count: 1,
        limit: 1,
    };
    assert_refused(
        &mut world,
        offer(fair.baker, fair.baker_grain, Some(10), 9),
        full.clone(),
    );
    assert_refused(&mut world, bid(&fair, fair.merchant, 0, 10, 1), full);

    // Taking an order back is always allowed, and makes room.
    world
        .apply(&by(fair.miller, Action::Withdraw { order: resting }))
        .unwrap();
    standing(world.apply(&bid(&fair, fair.merchant, 0, 10, 1)).unwrap());
    world.check().unwrap();
}

// ----- Taxes ----------------------------------------------------------------------------

#[test]
fn whoever_controls_a_place_takes_a_share_of_sales_and_wages_there() {
    let taxes = Taxes {
        on_sales: Share(1_000),
        on_wages: Share(500),
    };
    let (mut world, fair) = fair_with(taxes, None);
    let supply = total_money(&world);
    let mut events: Vec<Event> = Vec::new();

    // A tenth of what the seller is paid goes to the council.
    standing(
        world
            .apply(&offer(fair.miller, fair.miller_grain, Some(100), 7))
            .unwrap(),
    );
    world.apply(&bid(&fair, fair.merchant, 0, 100, 7)).unwrap();
    assert_eq!(funds(&world, fair.merchant), PURSE - 700);
    assert_eq!(funds(&world, fair.miller), PURSE + 630);
    assert_eq!(funds(&world, fair.council), 1_000 + 70);
    events.append(&mut world.take_events());
    assert_eq!(taxes_paid(&events, &fair), vec![70]);

    // A share too small to be a whole coin is not taken at all.
    world
        .apply(&offer(fair.miller, fair.miller_grain, Some(3), 3))
        .unwrap();
    world.apply(&bid(&fair, fair.merchant, 0, 3, 3)).unwrap();
    assert_eq!(funds(&world, fair.council), 1_070);
    assert!(taxes_paid(&world.take_events(), &fair).is_empty());

    // The council pays itself nothing on what it sells.
    world
        .apply(&offer(fair.council, fair.council_grain, Some(50), 4))
        .unwrap();
    world.apply(&bid(&fair, fair.merchant, 0, 50, 4)).unwrap();
    assert_eq!(funds(&world, fair.council), 1_270);
    assert!(taxes_paid(&world.take_events(), &fair).is_empty());

    // Where nobody is in control, nobody takes anything.
    world
        .apply(&offer(fair.baker, fair.hamlet_grain, Some(100), 5))
        .unwrap();
    world
        .apply(&by(
            fair.merchant,
            Action::Bid {
                place: fair.hamlet,
                ware: Ware::Goods(fair.grain),
                at_least: Grade(0),
                quantity: 100,
                price: Money(5),
            },
        ))
        .unwrap();
    assert_eq!(funds(&world, fair.baker), PURSE + 500);
    assert_eq!(loose(&world, &fair, fair.merchant, fair.hamlet), 100);
    world.take_events();

    // Wages: five workers for a day at four coin is twenty, of which the
    // council takes a twentieth from the people who were paid.
    world
        .apply(&by(
            fair.miller,
            Action::StartJob {
                facility: fair.mill,
                recipe: fair.grind,
                repeat: Repeat::Times(1),
            },
        ))
        .unwrap();
    assert_eq!(funds(&world, fair.townsfolk), 19);
    assert_eq!(funds(&world, fair.council), 1_271);
    assert_eq!(taxes_paid(&world.take_events(), &fair), vec![1]);

    // Only the controller sets the taxes, and what it sets applies from
    // the next coin that changes hands.
    let dearer = Taxes {
        on_sales: Share(2_500),
        on_wages: Share(500),
    };
    assert_refused(
        &mut world,
        by(
            fair.merchant,
            Action::SetTaxes {
                place: fair.town,
                taxes: dearer,
            },
        ),
        SimError::NotController {
            actor: fair.merchant,
            place: fair.town,
        },
    );
    assert_refused(
        &mut world,
        by(
            fair.council,
            Action::SetTaxes {
                place: fair.town,
                taxes,
            },
        ),
        SimError::NothingToDo,
    );
    assert_refused(
        &mut world,
        by(
            fair.council,
            Action::SetTaxes {
                place: fair.town,
                taxes: Taxes {
                    on_sales: Share(10_001),
                    on_wages: Share(0),
                },
            },
        ),
        SimError::InvalidDefinition("a tax cannot take more than the whole"),
    );
    world
        .apply(&by(
            fair.council,
            Action::SetTaxes {
                place: fair.town,
                taxes: dearer,
            },
        ))
        .unwrap();
    assert_eq!(world.place(fair.town).unwrap().taxes, dearer);
    world
        .apply(&offer(fair.baker, fair.baker_grain, Some(100), 8))
        .unwrap();
    world.apply(&bid(&fair, fair.merchant, 3, 100, 8)).unwrap();
    assert_eq!(funds(&world, fair.baker), PURSE + 500 + 600);
    assert_eq!(funds(&world, fair.council), 1_271 + 200);

    assert_eq!(total_money(&world), supply);
    world.check().unwrap();
}

// ----- Households -----------------------------------------------------------------------

/// The bids a people have standing, as (commodity, quantity, price), in
/// the order of the commodities' ids.
fn shopping_list(world: &World, fair: &Fair) -> Vec<(CommodityId, u64, i64)> {
    let mut list: Vec<(CommodityId, u64, i64)> = world
        .orders_of(fair.townsfolk)
        .filter(|order| order.shopping)
        .map(|order| match order.stand.ware {
            Ware::Goods(commodity) => (commodity, order.open, order.price.0),
            Ware::Object(_) => panic!("a people do not shop for objects"),
        })
        .collect();
    list.sort();
    list
}

/// What the town went short of in these events, as (commodity, wanted,
/// got).
fn shortages(events: &[Event]) -> Vec<(CommodityId, u64, u64)> {
    events
        .iter()
        .filter_map(|event| match event.kind {
            EventKind::WentShort {
                commodity,
                wanted,
                got,
                ..
            } => Some((commodity, wanted, got)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_people_use_what_they_have_and_bid_what_they_can_afford_for_the_rest() {
    let (mut world, fair) = fair_with(Taxes::default(), Some(THOUSAND));
    let supply = total_money(&world);
    let mut events: Vec<Event> = Vec::new();

    // The first morning there is nothing in the house. They go short of
    // everything, and put half their savings up for tomorrow: three
    // quarters of it for 300 kg of grain, a quarter for 20 m of cloth.
    world.advance(SimTime(DAY), &mut events).unwrap();
    assert_eq!(
        shortages(&events),
        vec![(fair.grain, 300, 0), (fair.cloth, 20, 0)]
    );
    assert_eq!(
        shopping_list(&world, &fair),
        vec![(fair.grain, 300, 10), (fair.cloth, 20, 50)]
    );
    assert_eq!(world.held(fair.townsfolk).unwrap(), Money(4_000));
    assert_eq!(funds(&world, fair.townsfolk), 4_000);
    world.check().unwrap();

    // Whoever turns up with grain is paid what the people bid, not what
    // the seller would have settled for.
    world.advance(SimTime(DAY + 6 * HOUR), &mut events).unwrap();
    let sold = placed(
        world
            .apply(&offer(fair.miller, fair.miller_grain, Some(200), 4))
            .unwrap(),
    );
    assert_eq!(sold.traded, 200);
    assert_eq!(funds(&world, fair.miller), PURSE + 2_000);
    assert_eq!(loose(&world, &fair, fair.townsfolk, fair.town), 200);

    // The second morning they eat what they bought, which was not enough,
    // and bid again from what they have left. The old bids lapse.
    events.clear();
    world.take_events();
    world.advance(SimTime(2 * DAY), &mut events).unwrap();
    assert_eq!(
        shortages(&events),
        vec![(fair.grain, 300, 200), (fair.cloth, 20, 0)]
    );
    assert_eq!(loose(&world, &fair, fair.townsfolk, fair.town), 0);
    // 6,000 left; half of it is 3,000; 2,250 for grain and 750 for cloth.
    assert_eq!(
        shopping_list(&world, &fair),
        vec![(fair.grain, 300, 7), (fair.cloth, 20, 37)]
    );
    assert_eq!(world.held(fair.townsfolk).unwrap(), Money(2_840));
    assert_eq!(funds(&world, fair.townsfolk), 3_160);
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(
                event.kind,
                EventKind::OrderClosed {
                    why: Closing::Lapsed,
                    ..
                }
            ))
            .count(),
        2
    );

    // More grain than they want arrives. Their bid takes what it asked
    // for at its own price and the rest stands at the seller's.
    world
        .advance(SimTime(2 * DAY + 6 * HOUR), &mut events)
        .unwrap();
    let glut = placed(
        world
            .apply(&offer(fair.baker, fair.baker_grain, Some(500), 3))
            .unwrap(),
    );
    assert_eq!(glut.traded, 300);
    assert_eq!(funds(&world, fair.baker), PURSE + 2_100);

    // The third morning they are fed. Grain standing on offer for less
    // than they would pay is bought on the spot at the seller's price,
    // and they keep the difference.
    events.clear();
    world.take_events();
    world.advance(SimTime(3 * DAY), &mut events).unwrap();
    assert_eq!(shortages(&events), vec![(fair.cloth, 20, 0)]);
    assert_eq!(funds(&world, fair.baker), PURSE + 2_100 + 600);
    assert_eq!(loose(&world, &fair, fair.townsfolk, fair.town), 200);
    // 3,900 left; half is 1,950; 1,462 for grain is 4 a kilo, and 487 for
    // cloth is 24 a metre. 200 kg came at 3; the other 100 is bid for.
    assert_eq!(
        shopping_list(&world, &fair),
        vec![(fair.grain, 100, 4), (fair.cloth, 20, 24)]
    );
    assert_eq!(world.held(fair.townsfolk).unwrap(), Money(880));
    assert_eq!(funds(&world, fair.townsfolk), 3_900 - 600 - 880);

    assert_eq!(total_money(&world), supply);
    world.check().unwrap();
}

#[test]
fn a_town_nobody_supplies_goes_short_quietly() {
    let (mut world, fair) = fair_with(Taxes::default(), Some(THOUSAND));
    let mut events: Vec<Event> = Vec::new();
    world.advance(SimTime(DAY), &mut events).unwrap();
    let bids: Vec<OrderId> = world
        .orders_of(fair.townsfolk)
        .map(|order| order.id)
        .collect();
    assert_eq!(bids.len(), 2);

    // Nothing has changed by the next morning, so the same bids are still
    // right and are left alone. The only news is that people went short.
    events.clear();
    world.advance(SimTime(10 * DAY), &mut events).unwrap();
    assert_eq!(events.len(), 2 * 9);
    assert!(events
        .iter()
        .all(|event| matches!(event.kind, EventKind::WentShort { .. })));
    assert_eq!(
        world
            .orders_of(fair.townsfolk)
            .map(|order| order.id)
            .collect::<Vec<_>>(),
        bids
    );
    assert_eq!(world.agenda().len(), 1);
    world.check().unwrap();
}

#[test]
fn people_with_no_money_bid_nothing_and_people_with_no_needs_cost_nothing() {
    let broke = Folk {
        savings: 0,
        ..THOUSAND
    };
    let (mut world, fair) = fair_with(Taxes::default(), Some(broke));
    let mut events: Vec<Event> = Vec::new();
    world.advance(SimTime(3 * DAY), &mut events).unwrap();
    assert_eq!(world.orders().count(), 0);
    assert_eq!(shortages(&events).len(), 6);
    assert_eq!(world.actor(fair.townsfolk).unwrap().held, None);
    world.check().unwrap();

    // A gift of grain is eaten like any other.
    world
        .apply(&by(
            fair.miller,
            Action::Give {
                thing: fair.miller_grain,
                quantity: Some(450),
                to: fair.townsfolk,
            },
        ))
        .unwrap();
    events.clear();
    world.take_events();
    world.advance(SimTime(5 * DAY), &mut events).unwrap();
    assert_eq!(
        shortages(&events),
        vec![
            (fair.cloth, 20, 0),
            (fair.grain, 300, 150),
            (fair.cloth, 20, 0)
        ]
    );
    assert_eq!(loose(&world, &fair, fair.townsfolk, fair.town), 0);

    // The people of the plain fair need nothing, so nothing is booked for
    // them and advancing past them is free.
    let (mut quiet, _) = plain_fair();
    assert!(quiet.agenda().is_empty());
    assert_eq!(quiet.advance_to(SimTime(YEAR_DAYS * DAY)).unwrap(), 0);
}

// ----- Replay ---------------------------------------------------------------------------

/// A fair with everything going at once: taxes, people shopping every
/// morning, grain standing on offer, and the mill at work.
/// A fair whose people start the first day with this much in the house.
fn stocked_fair(folk: Folk, grain: u64, cloth: u64) -> (World, Fair) {
    let (mut b, fair) = fair_builder(Taxes::default(), Some(folk));
    let at_home = Holder::Place(fair.town);
    if grain > 0 {
        b.bulk(fair.townsfolk, at_home, fair.grain, Grade(1), grain)
            .unwrap();
    }
    if cloth > 0 {
        b.bulk(fair.townsfolk, at_home, fair.cloth, Grade(1), cloth)
            .unwrap();
    }
    let mut world = b.build().unwrap();
    world.take_events();
    (world, fair)
}

fn people_of(world: &World, fair: &Fair) -> adona_sim::places::People {
    world.place(fair.town).unwrap().people.unwrap()
}

/// How many people the town had after each change in the events.
fn headcounts(events: &[Event]) -> Vec<(u64, u64)> {
    events
        .iter()
        .filter_map(|event| match event.kind {
            EventKind::PeopleChanged { was, now, .. } => Some((was, now)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_people_in_want_dwindle_by_as_much_as_they_went_short() {
    // With nothing in the house and nobody selling, a tenth go each day:
    // of 1,000, then of 900, then of 810.
    let (mut world, fair) = stocked_fair(MORTAL, 0, 0);
    let mut events: Vec<Event> = Vec::new();
    world.advance(SimTime(3 * DAY), &mut events).unwrap();
    world.check().unwrap();
    assert_eq!(
        headcounts(&events),
        vec![(1_000, 900), (900, 810), (810, 729)]
    );
    assert_eq!(people_of(&world, &fair).workers, 729);
    // Fewer people need less: the third day's grain was for 810.
    assert_eq!(shortages(&events)[4], (fair.grain, 243, 0));

    // Half the grain they need and all the cloth: half as many go.
    let (mut world, fair) = stocked_fair(MORTAL, 150, 20);
    world.advance_to(SimTime(DAY)).unwrap();
    assert_eq!(people_of(&world, &fair).workers, 950);

    // Half the grain and a quarter of the cloth: it is the need they
    // were shortest of that counts, so three quarters of a tenth go.
    let (mut world, fair) = stocked_fair(MORTAL, 150, 5);
    world.advance_to(SimTime(DAY)).unwrap();
    assert_eq!(people_of(&world, &fair).workers, 925);
    world.check().unwrap();

    // People whose way of living says nothing about their number stay
    // as many as they were, however they fare.
    let (mut world, fair) = stocked_fair(THOUSAND, 0, 0);
    let mut events: Vec<Event> = Vec::new();
    world.advance(SimTime(30 * DAY), &mut events).unwrap();
    assert_eq!(headcounts(&events), vec![]);
    assert_eq!(people_of(&world, &fair).workers, 1_000);
}

#[test]
fn a_people_who_want_for_nothing_grow_and_fractions_are_not_lost() {
    // Ten days' grain and cloth in the house. A fifth of one per cent of
    // 1,000 is two people a day; of 1,002 it is two and four thousandths,
    // and the thousandths are kept until they come to somebody.
    let (mut world, fair) = stocked_fair(MORTAL, 3_000, 200);
    let mut events: Vec<Event> = Vec::new();
    world.advance(SimTime(3 * DAY), &mut events).unwrap();
    world.check().unwrap();
    assert_eq!(shortages(&events), vec![]);
    assert_eq!(
        headcounts(&events),
        vec![(1_000, 1_002), (1_002, 1_004), (1_004, 1_006)]
    );
    let people = people_of(&world, &fair);
    assert_eq!((people.workers, people.tally), (1_006, 12_000));

    // A people too few for a day's growth to come to anyone still grow:
    // ten people gain a fiftieth of a person a day, and the fiftieth
    // person arrives on the fiftieth day.
    let ten = Folk {
        workers: 10,
        // Enough per head that ten of them still use a whole unit.
        grain: 1_000,
        cloth: 1_000,
        ..MORTAL
    };
    let (mut world, fair) = stocked_fair(ten, 2_000, 2_000);
    world.advance_to(SimTime(49 * DAY)).unwrap();
    let people = people_of(&world, &fair);
    assert_eq!((people.workers, people.tally), (10, 980_000));
    world.advance_to(SimTime(50 * DAY)).unwrap();
    let people = people_of(&world, &fair);
    assert_eq!((people.workers, people.tally), (11, 0));
    world.check().unwrap();
}

#[test]
fn those_at_work_are_not_the_ones_lost() {
    // Five people, all of whom die on a day with no grain, and all five
    // at work in the mill when that day comes.
    let doomed = Folk {
        workers: 5,
        savings: 0,
        grain: 1_000,
        cloth: 1_000,
        grows: 0,
        shrinks: 1_000_000,
    };
    let (mut world, fair) = stocked_fair(doomed, 0, 0);
    let grind = Action::StartJob {
        facility: fair.mill,
        recipe: fair.grind,
        repeat: Repeat::Times(1),
    };
    world.apply(&by(fair.miller, grind)).unwrap();
    assert_eq!(people_of(&world, &fair).free(), 0);

    // The shopping day comes while the run is still going. Nobody is
    // free to be lost, so the loss is owed.
    let mut events: Vec<Event> = Vec::new();
    world.advance(SimTime(DAY), &mut events).unwrap();
    world.check().unwrap();
    assert_eq!(headcounts(&events), vec![]);
    let people = people_of(&world, &fair);
    assert_eq!((people.workers, people.tally), (5, -5_000_000));
    // The run is over by the next one, and it is collected.
    events.clear();
    world.advance(SimTime(2 * DAY), &mut events).unwrap();
    world.check().unwrap();
    assert_eq!(headcounts(&events), vec![(5, 0)]);
    assert_eq!(people_of(&world, &fair).employed, 0);
}

#[test]
fn a_people_cannot_more_than_double_or_lose_more_than_all_in_a_day() {
    let (mut b, fair) = fair_builder(Taxes::default(), None);
    let living = |grows: u32, shrinks: u32| LivingSpec {
        key: "odd".into(),
        name: "Odd living".into(),
        needs: vec![Need {
            commodity: fair.grain,
            at_least: Grade(0),
            per_thousand: 1,
            weight: 1,
        }],
        every: Span(DAY),
        spends: Share(5_000),
        grows,
        shrinks,
    };
    let too_fast = SimError::InvalidDefinition(
        "a people cannot more than double, or lose more than all, in a day",
    );
    assert_eq!(b.living(living(1_000_001, 0)).unwrap_err(), too_fast);
    assert_eq!(b.living(living(0, 1_000_001)).unwrap_err(), too_fast);
    assert!(b.living(living(1_000_000, 1_000_000)).is_ok());
}

fn lively_fair() -> (World, Fair) {
    let taxes = Taxes {
        on_sales: Share(1_000),
        on_wages: Share(500),
    };
    let (mut b, fair) = fair_builder(taxes, Some(THOUSAND));
    b.offer(fair.miller_grain, Some(6_000), Money(3)).unwrap();
    b.offer(fair.merchant_cloth, Some(60), Money(30)).unwrap();
    b.job(fair.mill, fair.grind, Repeat::WhileSupplied).unwrap();
    let mut world = b.build().unwrap();
    world.take_events();
    (world, fair)
}

#[test]
fn markets_restore_and_rewind_exactly_with_orders_standing() {
    let (mut straight, fair) = lively_fair();
    let supply = total_money(&straight);
    straight.advance_to(SimTime(30 * DAY + 5 * HOUR)).unwrap();
    straight.check().unwrap();
    assert_eq!(total_money(&straight), supply);
    // It was lively: the people bought and ate, and the council was paid.
    assert!(on_stall(&straight, &fair, fair.miller, fair.town) < 6_000);
    assert!(funds(&straight, fair.council) > 1_000);

    // Saved at an awkward moment, with offers and bids standing, and
    // carried on from the save.
    let (mut saved, _) = lively_fair();
    saved.advance_to(SimTime(4 * DAY + 3_333)).unwrap();
    assert!(saved.orders().count() >= 2);
    let mut restored = World::restore(&saved.snapshot().unwrap()).unwrap();
    assert_eq!(restored.digest().unwrap(), saved.digest().unwrap());
    restored.advance_to(SimTime(30 * DAY + 5 * HOUR)).unwrap();
    assert_eq!(restored.digest().unwrap(), straight.digest().unwrap());

    // And a session rewinds through trades.
    let (world, fair) = lively_fair();
    let mut session = Session::begin(world, MemoryStore::default()).unwrap();
    session.advance(SimTime(6 * DAY + 77)).unwrap();
    let mark = session.world().moment();
    let digest = session.world().digest().unwrap();
    session
        .apply(offer(fair.baker, fair.baker_grain, Some(300), 2))
        .unwrap();
    session.apply(bid(&fair, fair.merchant, 0, 500, 4)).unwrap();
    session.advance(SimTime(15 * DAY)).unwrap();
    assert_ne!(session.world().digest().unwrap(), digest);
    session.rewind(mark).unwrap();
    assert_eq!(session.world().digest().unwrap(), digest);
    session.world().check().unwrap();
}
