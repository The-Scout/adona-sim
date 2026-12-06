//! Households: the people of a place as users of goods and spenders of
//! money.
//!
//! Wages put money in the hands of the people who work. This is how it
//! comes back. On each shopping day the people of a place
//!
//! - use up what they need from what they have, and go short of whatever
//!   they do not have;
//! - bid at their own market for what the next day will take, with a
//!   share of their savings divided among their needs.
//!
//! Each bid offers the most the households can afford for all of that
//! need: its part of the purse divided by the quantity wanted. Goods on
//! offer for less are bought on the spot at the sellers' prices and the
//! difference is kept. Where there is not enough on offer the bid stands
//! until the next shopping day, and whoever brings goods in the meantime
//! is paid what the bid offers. So what a people will pay follows what
//! they earn and how scarce things are, with no price written anywhere.
//!
//! How a people live decides how many of them there are. A shopping day
//! that leaves them short of nothing adds to their number; one that finds
//! them short takes from it, by as much as they were short of whatever
//! they lacked most. A day's change is a small part of a people, so it is
//! kept as a tally of millionths of a person and their number moves when
//! the tally comes to somebody. Those at work or serving in a crew are
//! not the ones lost: a loss waits for someone to be free.
//!
//! What a people need, how often they shop, how much of their savings
//! they will part with and how fast their number changes is a definition
//! in the catalog, shared by every place that lives that way. A place with nobody living in it, or whose
//! people need nothing, costs nothing: only places with something to shop
//! for have a wake booked.

use crate::agenda::WakeKey;
use crate::catalog::{Grade, LivingSpec, MILLION};
use crate::check::{Rule, Violation};
use crate::events::{Ending, EventKind};
use crate::ids::*;
use crate::ledger::Money;
use crate::market::{Closing, Side, Terms, Ware};
use crate::things::{Body, Holder};
use crate::time::Span;
use crate::world::{Wake, World};
use crate::SimError;
use std::collections::BTreeMap;

/// The bid a people would place for one need: so many units, of at least
/// this grade, at up to this much each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Wanted {
    at_least: Grade,
    quantity: u64,
    limit: Money,
}

impl World {
    /// Books the next shopping day for the people of a place.
    pub(crate) fn book_shopping(&mut self, place: PlaceId, every: Span) -> Result<(), SimError> {
        let wake = self.book(every, Wake::Shopping(place))?;
        let people = self
            .places
            .get_mut(&place)
            .and_then(|record| record.people.as_mut())
            .ok_or(SimError::UnknownPlace(place))?;
        people.shops = Some(wake);
        Ok(())
    }

    /// How much a people have at home of something that would meet a
    /// need.
    fn larder(
        &self,
        place: PlaceId,
        households: ActorId,
        commodity: CommodityId,
        at_least: Grade,
    ) -> u64 {
        self.things
            .piles(Holder::Place(place), households, commodity)
            .filter(|pile| matches!(pile.body, Body::Bulk { grade, .. } if grade >= at_least))
            .fold(0u64, |total, pile| total.saturating_add(pile.quantity()))
    }

    /// Uses up to `quantity` of what a people have at home, the worst that
    /// will do first. Returns how much there was to use.
    fn use_up(
        &mut self,
        place: PlaceId,
        households: ActorId,
        commodity: CommodityId,
        at_least: Grade,
        quantity: u64,
    ) -> Result<u64, SimError> {
        // Collected first because removing a pile changes the shelf being
        // read.
        let piles: Vec<(ThingId, u64)> = self
            .things
            .piles(Holder::Place(place), households, commodity)
            .filter(|pile| matches!(pile.body, Body::Bulk { grade, .. } if grade >= at_least))
            .map(|pile| (pile.id, pile.quantity()))
            .collect();
        let mut left = quantity;
        for (pile, has) in piles {
            if left == 0 {
                break;
            }
            let using = has.min(left);
            self.remove(pile, Some(using), Ending::Used { place })?;
            // `using` is at most `left`.
            left -= using;
        }
        Ok(quantity.saturating_sub(left))
    }

