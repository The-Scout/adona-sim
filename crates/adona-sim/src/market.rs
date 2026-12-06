//! Markets: offers and bids standing at places.
//!
//! A market is not a level of availability. It is the offers and bids that
//! actually stand at a place, each backed by something real:
//!
//! - an **offer** sets real goods aside at the place. They stay their
//!   owner's until sold, but cannot be used, moved or offered twice;
//! - a **bid** sets real money aside. It stays the bidder's until spent,
//!   but cannot be spent on anything else.
//!
//! So nothing can be sold that is not there and nothing can be bought with
//! money that is not held, and what a market shows is exactly what can be
//! had from it.
//!
//! An order trades the moment it meets one it agrees with: an arriving bid
//! takes the cheapest offers that will do, an arriving offer takes the
//! dearest bids it satisfies, oldest first among equals. The price paid is
//! the price of the order that was already standing. Whatever is left of
//! the arriving order then stands in its turn until it is met or withdrawn.
//! Prices are therefore never set by the engine. They are what the people
//! with goods and the people with money ask and bid, and they move as real
//! stocks run down and real needs go unmet.
//!
//! Buying changes who owns the goods and nothing else. They are still at
//! the place where they were sold, and stay there until something carries
//! them away. An actor may deal at a place without being there; moving what
//! it bought is a separate job.
//!
//! Orders in different currencies never meet: each currency has its own
//! book.

use crate::catalog::Grade;
use crate::check::{Rule, Violation};
use crate::events::{EventKind, Reason};
use crate::ids::*;
use crate::ledger::Money;
use crate::things::{Body, Holder};
use crate::world::World;
use crate::SimError;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// What an order is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Ware {
    /// So many units of a commodity.
    Goods(CommodityId),
    /// Individual objects of a design.
    Object(DesignId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Side {
    Sell,
    Buy,
}

/// Why an order stopped standing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Closing {
    /// All of it traded.
    Filled,
    /// Whoever placed it took it back.
    Withdrawn,
    /// It was a people's bid for a day that has passed.
    Lapsed,
    /// What was on offer was taken by an enemy who controls the place.
    Seized,
}

/// Which book an order stands in: one ware, at one place, in one currency.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Stand {
    pub ware: Ware,
    pub place: PlaceId,
    pub currency: CurrencyId,
}

/// An offer to sell or a bid to buy, standing at a place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Order {
    pub id: OrderId,
    pub actor: ActorId,
    pub side: Side,
    pub stand: Stand,
    /// Selling: the grade of the goods on offer. Buying: the lowest grade
    /// that will do.
    pub grade: Grade,
    /// For each unit. Selling: the least the seller will take. Buying: the
    /// most the buyer will pay.
    pub price: Money,
    /// Units still to trade. An order with none left is gone.
    pub open: u64,
    /// The object on offer, when what is being sold is one individual
    /// object rather than a quantity of goods.
    pub thing: Option<ThingId>,
    /// True for a bid a people placed on their shopping day. Those are
    /// looked at again every shopping day; nobody else's orders are.
    pub shopping: bool,
}

/// The orders standing for one ware at one place, arranged so that the
/// next one to trade is always at the front.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Book {
    /// Offers by grade; within a grade the cheapest first, then the oldest.
    asks: BTreeMap<Grade, BTreeSet<(Money, OrderId)>>,
    /// Bids by the lowest grade they accept. They are kept under the
    /// negated price, so that within a lane the dearest comes first, then
    /// the oldest.
    bids: BTreeMap<Grade, BTreeSet<(Money, OrderId)>>,
}

/// Where an order sits within its lane. Prices are above zero and never
/// near the ends of the range, so negating one cannot overflow.
fn slot(order: &Order) -> (Money, OrderId) {
    match order.side {
        Side::Sell => (order.price, order.id),
        Side::Buy => (Money(-order.price.0), order.id),
    }
}

impl Book {
    fn lanes(&self, side: Side) -> &BTreeMap<Grade, BTreeSet<(Money, OrderId)>> {
        match side {
            Side::Sell => &self.asks,
            Side::Buy => &self.bids,
        }
    }

