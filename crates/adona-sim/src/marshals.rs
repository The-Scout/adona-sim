//! Marshals: standing orders for an actor's forces.
//!
//! A steward keeps the works at one place going. A marshal does the same
//! for an actor's forces, wherever they are: it keeps a guard on every
//! place the actor controls and, if its orders say so, sends whatever
//! can be spared against the actor's enemies. It looks things over at a
//! set interval and does what its orders call for.
//!
//! Like a steward, a marshal has no powers of its own. Forming a party,
//! raising its crew, packing its supplies, telling it to hold and
//! sending it on its way are all things the actor could have ordered at
//! that moment, done through the same mechanics under the same rules.
//! When something cannot be done it is left for the next review.
//!
//! And a marshal knows only what its actor knows (see
//! [`crate::knowledge`]). It picks where to strike from the places the
//! actor knows of and judges the defenders by what was last seen of
//! them. A column finds out how things really stand when it gets there,
//! and looks before it commits itself: if what it finds is more than it
//! was sent to beat it turns round and goes back, and what it saw is
//! what the actor knows from then on. Old news makes for wasted
//! marches, which is the point.
//!
//! What it decides is kept simple, and every number in it is the
//! actor's to give:
//!
//! - It **guards**. At each place the actor controls, the actor's things
//!   of one design are put under arms and told to hold, until as many
//!   are under arms as the orders ask for: formed into a party from
//!   those standing loose there and manned from the people of the place.
//!   A marshal with leave to strike puts all of them under arms, the
//!   rest as a party of their own. Either way it stops at the most its
//!   orders let the actor have under arms at once, if they set a limit.
//! - It **strikes**, if its orders give it leave. Whole parties that
//!   could go and still leave the guard holding are a column. A column
//!   goes first where it is wanted at home: to the nearest place of the
//!   actor's own that has an enemy at it or fewer under arms than its
//!   guard should be. Failing that it marches on the nearest place the
//!   actor knows an enemy to control. Either way it goes only where it
//!   reckons it can win, with supplies for as long as its orders say
//!   packed from the actor's goods where it stood, and holds the place
//!   when it gets there if it still reckons so. No more parties go
//!   than can pack what they were told to, and none if none can, and
//!   nothing leaves a place that is being fought over. Nor does it
//!   take a way across the ground of someone the actor is at peace
//!   with who would mind a force that size coming (see
//!   [`crate::tempers`]): it looks for somewhere else to go. Once it is holding the actor's
//!   own ground, the column is that place's guard.
//! - It **falls back**, with the same leave. A party standing at one of
//!   the actor's places that is out of supply, where nothing of the
//!   actor's is lying to feed it, holds nothing by staying. It marches
//!   to the nearest of the actor's places that can feed it, and the
//!   place it left is then short of its guard, which is what sends the
//!   next party that can be spared there with supplies of its own. So
//!   a garrison nobody carts supplies to is kept up by changing it
//!   over.
//!
//! Whether a column can win is reckoned the way a battle goes: each
//! side's strength wears down what the other can take, so the side with
//! the greater strength times staying power is the one left standing.
//! The orders say how much the better of that a column must have.
//!
//! Whoever wants cleverer generalship gives different orders, or gives
//! none and commands by hand.

use crate::agenda::WakeKey;
use crate::catalog::Mass;
use crate::check::{Rule, Violation};
use crate::events::EventKind;
use crate::ids::*;
use crate::knowledge::Known;
use crate::limits::Resource;
use crate::parties::Whereabouts;
use crate::places::Position;
use crate::routes::Step;
use crate::things::{Body, Holder};
use crate::time::Span;
use crate::world::{Wake, World};
use crate::SimError;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// What a marshal is told to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Orders {
    /// The design it musters and marches. Parties with anything else in
    /// them are none of its business.
    pub design: DesignId,
    /// How many of them are to hold each place the actor controls.
    pub guard: u64,
    /// The most of them the actor is to have under arms at once, guards
    /// and columns together. Without this it is as many as there are.
    #[serde(default)]
    pub most: Option<u64>,
    /// Whether what is beyond the guard takes the field, and how.
    /// Without this each place is guarded by what is there and nothing
    /// moves.
    #[serde(default)]
    pub strike: Option<Strike>,
}

/// How a marshal uses what is beyond the guard: to make up the guard
/// where the actor's own places are short of it, and against the actor's
/// enemies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Strike {
    /// How much the better of the fight a column must expect before it
    /// marches, in hundredths: 100 marches on an even match, 150 only
    /// when half as good again as the defenders last seen.
    pub odds: u32,
    /// How many supply periods' worth of what a column uses up is
    /// packed before it sets out.
    #[serde(default)]
    pub packs: u64,
    /// Whether ground the actor knows to be nobody's is worth a column
    /// too.
    #[serde(default)]
    pub free_ground: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marshal {
    pub actor: ActorId,
    /// How long from one review to the next.
    pub every: Span,
    pub orders: Orders,
    /// The parties it has sent out, and where each is bound. A party
    /// stays here until it is lost, stops short, is holding ground that
    /// is the actor's, or is back where it was sent back to.
    pub columns: BTreeMap<PartyId, Errand>,
    /// The wake booked for the next review.
    pub wake: WakeKey,
}

