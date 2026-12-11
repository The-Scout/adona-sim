//! Stepping the world without letting it hurt the machine.
//!
//! The viewer never steps the world directly. Buttons ask for days, the
//! days wait in a queue, and each frame works through as many as fit in a
//! short burst of real time. Before every day it checks that going on is
//! safe: that the run is not past its length limit, that the world has not
//! outgrown its record limit, and that the machine still has memory to
//! spare. If not, the run stops with the reason on screen and the world as
//! it stood.
//!
//! This is what keeps a long run from freezing the window or eating the
//! computer's memory: the window gets control back several times a second
//! however much is queued, a run can be cancelled, and nothing grows
//! without something watching it.

use adona_guard::{Burst, MachineLimits, MachineWatch, Reading, Stop};
use adona_sim::World;
use serde::Deserialize;

/// How far the viewer lets a run go. Read from the `limits` block of the
/// seed file; anything the file leaves out keeps its default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct RunLimits {
    /// The last day a run may reach.
    pub days: u64,
    /// The most records of every kind the world may hold: events, lots,
    /// components, jobs and the rest.
    pub records: u64,
    /// The most rows any one list on screen shows.
    pub rows_shown: usize,
    /// What the machine itself may be asked to bear.
    pub machine: MachineLimits,
}

impl Default for RunLimits {
    fn default() -> RunLimits {
        RunLimits {
            days: 36_500,
            // Measured on the shipped seed, a record costs a little under
            // 200 bytes of memory, so this is about a gigabyte of world.
            records: 5_000_000,
            rows_shown: 200,
            machine: MachineLimits::default(),
        }
    }
}

/// Why stepping stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Halt {
    /// The run reached its last allowed day.
    Days { day: u64, limit: u64 },
    /// The world holds as many records as it is allowed.
    Records { count: u64, limit: u64 },
    /// The machine is short of memory.
    Machine(Stop),
}

impl std::fmt::Display for Halt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Halt::Days { day, limit } => write!(
                f,
                "Stopped at day {day}: the run-length limit is {limit} days. \
                 Raise limits.days in the seed file to go further."
            ),
            Halt::Records { count, limit } => write!(
                f,
                "Stopped: the world holds {count} records and the limit is {limit}. \
                 Raise limits.records in the seed file to go further."
            ),
            Halt::Machine(stop @ Stop::ProcessMemory { .. }) => write!(
                f,
                "Stopped: {stop}. Raise limits.machine.process_memory_mb in the seed \
                 file to go further."
            ),
            Halt::Machine(stop @ Stop::FreeMemory { .. }) => write!(
                f,
                "Stopped: {stop}. Close other programs, or lower \
                 limits.machine.free_memory_mb in the seed file."
            ),
        }
    }
}

/// How many records of every kind the world holds. Walks the world once,
/// so it is asked for after a burst of stepping and not every frame.
pub fn count_records(world: &World) -> u64 {
    let counts = [
        world.events().len(),
        world.lots_iter().count(),
        world.assets_iter().count(),
        world.components_iter().count(),
        world.production_jobs_iter().count(),
        world.formations_iter().count(),
        world.convoys_iter().count(),
        world.contracts_iter().count(),
        world.buy_orders_iter().count(),
    ];
    counts.iter().fold(0u64, |total, count| {
        total.saturating_add(u64::try_from(*count).unwrap_or(u64::MAX))
    })
}

/// The state of a guarded run: what has been asked for, what the world and
/// the machine looked like when last surveyed, and why it stopped if it did.
pub struct Run {
    limits: RunLimits,
    watch: MachineWatch,
    /// Days asked for and not yet stepped.
    queued: u64,
    halt: Option<Halt>,
    /// As of the last burst. A burst is a handful of days, so the limit is
    /// overshot by at most that much before it is noticed.
    records: u64,
    /// How many invariants were broken when the world last came to rest,
    /// or `None` while a run is under way. The check walks the whole world,
    /// so it is made once a run ends and never per frame.
    violations: Option<usize>,
}

impl Run {
    pub fn new(limits: RunLimits, world: &World) -> Run {
        Run {
            limits,
            watch: MachineWatch::new(limits.machine),
            queued: 0,
            halt: None,
            records: count_records(world),
            violations: Some(world.check_invariants().len()),
        }
    }

    pub fn limits(&self) -> RunLimits {
        self.limits
    }

    /// Asks for `days` more days. They are stepped over the coming frames.
    pub fn ask(&mut self, days: u64) {
        self.queued = self.queued.saturating_add(days);
        // Asking again is how a person retries after a stop; the checks
        // run afresh on the next frame.
        self.halt = None;
    }

    /// Drops whatever is still queued.
    pub fn cancel(&mut self) {
        self.queued = 0;
    }

    pub fn queued(&self) -> u64 {
        self.queued
    }

    pub fn halt(&self) -> Option<Halt> {
        self.halt
    }

    pub fn records(&self) -> u64 {
        self.records
    }

    pub fn violations(&self) -> Option<usize> {
        self.violations
    }

    /// What the machine last reported about its memory.
    pub fn memory(&mut self) -> Reading {
        self.watch.read()
    }

    /// One frame's share of the queued days. Returns how many were stepped.
    pub fn work(&mut self, world: &mut World) -> u64 {
        if self.queued == 0 {
            return 0;
        }
        let burst = Burst::start(&self.limits.machine);
        let mut stepped: u64 = 0;
        while self.queued > 0 {
            if let Err(halt) = self.may_step(world) {
                self.halt = Some(halt);
                self.queued = 0;
                break;
            }
            world.tick();
            stepped = stepped.saturating_add(1);
            self.queued = self.queued.saturating_sub(1);
            // Asked after the day, not before it, so that every frame makes
            // progress however slow a day has become.
            if burst.is_spent() {
                break;
            }
        }
        if stepped > 0 {
            self.records = count_records(world);
            self.violations = None;
        }
        if self.queued == 0 && self.violations.is_none() {
            self.violations = Some(world.check_invariants().len());
        }
        stepped
    }

