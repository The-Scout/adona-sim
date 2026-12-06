//! Battles: what happens when enemies hold the same ground.
//!
//! Nobody is ordered into a battle. Holding a place is being ready to
//! fight for it, so a battle is on at a place for exactly as long as
//! parties of two actors at war with each other are both holding it. An
//! attacker starts one by holding where an enemy holds; either side ends
//! it by standing down, leaving, or having nothing left there. A party
//! that is only passing through, or resting on its round, takes no part
//! and comes to no harm.
//!
//! A battle goes by rounds. Each round every side does harm equal to the
//! strength of its members there, all at once, so nobody gains by being
//! looked at first. A side with several enemies shares its harm among
//! them. The harm a side takes falls on its members one at a time,
//! starting with the one that has the least left to take: a member falls
//! when it has taken its design's toughness in harm, and the last one hit
//! carries what was left over into the next round and into every battle
//! after. Harm stays with the thing, not with the battle, so standing
//! down and coming back mends nothing.
//!
//! What falls is gone. What it carried and what was fitted to it is left
//! lying where it fell, still its owner's. Of its crew, a share the rules
//! set die and are gone from their home for good; the rest go home.
//!
//! How long a round is, what fighting on one's own ground is worth and
//! how deadly losing a thing is to its crew belong to the world's
//! [`Rules`](crate::rules). With no fighting rule set, nobody fights.
//!
//! Nothing here polls. A battle begins and ends where holding ground is
//! reckoned (see [`crate::holding`]), and one that is on has one wake
//! booked for its next round.
//!
//! A host that would rather play a battle out itself can take it in
//! hand: the world then fights no rounds of it, and the host says what
//! harm was done, as often as it likes, until it hands the battle back or
//! the battle ends. See [`crate::rulings`]. What the host says is held to
//! what is really there, and lands through the same mechanics as a round
//! here, so a battle that was played and one that was worked out leave
//! the same kind of world behind.

use crate::agenda::WakeKey;
use crate::check::{Rule, Violation};
use crate::events::{Ending, EventKind};
use crate::ids::*;
use crate::parties::Whereabouts;
use crate::rules::{Fighting, Throw};
use crate::things::{Body, Holder};
use crate::time::SimTime;
use crate::world::{Wake, World};
use crate::SimError;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// A place being fought over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Battle {
    pub place: PlaceId,
    pub since: SimTime,
    /// The wake booked for its next round. None while a host has the
    /// battle in hand, when no round is coming.
    pub wake: Option<WakeKey>,
}

impl Battle {
    /// Whether a host has taken this battle in hand.
    pub fn in_hand(&self) -> bool {
        self.wake.is_none()
    }
}

/// One actor's part in a battle: what it brings and who stands to be hit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Side {
    /// The harm it does in a round.
    pub strength: u64,
    /// Its members there, in no particular order.
    pub members: Vec<Member>,
}

/// A thing standing in a battle. The fields are in the order members are
/// compared by, which is the order a round hits them in: the one with
/// the least left to take first, then the oldest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Member {
    /// The harm it can still take before it falls.
    pub left: u64,
    pub thing: ThingId,
    pub party: PartyId,
}

/// Harm about to land on a member of a party.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Blow {
    pub thing: ThingId,
    pub party: PartyId,
    pub harm: u64,
}

impl World {
    /// The battle being fought at a place, if there is one.
    pub fn battle_at(&self, place: PlaceId) -> Option<&Battle> {
        self.battles.get(&place)
    }

    pub fn battles(&self) -> impl ExactSizeIterator<Item = &Battle> {
        self.battles.values()
    }

    /// The harm a thing carries from battle.
    pub fn harm_of(&self, thing: ThingId) -> u64 {
        self.harm.get(&thing).copied().unwrap_or(0)
    }