/// Where a column was sent, and where from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Errand {
    /// The place it set out from, and goes back to if it turns round.
    pub from: PlaceId,
    /// The place it was sent to hold, or is going back to.
    pub to: PlaceId,
    /// True for a party on its way back: one that turned round, or one
    /// that ran out of supply where it stood. It is sent to hold
    /// nothing, and is a column only until it gets there.
    #[serde(default)]
    pub back: bool,
}

/// What some parties come to in a fight.
#[derive(Debug, Clone, Copy, Default)]
struct Weight {
    strength: u64,
    can_take: u64,
}

impl Weight {
    fn add(&mut self, strength: u64, can_take: u64) -> Result<(), SimError> {
        self.strength = self
            .strength
            .checked_add(strength)
            .ok_or(SimError::Overflow)?;
        self.can_take = self
            .can_take
            .checked_add(can_take)
            .ok_or(SimError::Overflow)?;
        Ok(())
    }

    fn with(mut self, other: Weight) -> Result<Weight, SimError> {
        self.add(other.strength, other.can_take)?;
        Ok(self)
    }

    /// Strength times staying power: the side with more of it is the
    /// one left standing when each wears the other down. Two numbers of
    /// 64 bits multiplied always fit in 128.
    fn product(self) -> u128 {
        u128::from(self.strength) * u128::from(self.can_take)
    }
}

/// One of the marshal's parties standing at a place.
#[derive(Debug, Clone, Copy)]
struct Stood {
    party: PartyId,
    members: u64,
    holding: bool,
}

/// A place a column might be sent to.
#[derive(Debug, Clone, Copy)]
struct Target {
    place: PlaceId,
    position: Position,
    /// Whether it is the actor's own, and wants help.
    own: bool,
    /// What the actor has there already that a column would stand with.
    ours: Weight,
    /// What the actor's enemies had there when it last knew.
    theirs: Weight,
}

/// Goods to move from a pile into a member of a column.
type Packing = Vec<(ThingId, u64, ThingId)>;

/// Whether a column reckons it can win against what was last seen.
fn can_win(ours: Weight, theirs: Weight, odds: u32) -> Result<bool, SimError> {
    if theirs.can_take > 0 && ours.strength == 0 {
        // Nothing to hurt them with.
        return Ok(false);
    }
    let mine = ours.product().checked_mul(100).ok_or(SimError::Overflow)?;
    let wanted = theirs
        .product()
        .checked_mul(u128::from(odds))
        .ok_or(SimError::Overflow)?;
    Ok(mine >= wanted)
}

/// How far apart two positions are, squared, for telling nearer from
/// farther. The difference of two 64-bit numbers squared fits in 128
/// bits, and two of those added can be one bit too many, so that last
/// step is allowed to top out.
fn apart(a: Position, b: Position) -> u128 {
    let dx = (i128::from(a.x) - i128::from(b.x)).unsigned_abs();
    let dy = (i128::from(a.y) - i128::from(b.y)).unsigned_abs();
    (dx * dx).saturating_add(dy * dy)
}

impl World {
    /// The marshal an actor has, if it has left standing orders for its
    /// forces.
    pub fn marshal_of(&self, actor: ActorId) -> Option<&Marshal> {
        self.marshals.get(&actor)
    }

    pub fn marshals(&self) -> impl ExactSizeIterator<Item = &Marshal> {
        self.marshals.values()
    }

    /// Refuses orders that could never be carried out as written.
    fn vet_orders(&self, every: Span, orders: &Orders) -> Result<(), SimError> {
        if every.is_zero() {
            return Err(SimError::InvalidDefinition(
                "a marshal must wait a positive time between reviews",
            ));
        }
        if self.catalog.design(orders.design)?.spec.speeds.is_empty() {
            return Err(SimError::InvalidDefinition(
                "a marshal's design must be able to move, or it could not be formed into parties",
            ));
        }
        if orders.strike.is_some_and(|strike| strike.odds == 0) {
            return Err(SimError::InvalidDefinition(
                "the odds a column wants must be more than nothing",
            ));
        }
        Ok(())
    }

    /// Leaves standing orders for an actor's forces, in place of any it
    /// had before. Columns already sent out stay on their errand. The
    /// first review comes one interval from now.
    pub(crate) fn appoint(
        &mut self,
        actor: ActorId,
        every: Span,
        orders: Orders,
    ) -> Result<(), SimError> {
        self.actor(actor)?;
        self.vet_orders(every, &orders)?;
        let old = self.marshals.get(&actor);
        if old.is_some_and(|old| old.every == every && old.orders == orders) {
            return Err(SimError::NothingToDo);
        }
        if old.is_none() {
            self.room_for(Resource::Marshals)?;
            self.room_for(Resource::BookedWakes)?;
        }

        // Nothing above changed the world.
        let columns = match self.marshals.remove(&actor) {
            Some(old) => {
                self.agenda.cancel(old.wake);
                old.columns
            }
            None => BTreeMap::new(),
        };
        let wake = self.book(every, Wake::Marshal(actor))?;
        self.marshals.insert(
            actor,
            Marshal {
                actor,
                every,
                orders,
                columns,
                wake,
            },
        );
        self.emit(EventKind::MarshalAppointed { actor });
        Ok(())
    }