    fn may_step(&mut self, world: &World) -> Result<(), Halt> {
        let day = world.today();
        if day >= self.limits.days {
            return Err(Halt::Days {
                day,
                limit: self.limits.days,
            });
        }
        if self.records >= self.limits.records {
            return Err(Halt::Records {
                count: self.records,
                limit: self.limits.records,
            });
        }
        self.watch.check().map_err(Halt::Machine)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seed;

    fn seeded_world() -> World {
        let file: seed::WorldSeedFile =
            serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/world_seed.json")))
                .unwrap();
        seed::build_world(&file).unwrap()
    }

    /// Limits that never get in the way, with a burst long enough that a
    /// test's handful of days always fits in one.
    fn roomy() -> RunLimits {
        RunLimits {
            days: u64::MAX,
            records: u64::MAX,
            rows_shown: 200,
            machine: MachineLimits {
                process_memory_mb: u64::MAX,
                free_memory_mb: 0,
                burst_millis: 60_000,
            },
        }
    }

    fn drain(run: &mut Run, world: &mut World) -> u64 {
        let mut stepped = 0;
        while run.queued() > 0 {
            stepped += run.work(world);
        }
        stepped
    }

    #[test]
    fn queued_days_are_stepped_and_the_world_is_checked_when_it_comes_to_rest() {
        let mut world = seeded_world();
        let mut run = Run::new(roomy(), &world);
        assert_eq!(run.violations(), Some(0));
        let before = run.records();

        run.ask(10);
        assert_eq!(drain(&mut run, &mut world), 10);
        assert_eq!(world.today(), 10);
        assert_eq!(run.halt(), None);
        assert_eq!(run.violations(), Some(0));
        assert!(run.records() > before, "ten days of play left records");
        assert_eq!(run.records(), count_records(&world));
    }

    #[test]
    fn a_frame_gets_control_back_even_when_much_is_queued() {
        let mut world = seeded_world();
        let limits = RunLimits {
            machine: MachineLimits {
                burst_millis: 0,
                ..roomy().machine
            },
            ..roomy()
        };
        let mut run = Run::new(limits, &world);

        // With no time budget at all a frame still steps one day, so a run
        // always moves, and it steps only one, so the window always does.
        run.ask(1_000);
        assert_eq!(run.work(&mut world), 1);
        assert_eq!(run.queued(), 999);
        assert_eq!(run.violations(), None, "not checked while under way");

        run.cancel();
        assert_eq!(run.work(&mut world), 0);
        assert_eq!(world.today(), 1);
    }

    #[test]
    fn a_run_stops_at_its_last_day_and_says_how_to_go_further() {
        let mut world = seeded_world();
        let limits = RunLimits { days: 3, ..roomy() };
        let mut run = Run::new(limits, &world);

        run.ask(10);
        assert_eq!(drain(&mut run, &mut world), 3);
        assert_eq!(world.today(), 3);
        assert_eq!(run.halt(), Some(Halt::Days { day: 3, limit: 3 }));
        assert_eq!(run.queued(), 0, "what was left of the request is dropped");
        assert_eq!(
            run.violations(),
            Some(0),
            "and the world checked where it stopped"
        );
        assert_eq!(
            run.halt().unwrap().to_string(),
            "Stopped at day 3: the run-length limit is 3 days. \
             Raise limits.days in the seed file to go further."
        );

        // Asking again does not get around it.
        run.ask(1);
        assert_eq!(drain(&mut run, &mut world), 0);
        assert_eq!(world.today(), 3);
        assert!(run.halt().is_some());
    }

    #[test]
    fn a_run_stops_when_the_world_outgrows_its_record_limit() {
        let mut world = seeded_world();
        let start = count_records(&world);
        let limits = RunLimits {
            records: start + 1,
            ..roomy()
        };
        let mut run = Run::new(limits, &world);

        // One burst is allowed to finish; the next is not started.
        run.ask(5);
        assert_eq!(run.work(&mut world), 5);
        run.ask(5);
        assert_eq!(drain(&mut run, &mut world), 0);
        assert_eq!(world.today(), 5);
        match run.halt() {
            Some(Halt::Records { count, limit }) => {
                assert_eq!(limit, start + 1);
                assert_eq!(count, count_records(&world));
            }
            other => panic!("expected the record limit to stop the run, got {other:?}"),
        }
    }

    #[test]
    fn a_run_stops_when_the_machine_is_short_of_memory() {
        let mut world = seeded_world();
        let limits = RunLimits {
            machine: MachineLimits {
                process_memory_mb: 0,
                ..roomy().machine
            },
            ..roomy()
        };
        let mut run = Run::new(limits, &world);

        run.ask(10);
        assert_eq!(drain(&mut run, &mut world), 0);
        assert_eq!(world.today(), 0, "not a single day was stepped");
        assert!(matches!(
            run.halt(),
            Some(Halt::Machine(Stop::ProcessMemory { .. }))
        ));
    }

    #[test]
    fn the_shipped_seed_states_its_limits_and_they_are_the_defaults() {
        let file: seed::WorldSeedFile =
            serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/world_seed.json")))
                .unwrap();
        assert_eq!(file.limits, RunLimits::default());
        // A file that names only some keeps the defaults for the rest.
        let partial: RunLimits = serde_json::from_str(r#"{ "days": 730 }"#).unwrap();
        assert_eq!(
            partial,
            RunLimits {
                days: 730,
                ..RunLimits::default()
            }
        );
    }
}