    /// The harm a party does in a round of a battle fought where it
    /// stands now: its members' strength, with the edge the rules give
    /// whoever controls the ground. Nothing for a party on the road.
    pub fn strength_of(&self, party: PartyId) -> Result<u64, SimError> {
        let record = self.party(party)?;
        let mut strength: u64 = 0;
        for member in self.things.at(Holder::Party(party)) {
            if let Body::Serial { design, .. } = member.body {
                strength = strength
                    .checked_add(self.catalog.design(design)?.spec.strength)
                    .ok_or(SimError::Overflow)?;
            }
        }
        let (Whereabouts::At(place), Some(fighting)) = (record.whereabouts, self.rules.fighting)
        else {
            return Ok(strength);
        };
        if self.place(place)?.controller == Some(record.owner) {
            strength = strength
                .checked_add(fighting.home_edge.of_count(strength))
                .ok_or(SimError::Overflow)?;
        }
        Ok(strength)
    }

    /// The sides at a place as a round would find them now: every actor
    /// with a party holding it, what its parties there bring, and which
    /// of their members stand to be hit. A host that plays a battle
    /// itself starts from this.
    pub fn sides_at(&self, place: PlaceId) -> Result<BTreeMap<ActorId, Side>, SimError> {
        let mut sides: BTreeMap<ActorId, Side> = BTreeMap::new();
        for ((_, party), actor) in self
            .holding
            .range((place, PartyId(0))..=(place, PartyId(u64::MAX)))
        {
            let side = sides.entry(*actor).or_default();
            side.strength = side
                .strength
                .checked_add(self.strength_of(*party)?)
                .ok_or(SimError::Overflow)?;
            for member in self.things.at(Holder::Party(*party)) {
                if let Body::Serial { design, .. } = member.body {
                    side.members.push(Member {
                        left: self.left_to_take(member.id, design)?,
                        thing: member.id,
                        party: *party,
                    });
                }
            }
        }
        Ok(sides)
    }

    /// The harm a thing of this design can still take before it falls.
    pub(crate) fn left_to_take(&self, thing: ThingId, design: DesignId) -> Result<u64, SimError> {
        let toughness = self.catalog.design(design)?.spec.toughness;
        Ok(toughness.saturating_sub(self.harm_of(thing)))
    }

    /// Whether two actors at war with each other both hold `place`.
    fn fought_over(&self, place: PlaceId) -> bool {
        let holders = self.holders_at(place);
        holders
            .iter()
            .any(|one| holders.range(..*one).any(|other| self.at_war(*one, *other)))
    }

    /// Starts or ends the battle at a place according to who holds it
    /// now. Called wherever holding ground is reckoned.
    pub(crate) fn reckon_battle(&mut self, place: PlaceId) -> Result<(), SimError> {
        let Some(fighting) = self.rules.fighting else {
            return Ok(());
        };
        match (self.battles.get(&place).copied(), self.fought_over(place)) {
            (None, true) => {
                let wake = self.book(fighting.every, Wake::Battle(place))?;
                self.battles.insert(
                    place,
                    Battle {
                        place,
                        since: self.now,
                        wake: Some(wake),
                    },
                );
                self.emit(EventKind::BattleBegun { place });
            }
            (Some(battle), false) => {
                // When it is a round's own losses that end the battle the
                // wake is already spent, and cancelling it does nothing.
                // A battle in a host's hands has none to cancel, and ends
                // like any other: the next one here is the world's again.
                if let Some(wake) = battle.wake {
                    self.agenda.cancel(wake);
                }
                self.battles.remove(&place);
                self.emit(EventKind::BattleEnded { place });
            }
            _ => {}
        }
        Ok(())
    }

    /// A round of the battle at `place`.
    pub(crate) fn run_battle(&mut self, place: PlaceId, key: WakeKey) -> Result<(), SimError> {
        if self.battles.get(&place).and_then(|battle| battle.wake) != Some(key) {
            // A battle cancels its wake when it ends or is taken in
            // hand, so any other wake means the agenda and the battles
            // disagree.
            return Err(SimError::Broken(vec![Violation::new(
                Rule::AgendaMatchesProcesses,
                format!("a round came due at {place}, where no battle was waiting for one"),
            )]));
        }
        let Some(fighting) = self.rules.fighting else {
            return Ok(());
        };

        // Everything is measured before anything is hit, so the round is
        // the same whichever side is looked at first.
        let sides = self.sides_at(place)?;
        let blows = match fighting.dice {
            Some(throw) => self.blows_by_dice(place, &sides, throw)?,
            None => self.blows_by_strength(sides)?,
        };
        self.land(place, &blows, fighting)?;

        // If that did not end the battle, on to the next round.
        if self.battles.get(&place).and_then(|battle| battle.wake) == Some(key) {
            let wake = self.book(fighting.every, Wake::Battle(place))?;
            if let Some(battle) = self.battles.get_mut(&place) {
                battle.wake = Some(wake);
            }
        }
        Ok(())
    }

