//! Supply: what a party uses up by being in service.
//!
//! A design can list goods that one of it uses up in every supply period
//! while it is a member of a party: fuel, shot, spares, rations beyond
//! what its people eat at home. On each supply day the party takes what
//! all its members need from its owner's goods, first from what it
//! carries and then from what lies where it stands.
//!
//! It takes all of it or none. A party that cannot find everything is out
//! of supply: it uses nothing, says what it lacked, and can hold no
//! ground until a later supply day finds it everything again. It can
//! still move, which is how it gets back to where its supplies are; what
//! being out of supply does to a party in a fight belongs with fighting.
//!
//! So a garrison costs what it uses, has to be reached by whatever
//! carries that to it, and stops holding when it is not. Keeping a
//! distant post supplied is a round (see [`crate::rounds`]) with a stop
//! that tops the post up.
//!
//! How long a supply period is belongs to the world's
//! [`Rules`](crate::rules). With that rule unset nothing is used up in
//! service. Only parties with something to use up have a wake booked.

use crate::agenda::WakeKey;
use crate::check::{Rule, Violation};
use crate::events::{Ending, EventKind};
use crate::ids::*;
use crate::parties::Whereabouts;
use crate::things::{Body, Holder};
use crate::world::{Wake, World};
use crate::SimError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A party's supply clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Supply {
    /// The wake booked for its next supply day.
    pub wake: WakeKey,
    /// True from a supply day that found too little until one that finds
    /// enough.
    pub short: bool,
}

impl World {
    /// What a party uses up in one supply period: what its members'
    /// designs list, added up.
    pub fn upkeep_of(&self, party: PartyId) -> Result<BTreeMap<CommodityId, u64>, SimError> {
        self.party(party)?;
        let mut needs: BTreeMap<CommodityId, u64> = BTreeMap::new();
        for member in self.things.at(Holder::Party(party)) {
            let Body::Serial { design, .. } = member.body else {
                continue;
            };
            for keep in &self.catalog.design(design)?.spec.upkeep {
                let need = needs.entry(keep.commodity).or_default();
                *need = need.checked_add(keep.quantity).ok_or(SimError::Overflow)?;
            }
        }
        Ok(needs)
    }

    /// False for a party whose last supply day found too little.
    pub fn is_supplied(&self, party: PartyId) -> bool {
        !self
            .parties
            .get(&party)
            .and_then(|record| record.supply)
            .is_some_and(|supply| supply.short)
    }

    /// Refuses a party that is out of supply.
    pub(crate) fn must_be_supplied(&self, party: PartyId) -> Result<(), SimError> {
        self.party(party)?;
        if !self.is_supplied(party) {
            return Err(SimError::OutOfSupply(party));
        }
        Ok(())
    }

    /// Starts a party's supply clock if it has something to use up and
    /// no clock yet. It starts supplied; its first supply day is one
    /// period on. Called whenever a party gains a member.
    pub(crate) fn start_supply(&mut self, party: PartyId) -> Result<(), SimError> {
        let Some(every) = self.rules.supply_every else {
            return Ok(());
        };
        if self.party(party)?.supply.is_some() || self.upkeep_of(party)?.is_empty() {
            return Ok(());
        }
        let wake = self.book(every, Wake::Supply(party))?;
        if let Some(record) = self.parties.get_mut(&party) {
            record.supply = Some(Supply { wake, short: false });
        }
        Ok(())
    }

    /// A supply day: the party uses up what it needs, or finds it cannot.
    pub(crate) fn run_supply(&mut self, party: PartyId, key: WakeKey) -> Result<(), SimError> {
        let (owner, whereabouts, was_short) = match self.parties.get(&party) {
            Some(record) if record.supply.is_some_and(|supply| supply.wake == key) => (
                record.owner,
                record.whereabouts,
                record.supply.is_some_and(|supply| supply.short),
            ),
            // A party cancels its supply day when it ceases to exist, so
            // any other wake means the agenda and the parties disagree.
            _ => {
                return Err(SimError::Broken(vec![Violation::new(
                    Rule::AgendaMatchesProcesses,
                    format!("a supply day came for {party}, which was not waiting for one"),
                )]))
            }
        };
        let needs = self.upkeep_of(party)?;
        let Some(every) = self.rules.supply_every else {
            return Ok(());
        };
        if needs.is_empty() {
            // Its members no longer use anything up: the clock stops.
            if let Some(record) = self.parties.get_mut(&party) {
                record.supply = None;
            }
            return Ok(());
        }

        // Plan the whole day before taking anything: every need from the
        // owner's goods aboard first, then from the owner's goods lying
        // where the party stands.
        let mut shelves: Vec<Holder> = self
            .things
            .at(Holder::Party(party))
            .map(|member| Holder::Inside(member.id))
            .collect();
        if let Whereabouts::At(place) = whereabouts {
            shelves.push(Holder::Place(place));
        }
        let mut takes: Vec<(ThingId, u64)> = Vec::new();
        let mut lacking: Option<(CommodityId, u64, u64)> = None;
        for (commodity, wanted) in &needs {
            let mut left = *wanted;
            for shelf in &shelves {
                for pile in self.things.piles(*shelf, owner, *commodity) {
                    if left == 0 {
                        break;
                    }
                    let using = pile.quantity().min(left);
                    takes.push((pile.id, using));
                    // `using` is at most `left`.
                    left -= using;
                }
            }
            if left > 0 {
                lacking = Some((*commodity, *wanted, wanted.saturating_sub(left)));
                break;
            }
        }

        let short = lacking.is_some();
        match lacking {
            None => {
                for (pile, using) in takes {
                    self.remove(pile, Some(using), Ending::Supplied { party })?;
                }
                if was_short {
                    self.emit(EventKind::PartyResupplied { party });
                }
            }
            Some((commodity, wanted, had)) if !was_short => {
                self.emit(EventKind::PartyOutOfSupply {
                    party,
                    commodity,
                    wanted,
                    had,
                });
            }
            // Still out, and it has said so already.
            Some(_) => {}
        }
        let wake = self.book(every, Wake::Supply(party))?;
        if let Some(record) = self.parties.get_mut(&party) {
            record.supply = Some(Supply { wake, short });
        }
        if short && !was_short {
            if let Whereabouts::At(place) = whereabouts {
                self.lift_hold(party, place)?;
            }
        }
        Ok(())
    }

    pub(crate) fn find_supply_violations(
        &self,
        out: &mut Vec<Violation>,
        waiting: &mut BTreeMap<WakeKey, Wake>,
    ) {
        for party in self.parties.values() {
            let needs = self
                .upkeep_of(party.id)
                .is_ok_and(|needs| !needs.is_empty());
            match party.supply {
                Some(supply) => {
                    waiting.insert(supply.wake, Wake::Supply(party.id));
                    if self.rules.supply_every.is_none()
                        || (supply.short && self.is_holding(party.id))
                    {
                        out.push(Violation::new(
                            Rule::PartiesAreWellFormed,
                            format!(
                                "{} has a supply day in a world without them, or holds ground \
                                 while out of supply",
                                party.id
                            ),
                        ));
                    }
                }
                None if needs && self.rules.supply_every.is_some() => {
                    out.push(Violation::new(
                        Rule::PartiesAreWellFormed,
                        format!("{} uses supplies and has no supply day booked", party.id),
                    ));
                }
                None => {}
            }
        }
    }
}
