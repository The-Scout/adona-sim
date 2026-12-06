//! Crews: the people who serve with a party.
//!
//! Some things work themselves and some take people. A design says how
//! many it takes, and a party whose members take people can neither set
//! out nor hold ground until it has been manned.
//!
//! The people are real. A crew is raised from the workers of one place,
//! its home, and while it serves those workers are not there to be
//! hired: an army is paid for partly in the fields and workshops that go
//! short of hands. They are counted, like everyone else at a place, and
//! not named.
//!
//! A crew is paid by the party's owner, in advance, at the wage of its
//! home, and the pay goes to the households there, where it is taxed and
//! spent like any other wage. An owner that cannot meet a pay day loses
//! the crew: the people go home, and the party stops where it is and
//! holds nothing. So how many parties an actor can keep in the field
//! follows from what it earns and how many people it has, with no cap
//! written anywhere.
//!
//! How often crews are paid is one of the world's [`Rules`](crate::rules).
//! With that rule unset they serve unpaid, and only the people limit
//! them.

use crate::agenda::WakeKey;
use crate::check::{Rule, Violation};
use crate::events::{EventKind, Reason};
use crate::ids::*;
use crate::ledger::{Money, Share};
use crate::parties::{Party, Whereabouts};
use crate::things::{Body, Holder};
use crate::world::{Wake, World};
use crate::SimError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The people serving with a party.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Crew {
    /// The place they were raised from, and where their pay goes.
    pub home: PlaceId,
    pub count: u64,
    /// The wake booked for their next pay day, in a world where crews are
    /// paid.
    pub pay: Option<WakeKey>,
}

/// Why a crew stopped serving.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CrewEnd {
    /// The party's owner sent them home.
    Discharged,
    /// The party's owner could not meet a pay day.
    Unpaid,
}

impl World {
    /// How many people it takes to work a party: what its members'
    /// designs ask for, added up.
    pub fn crew_needed(&self, party: PartyId) -> Result<u64, SimError> {
        self.party(party)?;
        let mut needed: u64 = 0;
        for member in self.things.at(Holder::Party(party)) {
            if let Body::Serial { design, .. } = member.body {
                let crew = self.catalog.design(design)?.spec.crew;
                needed = needed.checked_add(crew).ok_or(SimError::Overflow)?;
            }
        }
        Ok(needed)
    }

    /// Refuses a party that takes people and has none.
    pub(crate) fn must_be_manned(&self, party: PartyId) -> Result<(), SimError> {
        if self.party(party)?.crew.is_none() && self.crew_needed(party)? > 0 {
            return Err(SimError::Unmanned(party));
        }
        Ok(())
    }

    /// What one pay day costs for `count` people at the wage of `home`.
    fn crew_bill(&self, home: PlaceId, count: u64) -> Result<Money, SimError> {
        let Some(every) = self.rules.pay_every else {
            return Ok(Money::ZERO);
        };
        let people = self
            .place(home)?
            .people
            .ok_or(SimError::NobodyLivesThere(home))?;
        // A day's wage for everyone, times the days in a pay period. The
        // period need not be a whole number of days, so the seconds are
        // multiplied in before the division and the result rounded down.
        let bill = i128::from(people.wage.0)
            .checked_mul(i128::from(count))
            .and_then(|daily| daily.checked_mul(i128::from(every.seconds())))
            .map(|total| total / i128::from(self.calendar.seconds_per_day()))
            .ok_or(SimError::Overflow)?;
        i64::try_from(bill)
            .map(Money)
            .map_err(|_| SimError::Overflow)
    }

    /// Pays a crew for the period ahead. Nothing moves when the bill
    /// comes to nothing.
    fn pay_crew(&mut self, party: PartyId, home: PlaceId, bill: Money) -> Result<(), SimError> {
        if !bill.is_positive() {
            return Ok(());
        }
        let owner = self.party(party)?.owner;
        let people = self
            .place(home)?
            .people
            .ok_or(SimError::NobodyLivesThere(home))?;
        let from = self.actor(owner)?.treasury;
        let to = self.actor(people.households)?.treasury;
        self.pay(from, to, bill, Reason::CrewPay { party })?;
        // Whoever controls their home takes its share, as of any wage.
        let share = self.place(home)?.taxes.on_wages;
        self.levy(home, to, bill, share)
    }

