//! Running a scenario with nobody watching.
//!
//! This is the plainest possible host for the simulation: it builds a
//! world from a scenario, lets time pass, and prints a report every so
//! often. There is no window and nothing to click. It is how a scenario
//! is tried out, how a long run is left going, and the shape any other
//! host follows.
//!
//! It keeps three promises to whoever owns the machine:
//!
//! - **It cannot run away.** A run is refused if it asks for more days
//!   than the run limits allow, and stopped if it takes more real time
//!   than they allow, if the program's memory or the machine's free
//!   memory passes the limits in [`adona_guard`], or if the world reaches
//!   one of its own limits. Stopping only ever ends the run early: what
//!   happened up to then is what would have happened anyway.
//! - **It keeps nothing.** Events are added up as they go by and dropped.
//!   Memory use does not grow with the length of the run.
//! - **It writes nothing to disk.** The scenario is read, and everything
//!   else goes to whatever the caller gave it to print on.

use adona_guard::{Burst, MachineLimits, MachineWatch};
use adona_sim::contracts::Outcome;
use adona_sim::crews::CrewEnd;
use adona_sim::events::{Ending, Event, EventKind, EventSink, Reason};
use adona_sim::ids::{ActorId, CommodityId};
use adona_sim::limits::Resource;
use adona_sim::market::Ware;
use adona_sim::time::SimTime;
use adona_sim::{Scenario, SimError, World};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};
use std::time::Instant;

/// What one run may ask of the machine. Plain data: a settings file
/// names the ones it wants to change and the rest keep their defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RunLimits {
    /// The most simulated days one run may cover.
    pub days: u64,
    /// The most real time one run may take, in seconds.
    pub seconds: u64,
    /// The largest scenario file that will be read, in bytes.
    pub scenario_bytes: u64,
    pub machine: MachineLimits,
}

impl Default for RunLimits {
    fn default() -> RunLimits {
        RunLimits {
            // A century.
            days: 36_500,
            seconds: 600,
            scenario_bytes: 64 * 1024 * 1024,
            machine: MachineLimits::default(),
        }
    }
}

/// What to run and how to report it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    /// How many simulated days to run.
    pub days: u64,
    /// How many simulated days pass between reports.
    pub report_every: u64,
    pub limits: RunLimits,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            days: 360,
            report_every: 90,
            limits: RunLimits::default(),
        }
    }
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ended {
    /// It ran for as long as it was asked to.
    Finished,
    /// It was stopped early, or never started. The message says why and
    /// has already been printed.
    Stopped(String),
}

/// What went on between two reports, added up as the events go by. The
/// events themselves are not kept.
#[derive(Debug, Default)]
struct Tally {
    purchases: i128,
    wages: i128,
    taxes: i128,
    trades: u64,
    /// Units and money traded, by what was traded.
    traded: BTreeMap<Ware, (u128, i128)>,
    runs: u64,
    made: u128,
    /// Units a people needed and did not have, by what it was.
    short: BTreeMap<CommodityId, u128>,
    idle: u64,
    ground_emptied: u64,
    /// Journeys that reached where they were going.
    arrivals: u64,
    /// Times a round found no way to its next stop.
    blocked: u64,
    /// Places that passed from one controller to another, or to a first.
    taken: u64,
    /// Parties a marshal sent from one place to another.
    columns: u64,
    /// Fights that began over a place.
    battles: u64,
    /// Times an actor was made hostile by its temper.
    provoked: u64,
    /// Offers of work made.
    offered: u64,
    /// Offers of work taken up.
    signed: u64,
    /// Contracts that ended with the work done.
    met: u64,
    /// Contracts that ended with the contractor losing its bond.
    failed: u64,
    /// Money paid for contracted work, advances included.
    contract_pay: i128,
    /// Crews that went home because their party's owner could not pay.
    unpaid: u64,
    /// Times a party found too little of what it uses on a supply day.
    unsupplied: u64,
    /// Things destroyed in battle.
    fallen: u64,
    /// People who died with them.
    dead: u64,
    /// Objects and piles taken from enemies on ground their taker
    /// controls.
    seized: u64,
    /// People added to places whose people wanted for nothing.
    grown: u64,
    /// People lost from places whose people went short.
    starved: u64,
}