    /// Ends an actor's standing orders for its forces. Its parties stay
    /// as they are, holding what they hold and going where they were
    /// going.
    pub(crate) fn stand_marshal_down(&mut self, actor: ActorId) -> Result<(), SimError> {
        let old = self.marshals.remove(&actor).ok_or(SimError::NothingToDo)?;
        self.agenda.cancel(old.wake);
        self.emit(EventKind::MarshalDismissed { actor });
        Ok(())
    }

    /// A party has ceased to exist: if it was one of its owner's
    /// columns, it is one no longer.
    pub(crate) fn column_lost(&mut self, owner: ActorId, party: PartyId) {
        if let Some(marshal) = self.marshals.get_mut(&owner) {
            marshal.columns.remove(&party);
        }
    }

    /// A party has come to the end of a journey: if it is a column and
    /// this is the place it was sent to, it looks the place over and
    /// either holds it or turns back.
    pub(crate) fn column_arrived(&mut self, party: PartyId) -> Result<(), SimError> {
        let record = self.party(party)?;
        let Whereabouts::At(place) = record.whereabouts else {
            return Ok(());
        };
        let owner = record.owner;
        let errand = self
            .marshals
            .get(&owner)
            .and_then(|marshal| marshal.columns.get(&party).copied());
        match errand {
            Some(errand) if errand.to == place && errand.back => {
                // Back where it was going: the next review finds it
                // standing there like any other party.
                self.column_lost(owner, party);
                Ok(())
            }
            Some(errand) if errand.to == place => self.look_and_hold(owner, party, errand),
            _ => Ok(()),
        }
    }

    /// What the actors `actor` is at war with have standing at a place,
    /// and what `actor` has there itself, as things are at this moment.
    /// Only for a place the actor is watching.
    fn sides_seen(&self, actor: ActorId, place: PlaceId) -> Result<(Weight, Weight), SimError> {
        let (mut ours, mut theirs) = (Weight::default(), Weight::default());
        for (whose, presence) in self.forces_at(place)? {
            let side = if whose == actor {
                &mut ours
            } else if self.at_war(actor, whose) {
                &mut theirs
            } else {
                continue;
            };
            // Those only standing there may hold when it comes to it.
            for force in [presence.holding, presence.standing] {
                side.add(force.strength, force.can_take)?;
            }
        }
        Ok((ours, theirs))
    }

    /// A column standing at the place it was sent to holds it, if it is
    /// fit to, the place has not passed meanwhile to someone the actor
    /// is at peace with, and, with everything of the actor's that is
    /// there or still coming, it reckons it can beat the enemies it
    /// finds. If not it goes back where it came from and is a column no
    /// longer. With
    /// nothing to say what odds it wants, an even match will do.
    fn look_and_hold(
        &mut self,
        actor: ActorId,
        party: PartyId,
        errand: Errand,
    ) -> Result<(), SimError> {
        if self.holding.contains_key(&(errand.to, party)) {
            return Ok(());
        }
        let (mut ours, theirs) = self.sides_seen(actor, errand.to)?;
        let mut odds = 100;
        if let Some(marshal) = self.marshals.get(&actor) {
            if let Some(strike) = marshal.orders.strike {
                odds = strike.odds;
            }
            // The rest of the column, where it is not here yet: sent
            // together, it is a moment behind at most.
            let coming: Vec<PartyId> = marshal
                .columns
                .iter()
                .filter(|(other, bound)| {
                    bound.to == errand.to
                        && !bound.back
                        && self
                            .parties
                            .get(other)
                            .is_some_and(|other| other.whereabouts != Whereabouts::At(errand.to))
                })
                .map(|(other, _)| *other)
                .collect();
            ours = ours.with(self.weight_of(&coming)?)?;
        }
        // A party with no crew or out of supply can hold nothing, and
        // is better off back where its supplies are.
        let fit = self.must_be_manned(party).is_ok() && self.must_be_supplied(party).is_ok();
        let wanted = !self.passed_to_a_friend(actor, errand.to, theirs)?;
        if fit && wanted && can_win(ours, theirs, odds)? {
            return self.hold_if_able(party, errand.to);
        }

        // Back where it came from, if there is a way it can go. Either
        // way its errand is over.
        self.column_lost(actor, party);
        if self.send_back(actor, party, errand.to, errand.from)? {
            self.emit(EventKind::ColumnTurnedBack {
                party,
                at: errand.to,
                to: errand.from,
            });
        }
        Ok(())
    }