    /// Mans a party with people of `home`: as many as its members take,
    /// out of those not working or serving already. The first period's
    /// pay is handed over on the spot.
    pub(crate) fn muster(&mut self, party: PartyId, home: PlaceId) -> Result<(), SimError> {
        let record = self.party(party)?;
        if record.crew.is_some() {
            return Err(SimError::NothingToDo);
        }
        let count = self.crew_needed(party)?;
        if count == 0 {
            return Err(SimError::NothingToDo);
        }
        let people = self
            .place(home)?
            .people
            .ok_or(SimError::NobodyLivesThere(home))?;
        if people.free() < count {
            return Err(SimError::TooFewPeople {
                place: home,
                wanted: count,
                free: people.free(),
            });
        }
        // Pay first: if the owner cannot afford it nothing has changed.
        let bill = self.crew_bill(home, count)?;
        self.pay_crew(party, home, bill)?;
        let pay = match self.rules.pay_every {
            Some(every) => Some(self.book(every, Wake::Pay(party))?),
            None => None,
        };
        if let Some(people) = self
            .places
            .get_mut(&home)
            .and_then(|record| record.people.as_mut())
        {
            people.serving = people
                .serving
                .checked_add(count)
                .ok_or(SimError::Overflow)?;
        }
        if let Some(record) = self.parties.get_mut(&party) {
            record.crew = Some(Crew { home, count, pay });
        }
        self.emit(EventKind::CrewMustered { party, home, count });
        Ok(())
    }

    /// Sends a party's crew home at its owner's word.
    pub(crate) fn discharge(&mut self, party: PartyId) -> Result<(), SimError> {
        if self.party(party)?.crew.is_none() {
            return Err(SimError::NothingToDo);
        }
        self.release_crew(party, CrewEnd::Discharged)
    }

    /// Ends a crew's service. The people are back among their home's
    /// workers at once; the party stops where it is and holds nothing.
    fn release_crew(&mut self, party: PartyId, why: CrewEnd) -> Result<(), SimError> {
        let record = self.party(party)?;
        let Some(crew) = record.crew else {
            return Ok(());
        };
        let whereabouts = record.whereabouts;
        if let Some(wake) = crew.pay {
            self.agenda.cancel(wake);
        }
        if let Some(people) = self
            .places
            .get_mut(&crew.home)
            .and_then(|record| record.people.as_mut())
        {
            people.serving = people
                .serving
                .checked_sub(crew.count)
                .ok_or(SimError::Overflow)?;
        }
        if let Some(record) = self.parties.get_mut(&party) {
            record.crew = None;
        }
        self.emit(EventKind::CrewReleased {
            party,
            home: crew.home,
            count: crew.count,
            why,
        });
        match whereabouts {
            Whereabouts::At(place) => self.lift_hold(party, place),
            Whereabouts::Between {
                moving: Some(_), ..
            } => self.halt(party),
            Whereabouts::Between { moving: None, .. } => Ok(()),
        }
    }

    /// The crew of a thing its party lost in battle leave its service:
    /// `lost` of them dead, and gone from their home for good, the rest
    /// back among its workers. The party keeps the crews of what it has
    /// left, and the pay already handed over for the period is not
    /// returned.
    pub(crate) fn crew_falls(
        &mut self,
        party: PartyId,
        size: u64,
        lost: Share,
    ) -> Result<(), SimError> {
        if size == 0 {
            return Ok(());
        }
        let Some(crew) = self.party(party)?.crew else {
            return Ok(());
        };
        // A crew is as many as its party's members take, so the people
        // of the thing that fell are among them.
        let staying = crew.count.checked_sub(size).ok_or(SimError::Overflow)?;
        let dead = lost.of_count(size);
        let spared = size.checked_sub(dead).ok_or(SimError::Overflow)?;
        if let Some(people) = self
            .places
            .get_mut(&crew.home)
            .and_then(|record| record.people.as_mut())
        {
            people.serving = people.serving.checked_sub(size).ok_or(SimError::Overflow)?;
            people.workers = people.workers.checked_sub(dead).ok_or(SimError::Overflow)?;
        }
        if staying == 0 {
            // Nobody is left to pay.
            if let Some(wake) = crew.pay {
                self.agenda.cancel(wake);
            }
        }
        if let Some(record) = self.parties.get_mut(&party) {
            record.crew = (staying > 0).then_some(Crew {
                count: staying,
                ..crew
            });
        }
        self.emit(EventKind::CrewFell {
            party,
            home: crew.home,
            dead,
            spared,
        });
        Ok(())
    }