    pub(crate) fn run_shopping(&mut self, place: PlaceId, key: WakeKey) -> Result<(), SimError> {
        let people = match self.place(place)?.people {
            Some(people) if people.shops == Some(key) => people,
            // A place has one shopping wake and books the next as this one
            // runs, so any other wake means the agenda and the place
            // disagree.
            _ => {
                return Err(SimError::Broken(vec![Violation::new(
                    Rule::AgendaMatchesProcesses,
                    format!("a shopping day came for {place}, which was not waiting for it"),
                )]))
            }
        };
        let Some(living) = people.living else {
            return Ok(());
        };
        // Cloned so that the definition is not borrowed from the catalog
        // while the world changes below.
        let spec = self.catalog.living(living)?.spec.clone();
        let households = people.households;

        // The bids these people left standing here last time, by what
        // they were for.
        let standing: BTreeMap<CommodityId, OrderId> = self
            .orders_of(households)
            .filter(|order| order.shopping && order.side == Side::Buy && order.stand.place == place)
            .filter_map(|order| match order.stand.ware {
                Ware::Goods(commodity) => Some((commodity, order.id)),
                Ware::Object(_) => None,
            })
            .collect();

        // Use up what the day takes, and see what the next one lacks.
        let mut lacking: Vec<(CommodityId, Grade, u64, u32)> = Vec::new();
        let mut weights: u64 = 0;
        // The need they went shortest of today, as how much was missing
        // out of how much was wanted.
        let mut worst: Option<(u64, u64)> = None;
        for need in &spec.needs {
            // Two u64 values multiplied always fit in a u128, and a
            // thousandth of the product of a u64 and anything a need may
            // hold is clamped back rather than trusted to fit.
            let daily = u128::from(people.workers) * u128::from(need.per_thousand) / 1_000;
            let wanted = u64::try_from(daily).unwrap_or(u64::MAX);
            if wanted == 0 {
                continue;
            }
            let got = self.use_up(place, households, need.commodity, need.at_least, wanted)?;
            if got < wanted {
                self.emit(EventKind::WentShort {
                    place,
                    commodity: need.commodity,
                    wanted,
                    got,
                });
                // `got` is less than `wanted`. Two fractions are compared
                // by cross-multiplying, which fits in a u128.
                let missing = wanted - got;
                let shorter = worst.is_none_or(|(most, of)| {
                    u128::from(missing) * u128::from(of) > u128::from(most) * u128::from(wanted)
                });
                if shorter {
                    worst = Some((missing, wanted));
                }
            }
            let left = self.larder(place, households, need.commodity, need.at_least);
            let lack = wanted.saturating_sub(left);
            if lack > 0 {
                lacking.push((need.commodity, need.at_least, lack, need.weight));
                weights = weights.saturating_add(u64::from(need.weight));
            }
        }

        self.count_people(place, &spec, worst)?;

        // What they are prepared to spend: a share of everything they
        // have, counting what is still set aside behind the old bids.
        let treasury = self.actor(households)?.treasury;
        let mut means = self.ledger.balance(treasury)?;
        for id in standing.values() {
            let order = self.order(*id)?;
            let units = i64::try_from(order.open).map_err(|_| SimError::Overflow)?;
            let aside = order.price.0.checked_mul(units).ok_or(SimError::Overflow)?;
            means = means.plus(Money(aside))?;
        }
        let purse = spec.spends.of(means);

        let mut wanted: BTreeMap<CommodityId, Wanted> = BTreeMap::new();
        for (commodity, at_least, quantity, weight) in lacking {
            // `weights` counts this need, so it is at least one; the
            // product of an i64 and a u32 fits in an i128.
            let budget = i128::from(purse.0) * i128::from(weight) / i128::from(weights.max(1));
            let limit = budget / i128::from(quantity);
            // Rounded down twice, the limit times the quantity can never
            // come to more than this need's part of the purse, so all the
            // bids together can never cost more than the people have.
            let limit = Money(i64::try_from(limit).map_err(|_| SimError::Overflow)?);
            if limit.is_positive() {
                wanted.insert(
                    commodity,
                    Wanted {
                        at_least,
                        quantity,
                        limit,
                    },
                );
            }
        }

        // A bid that is already exactly right is left alone. The rest
        // lapse, and their money comes home before any new bid is placed.
        for (commodity, id) in standing {
            let order = *self.order(id)?;
            let right = wanted.get(&commodity).is_some_and(|want| {
                want.limit == order.price
                    && want.quantity == order.open
                    && want.at_least == order.grade
            });
            if right {
                wanted.remove(&commodity);
            } else {
                self.close_order(id, Closing::Lapsed)?;
            }
        }
        for (commodity, want) in wanted {
            let terms = Terms {
                place,
                ware: Ware::Goods(commodity),
                at_least: want.at_least,
                quantity: want.quantity,
                price: want.limit,
            };
            self.bid(households, terms, true)?;
        }

        self.book_shopping(place, spec.every)
    }