    /// The blows of a round fought by strength: each side does its
    /// strength in harm, shared among its enemies there, and what a side
    /// has coming falls on its members one at a time.
    fn blows_by_strength(&self, mut sides: BTreeMap<ActorId, Side>) -> Result<Vec<Blow>, SimError> {
        let mut coming: BTreeMap<ActorId, u64> = BTreeMap::new();
        for (actor, side) in &sides {
            let enemies: Vec<ActorId> = sides
                .keys()
                .copied()
                .filter(|other| self.at_war(*actor, *other))
                .collect();
            let Ok(count) = u64::try_from(enemies.len()) else {
                return Err(SimError::Overflow);
            };
            if count == 0 || side.strength == 0 {
                continue;
            }
            // Shared evenly; what does not divide goes one each to the
            // first few, so none of it is lost.
            let (each, mut spare) = (side.strength / count, side.strength % count);
            for enemy in enemies {
                let extra = u64::from(spare > 0);
                spare = spare.saturating_sub(1);
                let harm = each.saturating_add(extra);
                if harm > 0 {
                    let total = coming.entry(enemy).or_default();
                    *total = total.checked_add(harm).ok_or(SimError::Overflow)?;
                }
            }
        }

        // What each side has coming falls on its members one at a time.
        let mut blows: Vec<Blow> = Vec::new();
        for (actor, harm) in coming {
            let Some(side) = sides.remove(&actor) else {
                continue;
            };
            let mut members = side.members;
            members.sort_unstable();
            let mut harm = harm;
            for Member { left, thing, party } in members {
                if harm < left {
                    if harm > 0 {
                        blows.push(Blow { thing, party, harm });
                    }
                    break;
                }
                // `left` is at most `harm`.
                harm -= left;
                blows.push(Blow {
                    thing,
                    party,
                    harm: left,
                });
            }
        }
        Ok(blows)
    }

    /// The blows of a round decided by dice (see [`Throw`]). Every actor
    /// with an enemy at the place throws, whoever controls it as the
    /// defender and anyone else as an attacker. All of them throw before
    /// anyone is judged, so the round is the same whichever is looked at
    /// first, and whoever is beaten by any enemy loses everything it has
    /// holding there. The dice are the world's own, asked by place,
    /// actor, moment and die, so the same history throws the same again.
    fn blows_by_dice(
        &mut self,
        place: PlaceId,
        sides: &BTreeMap<ActorId, Side>,
        throw: Throw,
    ) -> Result<Vec<Blow>, SimError> {
        let controller = self.place(place)?.controller;
        let mut counts: BTreeMap<ActorId, u64> = BTreeMap::new();
        for actor in sides.keys() {
            if !sides.keys().any(|other| self.at_war(*actor, *other)) {
                continue;
            }
            let dice = if controller == Some(*actor) {
                throw.defender
            } else {
                throw.attacker
            };
            let mut faces: Vec<u64> = (0..dice)
                .map(|die| {
                    let asked = [place.0, actor.0, self.now.0, u64::from(die)];
                    // A face is at most 255, so adding one cannot wrap.
                    self.dice.below("battle", &asked, u64::from(throw.sides)) + 1
                })
                .collect();
            faces.sort_unstable_by(|one, other| other.cmp(one));
            // At most 255 faces of at most 255 each.
            let count: u64 = faces.iter().take(usize::from(throw.keep)).sum();
            counts.insert(*actor, count);
        }
        let mut beaten: BTreeSet<ActorId> = BTreeSet::new();
        for (one, mine) in &counts {
            for (other, theirs) in counts.range(..*one) {
                if !self.at_war(*one, *other) {
                    continue;
                }
                match mine.cmp(theirs) {
                    std::cmp::Ordering::Less => beaten.insert(*one),
                    std::cmp::Ordering::Greater => beaten.insert(*other),
                    // Level goes to whoever's ground it is, and to
                    // nobody where it is neither's.
                    std::cmp::Ordering::Equal if controller == Some(*one) => beaten.insert(*other),
                    std::cmp::Ordering::Equal if controller == Some(*other) => beaten.insert(*one),
                    std::cmp::Ordering::Equal => false,
                };
            }
        }
        let mut blows: Vec<Blow> = Vec::new();
        for (actor, count) in counts {
            let lost = beaten.contains(&actor);
            self.emit(EventKind::BattleThrown {
                place,
                actor,
                count,
                beaten: lost,
            });
            if !lost {
                continue;
            }
            for member in sides.get(&actor).into_iter().flat_map(|side| &side.members) {
                blows.push(Blow {
                    thing: member.thing,
                    party: member.party,
                    harm: member.left,
                });
            }
        }
        Ok(blows)
    }