    /// A pay day: the crew is paid for the next period, or goes home.
    pub(crate) fn run_pay(&mut self, party: PartyId, key: WakeKey) -> Result<(), SimError> {
        let (owner, crew) = match self.parties.get(&party) {
            Some(Party {
                owner,
                crew: Some(crew),
                ..
            }) if crew.pay == Some(key) => (*owner, *crew),
            // A crew cancels its pay day when it is released, so any
            // other wake means the agenda and the crews disagree.
            _ => {
                return Err(SimError::Broken(vec![Violation::new(
                    Rule::AgendaMatchesProcesses,
                    format!("a pay day came for {party}, which was not waiting for one"),
                )]))
            }
        };
        let bill = self.crew_bill(crew.home, crew.count)?;
        let held = self.ledger.balance(self.actor(owner)?.treasury)?;
        if held < bill {
            // The wake that brought this is spent; nothing is left to
            // cancel.
            if let Some(record) = self.parties.get_mut(&party) {
                if let Some(crew) = record.crew.as_mut() {
                    crew.pay = None;
                }
            }
            return self.release_crew(party, CrewEnd::Unpaid);
        }
        self.pay_crew(party, crew.home, bill)?;
        let Some(every) = self.rules.pay_every else {
            return Ok(());
        };
        let wake = self.book(every, Wake::Pay(party))?;
        if let Some(record) = self.parties.get_mut(&party) {
            if let Some(crew) = record.crew.as_mut() {
                crew.pay = Some(wake);
            }
        }
        Ok(())
    }

    pub(crate) fn find_crew_violations(
        &self,
        out: &mut Vec<Violation>,
        waiting: &mut BTreeMap<WakeKey, Wake>,
    ) {
        let mut serving: BTreeMap<PlaceId, u128> = BTreeMap::new();
        for party in self.parties.values() {
            let Some(crew) = party.crew else {
                // A party without the people it takes is going nowhere
                // and holding nothing.
                let active = matches!(
                    party.whereabouts,
                    Whereabouts::Between {
                        moving: Some(_),
                        ..
                    }
                ) || self.is_holding(party.id);
                if active && self.crew_needed(party.id).map_or(true, |needed| needed > 0) {
                    out.push(Violation::new(
                        Rule::PartiesAreWellFormed,
                        format!("{} is moving or holding ground with no crew", party.id),
                    ));
                }
                continue;
            };
            *serving.entry(crew.home).or_default() += u128::from(crew.count);
            if let Some(wake) = crew.pay {
                waiting.insert(wake, Wake::Pay(party.id));
            }
            if crew.count == 0 || crew.pay.is_some() != self.rules.pay_every.is_some() {
                out.push(Violation::new(
                    Rule::PeopleAreAccountedFor,
                    format!(
                        "{} has an empty crew, or one whose pay day does not follow the rules",
                        party.id
                    ),
                ));
            }
        }
        for place in self.places.values() {
            let away = serving.remove(&place.id).unwrap_or(0);
            let counted = place.people.map_or(0, |people| people.serving);
            let fits = place.people.is_none_or(|people| {
                people
                    .employed
                    .checked_add(people.serving)
                    .is_some_and(|busy| busy <= people.workers)
            });
            if u128::from(counted) != away || !fits {
                out.push(Violation::new(
                    Rule::PeopleAreAccountedFor,
                    format!(
                        "{} counts {counted} of its people serving, crews raised there add up to \
                         {away}, or more are busy than live there",
                        place.id
                    ),
                ));
            }
        }
        for (home, away) in serving {
            out.push(Violation::new(
                Rule::PeopleAreAccountedFor,
                format!("{away} people serve from unknown {home}"),
            ));
        }
    }
}