    /// Whether a place a column was sent to has since passed to someone
    /// the actor is at peace with, leaving the column nothing to do
    /// there: no enemy stands at it to be fought, or the one whose
    /// ground it now is would take a party holding on it amiss (see
    /// [`crate::tempers`]). The column is standing there, so this is
    /// what it sees and not what the actor remembered when it sent it.
    /// Free ground and the actor's own are never so.
    fn passed_to_a_friend(
        &self,
        actor: ActorId,
        place: PlaceId,
        theirs: Weight,
    ) -> Result<bool, SimError> {
        let Some(controller) = self.place(place)?.controller else {
            return Ok(false);
        };
        if controller == actor || self.at_war(actor, controller) {
            return Ok(false);
        }
        let minded = self
            .tempers
            .get(&controller)
            .is_some_and(|temper| temper.holding);
        Ok(minded || (theirs.strength == 0 && theirs.can_take == 0))
    }

    /// Sets a party marching from the place it stands at to another, as
    /// one on its way back, if there is a way it can go. It stays one of
    /// the marshal's columns until it gets there, so that it is still
    /// counted among those under arms. Returns whether it set out.
    fn send_back(
        &mut self,
        actor: ActorId,
        party: PartyId,
        from: PlaceId,
        to: PlaceId,
    ) -> Result<bool, SimError> {
        let speeds = self.party_speeds(party)?;
        let longest = usize::try_from(self.limits.journey_steps).unwrap_or(usize::MAX);
        let way = match self.fastest_way(&speeds, from, to)? {
            Some(steps) if !steps.is_empty() && steps.len() <= longest => steps,
            _ => return Ok(false),
        };
        match self.set_out(party, &way) {
            Ok(()) => {}
            // A crew that went home cannot march it anywhere.
            Err(SimError::Unmanned(_)) => return Ok(false),
            Err(other) => return Err(other),
        }
        if let Some(marshal) = self.marshals.get_mut(&actor) {
            marshal.columns.insert(
                party,
                Errand {
                    from,
                    to,
                    back: true,
                },
            );
        }
        Ok(true)
    }

    /// Whether one supply period's worth of what a party uses up is to
    /// be had at a place: aboard it, or among its owner's goods lying
    /// there. This is where a supply day would look.
    fn could_feed(
        &self,
        actor: ActorId,
        place: PlaceId,
        party: PartyId,
        needs: &BTreeMap<CommodityId, u64>,
    ) -> bool {
        needs.iter().all(|(commodity, wanted)| {
            let mut found = self
                .things
                .quantity(Holder::Place(place), actor, *commodity);
            for member in self.things.at(Holder::Party(party)) {
                found = found.saturating_add(self.things.quantity(
                    Holder::Inside(member.id),
                    actor,
                    *commodity,
                ));
            }
            found >= *wanted
        })
    }

    /// Sends back to its stores each party the marshal has standing at
    /// one of the actor's places that is out of supply and cannot be fed
    /// where it is: to the nearest of the actor's places where a supply
    /// period's worth for it is lying. A party out of supply holds
    /// nothing, so nothing is given up by going, and the place it leaves
    /// is then short of its guard and wanted by whatever can be spared
    /// elsewhere.
    fn see_to_falling_back(
        &mut self,
        actor: ActorId,
        place: PlaceId,
        orders: &Orders,
        places: &[PlaceId],
    ) -> Result<(), SimError> {
        // Collected first because marching them off changes who stands
        // here.
        let short: Vec<PartyId> = self
            .stood_at(actor, place, orders.design)
            .iter()
            .map(|stood| stood.party)
            .filter(|party| !self.is_supplied(*party) && self.must_be_manned(*party).is_ok())
            .collect();
        if short.is_empty() {
            return Ok(());
        }
        let here = self.place(place)?.position;
        for party in short {
            let needs = self.upkeep_of(party)?;
            // Stores have come since its last supply day, which the next
            // one will find.
            if self.could_feed(actor, place, party, &needs) {
                continue;
            }
            let mut stores: Vec<(u128, PlaceId)> = Vec::new();
            for other in places {
                if *other != place && self.could_feed(actor, *other, party, &needs) {
                    stores.push((apart(here, self.place(*other)?.position), *other));
                }
            }
            stores.sort_unstable();
            for (_, to) in stores {
                if self.send_back(actor, party, place, to)? {
                    self.emit(EventKind::FellBack {
                        party,
                        at: place,
                        to,
                    });
                    break;
                }
            }
        }
        Ok(())
    }

    /// Tells a party to hold where it stands, unless it is doing so
    /// already. A party with no crew or out of supply cannot, which
    /// changes nothing and is left for the next review.
    fn hold_if_able(&mut self, party: PartyId, place: PlaceId) -> Result<(), SimError> {
        if self.holding.contains_key(&(place, party)) {
            return Ok(());
        }
        match self.hold(party) {
            Ok(()) | Err(SimError::OutOfSupply(_) | SimError::Unmanned(_)) => Ok(()),
            Err(other) => Err(other),
        }
    }

