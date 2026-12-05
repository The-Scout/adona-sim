//! Simulation time.
//!
//! Time is a whole number of seconds since the scenario's clock started.
//! Seconds, not days, because the order in which a relief column and an
//! assault arrive has to be decidable; whole numbers, not floats, because the
//! same history must come out on every machine.
//!
//! How long a day or a year is belongs to the scenario, so it lives in a
//! [`Calendar`] supplied as data rather than in constants here.

use crate::SimError;
use serde::{Deserialize, Serialize};

/// An instant: seconds since the scenario clock started.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct SimTime(pub u64);

/// A length of time in seconds.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Span(pub u64);

impl SimTime {
    pub const START: SimTime = SimTime(0);

    pub fn seconds(self) -> u64 {
        self.0
    }

    /// The instant `span` after this one.
    pub fn after(self, span: Span) -> Result<SimTime, SimError> {
        self.0
            .checked_add(span.0)
            .map(SimTime)
            .ok_or(SimError::Overflow)
    }

    /// Time elapsed since `earlier`; zero if `earlier` is in the future.
    pub fn since(self, earlier: SimTime) -> Span {
        Span(self.0.saturating_sub(earlier.0))
    }
}

impl Span {
    pub const ZERO: Span = Span(0);

    pub fn seconds(self) -> u64 {
        self.0
    }

    pub fn is_zero(self) -> bool {
        self.0 == 0
    }

    pub fn times(self, count: u64) -> Result<Span, SimError> {
        self.0
            .checked_mul(count)
            .map(Span)
            .ok_or(SimError::Overflow)
    }
}

impl std::fmt::Display for SimTime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "t+{}s", self.0)
    }
}

/// The scenario's own day and year lengths.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Calendar {
    seconds_per_day: u64,
    days_per_year: u64,
}

/// An instant broken into calendar parts, all counted from zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Date {
    pub year: u64,
    pub day_of_year: u64,
    pub second_of_day: u64,
}

impl Calendar {
    pub fn new(seconds_per_day: u64, days_per_year: u64) -> Result<Calendar, SimError> {
        if seconds_per_day == 0 || days_per_year == 0 {
            return Err(SimError::InvalidDefinition(
                "a calendar needs non-zero day and year lengths",
            ));
        }
        // A year must be expressible in seconds, or `years` below could
        // never succeed for this calendar.
        seconds_per_day
            .checked_mul(days_per_year)
            .ok_or(SimError::Overflow)?;
        Ok(Calendar {
            seconds_per_day,
            days_per_year,
        })
    }

    pub fn seconds_per_day(&self) -> u64 {
        self.seconds_per_day
    }

    pub fn days_per_year(&self) -> u64 {
        self.days_per_year
    }

    pub fn days(&self, count: u64) -> Result<Span, SimError> {
        Span(self.seconds_per_day).times(count)
    }

    pub fn years(&self, count: u64) -> Result<Span, SimError> {
        self.days(self.days_per_year)?.times(count)
    }

    /// Whole days elapsed at `time`.
    pub fn day_number(&self, time: SimTime) -> u64 {
        // `seconds_per_day` is non-zero by construction.
        time.0 / self.seconds_per_day
    }

    pub fn date(&self, time: SimTime) -> Date {
        let day = self.day_number(time);
        Date {
            year: day / self.days_per_year,
            day_of_year: day % self.days_per_year,
            second_of_day: time.0 % self.seconds_per_day,
        }
    }
}
