//! A guard for whatever program runs a simulation.
//!
//! The simulation core limits itself in ways that are the same on every
//! machine: how many records, how much work per call. Those limits cannot
//! see the machine. This crate can. It gives a host two things:
//!
//! - a [`MachineWatch`], which reads how much memory the program is using
//!   and how much the whole machine has left, and says stop before either
//!   runs out;
//! - a [`Burst`], a budget of real time for one stretch of work, so a
//!   window stays responsive and a long run can always be interrupted.
//!
//! It belongs to the host and not to the core on purpose. Memory and
//! clocks differ from machine to machine and run to run, and a simulation
//! that consulted them could not be replayed. A host that stops stepping
//! because of them changes only how far the run got, never what happened
//! in it.
//!
//! Reading memory means asking the operating system. Nothing here writes
//! to disk.

use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

const BYTES_PER_MB: u64 = 1024 * 1024;

/// What the machine may be asked to bear. Plain data: a settings file names
/// the ones it wants to change and the rest keep their defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MachineLimits {
    /// The most memory, in megabytes, this program may use.
    pub process_memory_mb: u64,
    /// The least memory, in megabytes, that must stay free on the machine
    /// as a whole, whoever is using the rest.
    pub free_memory_mb: u64,
    /// The longest, in milliseconds, one burst of work may run before the
    /// program gets control back.
    pub burst_millis: u64,
}

impl Default for MachineLimits {
    fn default() -> MachineLimits {
        MachineLimits {
            process_memory_mb: 4_096,
            free_memory_mb: 1_024,
            burst_millis: 200,
        }
    }
}

/// What the machine reported when asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Reading {
    /// Memory this program holds.
    pub process_bytes: u64,
    /// Memory the machine could still hand out.
    pub free_bytes: u64,
    /// Memory the machine has in all. Zero where the system would not say,
    /// in which case the other two mean nothing.
    pub total_bytes: u64,
}

impl Reading {
    /// Whether the machine answered. Where it does not, a watch cannot
    /// judge and lets the run go on: the core's own limits still apply.
    pub fn is_known(&self) -> bool {
        self.total_bytes > 0
    }

    pub fn process_mb(&self) -> u64 {
        self.process_bytes / BYTES_PER_MB
    }

    pub fn free_mb(&self) -> u64 {
        self.free_bytes / BYTES_PER_MB
    }
}

/// Why a watch said stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// This program is using more memory than it is allowed.
    ProcessMemory { used_mb: u64, limit_mb: u64 },
    /// The machine as a whole is running short of memory.
    FreeMemory { free_mb: u64, floor_mb: u64 },
}

impl std::fmt::Display for Stop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Stop::ProcessMemory { used_mb, limit_mb } => write!(
                f,
                "this program is using {used_mb} MB of memory and its limit is {limit_mb} MB"
            ),
            Stop::FreeMemory { free_mb, floor_mb } => write!(
                f,
                "only {free_mb} MB of memory is free on this computer and at least \
                 {floor_mb} MB must stay free"
            ),
        }
    }
}

impl std::error::Error for Stop {}

/// Decides whether a reading is within the limits. Separate from taking the
/// reading so the decision can be relied on without a machine in the state
/// being asked about.
pub fn judge(limits: &MachineLimits, reading: &Reading) -> Result<(), Stop> {
    if !reading.is_known() {
        return Ok(());
    }
    let used_mb = reading.process_mb();
    if used_mb > limits.process_memory_mb {
        return Err(Stop::ProcessMemory {
            used_mb,
            limit_mb: limits.process_memory_mb,
        });
    }
    let free_mb = reading.free_mb();
    if free_mb < limits.free_memory_mb {
        return Err(Stop::FreeMemory {
            free_mb,
            floor_mb: limits.free_memory_mb,
        });
    }
    Ok(())
}

/// How long a reading is trusted before the system is asked again. Memory
/// does not move fast enough at simulation speeds for a shorter interval to
/// catch anything a longer one misses, and asking is not free.
const TRUST_READING_FOR: Duration = Duration::from_millis(100);

/// Watches the machine's memory for a host.
pub struct MachineWatch {
    limits: MachineLimits,
    system: System,
    /// This process, if the system will identify it.
    me: Option<Pid>,
    last: Option<(Instant, Reading)>,
}

impl MachineWatch {
    pub fn new(limits: MachineLimits) -> MachineWatch {
        MachineWatch {
            limits,
            // `new` gathers nothing yet; each reading asks only for memory.
            system: System::new(),
            me: sysinfo::get_current_pid().ok(),
            last: None,
        }
    }

    pub fn limits(&self) -> MachineLimits {
        self.limits
    }

    /// The current reading, asking the system only if the last answer has
    /// gone stale.
    pub fn read(&mut self) -> Reading {
        if let Some((taken, reading)) = self.last {
            if taken.elapsed() < TRUST_READING_FOR {
                return reading;
            }
        }
        let reading = self.ask();
        self.last = Some((Instant::now(), reading));
        reading
    }

