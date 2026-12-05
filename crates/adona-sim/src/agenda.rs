//! The agenda: what is due to happen, in order.
//!
//! Nothing in the simulation loops over the whole world every day. Each
//! process that is waiting on time books one wake for the moment it next has
//! something to do, and advancing the clock means taking wakes off the front
//! of the agenda in order. A quiet world costs nothing to fast-forward, and
//! a busy one costs in proportion to what actually happens.
//!
//! Wakes at the same instant run in the order they were booked. A process
//! that changes its plans cancels its wake and books another, so the agenda
//! never carries a wake nobody is waiting for.

use crate::time::SimTime;
use crate::SimError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Identifies one booked wake. The sequence number breaks ties between wakes
/// due at the same instant and makes every key unique for the life of the
/// world.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct WakeKey {
    pub at: SimTime,
    pub seq: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(bound(serialize = "W: Serialize", deserialize = "W: Deserialize<'de>"))]
pub struct Agenda<W> {
    #[serde(with = "crate::pairs")]
    booked: BTreeMap<WakeKey, W>,
    next_seq: u64,
}

impl<W> Default for Agenda<W> {
    fn default() -> Self {
        Agenda {
            booked: BTreeMap::new(),
            next_seq: 0,
        }
    }
}

impl<W> Agenda<W> {
    pub fn book(&mut self, at: SimTime, wake: W) -> Result<WakeKey, SimError> {
        let key = WakeKey {
            at,
            seq: self.next_seq,
        };
        self.next_seq = self.next_seq.checked_add(1).ok_or(SimError::Overflow)?;
        self.booked.insert(key, wake);
        Ok(key)
    }

    /// Removes a booked wake. Returns `None` if it already ran or was never
    /// booked.
    pub fn cancel(&mut self, key: WakeKey) -> Option<W> {
        self.booked.remove(&key)
    }

    /// Takes the earliest wake if it is due at or before `until`.
    pub fn take_due(&mut self, until: SimTime) -> Option<(WakeKey, W)> {
        let first = self.booked.first_entry()?;
        if first.key().at > until {
            return None;
        }
        Some(first.remove_entry())
    }

    pub fn get(&self, key: WakeKey) -> Option<&W> {
        self.booked.get(&key)
    }

    /// When the next wake is due, if any is booked.
    pub fn next_at(&self) -> Option<SimTime> {
        self.booked.keys().next().map(|key| key.at)
    }

    pub fn iter(&self) -> impl Iterator<Item = (WakeKey, &W)> {
        self.booked.iter().map(|(key, wake)| (*key, wake))
    }

    pub fn len(&self) -> usize {
        self.booked.len()
    }

    pub fn is_empty(&self) -> bool {
        self.booked.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wakes_come_out_in_time_order_then_booking_order() {
        let mut agenda = Agenda::default();
        agenda.book(SimTime(50), "late").unwrap();
        agenda.book(SimTime(10), "first at ten").unwrap();
        agenda.book(SimTime(10), "second at ten").unwrap();

        let mut order = Vec::new();
        while let Some((_, wake)) = agenda.take_due(SimTime(100)) {
            order.push(wake);
        }
        assert_eq!(order, ["first at ten", "second at ten", "late"]);
    }

    #[test]
    fn a_wake_is_not_taken_before_it_is_due() {
        let mut agenda = Agenda::default();
        agenda.book(SimTime(10), ()).unwrap();
        assert!(agenda.take_due(SimTime(9)).is_none());
        assert!(agenda.take_due(SimTime(10)).is_some());
        assert!(agenda.is_empty());
    }

    #[test]
    fn a_cancelled_wake_never_runs() {
        let mut agenda = Agenda::default();
        let key = agenda.book(SimTime(10), "cancelled").unwrap();
        agenda.book(SimTime(20), "kept").unwrap();
        assert_eq!(agenda.cancel(key), Some("cancelled"));
        assert_eq!(agenda.cancel(key), None);
        assert_eq!(
            agenda.take_due(SimTime(100)).map(|(_, wake)| wake),
            Some("kept")
        );
    }
}