impl EventSink for Tally {
    fn event(&mut self, event: Event) {
        // Sums are kept in 128 bits, which no run could fill.
        match event.kind {
            EventKind::MoneyMoved { amount, reason, .. } => {
                let amount = i128::from(amount.0);
                match reason {
                    Reason::Purchase { .. } => self.purchases += amount,
                    Reason::Wages { .. } | Reason::CrewPay { .. } => self.wages += amount,
                    Reason::Tax { .. } => self.taxes += amount,
                    Reason::ContractAdvance { .. } | Reason::ContractPay { .. } => {
                        self.contract_pay += amount;
                    }
                    Reason::Payment
                    | Reason::BidHeld { .. }
                    | Reason::BidReleased { .. }
                    | Reason::ContractHeld { .. }
                    | Reason::ContractReleased { .. }
                    | Reason::ContractForfeit { .. } => {}
                }
            }
            EventKind::Traded {
                ware,
                quantity,
                price,
                ..
            } => {
                self.trades = self.trades.saturating_add(1);
                let entry = self.traded.entry(ware).or_default();
                entry.0 += u128::from(quantity);
                entry.1 += i128::from(price.0) * i128::from(quantity);
            }
            EventKind::Made { quantity, .. } => {
                self.runs = self.runs.saturating_add(1);
                self.made += u128::from(quantity);
            }
            EventKind::WentShort {
                commodity,
                wanted,
                got,
                ..
            } => {
                *self.short.entry(commodity).or_default() += u128::from(wanted.saturating_sub(got));
            }
            EventKind::WorksIdle { .. } => self.idle = self.idle.saturating_add(1),
            EventKind::DepositExhausted { .. } => {
                self.ground_emptied = self.ground_emptied.saturating_add(1);
            }
            EventKind::PartyArrived { .. } => self.arrivals = self.arrivals.saturating_add(1),
            EventKind::RoundBlocked { .. } => self.blocked = self.blocked.saturating_add(1),
            EventKind::PlaceTaken { .. } => self.taken = self.taken.saturating_add(1),
            EventKind::ColumnSent { .. } => self.columns = self.columns.saturating_add(1),
            EventKind::BattleBegun { .. } => self.battles = self.battles.saturating_add(1),
            EventKind::Provoked { .. } => self.provoked = self.provoked.saturating_add(1),
            EventKind::ContractOffered { .. } => self.offered = self.offered.saturating_add(1),
            EventKind::ContractSigned { .. } => self.signed = self.signed.saturating_add(1),
            EventKind::ContractEnded { how, .. } => match how {
                Outcome::Met => self.met = self.met.saturating_add(1),
                Outcome::Unmet | Outcome::Abandoned | Outcome::Lost => {
                    self.failed = self.failed.saturating_add(1);
                }
                Outcome::Retracted | Outcome::Lapsed | Outcome::Void => {}
            },
            EventKind::PartyOutOfSupply { .. } => {
                self.unsupplied = self.unsupplied.saturating_add(1);
            }
            EventKind::ThingRetired {
                cause: Ending::Fell { .. },
                ..
            } => self.fallen = self.fallen.saturating_add(1),
            EventKind::CrewFell { dead, .. } => self.dead = self.dead.saturating_add(dead),
            EventKind::Seized { things, .. } => {
                self.seized = self.seized.saturating_add(things);
            }
            EventKind::PeopleChanged { was, now, .. } => {
                self.grown = self.grown.saturating_add(now.saturating_sub(was));
                self.starved = self.starved.saturating_add(was.saturating_sub(now));
            }
            EventKind::CrewReleased {
                why: CrewEnd::Unpaid,
                ..
            } => self.unpaid = self.unpaid.saturating_add(1),
            _ => {}
        }
    }
}