    /// Harm lands on members of parties holding `place`, in the order
    /// given. A member that takes all it had left falls; one that takes
    /// less carries it. Shared by the world's own rounds and by a host's
    /// say of how a battle it played went, so both leave the same marks.
    fn land(&mut self, place: PlaceId, blows: &[Blow], fighting: Fighting) -> Result<(), SimError> {
        let mut emptied: BTreeSet<PartyId> = BTreeSet::new();
        for &Blow { thing, party, harm } in blows {
            let Body::Serial { design, .. } = self.things.get(thing)?.body else {
                return Err(SimError::NotInParty(thing));
            };
            if harm < self.left_to_take(thing, design)? {
                let carried = self.harm.entry(thing).or_default();
                *carried = carried.checked_add(harm).ok_or(SimError::Overflow)?;
                let total = *carried;
                self.emit(EventKind::ThingHarmed { thing, harm, total });
                continue;
            }
            self.lose(thing, party, place, fighting)?;
            if self.things.at(Holder::Party(party)).next().is_none() {
                emptied.insert(party);
            }
        }

        // Parties with nothing left cease to exist. All of them stop
        // holding before the ground is looked at again, and it is looked
        // at once: sides that destroy each other at the same moment are
        // both gone, and neither is left holding the place for the
        // instant between.
        for party in &emptied {
            self.drop_hold(*party, place);
            self.disband(*party, place)?;
        }
        if !emptied.is_empty() {
            self.reckon(place)?;
        }
        Ok(())
    }

    /// A host takes the battle at `place` in hand: the round that was
    /// coming is called off and no more are booked until it is handed
    /// back.
    pub(crate) fn take_over(&mut self, place: PlaceId) -> Result<(), SimError> {
        let battle = *self.battles.get(&place).ok_or(SimError::NoBattle(place))?;
        let Some(wake) = battle.wake else {
            return Err(SimError::NothingToDo);
        };
        self.agenda.cancel(wake);
        if let Some(battle) = self.battles.get_mut(&place) {
            battle.wake = None;
        }
        self.emit(EventKind::BattleTakenOver { place });
        Ok(())
    }

    /// The host gives the battle at `place` back. The world's rounds go
    /// on from here, the first a whole round from now: what was fought
    /// in the host's hands is not fought over again.
    pub(crate) fn hand_back(&mut self, place: PlaceId) -> Result<(), SimError> {
        let battle = *self.battles.get(&place).ok_or(SimError::NoBattle(place))?;
        if !battle.in_hand() {
            return Err(SimError::NothingToDo);
        }
        let Some(fighting) = self.rules.fighting else {
            // Battles only begin under a fighting rule, and rules do not
            // change once a world is built.
            return Err(SimError::NoBattle(place));
        };
        let wake = self.book(fighting.every, Wake::Battle(place))?;
        if let Some(battle) = self.battles.get_mut(&place) {
            battle.wake = Some(wake);
        }
        self.emit(EventKind::BattleHandedBack { place });
        Ok(())
    }

