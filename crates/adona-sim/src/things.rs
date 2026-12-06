//! Things: everything physical.
//!
//! One model covers every material object in a world. A thing is either a
//! pile (a quantity of a commodity) or an individual object of an exact
//! design. Either way it has exactly one owner and exactly one holder, and
//! those are separate facts: goods can sit in someone else's truck.
//!
//! A holder is a spot on the map, a party on the move, the inside of a
//! container, a slot on another object, or a place's market stalls. Parts
//! in slots and cargo in containers nest, so where a thing "is" is found by
//! walking outwards to the place, party or stall that holds it all.
//!
//! Two rules keep the number of records tied to how much actually exists
//! rather than to how long the world has been running:
//!
//! - identical goods (same commodity, grade and origin) with the same owner
//!   at the same spot are always one pile, so a mine that produces daily
//!   tops up one record instead of leaving a trail of them;
//! - a record that leaves play is removed and handed to the caller, who
//!   passes it on as an event for an archive to keep. History is never lost,
//!   it just does not weigh on the running world.
//!
//! Every lookup the simulation needs often goes through the shelf index, so
//! no process ever has to scan all things to find the few it wants.

use crate::catalog::Grade;
use crate::check::{Rule, Violation};
use crate::ids::*;
use crate::time::SimTime;
use crate::SimError;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::{BTreeMap, BTreeSet};

/// Where a thing is held.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Holder {
    /// Loose at a place.
    Place(PlaceId),
    /// Travelling as a member of a party, wherever that party is.
    Party(PartyId),
    /// Cargo inside a container.
    Inside(ThingId),
    /// A part fitted to a numbered slot of a host object.
    Fitted { host: ThingId, slot: u16 },
    /// Set out for sale at a place. Still its owner's and still at the
    /// place, but spoken for: it stays put until it is sold or the offer
    /// is withdrawn. Keeping this apart from goods lying loose is what
    /// stops the same goods being sold twice, or used up while on offer.
    Stall(PlaceId),
}

impl Holder {
    /// The object this holder is part of, when it is one.
    pub fn host(self) -> Option<ThingId> {
        match self {
            Holder::Place(_) | Holder::Party(_) | Holder::Stall(_) => None,
            Holder::Inside(host) | Holder::Fitted { host, .. } => Some(host),
        }
    }
}

/// Where a thing physically came from. Later sales, seizures and moves do
/// not rewrite it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Origin {
    /// It existed before the scenario's clock started.
    Seeded,
    /// It was taken out of the ground from this deposit.
    Extracted { deposit: DepositId },
    /// It was made by this facility. Which run made it, and from what, is
    /// in the events of the time; the record carries only what tells one
    /// maker's goods from another's, so that a facility's output of the
    /// same goods stays one pile however many runs produced it.
    Made { maker: ThingId },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Body {
    Bulk {
        commodity: CommodityId,
        quantity: u64,
        grade: Grade,
    },
    Serial {
        design: DesignId,
        grade: Grade,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Thing {
    pub id: ThingId,
    pub owner: ActorId,
    pub holder: Holder,
    pub body: Body,
    pub origin: Origin,
    /// When this record came into being.
    pub since: SimTime,
}

impl Thing {
    /// Units in a pile; one for an individual object.
    pub fn quantity(&self) -> u64 {
        match self.body {
            Body::Bulk { quantity, .. } => quantity,
            Body::Serial { .. } => 1,
        }
    }
}

/// What makes two piles the same goods.
type Stamp = (Grade, Origin);

/// One owner's things at one holder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Shelf {
    piles: BTreeMap<CommodityId, BTreeMap<Stamp, ThingId>>,
    serials: BTreeMap<DesignId, BTreeSet<ThingId>>,
}

impl Shelf {
    fn is_empty(&self) -> bool {
        self.piles.is_empty() && self.serials.is_empty()
    }

    fn ids(&self) -> impl Iterator<Item = ThingId> + '_ {
        let piles = self
            .piles
            .values()
            .flat_map(|stamps| stamps.values().copied());
        let serials = self.serials.values().flat_map(|ids| ids.iter().copied());
        piles.chain(serials)
    }
}