    fn lanes_mut(&mut self, side: Side) -> &mut BTreeMap<Grade, BTreeSet<(Money, OrderId)>> {
        match side {
            Side::Sell => &mut self.asks,
            Side::Buy => &mut self.bids,
        }
    }

    fn add(&mut self, order: &Order) {
        self.lanes_mut(order.side)
            .entry(order.grade)
            .or_default()
            .insert(slot(order));
    }

    fn drop(&mut self, order: &Order) {
        let lanes = self.lanes_mut(order.side);
        if let Some(lane) = lanes.get_mut(&order.grade) {
            lane.remove(&slot(order));
            if lane.is_empty() {
                lanes.remove(&order.grade);
            }
        }
    }

    fn is_empty(&self) -> bool {
        self.asks.is_empty() && self.bids.is_empty()
    }

    /// Offers of at least this grade, cheapest first.
    pub fn offers(&self, at_least: Grade) -> impl Iterator<Item = OrderId> + '_ {
        in_turn(self.asks.range(at_least..).map(|(_, lane)| lane))
    }

    /// Bids that goods of this grade would satisfy, dearest first.
    pub fn bids(&self, grade: Grade) -> impl Iterator<Item = OrderId> + '_ {
        in_turn(self.bids.range(..=grade).map(|(_, lane)| lane))
    }
}

/// Reads several lanes as one queue: always the front-most slot of any
/// lane next. Each lane is already in order, so this never has to look
/// further than the front of each.
fn in_turn<'a>(
    lanes: impl Iterator<Item = &'a BTreeSet<(Money, OrderId)>>,
) -> impl Iterator<Item = OrderId> + 'a {
    let mut fronts: Vec<_> = lanes.map(|lane| lane.iter().peekable()).collect();
    std::iter::from_fn(move || {
        let next = fronts
            .iter_mut()
            .enumerate()
            .filter_map(|(index, lane)| lane.peek().map(|slot| (**slot, index)))
            .min()?;
        fronts[next.1].next();
        Some(next.0 .1)
    })
}

/// What a bid asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Terms {
    pub place: PlaceId,
    pub ware: Ware,
    /// The lowest grade that will do.
    pub at_least: Grade,
    pub quantity: u64,
    /// The most to pay for each unit.
    pub price: Money,
}

/// One trade an arriving order makes with an order already standing.
#[derive(Debug, Clone, Copy)]
struct Fill {
    resting: OrderId,
    quantity: u64,
    /// For each unit: the standing order's price.
    price: Money,
}

/// What became of an order that was placed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placed {
    /// The order left standing, if it did not all trade at once.
    pub standing: Option<OrderId>,
    /// Units that traded straight away.
    pub traded: u64,
}

/// `quantity` units at `price` each.
fn cost(quantity: u64, price: Money) -> Result<Money, SimError> {
    let units = i64::try_from(quantity).map_err(|_| SimError::Overflow)?;
    price
        .0
        .checked_mul(units)
        .map(Money)
        .ok_or(SimError::Overflow)
}

impl World {
    pub fn order(&self, id: OrderId) -> Result<&Order, SimError> {
        self.orders.get(&id).ok_or(SimError::UnknownOrder(id))
    }

    pub fn orders(&self) -> impl Iterator<Item = &Order> {
        self.orders.values()
    }

    /// Every order an actor has standing, oldest first.
    pub fn orders_of(&self, actor: ActorId) -> impl Iterator<Item = &Order> {
        self.orders_by
            .get(&actor)
            .into_iter()
            .flatten()
            .filter_map(|id| self.orders.get(id))
    }

    pub fn book_at(&self, stand: Stand) -> Option<&Book> {
        self.books.get(&stand)
    }

