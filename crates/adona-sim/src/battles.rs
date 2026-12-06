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

use crate::agenda::WakeKey;
use crate::check::{Rule, Violation};
use crate::events::{Ending, EventKind};
use crate::ids::*;
use crate::parties::Whereabouts;
use crate::rules::Fighting;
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
    /// The wake booked for its next round.
    pub wake: WakeKey,
}

/// One actor's part in a round: what it brings and who stands to be hit.
#[derive(Debug, Default)]
struct Side {
    strength: u64,
    /// Its members there, each with the harm it can still take.
    members: Vec<(u64, ThingId, PartyId)>,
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
                        wake,
                    },
                );
                self.emit(EventKind::BattleBegun { place });
            }
            (Some(battle), false) => {
                // When it is a round's own losses that end the battle the
                // wake is already spent, and cancelling it does nothing.
                self.agenda.cancel(battle.wake);
                self.battles.remove(&place);
                self.emit(EventKind::BattleEnded { place });
            }
            _ => {}
        }
        Ok(())
    }

    /// A round of the battle at `place`.
    pub(crate) fn run_battle(&mut self, place: PlaceId, key: WakeKey) -> Result<(), SimError> {
        if self.battles.get(&place).map(|battle| battle.wake) != Some(key) {
            // A battle cancels its wake when it ends, so any other wake
            // means the agenda and the battles disagree.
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
        let mut sides: BTreeMap<ActorId, Side> = BTreeMap::new();
        let holding: Vec<(PartyId, ActorId)> = self
            .holding
            .range((place, PartyId(0))..=(place, PartyId(u64::MAX)))
            .map(|((_, party), actor)| (*party, *actor))
            .collect();
        for (party, actor) in holding {
            let side = sides.entry(actor).or_default();
            side.strength = side
                .strength
                .checked_add(self.strength_of(party)?)
                .ok_or(SimError::Overflow)?;
            for member in self.things.at(Holder::Party(party)) {
                if let Body::Serial { design, .. } = member.body {
                    let toughness = self.catalog.design(design)?.spec.toughness;
                    let left = toughness.saturating_sub(self.harm_of(member.id));
                    side.members.push((left, member.id, party));
                }
            }
        }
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

        let mut emptied: BTreeSet<PartyId> = BTreeSet::new();
        for (actor, harm) in coming {
            let Some(side) = sides.remove(&actor) else {
                continue;
            };
            let mut members = side.members;
            // Least left to take first, then oldest.
            members.sort_unstable();
            let mut harm = harm;
            for (left, thing, party) in members {
                if harm < left {
                    if harm > 0 {
                        let carried = self.harm.entry(thing).or_default();
                        *carried = carried.checked_add(harm).ok_or(SimError::Overflow)?;
                        let total = *carried;
                        self.emit(EventKind::ThingHarmed { thing, harm, total });
                    }
                    break;
                }
                // `left` is at most `harm`.
                harm -= left;
                self.lose(thing, party, place, fighting)?;
                if self.things.at(Holder::Party(party)).next().is_none() {
                    emptied.insert(party);
                }
            }
        }

        // Parties with nothing left cease to exist. All of them stop
        // holding before the ground is looked at again, and it is looked
        // at once: sides that destroy each other in the same round are
        // both gone, and neither is left holding the place for the
        // instant between.
        for party in &emptied {
            self.drop_hold(*party, place);
            self.disband(*party, place)?;
        }
        if !emptied.is_empty() {
            self.reckon(place)?;
        }
        // If that did not end the battle, on to the next round.
        if self.battles.get(&place).map(|battle| battle.wake) == Some(key) {
            let wake = self.book(fighting.every, Wake::Battle(place))?;
            if let Some(battle) = self.battles.get_mut(&place) {
                battle.wake = wake;
            }
        }
        Ok(())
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
            waiting.insert(battle.wake, Wake::Battle(battle.place));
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