    /// Reads the machine and says whether it is safe to go on.
    pub fn check(&mut self) -> Result<Reading, Stop> {
        let reading = self.read();
        judge(&self.limits, &reading)?;
        Ok(reading)
    }

    fn ask(&mut self) -> Reading {
        self.system.refresh_memory();
        let process_bytes = match self.me {
            Some(me) => {
                self.system.refresh_processes_specifics(
                    ProcessesToUpdate::Some(&[me]),
                    false,
                    ProcessRefreshKind::new().with_memory(),
                );
                self.system
                    .process(me)
                    .map(|process| process.memory())
                    .unwrap_or(0)
            }
            None => 0,
        };
        Reading {
            process_bytes,
            free_bytes: self.system.available_memory(),
            total_bytes: self.system.total_memory(),
        }
    }
}

/// A budget of real time for one stretch of work.
#[derive(Debug, Clone, Copy)]
pub struct Burst {
    started: Instant,
    budget: Duration,
}

impl Burst {
    pub fn start(limits: &MachineLimits) -> Burst {
        Burst {
            started: Instant::now(),
            budget: Duration::from_millis(limits.burst_millis),
        }
    }

    /// Whether the budget has run out. Asked between units of work; the
    /// unit in progress is always allowed to finish.
    pub fn is_spent(&self) -> bool {
        self.started.elapsed() >= self.budget
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(process_mb: u64, free_mb: u64) -> Reading {
        Reading {
            process_bytes: process_mb * BYTES_PER_MB,
            free_bytes: free_mb * BYTES_PER_MB,
            total_bytes: 16_384 * BYTES_PER_MB,
        }
    }

    #[test]
    fn a_program_within_its_memory_is_let_go_on() {
        let limits = MachineLimits::default();
        assert_eq!(judge(&limits, &reading(500, 8_000)), Ok(()));
        // Exactly at either line is still within it.
        assert_eq!(judge(&limits, &reading(4_096, 1_024)), Ok(()));
    }

    #[test]
    fn a_program_over_its_memory_is_stopped_and_told_why() {
        let limits = MachineLimits::default();
        let stop = judge(&limits, &reading(4_097, 8_000)).unwrap_err();
        assert_eq!(
            stop,
            Stop::ProcessMemory {
                used_mb: 4_097,
                limit_mb: 4_096
            }
        );
        assert_eq!(
            stop.to_string(),
            "this program is using 4097 MB of memory and its limit is 4096 MB"
        );
    }

    #[test]
    fn a_machine_running_short_stops_the_program_whoever_used_the_memory() {
        let limits = MachineLimits::default();
        let stop = judge(&limits, &reading(100, 1_023)).unwrap_err();
        assert_eq!(
            stop,
            Stop::FreeMemory {
                free_mb: 1_023,
                floor_mb: 1_024
            }
        );
        assert_eq!(
            stop.to_string(),
            "only 1023 MB of memory is free on this computer and at least 1024 MB must stay free"
        );
    }

    #[test]
    fn a_machine_that_will_not_say_is_not_guessed_at() {
        let limits = MachineLimits::default();
        assert_eq!(judge(&limits, &Reading::default()), Ok(()));
    }

    #[test]
    fn the_watch_reads_this_machine() {
        let mut watch = MachineWatch::new(MachineLimits::default());
        let reading = watch.read();
        assert!(reading.is_known(), "the test machine reports its memory");
        assert!(reading.process_bytes > 0);
        assert!(reading.free_bytes <= reading.total_bytes);

        // A limit this program is certainly over trips the watch for real.
        let mut strict = MachineWatch::new(MachineLimits {
            process_memory_mb: 0,
            ..MachineLimits::default()
        });
        assert!(matches!(strict.check(), Err(Stop::ProcessMemory { .. })));
        // A floor the machine cannot meet does too.
        let mut greedy = MachineWatch::new(MachineLimits {
            free_memory_mb: u64::MAX / BYTES_PER_MB,
            ..MachineLimits::default()
        });
        assert!(matches!(greedy.check(), Err(Stop::FreeMemory { .. })));
    }

    #[test]
    fn a_burst_runs_out() {
        let none = Burst::start(&MachineLimits {
            burst_millis: 0,
            ..MachineLimits::default()
        });
        assert!(none.is_spent());
        let long = Burst::start(&MachineLimits {
            burst_millis: 60_000,
            ..MachineLimits::default()
        });
        assert!(!long.is_spent());
    }

    #[test]
    fn limits_are_plain_data_with_safe_defaults() {
        let limits: MachineLimits = serde_json::from_str(r#"{ "burst_millis": 50 }"#).unwrap();
        assert_eq!(
            limits,
            MachineLimits {
                burst_millis: 50,
                ..MachineLimits::default()
            }
        );
    }
}