type Shelves = BTreeMap<(Holder, ActorId), Shelf>;

/// Puts a record on its shelf. Returns false if identical goods were already
/// there, which callers prevent by merging first.
fn shelve(shelves: &mut Shelves, thing: &Thing) -> bool {
    let shelf = shelves.entry((thing.holder, thing.owner)).or_default();
    match thing.body {
        Body::Bulk {
            commodity, grade, ..
        } => shelf
            .piles
            .entry(commodity)
            .or_default()
            .insert((grade, thing.origin), thing.id)
            .is_none(),
        Body::Serial { design, .. } => shelf.serials.entry(design).or_default().insert(thing.id),
    }
}

/// Takes a record off its shelf, dropping any level left empty so the index
/// never holds more than what exists.
fn unshelve(shelves: &mut Shelves, thing: &Thing) {
    let spot = (thing.holder, thing.owner);
    let Some(shelf) = shelves.get_mut(&spot) else {
        return;
    };
    match thing.body {
        Body::Bulk {
            commodity, grade, ..
        } => {
            if let Some(stamps) = shelf.piles.get_mut(&commodity) {
                stamps.remove(&(grade, thing.origin));
                if stamps.is_empty() {
                    shelf.piles.remove(&commodity);
                }
            }
        }
        Body::Serial { design, .. } => {
            if let Some(ids) = shelf.serials.get_mut(&design) {
                ids.remove(&thing.id);
                if ids.is_empty() {
                    shelf.serials.remove(&design);
                }
            }
        }
    }
    if shelf.is_empty() {
        shelves.remove(&spot);
    }
}

fn shelves_of(live: &BTreeMap<ThingId, Thing>) -> Shelves {
    let mut shelves = Shelves::new();
    for thing in live.values() {
        shelve(&mut shelves, thing);
    }
    shelves
}

/// The result of adding goods: the pile they are now part of, and whether
/// that pile is a new record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Added {
    pub thing: ThingId,
    pub is_new: bool,
}

/// The result of changing a thing's owner or holder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Reassigned {
    /// The record the goods are in now. Differs from the record asked about
    /// when part of a pile moved or the goods joined a pile already there.
    pub result: ThingId,
    pub quantity: u64,
    /// The asked-about record as it was, if joining another pile ended it.
    pub absorbed: Option<Thing>,
    /// True when `result` is a record this call created.
    pub is_new: bool,
}

/// The result of taking goods out of play.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Taken {
    pub quantity: u64,
    /// The record as it was, if nothing of it is left.
    pub gone: Option<Thing>,
}

#[derive(Debug, Clone, Default)]
pub struct Things {
    live: BTreeMap<ThingId, Thing>,
    /// Derived from `live`; rebuilt on load rather than saved.
    shelves: Shelves,
}

impl Things {
    pub fn get(&self, id: ThingId) -> Result<&Thing, SimError> {
        self.live.get(&id).ok_or(SimError::UnknownThing(id))
    }

    pub fn len(&self) -> usize {
        self.live.len()
    }