    /// Mans a party from the people of the place it stands at, if it
    /// takes people and has none, and tells it to hold.
    fn man_and_hold(&mut self, party: PartyId, place: PlaceId) -> Result<(), SimError> {
        if self.party(party)?.crew.is_none() && self.crew_needed(party)? > 0 {
            match self.muster(party, place) {
                Ok(()) => {}
                // Nobody to raise or nothing to pay them with: none of
                // these changed anything, and the next review tries again.
                Err(
                    SimError::TooFewPeople { .. }
                    | SimError::NobodyLivesThere(_)
                    | SimError::InsufficientFunds { .. },
                ) => return Ok(()),
                Err(other) => return Err(other),
            }
        }
        self.hold_if_able(party, place)
    }

    /// The actor's parties standing at a place that are the marshal's to
    /// order: made up of nothing but the design, not on a round, and not
    /// a column on an errand. Oldest first.
    fn stood_at(&self, actor: ActorId, place: PlaceId, design: DesignId) -> Vec<Stood> {
        let columns = self.marshals.get(&actor).map(|marshal| &marshal.columns);
        let mut stood = Vec::new();
        for party in self.parties_at(place) {
            if party.owner != actor
                || self.rounds_by.contains_key(&party.id)
                || columns.is_some_and(|columns| columns.contains_key(&party.id))
            {
                continue;
            }
            let mut members: u64 = 0;
            let mut only = true;
            for member in self.things.at(Holder::Party(party.id)) {
                match member.body {
                    Body::Serial { design: its, .. } if its == design => {
                        members = members.saturating_add(1);
                    }
                    _ => only = false,
                }
            }
            if only && members > 0 {
                stood.push(Stood {
                    party: party.id,
                    members,
                    holding: self.holding.contains_key(&(place, party.id)),
                });
            }
        }
        stood
    }

    /// Puts the actor's things of the design at one of its places under
    /// arms and has them hold it: as many as the guard takes, and, for a
    /// marshal with leave to strike, all the rest as a party of their
    /// own, so that the guard can stay when they go. `room` is how many
    /// more the orders let the actor put under arms, and is drawn down.
    fn see_to_guard(
        &mut self,
        actor: ActorId,
        place: PlaceId,
        orders: &Orders,
        room: &mut u64,
    ) -> Result<(), SimError> {
        let mut parties: Vec<PartyId> = Vec::new();
        let mut under_arms: u64 = 0;
        for stood in self.stood_at(actor, place, orders.design) {
            parties.push(stood.party);
            under_arms = under_arms.saturating_add(stood.members);
        }
        let short = usize::try_from(orders.guard.saturating_sub(under_arms)).unwrap_or(usize::MAX);
        let wanted = match orders.strike {
            Some(_) => usize::MAX,
            None => short,
        };
        let most = wanted.min(usize::try_from(*room).unwrap_or(usize::MAX));
        if most > 0 {
            // Collected first because forming a party moves them. Works
            // in the middle of a run stay at their work.
            let loose: Vec<ThingId> = self
                .things
                .serials(Holder::Place(place), actor, orders.design)
                .filter(|thing| !self.is_busy(thing.id))
                .take(most)
                .map(|thing| thing.id)
                .collect();
            *room = room.saturating_sub(u64::try_from(loose.len()).unwrap_or(u64::MAX));
            let (guard, spare) = loose.split_at(short.min(loose.len()));
            for members in [guard, spare] {
                if !members.is_empty() {
                    parties.push(self.form_party(actor, place, members)?);
                }
            }
        }
        for party in parties {
            self.man_and_hold(party, place)?;
        }
        Ok(())
    }

    /// Looks to the columns already out: one that is holding ground of
    /// the actor's is a column no longer, and neither is one that
    /// stopped short or went somewhere else. One that has reached its
    /// place and is not holding it looks again.
    fn see_to_columns(&mut self, actor: ActorId) -> Result<(), SimError> {
        // Copied so the marshal is not borrowed while parties are given
        // orders below; it is one short entry for each column.
        let columns: Vec<(PartyId, Errand)> = match self.marshals.get(&actor) {
            Some(marshal) => marshal
                .columns
                .iter()
                .map(|(party, errand)| (*party, *errand))
                .collect(),
            None => return Ok(()),
        };
        for (party, errand) in columns {
            let arrived = match self.parties.get(&party).map(|record| record.whereabouts) {
                Some(Whereabouts::At(place)) if place == errand.to => true,
                // Still on its way.
                Some(Whereabouts::Between {
                    moving: Some(_), ..
                }) => continue,
                // Halted on the road, standing somewhere else, or gone.
                _ => false,
            };
            if arrived && !errand.back {
                self.look_and_hold(actor, party, errand)?;
            }
            let settled = errand.back
                || (self.holding.contains_key(&(errand.to, party))
                    && self.place(errand.to)?.controller == Some(actor));
            if !arrived || settled {
                if let Some(marshal) = self.marshals.get_mut(&actor) {
                    marshal.columns.remove(&party);
                }
            }
        }
        Ok(())
    }