    /// The host says what harm was done in the battle it has in hand at
    /// `place`. Every thing named must be standing in that battle with
    /// an enemy to have done it, and must have taken some; if any is
    /// not, none of it happens.
    pub(crate) fn fought(
        &mut self,
        place: PlaceId,
        harm: &BTreeMap<ThingId, u64>,
    ) -> Result<(), SimError> {
        let battle = self.battles.get(&place).ok_or(SimError::NoBattle(place))?;
        if !battle.in_hand() {
            return Err(SimError::NotInHand(place));
        }
        let Some(fighting) = self.rules.fighting else {
            return Err(SimError::NoBattle(place));
        };
        if harm.is_empty() {
            return Err(SimError::NothingToDo);
        }
        // Everything is checked before anything is hit.
        let holders = self.holders_at(place);
        let mut opposed: BTreeMap<ActorId, bool> = BTreeMap::new();
        let mut blows: Vec<Blow> = Vec::new();
        for (&thing, &harm) in harm {
            let out = SimError::NotInBattle { thing, place };
            let record = self.things.get(thing)?;
            let (Body::Serial { .. }, Holder::Party(party)) = (record.body, record.holder) else {
                return Err(out);
            };
            let Some(&actor) = self.holding.get(&(place, party)) else {
                return Err(out);
            };
            let has_enemy = *opposed
                .entry(actor)
                .or_insert_with(|| holders.iter().any(|other| self.at_war(actor, *other)));
            if !has_enemy {
                return Err(out);
            }
            if harm == 0 {
                return Err(SimError::NothingToDo);
            }
            blows.push(Blow { thing, party, harm });
        }
        self.land(place, &blows, fighting)
    }

    /// A member of a party falls in the battle at `place`.
    fn lose(
        &mut self,
        thing: ThingId,
        party: PartyId,
        place: PlaceId,
        fighting: Fighting,
    ) -> Result<(), SimError> {
        let Body::Serial { design, .. } = self.things.get(thing)?.body else {
            return Err(SimError::NotInParty(thing));
        };
        let crew = self.catalog.design(design)?.spec.crew;
        // What it carried and what was fitted to it lies where it fell.
        // Collected first because moving them changes what is listed.
        let left: Vec<(ThingId, ActorId)> = self
            .things
            .at(Holder::Inside(thing))
            .chain(self.things.parts(thing))
            .map(|item| (item.id, item.owner))
            .collect();
        for (item, owner) in left {
            self.hand_over(item, None, owner, Holder::Place(place))?;
        }
        self.remove(thing, None, Ending::Fell { place })?;
        self.crew_falls(party, crew, fighting.crew_lost)
    }

    pub(crate) fn find_battle_violations(
        &self,
        out: &mut Vec<Violation>,
        waiting: &mut BTreeMap<WakeKey, Wake>,
    ) {
        for battle in self.battles.values() {
            // One in a host's hands waits for the host, not for a wake.
            if let Some(wake) = battle.wake {
                waiting.insert(wake, Wake::Battle(battle.place));
            }
        }
        // A battle is on exactly where enemies hold the same ground.
        let mut places: BTreeSet<PlaceId> = self.battles.keys().copied().collect();
        if self.rules.fighting.is_some() {
            places.extend(self.holding.keys().map(|(place, _)| *place));
        }
        for place in places {
            let due = self.rules.fighting.is_some() && self.fought_over(place);
            if due != self.battles.contains_key(&place) {
                out.push(Violation::new(
                    Rule::BattlesAreFought,
                    format!(
                        "{place} has a battle with no enemies holding it, or enemies holding it \
                         and no battle"
                    ),
                ));
            }
        }
        for (thing, harm) in &self.harm {
            let toughness = self
                .things
                .get(*thing)
                .ok()
                .and_then(|record| match record.body {
                    Body::Serial { design, .. } => self.catalog.design(design).ok(),
                    Body::Bulk { .. } => None,
                })
                .map(|design| design.spec.toughness);
            if *harm == 0 || toughness.is_none_or(|toughness| *harm >= toughness) {
                out.push(Violation::new(
                    Rule::BattlesAreFought,
                    format!(
                        "{thing} carries {harm} harm, which is none, enough to have destroyed \
                         it, or on something that is not there"
                    ),
                ));
            }
        }
    }
}