    /// Everywhere `ware` has orders standing, in any currency. This is the
    /// wide view of a market: it says where to look, and the goods are
    /// still wherever they are.
    pub fn stands_for(&self, ware: Ware) -> impl Iterator<Item = Stand> + '_ {
        let low = Stand {
            ware,
            place: PlaceId(u64::MIN),
            currency: CurrencyId(u64::MIN),
        };
        let high = Stand {
            ware,
            place: PlaceId(u64::MAX),
            currency: CurrencyId(u64::MAX),
        };
        self.books.range(low..=high).map(|(stand, _)| *stand)
    }

    /// The cheapest offer standing that is at least this good.
    pub fn best_offer(&self, stand: Stand, at_least: Grade) -> Option<&Order> {
        let id = self.books.get(&stand)?.offers(at_least).next()?;
        self.orders.get(&id)
    }

    /// The dearest bid standing that goods of this grade would satisfy.
    pub fn best_bid(&self, stand: Stand, grade: Grade) -> Option<&Order> {
        let id = self.books.get(&stand)?.bids(grade).next()?;
        self.orders.get(&id)
    }

    /// Money an actor has set aside against its standing bids.
    pub fn held(&self, actor: ActorId) -> Result<Money, SimError> {
        match self.actor(actor)?.held {
            Some(account) => self.ledger.balance(account),
            None => Ok(Money::ZERO),
        }
    }

    /// How much of one ware an actor has set out for sale at a place.
    pub fn on_offer(&self, actor: ActorId, stand: Stand) -> u64 {
        self.orders_of(actor)
            .filter(|order| order.side == Side::Sell && order.stand == stand)
            .fold(0u64, |total, order| total.saturating_add(order.open))
    }

    fn currency_of(&self, actor: ActorId) -> Result<CurrencyId, SimError> {
        let treasury = self.actor(actor)?.treasury;
        Ok(self.ledger.account(treasury)?.currency)
    }

    /// The account an actor's bid money is set aside in, opened the first
    /// time it is needed.
    pub(crate) fn held_account(&mut self, actor: ActorId) -> Result<AccountId, SimError> {
        if let Some(account) = self.actor(actor)?.held {
            return Ok(account);
        }
        let currency = self.currency_of(actor)?;
        let account = AccountId(self.ids.take()?);
        self.ledger.open(account, actor, currency)?;
        if let Some(record) = self.actors.get_mut(&actor) {
            record.held = Some(account);
        }
        Ok(account)
    }

    /// Works out which standing orders an arriving order would trade with,
    /// without changing anything. An actor's own orders are passed over: it
    /// cannot trade with itself.
    fn plan_fills(
        &self,
        actor: ActorId,
        side: Side,
        stand: Stand,
        grade: Grade,
        price: Money,
        quantity: u64,
    ) -> Vec<Fill> {
        let mut fills = Vec::new();
        let Some(book) = self.books.get(&stand) else {
            return fills;
        };
        let across: Box<dyn Iterator<Item = OrderId> + '_> = match side {
            Side::Buy => Box::new(book.offers(grade)),
            Side::Sell => Box::new(book.bids(grade)),
        };
        let mut left = quantity;
        for id in across {
            if left == 0 {
                break;
            }
            let Some(resting) = self.orders.get(&id) else {
                continue;
            };
            let agreeable = match side {
                Side::Buy => resting.price <= price,
                Side::Sell => resting.price >= price,
            };
            // The queue is in price order, so the first that will not do
            // ends it.
            if !agreeable {
                break;
            }
            if resting.actor == actor {
                continue;
            }
            let taking = left.min(resting.open);
            fills.push(Fill {
                resting: id,
                quantity: taking,
                price: resting.price,
            });
            // `taking` is at most `left`.
            left -= taking;
        }
        fills
    }

    /// True if anything is stowed in an object or in any part fitted to
    /// it, at any depth.
    fn carries_cargo(&self, thing: ThingId) -> bool {
        let mut hosts = vec![thing];
        while let Some(host) = hosts.pop() {
            if self.things.at(Holder::Inside(host)).next().is_some() {
                return true;
            }
            hosts.extend(self.things.parts(host).map(|part| part.id));
        }
        false
    }

    fn list(&mut self, order: Order) {
        self.books.entry(order.stand).or_default().add(&order);
        self.orders_by
            .entry(order.actor)
            .or_default()
            .insert(order.id);
        self.orders.insert(order.id, order);
        self.emit(EventKind::OrderPlaced { order });
    }

    /// Takes an order out of the books. What was set aside for it is the
    /// caller's to deal with.
    fn delist(&mut self, id: OrderId, why: Closing) -> Result<Order, SimError> {
        let order = self.orders.remove(&id).ok_or(SimError::UnknownOrder(id))?;
        if let Some(book) = self.books.get_mut(&order.stand) {
            book.drop(&order);
            if book.is_empty() {
                self.books.remove(&order.stand);
            }
        }
        if let Some(mine) = self.orders_by.get_mut(&order.actor) {
            mine.remove(&id);
            if mine.is_empty() {
                self.orders_by.remove(&order.actor);
            }
        }
        self.emit(EventKind::OrderClosed { order: id, why });
        Ok(order)
    }

    /// Records that `quantity` of a standing order has traded, closing it
    /// if that was the last of it.
    fn fill_resting(&mut self, id: OrderId, quantity: u64) -> Result<(), SimError> {
        let order = self.orders.get_mut(&id).ok_or(SimError::UnknownOrder(id))?;
        order.open = order.open.checked_sub(quantity).ok_or(SimError::Overflow)?;
        if order.open == 0 {
            self.delist(id, Closing::Filled)?;
        }
        Ok(())
    }

    /// Moves goods from a seller's stall into `to`'s hands at the place.
    /// Goods of one grade on a stall are interchangeable whatever their
    /// origin, so the piles are taken in the order they are shelved.
    fn off_the_stall(
        &mut self,
        seller: ActorId,
        place: PlaceId,
        commodity: CommodityId,
        grade: Grade,
        quantity: u64,
        to: ActorId,
    ) -> Result<(), SimError> {
        // Collected first because handing a pile over changes the shelf
        // being read.
        let piles: Vec<(ThingId, u64)> = self
            .things
            .piles(Holder::Stall(place), seller, commodity)
            .filter(|pile| matches!(pile.body, Body::Bulk { grade: of, .. } if of == grade))
            .map(|pile| (pile.id, pile.quantity()))
            .collect();
        let mut left = quantity;
        for (pile, has) in piles {
            if left == 0 {
                break;
            }
            let moving = has.min(left);
            self.hand_over(pile, Some(moving), to, Holder::Place(place))?;
            // `moving` is at most `left`.
            left -= moving;
        }
        if left > 0 {
            // Every offer's goods are set aside when it is placed, so a
            // stall that comes up short means the books and the stalls
            // disagree.
            return Err(SimError::Broken(vec![Violation::new(
                Rule::OrdersAreBacked,
                format!("{seller}'s stall at {place} is {left} short of {commodity}"),
            )]));
        }
        Ok(())
    }

    /// Money for a trade: the buyer's side pays the seller, and whoever
    /// controls the place takes its share of what the seller received.
    fn settle(
        &mut self,
        place: PlaceId,
        from: AccountId,
        seller: ActorId,
        amount: Money,
    ) -> Result<(), SimError> {
        let to = self.actor(seller)?.treasury;
        self.pay(from, to, amount, Reason::Purchase { place })?;
        let share = self.place(place)?.taxes.on_sales;
        self.levy(place, to, amount, share)
    }

    /// Sets a thing out for sale at the place where it lies. `quantity`
    /// picks part of a pile; `None` means all of it, and is the only choice
    /// for an individual object. With `stands`, whatever does not sell at
    /// once is moved to the place's stalls and stands there as an offer;
    /// without it, what the standing bids will not take stays where it is
    /// and nothing is left on the market.
    pub(crate) fn offer(
        &mut self,
        actor: ActorId,
        thing: ThingId,
        quantity: Option<u64>,
        price: Money,
        stands: bool,
    ) -> Result<Placed, SimError> {
        if !price.is_positive() {
            return Err(SimError::NoPrice);
        }
        let record = *self.things.get(thing)?;
        if record.owner != actor {
            return Err(SimError::NotOwner { actor, thing });
        }
        let Holder::Place(place) = record.holder else {
            return Err(SimError::NotAtAPlace);
        };
        let (ware, grade, selling) = match record.body {
            Body::Bulk {
                commodity,
                quantity: have,
                grade,
            } => {
                let selling = quantity.unwrap_or(have);
                if selling == 0 {
                    return Err(SimError::NothingToDo);
                }
                if selling > have {
                    return Err(SimError::InsufficientQuantity {
                        thing,
                        wanted: selling,
                        available: have,
                    });
                }
                (Ware::Goods(commodity), grade, selling)
            }
            Body::Serial { design, grade } => {
                if quantity.is_some() {
                    return Err(SimError::NotBulk(thing));
                }
                if self.is_busy(thing) {
                    return Err(SimError::Busy(thing));
                }
                // Its fitted parts are part of it and go with it. Cargo is
                // not, and may be somebody else's.
                if self.carries_cargo(thing) {
                    return Err(SimError::NotEmpty(thing));
                }
                (Ware::Object(design), grade, 1)
            }
        };
        let stand = Stand {
            ware,
            place,
            currency: self.currency_of(actor)?,
        };
        let fills = self.plan_fills(actor, Side::Sell, stand, grade, price, selling);

        // Nothing above changed the world, and nothing below can be
        // refused: the goods are here, and every bid's money was set aside
        // when it was placed.
        let is_pile = matches!(record.body, Body::Bulk { .. });
        let mut left = selling;
        for fill in &fills {
            let buyer = *self.order(fill.resting)?;
            // Said first, so that whoever reads the events meets the
            // trade before the goods and money it moved.
            self.emit(EventKind::Traded {
                place,
                ware,
                grade,
                quantity: fill.quantity,
                price: fill.price,
                seller: actor,
                buyer: buyer.actor,
                resting: fill.resting,
            });
            let part = is_pile.then_some(fill.quantity);
            self.hand_over(thing, part, buyer.actor, Holder::Place(place))?;
            let from = self.held_account(buyer.actor)?;
            self.settle(place, from, actor, cost(fill.quantity, fill.price)?)?;
            self.fill_resting(fill.resting, fill.quantity)?;
            left = left.checked_sub(fill.quantity).ok_or(SimError::Overflow)?;
        }
        let traded = selling.saturating_sub(left);
        if left == 0 || !stands {
            return Ok(Placed {
                standing: None,
                traded,
            });
        }
        let id = OrderId(self.ids.take()?);
        let part = is_pile.then_some(left);
        let stalled = self.hand_over(thing, part, actor, Holder::Stall(place))?;
        self.list(Order {
            id,
            actor,
            side: Side::Sell,
            stand,
            grade,
            price,
            open: left,
            thing: (!is_pile).then_some(stalled),
            shopping: false,
        });
        Ok(Placed {
            standing: Some(id),
            traded,
        })
    }

    /// Places a bid. The actor must be able to pay for all of it at the
    /// price it names. What is on offer cheaply enough is bought at once,
    /// at the sellers' prices; the money for the rest is set aside and the
    /// bid stands. `shopping` marks a bid placed by a people's shopping
    /// day rather than by anyone's order.
    pub(crate) fn bid(
        &mut self,
        actor: ActorId,
        terms: Terms,
        shopping: bool,
    ) -> Result<Placed, SimError> {
        let Terms {
            place,
            ware,
            at_least,
            quantity,
            price,
        } = terms;
        if !price.is_positive() {
            return Err(SimError::NoPrice);
        }
        if quantity == 0 {
            return Err(SimError::NothingToDo);
        }
        self.place(place)?;
        match ware {
            Ware::Goods(commodity) => {
                self.catalog.commodity(commodity)?;
            }
            Ware::Object(design) => {
                self.catalog.design(design)?;
            }
        }
        let treasury = self.actor(actor)?.treasury;
        let stand = Stand {
            ware,
            place,
            currency: self.currency_of(actor)?,
        };
        let fills = self.plan_fills(actor, Side::Buy, stand, at_least, price, quantity);

        let mut left = quantity;
        let mut spending = Money::ZERO;
        for fill in &fills {
            spending = spending.plus(cost(fill.quantity, fill.price)?)?;
            left = left.checked_sub(fill.quantity).ok_or(SimError::Overflow)?;
        }
        let aside = cost(left, price)?;
        let needed = spending.plus(aside)?;
        let available = self.ledger.balance(treasury)?;
        if available < needed {
            return Err(SimError::InsufficientFunds {
                account: treasury,
                wanted: needed,
                available,
            });
        }

        // Nothing above changed the world, and nothing below can be
        // refused: the money is here, and every offer's goods were set
        // aside when it was placed.
        for fill in &fills {
            let offer = *self.order(fill.resting)?;
            // Said first, for the same reason as in `offer`.
            self.emit(EventKind::Traded {
                place,
                ware,
                grade: offer.grade,
                quantity: fill.quantity,
                price: fill.price,
                seller: offer.actor,
                buyer: actor,
                resting: fill.resting,
            });
            match (ware, offer.thing) {
                (Ware::Goods(commodity), _) => {
                    self.off_the_stall(
                        offer.actor,
                        place,
                        commodity,
                        offer.grade,
                        fill.quantity,
                        actor,
                    )?;
                }
                (Ware::Object(_), Some(thing)) => {
                    self.hand_over(thing, None, actor, Holder::Place(place))?;
                }
                (Ware::Object(_), None) => {
                    return Err(SimError::Broken(vec![Violation::new(
                        Rule::OrdersAreBacked,
                        format!("{} offers an object but names none", offer.id),
                    )]));
                }
            }
            self.settle(
                place,
                treasury,
                offer.actor,
                cost(fill.quantity, fill.price)?,
            )?;
            self.fill_resting(fill.resting, fill.quantity)?;
        }
        let traded = quantity.saturating_sub(left);
        if left == 0 {
            return Ok(Placed {
                standing: None,
                traded,
            });
        }
        let id = OrderId(self.ids.take()?);
        let held = self.held_account(actor)?;
        self.pay(treasury, held, aside, Reason::BidHeld { order: id })?;
        self.list(Order {
            id,
            actor,
            side: Side::Buy,
            stand,
            grade: at_least,
            price,
            open: left,
            thing: None,
            shopping,
        });
        Ok(Placed {
            standing: Some(id),
            traded,
        })
    }

    /// Takes an order out of the market and gives back what was set aside
    /// for it: the goods return from the stall to the place, or the money
    /// returns to the treasury.
    pub(crate) fn close_order(&mut self, id: OrderId, why: Closing) -> Result<(), SimError> {
        let order = self.delist(id, why)?;
        let place = order.stand.place;
        match (order.side, order.stand.ware, order.thing) {
            (Side::Sell, Ware::Goods(commodity), _) => self.off_the_stall(
                order.actor,
                place,
                commodity,
                order.grade,
                order.open,
                order.actor,
            ),
            (Side::Sell, Ware::Object(_), Some(thing)) => self
                .hand_over(thing, None, order.actor, Holder::Place(place))
                .map(|_| ()),
            (Side::Sell, Ware::Object(_), None) => Err(SimError::Broken(vec![Violation::new(
                Rule::OrdersAreBacked,
                format!("{id} offered an object but named none"),
            )])),
            (Side::Buy, ..) => {
                let held = self.held_account(order.actor)?;
                let treasury = self.actor(order.actor)?.treasury;
                self.pay(
                    held,
                    treasury,
                    cost(order.open, order.price)?,
                    Reason::BidReleased { order: id },
                )
            }
        }
    }

    pub(crate) fn find_market_violations(&self, out: &mut Vec<Violation>) {
        // What the open orders say should be set aside, totalled in one
        // pass and then compared with what actually is.
        let mut stalled: BTreeMap<(PlaceId, ActorId, CommodityId, Grade), u128> = BTreeMap::new();
        let mut objects: BTreeSet<ThingId> = BTreeSet::new();
        let mut owed: BTreeMap<ActorId, i128> = BTreeMap::new();

        for order in self.orders.values() {
            let place = order.stand.place;
            if order.open == 0 || !order.price.is_positive() {
                out.push(Violation::new(
                    Rule::NoEmptyRecords,
                    format!("{} stands for nothing or at no price", order.id),
                ));
            }
            if !self.places.contains_key(&place) {
                out.push(Violation::new(
                    Rule::ReferencesResolve,
                    format!("{} stands at unknown {place}", order.id),
                ));
            }
            if self.currency_of(order.actor).ok() != Some(order.stand.currency) {
                out.push(Violation::new(
                    Rule::ReferencesResolve,
                    format!(
                        "{} is not in the currency of {}, or that actor is unknown",
                        order.id, order.actor
                    ),
                ));
            }
            let defined = match order.stand.ware {
                Ware::Goods(commodity) => self.catalog.commodity(commodity).is_ok(),
                Ware::Object(design) => self.catalog.design(design).is_ok(),
            };
            if !defined {
                out.push(Violation::new(
                    Rule::ReferencesResolve,
                    format!("{} is for a ware that is not defined", order.id),
                ));
            }
            let in_book = self
                .books
                .get(&order.stand)
                .and_then(|book| book.lanes(order.side).get(&order.grade))
                .is_some_and(|lane| lane.contains(&slot(order)));
            let in_list = self
                .orders_by
                .get(&order.actor)
                .is_some_and(|mine| mine.contains(&order.id));
            if !in_book || !in_list {
                out.push(Violation::new(
                    Rule::IndexesAgree,
                    format!("{} is missing from its book or its actor's list", order.id),
                ));
            }
            match (order.side, order.stand.ware, order.thing) {
                (Side::Sell, Ware::Goods(commodity), None) => {
                    // u128 cannot overflow summing u64 quantities.
                    *stalled
                        .entry((place, order.actor, commodity, order.grade))
                        .or_default() += u128::from(order.open);
                }
                (Side::Sell, Ware::Object(design), Some(thing)) => {
                    let there = self.things.get(thing).ok().is_some_and(|record| {
                        record.owner == order.actor
                            && record.holder == Holder::Stall(place)
                            && record.body
                                == Body::Serial {
                                    design,
                                    grade: order.grade,
                                }
                    });
                    if !there || order.open != 1 || !objects.insert(thing) {
                        out.push(Violation::new(
                            Rule::OrdersAreBacked,
                            format!("{} offers {thing}, which is not set out for it", order.id),
                        ));
                    }
                }
                (Side::Buy, _, None) => {
                    // i128 cannot overflow summing products of an i64 and
                    // a u64.
                    *owed.entry(order.actor).or_default() +=
                        i128::from(order.price.0) * i128::from(order.open);
                }
                _ => out.push(Violation::new(
                    Rule::OrdersAreBacked,
                    format!("{} names a thing it should not, or none", order.id),
                )),
            }
        }

        let mut listed: usize = 0;
        for (stand, book) in &self.books {
            if book.is_empty() {
                out.push(Violation::new(
                    Rule::IndexesAgree,
                    format!("an empty book is kept at {}", stand.place),
                ));
            }
            for side in [Side::Sell, Side::Buy] {
                for (grade, lane) in book.lanes(side) {
                    if lane.is_empty() {
                        out.push(Violation::new(
                            Rule::IndexesAgree,
                            format!("an empty lane is kept at {}", stand.place),
                        ));
                    }
                    for entry in lane {
                        listed = listed.saturating_add(1);
                        let agrees = self.orders.get(&entry.1).is_some_and(|order| {
                            order.stand == *stand
                                && order.side == side
                                && order.grade == *grade
                                && slot(order) == *entry
                        });
                        if !agrees {
                            out.push(Violation::new(
                                Rule::IndexesAgree,
                                format!("a book lists {} where it does not belong", entry.1),
                            ));
                        }
                    }
                }
            }
            self.find_unsettled(*stand, book, out);
        }
        let by_actor: usize = self.orders_by.values().map(BTreeSet::len).sum();
        if listed != self.orders.len() || by_actor != self.orders.len() {
            out.push(Violation::new(
                Rule::IndexesAgree,
                format!(
                    "{} orders stand, the books list {listed} and the actors' lists {by_actor}",
                    self.orders.len()
                ),
            ));
        }

        // The stalls must hold exactly what is on offer, no more and no
        // less.
        let mut on_stalls: BTreeMap<(PlaceId, ActorId, CommodityId, Grade), u128> = BTreeMap::new();
        for thing in self.things.iter() {
            let Holder::Stall(place) = thing.holder else {
                continue;
            };
            match thing.body {
                Body::Bulk {
                    commodity,
                    quantity,
                    grade,
                } => {
                    *on_stalls
                        .entry((place, thing.owner, commodity, grade))
                        .or_default() += u128::from(quantity);
                }
                Body::Serial { .. } => {
                    if !objects.contains(&thing.id) {
                        out.push(Violation::new(
                            Rule::OrdersAreBacked,
                            format!("{} is set out for sale but no offer names it", thing.id),
                        ));
                    }
                }
            }
        }
        if stalled != on_stalls {
            out.push(Violation::new(
                Rule::OrdersAreBacked,
                "the goods on the stalls are not exactly the goods on offer".to_string(),
            ));
        }

        // And every actor must hold back exactly what its bids could cost
        // and its contracts have set aside, which is kept in the same
        // account (see [`crate::contracts`]).
        for (actor, aside) in self.contract_money() {
            *owed.entry(actor).or_default() += aside;
        }
        for actor in self.actors.values() {
            let held = match actor.held {
                Some(account) => match self.ledger.account(account) {
                    Ok(record) if record.holder == actor.id => i128::from(record.balance.0),
                    _ => {
                        out.push(Violation::new(
                            Rule::ReferencesResolve,
                            format!("{} has no account of its own for held money", actor.id),
                        ));
                        continue;
                    }
                },
                None => 0,
            };
            let bids = owed.remove(&actor.id).unwrap_or(0);
            if held != bids {
                out.push(Violation::new(
                    Rule::OrdersAreBacked,
                    format!(
                        "{} holds back {held} but its bids and contracts come to {bids}",
                        actor.id
                    ),
                ));
            }
        }
        for actor in owed.keys() {
            out.push(Violation::new(
                Rule::ReferencesResolve,
                format!("bids or contracts stand for unknown {actor}"),
            ));
        }
    }

    /// Looks for a bid and an offer from different actors that agree and
    /// yet both still stand. Matching leaves none, so finding one means an
    /// order got into a book without being matched.
    fn find_unsettled(&self, stand: Stand, book: &Book, out: &mut Vec<Violation>) {
        for (grade, lane) in &book.asks {
            // The dearest bid these goods would satisfy, and the dearest
            // from anyone else, since an offer may sit beside its own
            // actor's bid.
            let mut bids = book.bids(*grade).filter_map(|id| self.orders.get(&id));
            let Some(top) = bids.next() else {
                continue;
            };
            let other = bids.find(|bid| bid.actor != top.actor);
            for (price, id) in lane {
                if *price > top.price {
                    break;
                }
                let Some(offer) = self.orders.get(id) else {
                    continue;
                };
                let rival = if offer.actor == top.actor {
                    other
                } else {
                    Some(top)
                };
                if rival.is_some_and(|bid| bid.price >= offer.price) {
                    out.push(Violation::new(
                        Rule::BooksAreSettled,
                        format!(
                            "{} at {} could have been taken by a standing bid",
                            offer.id, stand.place
                        ),
                    ));
                    break;
                }
            }
        }
    }
}