    /// What some of an actor's parties come to in a fight on ground that
    /// is not their own.
    fn weight_of(&self, parties: &[PartyId]) -> Result<Weight, SimError> {
        let mut weight = Weight::default();
        for party in parties {
            for member in self.things.at(Holder::Party(*party)) {
                let Body::Serial { design, .. } = member.body else {
                    continue;
                };
                weight.add(
                    self.catalog.design(design)?.spec.strength,
                    self.left_to_take(member.id, design)?,
                )?;
            }
        }
        Ok(weight)
    }

    /// The places the actor knows of that a column of its might be sent
    /// to: its own that have fewer under arms than their guard should
    /// be, an enemy's, and nobody's if the orders say so. Not one a
    /// column is out for already.
    fn targets(
        &self,
        actor: ActorId,
        orders: &Orders,
        strike: Strike,
    ) -> Result<Vec<Target>, SimError> {
        let spoken_for: BTreeSet<PlaceId> = self
            .marshals
            .get(&actor)
            .map(|marshal| {
                marshal
                    .columns
                    .values()
                    .filter(|errand| !errand.back)
                    .map(|errand| errand.to)
                    .collect()
            })
            .unwrap_or_default();
        let mut targets = Vec::new();
        for (place, known) in self.known_to(actor) {
            if spoken_for.contains(&place) {
                continue;
            }
            // Who controls it as far as the actor knows, asked before
            // anything dearer.
            let controller = match known {
                Known::Watching => self.place(place)?.controller,
                Known::Remembered(memory) => memory.controller,
            };
            if controller == Some(actor) {
                // Its own: wanted where an enemy stands or the guard is
                // short, and whoever goes stands with what is there.
                let (ours, theirs) = self.sides_seen(actor, place)?;
                let under_arms = self
                    .stood_at(actor, place, orders.design)
                    .iter()
                    .fold(0u64, |total, stood| total.saturating_add(stood.members));
                if theirs.can_take > 0 || theirs.strength > 0 || under_arms < orders.guard {
                    targets.push(Target {
                        place,
                        position: self.place(place)?.position,
                        own: true,
                        ours,
                        theirs,
                    });
                }
                continue;
            }
            let wanted = match controller {
                Some(them) => self.at_war(actor, them),
                None => strike.free_ground,
            };
            if !wanted {
                continue;
            }
            let Some(sighting) = self.knows(actor, place)? else {
                continue;
            };
            let mut theirs = Weight::default();
            for (whose, presence) in &sighting.forces {
                if !self.at_war(actor, *whose) {
                    continue;
                }
                // Those only standing there may hold when a column comes.
                for force in [presence.holding, presence.standing] {
                    theirs.add(force.strength, force.can_take)?;
                }
            }
            targets.push(Target {
                place,
                position: self.place(place)?.position,
                own: false,
                ours: Weight::default(),
                theirs,
            });
        }
        Ok(targets)
    }

    /// Plans the packing of `periods` supply periods' worth of what each
    /// party uses up, from the actor's goods lying at `place`, counting
    /// what is aboard already. `None` if there is not enough, or not the
    /// room for it: a column packs all it was told to or does not go.
    fn plan_packing(
        &self,
        actor: ActorId,
        place: PlaceId,
        parties: &[PartyId],
        periods: u64,
    ) -> Result<Option<Packing>, SimError> {
        let shelf = Holder::Place(place);
        // What each pile on the shelf has left as the plan draws on it.
        let mut left: BTreeMap<ThingId, u64> = BTreeMap::new();
        let mut moves: Packing = Vec::new();
        for party in parties {
            // The members that can carry anything, with the room each
            // has left as the plan fills it.
            let mut room: Vec<(ThingId, u64)> = Vec::new();
            for member in self.things.at(Holder::Party(*party)) {
                let Body::Serial { design, .. } = member.body else {
                    continue;
                };
                let carries = self.catalog.design(design)?.spec.carries;
                if carries != Mass::ZERO {
                    let free = carries.0.saturating_sub(self.load_of(member.id)?.0);
                    room.push((member.id, free));
                }
            }
            for (commodity, each) in self.upkeep_of(*party)? {
                let wanted = each.checked_mul(periods).ok_or(SimError::Overflow)?;
                let aboard = room.iter().fold(0u64, |total, (member, _)| {
                    total.saturating_add(self.things.quantity(
                        Holder::Inside(*member),
                        actor,
                        commodity,
                    ))
                });
                let mut need = wanted.saturating_sub(aboard);
                let unit = self.catalog.commodity(commodity)?.spec.unit_mass.0;
                for (carrier, free) in &mut room {
                    if need == 0 {
                        break;
                    }
                    // Goods that weigh nothing take up no room.
                    let fits = free.checked_div(unit).unwrap_or(need);
                    let mut taking = fits.min(need);
                    for pile in self.things.piles(shelf, actor, commodity) {
                        if taking == 0 {
                            break;
                        }
                        let has = left.entry(pile.id).or_insert_with(|| pile.quantity());
                        let part = (*has).min(taking);
                        if part == 0 {
                            continue;
                        }
                        moves.push((pile.id, part, *carrier));
                        // `part` is at most each of these, and what it
                        // weighs is at most what was free.
                        *has -= part;
                        taking -= part;
                        need -= part;
                        *free = free.saturating_sub(part.saturating_mul(unit));
                    }
                }
                if need > 0 {
                    return Ok(None);
                }
            }
        }
        Ok(Some(moves))
    }