/// A whole number with its thousands set apart, for reading.
fn grouped(number: i128) -> String {
    let digits = number.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    if number < 0 {
        out.push('-');
    }
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn ware_name(world: &World, ware: Ware) -> String {
    match ware {
        Ware::Goods(commodity) => world
            .catalog()
            .commodity(commodity)
            .map_or_else(|_| commodity.to_string(), |found| found.spec.name.clone()),
        Ware::Object(design) => world
            .catalog()
            .design(design)
            .map_or_else(|_| design.to_string(), |found| found.spec.name.clone()),
    }
}

fn date(world: &World) -> String {
    let now = world.now();
    let date = world.calendar().date(now);
    format!(
        "After {} days (year {}, day {})",
        grouped(i128::from(world.calendar().day_number(now))),
        date.year + 1,
        date.day_of_year + 1
    )
}

/// Prints where the world stands and what the tally saw since the last
/// report.
fn report(world: &World, tally: &Tally, out: &mut dyn Write) -> io::Result<()> {
    writeln!(out)?;
    writeln!(out, "{}", date(world))?;

    writeln!(
        out,
        "  Since the last report: {} spent on goods in {} trades, {} paid in wages, {} taken in tax.",
        grouped(tally.purchases),
        grouped(i128::from(tally.trades)),
        grouped(tally.wages),
        grouped(tally.taxes),
    )?;
    writeln!(
        out,
        "  Works finished {} runs and made {} units.",
        grouped(i128::from(tally.runs)),
        grouped(i128::try_from(tally.made).unwrap_or(i128::MAX)),
    )?;
    for (ware, (units, money)) in &tally.traded {
        let units = i128::try_from(*units).unwrap_or(i128::MAX);
        // An entry is only made by a trade, which is of at least one
        // unit; the guard is against dividing by nothing all the same.
        let each = money.checked_div(units).unwrap_or(0);
        writeln!(
            out,
            "    {}: {} traded, at about {} each",
            ware_name(world, *ware),
            grouped(units),
            grouped(each),
        )?;
    }
    if tally.short.is_empty() {
        writeln!(out, "  Nobody went short of anything.")?;
    }
    for (commodity, units) in &tally.short {
        writeln!(
            out,
            "  People went short of {} units of {}.",
            grouped(i128::try_from(*units).unwrap_or(i128::MAX)),
            ware_name(world, Ware::Goods(*commodity)),
        )?;
    }
    if tally.idle > 0 {
        writeln!(
            out,
            "  Stewards reported works standing idle {} times.",
            grouped(i128::from(tally.idle))
        )?;
    }
    if tally.arrivals > 0 {
        writeln!(
            out,
            "  Parties on the road finished {} journeys.",
            grouped(i128::from(tally.arrivals))
        )?;
    }
    if tally.blocked > 0 {
        writeln!(
            out,
            "  Rounds found no way to their next stop {} times.",
            grouped(i128::from(tally.blocked))
        )?;
    }
    if tally.columns > 0 {
        writeln!(
            out,
            "  Marshals sent {} parties to guard or to take a place.",
            grouped(i128::from(tally.columns))
        )?;
    }
    if tally.battles > 0 {
        writeln!(
            out,
            "  {} battles began.",
            grouped(i128::from(tally.battles))
        )?;
    }
    if tally.provoked > 0 {
        writeln!(
            out,
            "  {} times an actor that had been keeping the peace was provoked.",
            grouped(i128::from(tally.provoked))
        )?;
    }
    if tally.offered > 0 || tally.signed > 0 || tally.met > 0 || tally.failed > 0 {
        writeln!(
            out,
            "  {} offers of work were made and {} taken up; {} contracts were met and {} \
             failed; {} was paid for contracted work.",
            grouped(i128::from(tally.offered)),
            grouped(i128::from(tally.signed)),
            grouped(i128::from(tally.met)),
            grouped(i128::from(tally.failed)),
            grouped(tally.contract_pay),
        )?;
    }
    if tally.taken > 0 {
        writeln!(
            out,
            "  {} places changed hands.",
            grouped(i128::from(tally.taken))
        )?;
    }
    if tally.unpaid > 0 {
        writeln!(
            out,
            "  {} crews went home unpaid.",
            grouped(i128::from(tally.unpaid))
        )?;
    }
    if tally.unsupplied > 0 {
        writeln!(
            out,
            "  Parties ran out of supply {} times.",
            grouped(i128::from(tally.unsupplied))
        )?;
    }
    if tally.fallen > 0 {
        writeln!(
            out,
            "  {} things were destroyed in battle, and {} of their crews died with them.",
            grouped(i128::from(tally.fallen)),
            grouped(i128::from(tally.dead))
        )?;
    }
    if tally.seized > 0 {
        writeln!(
            out,
            "  {} lots of works and goods were seized from enemies.",
            grouped(i128::from(tally.seized))
        )?;
    }
    // Each war once, whichever side is hostile. Counted for the report
    // only, and bounded by the world's limit on hostilities.
    let wars: BTreeSet<(ActorId, ActorId)> = world
        .hostilities()
        .map(|(a, b)| (a.min(b), a.max(b)))
        .collect();
    if !wars.is_empty() {
        writeln!(
            out,
            "  {} pairs of actors are at war. {} parties are holding ground, {} places are being fought over and {} are being taken.",
            grouped(i128::try_from(wars.len()).unwrap_or(i128::MAX)),
            grouped(i128::try_from(world.holds().len()).unwrap_or(i128::MAX)),
            grouped(i128::try_from(world.battles().len()).unwrap_or(i128::MAX)),
            grouped(i128::try_from(world.claims().len()).unwrap_or(i128::MAX)),
        )?;
    }
    if tally.ground_emptied > 0 {
        writeln!(
            out,
            "  {} deposits were dug out.",
            grouped(i128::from(tally.ground_emptied))
        )?;
    }

    // Who holds what, from one pass over the places and one over the
    // actors.
    let mut holdings: BTreeMap<ActorId, u64> = BTreeMap::new();
    let mut unheld: u64 = 0;
    let mut living: u128 = 0;
    for place in world.places() {
        if let Some(people) = place.people {
            living = living.saturating_add(u128::from(people.workers));
        }
        match place.controller {
            Some(holder) => {
                let count = holdings.entry(holder).or_default();
                *count = count.saturating_add(1);
            }
            None => unheld = unheld.saturating_add(1),
        }
    }
    if tally.grown > 0 || tally.starved > 0 {
        writeln!(
            out,
            "  {} people in all: {} more in places that wanted for nothing, {} fewer in places that went short.",
            grouped(i128::try_from(living).unwrap_or(i128::MAX)),
            grouped(i128::from(tally.grown)),
            grouped(i128::from(tally.starved)),
        )?;
    } else if living > 0 {
        writeln!(
            out,
            "  {} people in all.",
            grouped(i128::try_from(living).unwrap_or(i128::MAX))
        )?;
    }
    let (mut others, mut others_money) = (0u64, 0i128);
    writeln!(out, "  Who holds the ground:")?;
    for actor in world.actors() {
        let funds = world.funds(actor.id).map_or(0, |money| i128::from(money.0));
        let aside = world.held(actor.id).map_or(0, |money| i128::from(money.0));
        match holdings.get(&actor.id) {
            Some(places) => writeln!(
                out,
                "    {:<28} {:>4} places   {:>16} in the treasury",
                actor.name,
                places,
                grouped(funds + aside),
            )?,
            None => {
                others = others.saturating_add(1);
                others_money += funds + aside;
            }
        }
    }
    writeln!(out, "    {:<28} {unheld:>4} places", "(nobody)")?;
    writeln!(
        out,
        "  Everyone else: {} actors with {} between them.",
        grouped(i128::from(others)),
        grouped(others_money),
    )?;
    writeln!(
        out,
        "  The world holds {} things, {} jobs running, {} offers and bids, {} stewards, {} rounds.",
        grouped(i128::from(world.count(Resource::Things))),
        grouped(i128::from(world.count(Resource::Jobs))),
        grouped(i128::from(world.count(Resource::Orders))),
        grouped(i128::from(world.count(Resource::Stewards))),
        grouped(i128::from(world.count(Resource::Rounds))),
    )
}

/// Advances the world to `until`, carrying on through the core's budget
/// of work per call, which exists to hand control back and is not a
/// reason to stop.
fn advance(world: &mut World, until: SimTime, tally: &mut Tally) -> Result<u64, SimError> {
    let mut ran: u64 = 0;
    loop {
        match world.advance(until, tally) {
            Ok(wakes) => return Ok(ran.saturating_add(wakes)),
            Err(SimError::LimitReached {
                what: Resource::WakesPerAdvance,
                count,
                ..
            }) => ran = ran.saturating_add(count),
            Err(other) => return Err(other),
        }
    }
}

fn stopped(out: &mut dyn Write, why: String) -> io::Result<Ended> {
    writeln!(out)?;
    writeln!(out, "Stopped: {why}")?;
    Ok(Ended::Stopped(why))
}

/// Builds the scenario in `text` and runs it, printing to `out`.
///
/// The only error returned is a failure to print. Everything else that
/// can go wrong is a reason to stop, which is printed and returned as
/// [`Ended::Stopped`].
pub fn run(text: &str, settings: &Settings, out: &mut dyn Write) -> io::Result<Ended> {
    let limits = settings.limits;
    if settings.days > limits.days {
        let why = format!(
            "{} days were asked for and the limit for one run is {}. Nothing was run; \
             ask for fewer days or raise the limit.",
            grouped(i128::from(settings.days)),
            grouped(i128::from(limits.days)),
        );
        return stopped(out, why);
    }
    if settings.report_every == 0 {
        return stopped(out, "the days between reports must be at least one".into());
    }
    let built = Scenario::from_json(text).and_then(|scenario| scenario.build());
    let mut world = match built {
        Ok(world) => world,
        Err(error) => return stopped(out, error.to_string()),
    };
    // What building the world produced is not part of the run's story.
    world.take_events();

    writeln!(
        out,
        "The world begins with {} places joined by {} routes, {} actors and {} things.",
        grouped(i128::from(world.count(Resource::Places))),
        grouped(i128::from(world.count(Resource::Routes))),
        grouped(i128::from(world.count(Resource::Actors))),
        grouped(i128::from(world.count(Resource::Things))),
    )?;
    for currency in world.ledger().currencies() {
        writeln!(
            out,
            "There are {} {} in it, and there always will be.",
            grouped(i128::from(currency.issued.0)),
            currency.key,
        )?;
    }

    let started = Instant::now();
    let mut watch = MachineWatch::new(limits.machine);
    let mut burst = Burst::start(&limits.machine);
    let mut tally = Tally::default();
    let mut wakes: u64 = 0;
    let seconds_per_day = world.calendar().seconds_per_day();
    let begins = world.calendar().day_number(world.now());
    let mut halted: Option<String> = None;
    let mut reported_at: u64 = 0;
    for day in 1..=settings.days {
        let until = begins
            .checked_add(day)
            .and_then(|number| number.checked_mul(seconds_per_day));
        let Some(until) = until else {
            halted = Some("the calendar ran out of numbers".into());
            break;
        };
        match advance(&mut world, SimTime(until), &mut tally) {
            Ok(ran) => wakes = wakes.saturating_add(ran),
            Err(error) => {
                halted = Some(error.to_string());
                break;
            }
        }
        if day % settings.report_every == 0 {
            report(&world, &tally, out)?;
            tally = Tally::default();
            reported_at = day;
        }
        // The machine is looked at between days, once per burst of work
        // and not once per day: asking is not free.
        if burst.is_spent() {
            if let Err(stop) = watch.check() {
                halted = Some(format!(
                    "{stop}. The run ended early to keep this computer safe."
                ));
                break;
            }
            let taken = started.elapsed().as_secs();
            if taken >= limits.seconds {
                halted = Some(format!(
                    "the run has taken {taken} seconds and its limit is {}. Ask for fewer \
                     days or raise the limit to go further.",
                    limits.seconds
                ));
                break;
            }
            burst = Burst::start(&limits.machine);
        }
    }

    let days_run = world
        .calendar()
        .day_number(world.now())
        .saturating_sub(begins);
    if days_run > reported_at {
        report(&world, &tally, out)?;
    }
    writeln!(out)?;
    match world.check() {
        Ok(()) => writeln!(
            out,
            "The books balance: every thing has one owner and one place, and no money was \
             made or lost."
        )?,
        Err(violations) => {
            for violation in violations.iter().take(20) {
                writeln!(out, "  {violation:?}")?;
            }
            let why = format!(
                "the world failed its own check in {} ways. This is a fault in the \
                 simulation, not in the scenario.",
                violations.len()
            );
            return stopped(out, why);
        }
    }
    writeln!(
        out,
        "Ran {} days in {:.1} seconds of real time, doing {} pieces of work.",
        grouped(i128::from(days_run)),
        started.elapsed().as_secs_f64(),
        grouped(i128::from(wakes)),
    )?;
    match halted {
        Some(why) => stopped(out, why),
        None => Ok(Ended::Finished),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Compiled in, so the tests read nothing from disk.
    const THREE_LEAGUES: &str = include_str!("../../../scenarios/three_leagues.json");

    fn run_with(settings: Settings) -> (Ended, String) {
        let mut printed: Vec<u8> = Vec::new();
        let ended = run(THREE_LEAGUES, &settings, &mut printed).expect("printing to memory");
        (ended, String::from_utf8(printed).expect("plain text"))
    }

    #[test]
    fn a_run_reports_and_finishes() {
        let settings = Settings {
            days: 100,
            report_every: 40,
            ..Settings::default()
        };
        let (ended, printed) = run_with(settings);
        assert_eq!(ended, Ended::Finished, "{printed}");
        // Reports at days 40 and 80 and a last one for the 20 left over.
        for day in ["After 40 days", "After 80 days", "After 100 days"] {
            assert!(printed.contains(day), "{printed}");
        }
        assert!(!printed.contains("After 120 days"));
        for told in [
            "Northern League",
            "Bread:",
            "The books balance",
            "Ran 100 days",
            "and there always will be",
        ] {
            assert!(printed.contains(told), "missing {told:?} in:\n{printed}");
        }
        assert!(!printed.contains("Stopped"));
    }

    #[test]
    fn the_same_run_prints_the_same_story() {
        let settings = Settings {
            days: 60,
            report_every: 30,
            ..Settings::default()
        };
        // Everything but the line that says how long it took.
        let story = |printed: String| -> Vec<String> {
            printed
                .lines()
                .filter(|line| !line.starts_with("Ran "))
                .map(str::to_string)
                .collect()
        };
        assert_eq!(story(run_with(settings).1), story(run_with(settings).1));
    }

    #[test]
    fn a_run_longer_than_the_limit_is_refused_before_it_starts() {
        let settings = Settings {
            days: 400,
            limits: RunLimits {
                days: 365,
                ..RunLimits::default()
            },
            ..Settings::default()
        };
        let (ended, printed) = run_with(settings);
        assert!(matches!(ended, Ended::Stopped(_)));
        assert!(printed.contains("Nothing was run"));
        assert!(!printed.contains("The world begins"));
    }

    #[test]
    fn the_guard_ends_a_run_early_and_says_why() {
        // No memory allowed and no time between looks at the machine, so
        // the first look stops the run.
        let machine = MachineLimits {
            process_memory_mb: 0,
            burst_millis: 0,
            ..MachineLimits::default()
        };
        let settings = Settings {
            days: 50,
            limits: RunLimits {
                machine,
                ..RunLimits::default()
            },
            ..Settings::default()
        };
        let (ended, printed) = run_with(settings);
        let Ended::Stopped(why) = ended else {
            panic!("the run was not stopped:\n{printed}");
        };
        assert!(why.contains("memory"), "{why}");
        // It stopped after one day, reported what there was, and the
        // world it stopped in is sound.
        assert!(printed.contains("After 1 days"), "{printed}");
        assert!(printed.contains("The books balance"));
        assert!(printed.contains("Ran 1 days"));
    }

    #[test]
    fn a_run_out_of_real_time_ends_early() {
        let machine = MachineLimits {
            burst_millis: 0,
            ..MachineLimits::default()
        };
        let settings = Settings {
            days: 50,
            limits: RunLimits {
                seconds: 0,
                machine,
                ..RunLimits::default()
            },
            ..Settings::default()
        };
        let (ended, printed) = run_with(settings);
        assert!(matches!(&ended, Ended::Stopped(why) if why.contains("seconds")));
        assert!(printed.contains("Ran 1 days"), "{printed}");
    }

    #[test]
    fn a_world_at_its_own_limit_stops_the_run_cleanly() {
        // Room for the things the scenario starts with and almost nothing
        // made after.
        let tight = THREE_LEAGUES.replacen(
            "\"currencies\"",
            "\"limits\": { \"things\": 75 },\n  \"currencies\"",
            1,
        );
        let mut printed: Vec<u8> = Vec::new();
        let ended = run(&tight, &Settings::default(), &mut printed).unwrap();
        let printed = String::from_utf8(printed).unwrap();
        let Ended::Stopped(why) = ended else {
            panic!("the run was not stopped:\n{printed}");
        };
        assert!(why.contains("safety limit"), "{why}");
        assert!(printed.contains("The books balance"), "{printed}");
    }

    #[test]
    fn a_scenario_that_does_not_build_is_explained() {
        let mut printed: Vec<u8> = Vec::new();
        let ended = run("{ \"seed\": 1 }", &Settings::default(), &mut printed).unwrap();
        assert!(matches!(ended, Ended::Stopped(_)));
        assert!(String::from_utf8(printed)
            .unwrap()
            .contains("could not be read"));
    }

    #[test]
    fn numbers_are_grouped_for_reading() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1_000), "1,000");
        assert_eq!(grouped(-1_234_567), "-1,234,567");
    }
}