    /// What a shopping day does to how many people there are. `worst` is
    /// the need they went shortest of, as how much was missing out of
    /// how much was wanted, or `None` if they went short of nothing.
    fn count_people(
        &mut self,
        place: PlaceId,
        living: &LivingSpec,
        worst: Option<(u64, u64)>,
    ) -> Result<(), SimError> {
        let Some(people) = self.place(place)?.people else {
            return Ok(());
        };
        // In millionths of a person. A u64 times a u32 times a u64, the
        // last divided straight out again by something no smaller, stays
        // well inside an i128.
        let change: i128 = match worst {
            None => i128::from(people.workers) * i128::from(living.grows),
            Some((missing, wanted)) => {
                let all = i128::from(people.workers) * i128::from(living.shrinks);
                -(all * i128::from(missing) / i128::from(wanted.max(1)))
            }
        };
        if change == 0 {
            return Ok(());
        }
        let million = i128::from(MILLION);
        let tally = i128::from(people.tally)
            .checked_add(change)
            .ok_or(SimError::Overflow)?;
        let whole = tally / million;
        let (now, tally) = if whole >= 0 {
            let more = u64::try_from(whole).map_err(|_| SimError::Overflow)?;
            let now = people.workers.checked_add(more).ok_or(SimError::Overflow)?;
            (now, tally - whole * million)
        } else {
            // Only those neither at work nor serving are there to be
            // lost. What cannot be taken today stays owed.
            let due = u64::try_from(-whole).unwrap_or(u64::MAX);
            let lost = due.min(people.free());
            // `lost` is at most `free`, which is at most `workers`.
            (people.workers - lost, tally + i128::from(lost) * million)
        };
        let tally = i64::try_from(tally).map_err(|_| SimError::Overflow)?;
        if let Some(record) = self
            .places
            .get_mut(&place)
            .and_then(|record| record.people.as_mut())
        {
            record.workers = now;
            record.tally = tally;
        }
        if now != people.workers {
            self.emit(EventKind::PeopleChanged {
                place,
                was: people.workers,
                now,
            });
        }
        Ok(())
    }

    pub(crate) fn find_household_violations(
        &self,
        out: &mut Vec<Violation>,
        waiting: &mut BTreeMap<WakeKey, Wake>,
    ) {
        for place in self.places.values() {
            let Some(people) = place.people else {
                continue;
            };
            // Growth is taken up as soon as it comes to a whole person,
            // so a tally of a million or more was never settled.
            if people.tally >= i64::from(MILLION) {
                out.push(Violation::new(
                    Rule::PeopleAreAccountedFor,
                    format!(
                        "the people of {} are owed {} millionths of a person, which is one or \
                         more",
                        place.id, people.tally
                    ),
                ));
            }
            match (people.living, people.shops) {
                (Some(living), Some(wake)) => {
                    waiting.insert(wake, Wake::Shopping(place.id));
                    if self.catalog.living(living).is_err() {
                        out.push(Violation::new(
                            Rule::ReferencesResolve,
                            format!("the people of {} live by unknown {living}", place.id),
                        ));
                    }
                }
                (None, None) => {}
                _ => out.push(Violation::new(
                    Rule::AgendaMatchesProcesses,
                    format!(
                        "the people of {} have a shopping day booked and nothing to shop for, \
                         or the other way round",
                        place.id
                    ),
                )),
            }
        }
        for order in self.orders.values() {
            if !order.shopping {
                continue;
            }
            let theirs = self
                .places
                .get(&order.stand.place)
                .and_then(|place| place.people)
                .is_some_and(|people| people.households == order.actor);
            if !theirs || order.side != Side::Buy || !matches!(order.stand.ware, Ware::Goods(_)) {
                out.push(Violation::new(
                    Rule::OrdersAreBacked,
                    format!(
                        "{} is marked as a people's shopping but is not a bid for goods by the \
                         households of its place",
                        order.id
                    ),
                ));
            }
        }
    }
}