    /// Whether marching these parties along this way would take them
    /// across ground of someone the actor is at peace with who minds a
    /// party of their strength coming (see [`crate::tempers`]). Whose
    /// ground it is, is as far as the actor knows. What the other minds
    /// is taken to be common knowledge: a temper nobody knew of would
    /// warn nobody off.
    fn gives_offence(
        &self,
        actor: ActorId,
        column: &[PartyId],
        steps: &[Step],
    ) -> Result<bool, SimError> {
        if self.tempers.is_empty() {
            return Ok(false);
        }
        // Each party is judged as it arrives, so the strongest decides:
        // by what it is on ground that is not its own, which is what it
        // will be standing on.
        let mut strongest: u64 = 0;
        for party in column {
            strongest = strongest.max(self.weight_of(&[*party])?.strength);
        }
        for step in steps {
            let controller = match self.known.get(&(actor, step.to)) {
                Some(Known::Watching) => self.place(step.to)?.controller,
                Some(Known::Remembered(memory)) => memory.controller,
                None => None,
            };
            let Some(controller) = controller else {
                continue;
            };
            if controller == actor || self.at_war(actor, controller) {
                continue;
            }
            let minded = self
                .tempers
                .get(&controller)
                .and_then(|temper| temper.trespass)
                .is_some_and(|least| strongest >= least);
            if minded {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Sends what one of the actor's places can spare to the nearest
    /// place that wants it and that it reckons it can win at: one of
    /// the actor's own before anyone else's.
    /// `targets` is filled the first time it is wanted and shared by all
    /// the places of one review, so that two of them do not send for the
    /// same place.
    fn see_to_striking(
        &mut self,
        actor: ActorId,
        place: PlaceId,
        orders: &Orders,
        strike: Strike,
        targets: &mut Option<Vec<Target>>,
    ) -> Result<(), SimError> {
        // Nobody walks away from a fight at home.
        if self.battles.contains_key(&place) {
            return Ok(());
        }
        // Whole parties that could go and still leave the guard holding,
        // newest first, so that those who have held the place longest
        // are the ones who stay.
        let stood = self.stood_at(actor, place, orders.design);
        let mut holding = stood
            .iter()
            .filter(|stood| stood.holding)
            .fold(0u64, |total, stood| total.saturating_add(stood.members));
        let mut column: Vec<PartyId> = Vec::new();
        for stood in stood.iter().rev() {
            let fit_to_go = self.must_be_manned(stood.party).is_ok()
                && self.must_be_supplied(stood.party).is_ok();
            let leaves = if stood.holding { stood.members } else { 0 };
            if fit_to_go && holding.saturating_sub(leaves) >= orders.guard {
                // `leaves` is at most `holding`: it is part of that sum.
                holding -= leaves;
                column.push(stood.party);
            }
        }
        // Where nothing is used up in service there is nothing to pack.
        let periods = match self.rules.supply_every {
            Some(_) => strike.packs,
            None => 0,
        };
        // No more go than can pack what the orders say: those who have
        // stood here longest are left behind first. Without this a force
        // too big for the stores at hand would never leave at all.
        let mut packing = self.plan_packing(actor, place, &column, periods)?;
        while packing.is_none() && column.pop().is_some() && !column.is_empty() {
            packing = self.plan_packing(actor, place, &column, periods)?;
        }
        let (Some(first), Some(packing)) = (column.first().copied(), packing) else {
            return Ok(());
        };
        let ours = self.weight_of(&column)?;

        // Where it could win: the actor's own places first, and then
        // nearest first as the crow flies. The roads are asked only
        // about places worth going to.
        if targets.is_none() {
            *targets = Some(self.targets(actor, orders, strike)?);
        }
        let Some(known) = targets.as_mut() else {
            return Ok(());
        };
        let here = self.place(place)?.position;
        let mut winnable: Vec<(bool, u128, PlaceId)> = Vec::new();
        for target in known.iter() {
            if target.place != place
                && can_win(ours.with(target.ours)?, target.theirs, strike.odds)?
            {
                winnable.push((!target.own, apart(here, target.position), target.place));
            }
        }
        winnable.sort_unstable();
        // Every member is of the one design, so the first party's speeds
        // are the column's.
        let speeds = self.party_speeds(first)?;
        let longest = usize::try_from(self.limits.journey_steps).unwrap_or(usize::MAX);
        let mut way: Option<(PlaceId, Vec<Step>)> = None;
        for (_, _, target) in winnable {
            // A way with more legs than one order may have is not one
            // the actor could have ordered either.
            match self.fastest_way(&speeds, place, target)? {
                Some(steps)
                    if !steps.is_empty()
                        && steps.len() <= longest
                        && !self.gives_offence(actor, &column, &steps)? =>
                {
                    way = Some((target, steps));
                    break;
                }
                _ => {}
            }
        }
        let Some((target, steps)) = way else {
            return Ok(());
        };
        // Everything is settled; now it happens.
        for (pile, quantity, into) in packing {
            self.hand_over(pile, Some(quantity), actor, Holder::Inside(into))?;
        }
        for party in column {
            self.set_out(party, &steps)?;
            if let Some(marshal) = self.marshals.get_mut(&actor) {
                marshal.columns.insert(
                    party,
                    Errand {
                        from: place,
                        to: target,
                        back: false,
                    },
                );
            }
            self.emit(EventKind::ColumnSent {
                party,
                from: place,
                to: target,
            });
        }
        known.retain(|other| other.place != target);
        Ok(())
    }

    pub(crate) fn run_marshal(&mut self, actor: ActorId, key: WakeKey) -> Result<(), SimError> {
        let (every, orders) = match self.marshals.get(&actor) {
            Some(marshal) if marshal.wake == key => (marshal.every, marshal.orders),
            // A marshal has one review booked and books the next as this
            // one runs, so any other wake means the agenda and the
            // marshals disagree.
            _ => {
                return Err(SimError::Broken(vec![Violation::new(
                    Rule::AgendaMatchesProcesses,
                    format!("a review came for the marshal of {actor}, who was not waiting for it"),
                )]))
            }
        };
        self.see_to_columns(actor)?;
        // The places the actor controls, found among those it watches.
        // Collected first because seeing to them changes what it watches.
        let places: Vec<PlaceId> = self
            .known_to(actor)
            .filter(|(_, known)| matches!(known, Known::Watching))
            .map(|(place, _)| place)
            .filter(|place| {
                self.places
                    .get(place)
                    .is_some_and(|record| record.controller == Some(actor))
            })
            .collect();
        // How many more may be put under arms, where the orders set a
        // limit: the limit less those out in columns and those standing
        // at the actor's places already.
        let mut room = match orders.most {
            None => u64::MAX,
            Some(most) => {
                let mut under_arms: u64 = 0;
                let columns = self.marshals.get(&actor).map(|marshal| &marshal.columns);
                for party in columns.into_iter().flat_map(|columns| columns.keys()) {
                    let members = self.things.at(Holder::Party(*party)).count();
                    under_arms =
                        under_arms.saturating_add(u64::try_from(members).unwrap_or(u64::MAX));
                }
                for place in &places {
                    for stood in self.stood_at(actor, *place, orders.design) {
                        under_arms = under_arms.saturating_add(stood.members);
                    }
                }
                most.saturating_sub(under_arms)
            }
        };
        // Every guard is seen to before anything is sent anywhere, so
        // that a column knows which places are still short of theirs.
        for place in &places {
            self.see_to_guard(actor, *place, &orders, &mut room)?;
        }
        if let Some(strike) = orders.strike {
            // Only a marshal with leave to send parties about sends any
            // back: it is the same leave that sends another in its place.
            for place in &places {
                self.see_to_falling_back(actor, *place, &orders, &places)?;
            }
            let mut targets: Option<Vec<Target>> = None;
            for place in &places {
                self.see_to_striking(actor, *place, &orders, strike, &mut targets)?;
            }
        }
        let wake = self.book(every, Wake::Marshal(actor))?;
        if let Some(marshal) = self.marshals.get_mut(&actor) {
            marshal.wake = wake;
        }
        Ok(())
    }

    pub(crate) fn find_marshal_violations(
        &self,
        out: &mut Vec<Violation>,
        waiting: &mut BTreeMap<WakeKey, Wake>,
    ) {
        for (actor, marshal) in &self.marshals {
            waiting.insert(marshal.wake, Wake::Marshal(*actor));
            if marshal.actor != *actor
                || !self.actors.contains_key(actor)
                || self.catalog.design(marshal.orders.design).is_err()
            {
                out.push(Violation::new(
                    Rule::ReferencesResolve,
                    format!(
                        "the marshal of {actor} serves an unknown actor or musters an unknown \
                         design"
                    ),
                ));
            }
            if marshal.every.is_zero() {
                out.push(Violation::new(
                    Rule::NoEmptyRecords,
                    format!("the marshal of {actor} has no time between reviews"),
                ));
            }
            for (party, errand) in &marshal.columns {
                let theirs = self
                    .parties
                    .get(party)
                    .is_some_and(|record| record.owner == *actor);
                let places =
                    self.places.contains_key(&errand.from) && self.places.contains_key(&errand.to);
                if !theirs || !places {
                    out.push(Violation::new(
                        Rule::ReferencesResolve,
                        format!(
                            "the marshal of {actor} counts {party} as a column for {}, and the \
                             party is not the actor's or a place does not exist",
                            errand.to
                        ),
                    ));
                }
            }
        }
    }
}