    pub fn is_empty(&self) -> bool {
        self.live.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Thing> {
        self.live.values()
    }

    fn shelf_range(&self, low: Holder, high: Holder) -> impl Iterator<Item = &Shelf> {
        self.shelves
            .range((low, ActorId(u64::MIN))..=(high, ActorId(u64::MAX)))
            .map(|(_, shelf)| shelf)
    }

    /// Everything held directly by `holder`, whoever owns it.
    pub fn at(&self, holder: Holder) -> impl Iterator<Item = &Thing> {
        self.shelf_range(holder, holder)
            .flat_map(Shelf::ids)
            .filter_map(|id| self.live.get(&id))
    }

    /// Everything `owner` has directly at `holder`.
    pub fn owned_at(&self, holder: Holder, owner: ActorId) -> impl Iterator<Item = &Thing> {
        self.shelves
            .get(&(holder, owner))
            .into_iter()
            .flat_map(Shelf::ids)
            .filter_map(|id| self.live.get(&id))
    }

    /// `owner`'s piles of one commodity at `holder`, lowest grade first.
    pub fn piles(
        &self,
        holder: Holder,
        owner: ActorId,
        commodity: CommodityId,
    ) -> impl Iterator<Item = &Thing> {
        self.shelves
            .get(&(holder, owner))
            .and_then(|shelf| shelf.piles.get(&commodity))
            .into_iter()
            .flat_map(|stamps| stamps.values())
            .filter_map(|id| self.live.get(id))
    }

    /// How much of one commodity `owner` has at `holder`, across grades and
    /// origins.
    pub fn quantity(&self, holder: Holder, owner: ActorId, commodity: CommodityId) -> u64 {
        self.piles(holder, owner, commodity)
            .fold(0u64, |total, pile| total.saturating_add(pile.quantity()))
    }

    /// `owner`'s individual objects of one design at `holder`.
    pub fn serials(
        &self,
        holder: Holder,
        owner: ActorId,
        design: DesignId,
    ) -> impl Iterator<Item = &Thing> {
        self.shelves
            .get(&(holder, owner))
            .and_then(|shelf| shelf.serials.get(&design))
            .into_iter()
            .flatten()
            .filter_map(|id| self.live.get(id))
    }

    /// The part in a slot, if any.
    pub fn in_slot(&self, host: ThingId, slot: u16) -> Option<&Thing> {
        self.at(Holder::Fitted { host, slot }).next()
    }

    /// Every part fitted to `host`, in slot order.
    pub fn parts(&self, host: ThingId) -> impl Iterator<Item = &Thing> {
        let low = Holder::Fitted {
            host,
            slot: u16::MIN,
        };
        let high = Holder::Fitted {
            host,
            slot: u16::MAX,
        };
        self.shelf_range(low, high)
            .flat_map(Shelf::ids)
            .filter_map(|id| self.live.get(&id))
    }

    /// True if anything is stowed in or fitted to `host`.
    pub fn has_dependents(&self, host: ThingId) -> bool {
        self.at(Holder::Inside(host)).next().is_some() || self.parts(host).next().is_some()
    }

    /// The outermost holder: the place, party or stall that `holder` is
    /// ultimately with, found by walking out through containers and hosts.
    pub fn site(&self, holder: Holder) -> Result<Holder, SimError> {
        let mut current = holder;
        // A chain longer than the number of things can only be a loop.
        for _ in 0..=self.live.len() {
            let Some(host) = current.host() else {
                return Ok(current);
            };
            current = self.get(host)?.holder;
        }
        match current.host() {
            Some(host) => Err(SimError::WouldContainItself(host)),
            None => Ok(current),
        }
    }

    /// True if `inner` is `outer` or is held, at any depth, by `outer`.
    pub fn is_within(&self, inner: ThingId, outer: ThingId) -> bool {
        let mut current = inner;
        for _ in 0..=self.live.len() {
            if current == outer {
                return true;
            }
            match self
                .live
                .get(&current)
                .and_then(|thing| thing.holder.host())
            {
                Some(host) => current = host,
                None => return false,
            }
        }
        false
    }

    fn pile(
        &self,
        holder: Holder,
        owner: ActorId,
        commodity: CommodityId,
        stamp: Stamp,
    ) -> Option<ThingId> {
        self.shelves
            .get(&(holder, owner))?
            .piles
            .get(&commodity)?
            .get(&stamp)
            .copied()
    }

    /// A holder that is part of an object needs that object to exist and to
    /// be an individual object; a pile cannot hold anything.
    fn check_host(&self, holder: Holder) -> Result<(), SimError> {
        if let Some(host) = holder.host() {
            if !matches!(self.get(host)?.body, Body::Serial { .. }) {
                return Err(SimError::NotSerial(host));
            }
        }
        Ok(())
    }

    fn set_quantity(&mut self, thing: ThingId, to: u64) {
        if let Some(Thing {
            body: Body::Bulk { quantity, .. },
            ..
        }) = self.live.get_mut(&thing)
        {
            *quantity = to;
        }
    }

    /// Changes where a record is shelved without touching what it is.
    fn rehome(&mut self, thing: ThingId, owner: ActorId, holder: Holder) {
        if let Some(record) = self.live.get_mut(&thing) {
            unshelve(&mut self.shelves, record);
            record.owner = owner;
            record.holder = holder;
            shelve(&mut self.shelves, record);
        }
    }

    fn withdraw(&mut self, thing: ThingId) -> Option<Thing> {
        let record = self.live.remove(&thing)?;
        unshelve(&mut self.shelves, &record);
        Some(record)
    }

    /// Brings a new thing into play. Goods join the matching pile if one is
    /// already at that spot in the same hands; anything else gets a record
    /// of its own.
    pub(crate) fn add(
        &mut self,
        ids: &mut Ids,
        now: SimTime,
        owner: ActorId,
        holder: Holder,
        origin: Origin,
        body: Body,
    ) -> Result<Added, SimError> {
        self.check_host(holder)?;
        match body {
            Body::Bulk {
                commodity,
                quantity,
                grade,
            } => {
                if quantity == 0 {
                    return Err(SimError::NothingToDo);
                }
                if matches!(holder, Holder::Fitted { .. }) {
                    return Err(SimError::InvalidDefinition(
                        "a pile cannot be fitted to a slot",
                    ));
                }
                if let Some(existing) = self.pile(holder, owner, commodity, (grade, origin)) {
                    let total = self
                        .get(existing)?
                        .quantity()
                        .checked_add(quantity)
                        .ok_or(SimError::Overflow)?;
                    self.set_quantity(existing, total);
                    return Ok(Added {
                        thing: existing,
                        is_new: false,
                    });
                }
            }
            Body::Serial { .. } => {
                if let Holder::Fitted { host, slot } = holder {
                    if self.in_slot(host, slot).is_some() {
                        return Err(SimError::SlotOccupied { host, slot });
                    }
                }
            }
        }
        let id = ThingId(ids.take()?);
        let record = Thing {
            id,
            owner,
            holder,
            body,
            origin,
            since: now,
        };
        shelve(&mut self.shelves, &record);
        self.live.insert(id, record);
        Ok(Added {
            thing: id,
            is_new: true,
        })
    }

    /// Gives a thing a new owner, a new holder, or both. For a pile,
    /// `quantity` picks how much; `None` means all of it. Everything is
    /// validated before anything changes.
    pub(crate) fn reassign(
        &mut self,
        ids: &mut Ids,
        now: SimTime,
        thing: ThingId,
        quantity: Option<u64>,
        owner: ActorId,
        holder: Holder,
    ) -> Result<Reassigned, SimError> {
        let current = *self.get(thing)?;
        if current.owner == owner && current.holder == holder {
            return Err(SimError::NothingToDo);
        }
        self.check_host(holder)?;
        if let Some(host) = holder.host() {
            if self.is_within(host, thing) {
                return Err(SimError::WouldContainItself(thing));
            }
        }
        match current.body {
            Body::Serial { .. } => {
                if quantity.is_some() {
                    return Err(SimError::NotBulk(thing));
                }
                if let Holder::Fitted { host, slot } = holder {
                    // Staying in the same slot under a new owner is fine;
                    // only a different occupant blocks the move.
                    if current.holder != holder && self.in_slot(host, slot).is_some() {
                        return Err(SimError::SlotOccupied { host, slot });
                    }
                }
                self.rehome(thing, owner, holder);
                if current.owner != owner {
                    self.pass_parts_to(thing, owner);
                }
                Ok(Reassigned {
                    result: thing,
                    quantity: 1,
                    absorbed: None,
                    is_new: false,
                })
            }
            Body::Bulk {
                commodity,
                quantity: have,
                grade,
            } => {
                if matches!(holder, Holder::Fitted { .. }) {
                    return Err(SimError::NotSerial(thing));
                }
                let moving = quantity.unwrap_or(have);
                if moving == 0 {
                    return Err(SimError::NothingToDo);
                }
                if moving > have {
                    return Err(SimError::InsufficientQuantity {
                        thing,
                        wanted: moving,
                        available: have,
                    });
                }
                let whole = moving == have;
                match self.pile(holder, owner, commodity, (grade, current.origin)) {
                    Some(target) => {
                        let total = self
                            .get(target)?
                            .quantity()
                            .checked_add(moving)
                            .ok_or(SimError::Overflow)?;
                        self.set_quantity(target, total);
                        let absorbed = if whole {
                            self.withdraw(thing)
                        } else {
                            // `moving < have` was established above.
                            self.set_quantity(thing, have - moving);
                            None
                        };
                        Ok(Reassigned {
                            result: target,
                            quantity: moving,
                            absorbed,
                            is_new: false,
                        })
                    }
                    None if whole => {
                        self.rehome(thing, owner, holder);
                        Ok(Reassigned {
                            result: thing,
                            quantity: moving,
                            absorbed: None,
                            is_new: false,
                        })
                    }
                    None => {
                        let id = ThingId(ids.take()?);
                        let record = Thing {
                            id,
                            owner,
                            holder,
                            body: Body::Bulk {
                                commodity,
                                quantity: moving,
                                grade,
                            },
                            origin: current.origin,
                            since: now,
                        };
                        // `moving < have` was established above.
                        self.set_quantity(thing, have - moving);
                        shelve(&mut self.shelves, &record);
                        self.live.insert(id, record);
                        Ok(Reassigned {
                            result: id,
                            quantity: moving,
                            absorbed: None,
                            is_new: true,
                        })
                    }
                }
            }
        }
    }

    /// Parts belong to whoever owns the object they are fitted to, so a
    /// change of owner carries down through every fitted part. Cargo inside
    /// is not touched: it may be someone else's.
    fn pass_parts_to(&mut self, host: ThingId, owner: ActorId) {
        let mut hosts = vec![host];
        while let Some(current) = hosts.pop() {
            // Collected first because re-shelving below needs `self` whole.
            let parts: Vec<(ThingId, Holder)> = self
                .parts(current)
                .map(|part| (part.id, part.holder))
                .collect();
            for (part, holder) in parts {
                self.rehome(part, owner, holder);
                hosts.push(part);
            }
        }
    }

    /// Takes goods out of play: used up, destroyed, or otherwise gone. For a
    /// pile, `quantity` picks how much; `None` means all of it. An object
    /// that still holds parts or cargo cannot be taken.
    pub(crate) fn take(
        &mut self,
        thing: ThingId,
        quantity: Option<u64>,
    ) -> Result<Taken, SimError> {
        let current = *self.get(thing)?;
        match current.body {
            Body::Serial { .. } => {
                if quantity.is_some() {
                    return Err(SimError::NotBulk(thing));
                }
                if self.has_dependents(thing) {
                    return Err(SimError::NotEmpty(thing));
                }
                Ok(Taken {
                    quantity: 1,
                    gone: self.withdraw(thing),
                })
            }
            Body::Bulk { quantity: have, .. } => {
                let taking = quantity.unwrap_or(have);
                if taking == 0 {
                    return Err(SimError::NothingToDo);
                }
                if taking > have {
                    return Err(SimError::InsufficientQuantity {
                        thing,
                        wanted: taking,
                        available: have,
                    });
                }
                if taking == have {
                    Ok(Taken {
                        quantity: taking,
                        gone: self.withdraw(thing),
                    })
                } else {
                    self.set_quantity(thing, have - taking);
                    Ok(Taken {
                        quantity: taking,
                        gone: None,
                    })
                }
            }
        }
    }

    /// Checks what can be checked without knowing the definitions: that the
    /// records are well-formed and the index matches them.
    pub(crate) fn find_violations(&self, out: &mut Vec<Violation>) {
        for thing in self.live.values() {
            if let Body::Bulk { quantity: 0, .. } = thing.body {
                out.push(Violation::new(
                    Rule::NoEmptyRecords,
                    format!("{} is an empty pile", thing.id),
                ));
            }
            if let Some(host) = thing.holder.host() {
                match self.live.get(&host) {
                    None => out.push(Violation::new(
                        Rule::ThingsAreSomewhere,
                        format!("{} is held by {host}, which does not exist", thing.id),
                    )),
                    Some(Thing {
                        body: Body::Bulk { .. },
                        ..
                    }) => out.push(Violation::new(
                        Rule::ThingsAreSomewhere,
                        format!("{} is held by {host}, which is a pile", thing.id),
                    )),
                    Some(record) => {
                        if matches!(thing.holder, Holder::Fitted { .. })
                            && record.owner != thing.owner
                        {
                            out.push(Violation::new(
                                Rule::PartsFitTheirSlots,
                                format!(
                                    "{} is fitted to {host} but has a different owner",
                                    thing.id
                                ),
                            ));
                        }
                    }
                }
            }
            if matches!(
                (thing.body, thing.holder),
                (Body::Bulk { .. }, Holder::Fitted { .. })
            ) {
                out.push(Violation::new(
                    Rule::PartsFitTheirSlots,
                    format!("{} is a pile fitted to a slot", thing.id),
                ));
            }
            if self.site(thing.holder).is_err() {
                out.push(Violation::new(
                    Rule::ThingsAreSomewhere,
                    format!("{} is not ultimately at any place", thing.id),
                ));
            }
        }

        let rebuilt = shelves_of(&self.live);
        let shelved: usize = rebuilt.values().map(|shelf| shelf.ids().count()).sum();
        if shelved != self.live.len() {
            // Two piles with the same key collapse to one index entry.
            out.push(Violation::new(
                Rule::PilesAreMerged,
                format!(
                    "{} things but only {shelved} distinct spots for them",
                    self.live.len()
                ),
            ));
        }
        if rebuilt != self.shelves {
            out.push(Violation::new(
                Rule::IndexesAgree,
                "the shelf index does not match the things it indexes".to_string(),
            ));
        }
        let mut slots_seen = BTreeSet::new();
        for (holder, _) in rebuilt.keys() {
            if matches!(holder, Holder::Fitted { .. }) && !slots_seen.insert(*holder) {
                out.push(Violation::new(
                    Rule::PartsFitTheirSlots,
                    format!("{holder:?} holds parts of more than one owner"),
                ));
            }
        }
        for ((holder, _), shelf) in &rebuilt {
            if matches!(holder, Holder::Fitted { .. }) && shelf.ids().count() > 1 {
                out.push(Violation::new(
                    Rule::PartsFitTheirSlots,
                    format!("{holder:?} holds more than one part"),
                ));
            }
        }
    }
}

impl Serialize for Things {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.live.values())
    }
}

impl<'de> Deserialize<'de> for Things {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let records = Vec::<Thing>::deserialize(deserializer)?;
        let live: BTreeMap<ThingId, Thing> = records
            .into_iter()
            .map(|record| (record.id, record))
            .collect();
        let shelves = shelves_of(&live);
        Ok(Things { live, shelves })
    }
}
