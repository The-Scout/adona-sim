//! Keeping a world: snapshots, the command log, and rewinding.
//!
//! The simulation itself never touches a disk or a database. A host that
//! wants persistence gives it a [`SimStore`], a small interface any backend
//! can implement: a file, a database, a network service. [`MemoryStore`] is
//! the reference implementation and keeps everything in memory.
//!
//! A [`Session`] ties a world to a store. It records every accepted command,
//! passes events along, and takes a snapshot when the host asks for a
//! checkpoint, and only then. Because the world is deterministic, that is
//! enough to return to any earlier moment exactly: load the last snapshot
//! before it and re-apply the commands since.

use crate::command::{Command, Receipt};
use crate::events::{Event, EventSink};
use crate::snapshot::Snapshot;
use crate::time::SimTime;
use crate::world::World;
use crate::SimError;
use serde::{Deserialize, Serialize};

/// One accepted command, with when it was applied and its position in the
/// world's whole history of commands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoggedCommand {
    pub index: u64,
    pub at: SimTime,
    pub command: Command,
}

/// A point in a world's history: a time, and how many commands had been
/// accepted by then. The count is what tells apart the moments just before
/// and just after a command given at the same instant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Moment {
    pub at: SimTime,
    pub commands: u64,
}

impl Moment {
    /// The moment after everything that happened at `time`, however many
    /// commands that took.
    pub fn end_of(time: SimTime) -> Moment {
        Moment {
            at: time,
            commands: u64::MAX,
        }
    }

    /// True if a state at `at` with `commands` accepted lies at or before
    /// this moment.
    fn includes(&self, at: SimTime, commands: u64) -> bool {
        at <= self.at && commands <= self.commands
    }
}

impl World {
    /// The moment this world is at, for returning to later.
    pub fn moment(&self) -> Moment {
        Moment {
            at: self.now(),
            commands: self.commands_applied(),
        }
    }
}

/// What a persistence backend has to be able to do.
pub trait SimStore {
    type Error: std::error::Error + 'static;

    fn save_snapshot(&mut self, snapshot: Snapshot) -> Result<(), Self::Error>;

    /// The most recently saved snapshot taken at or before `moment`.
    fn snapshot_before(&self, moment: Moment) -> Result<Option<Snapshot>, Self::Error>;

    fn log_command(&mut self, entry: LoggedCommand) -> Result<(), Self::Error>;

    /// Every logged command whose index is `index` or later, in order.
    fn commands_from(&self, index: u64) -> Result<Vec<LoggedCommand>, Self::Error>;

    fn log_events(&mut self, events: Vec<Event>) -> Result<(), Self::Error>;

    /// Forgets the future after a rewind: snapshots taken after `moment`,
    /// commands from index `moment.commands` on, and events from sequence
    /// number `events` on.
    fn forget_after(&mut self, moment: Moment, events: u64) -> Result<(), Self::Error>;
}

/// A store that keeps everything in memory and so never touches a disk. It
/// holds the whole event history, which suits tests and tools; a long-running
/// game wants a backend that puts history somewhere cheaper.
#[derive(Debug, Clone, Default)]
pub struct MemoryStore {
    snapshots: Vec<Snapshot>,
    commands: Vec<LoggedCommand>,
    events: Vec<Event>,
}

impl MemoryStore {
    pub fn snapshots(&self) -> &[Snapshot] {
        &self.snapshots
    }

    pub fn commands(&self) -> &[LoggedCommand] {
        &self.commands
    }

    pub fn events(&self) -> &[Event] {
        &self.events
    }
}

impl SimStore for MemoryStore {
    type Error = std::convert::Infallible;

    fn save_snapshot(&mut self, snapshot: Snapshot) -> Result<(), Self::Error> {
        self.snapshots.push(snapshot);
        Ok(())
    }

    fn snapshot_before(&self, moment: Moment) -> Result<Option<Snapshot>, Self::Error> {
        // Snapshots are saved in order, so the last match is the latest.
        Ok(self
            .snapshots
            .iter()
            .rev()
            .find(|snapshot| moment.includes(snapshot.at, snapshot.commands_applied))
            .cloned())
    }

    fn log_command(&mut self, entry: LoggedCommand) -> Result<(), Self::Error> {
        self.commands.push(entry);
        Ok(())
    }

    fn commands_from(&self, index: u64) -> Result<Vec<LoggedCommand>, Self::Error> {
        Ok(self
            .commands
            .iter()
            .filter(|entry| entry.index >= index)
            .cloned()
            .collect())
    }

    fn log_events(&mut self, mut events: Vec<Event>) -> Result<(), Self::Error> {
        self.events.append(&mut events);
        Ok(())
    }

    fn forget_after(&mut self, moment: Moment, events: u64) -> Result<(), Self::Error> {
        self.snapshots
            .retain(|snapshot| moment.includes(snapshot.at, snapshot.commands_applied));
        self.commands.retain(|entry| entry.index < moment.commands);
        self.events.retain(|event| event.seq < events);
        Ok(())
    }
}

#[derive(Debug)]
pub enum SessionError<E> {
    /// The simulation refused or failed.
    Sim(SimError),
    /// The store failed.
    Store(E),
}

impl<E> From<SimError> for SessionError<E> {
    fn from(error: SimError) -> Self {
        SessionError::Sim(error)
    }
}

impl<E: std::fmt::Display> std::fmt::Display for SessionError<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SessionError::Sim(error) => write!(f, "{error}"),
            SessionError::Store(error) => write!(f, "store: {error}"),
        }
    }
}

impl<E: std::error::Error> std::error::Error for SessionError<E> {}

/// How many events are gathered before being handed to the store in one
/// call. A batching detail with no effect on what is stored.
const EVENT_BATCH: usize = 1024;

/// Collects events and passes them to a store in batches, so advancing a
/// long stretch never holds its whole event history in memory at once.
struct Forward<'a, S: SimStore> {
    store: &'a mut S,
    pending: Vec<Event>,
    /// The first store failure. A sink cannot return an error, so it is
    /// kept here and reported once the advance returns.
    failure: Option<S::Error>,
}

impl<S: SimStore> Forward<'_, S> {
    fn send(&mut self) {
        if self.failure.is_some() || self.pending.is_empty() {
            return;
        }
        let batch = std::mem::take(&mut self.pending);
        if let Err(error) = self.store.log_events(batch) {
            self.failure = Some(error);
        }
    }
}

impl<S: SimStore> EventSink for Forward<'_, S> {
    fn event(&mut self, event: Event) {
        self.pending.push(event);
        if self.pending.len() >= EVENT_BATCH {
            self.send();
        }
    }
}

/// A world together with the store that keeps its history.
#[derive(Debug)]
pub struct Session<S: SimStore> {
    world: World,
    store: S,
}

impl<S: SimStore> Session<S> {
    /// Starts keeping `world` in `store`, beginning with a snapshot of it as
    /// it stands. That first snapshot is what every later rewind builds on.
    pub fn begin(mut world: World, mut store: S) -> Result<Self, SessionError<S::Error>> {
        store
            .log_events(world.take_events())
            .map_err(SessionError::Store)?;
        store
            .save_snapshot(world.snapshot()?)
            .map_err(SessionError::Store)?;
        Ok(Session { world, store })
    }

    pub fn world(&self) -> &World {
        &self.world
    }

    pub fn store(&self) -> &S {
        &self.store
    }

    pub fn into_parts(self) -> (World, S) {
        (self.world, self.store)
    }

    /// Applies a command and, if it was accepted, records it.
    pub fn apply(&mut self, command: Command) -> Result<Receipt, SessionError<S::Error>> {
        let index = self.world.commands_applied();
        let receipt = self.world.apply(&command)?;
        let entry = LoggedCommand {
            index,
            at: self.world.now(),
            command,
        };
        self.store.log_command(entry).map_err(SessionError::Store)?;
        self.store
            .log_events(self.world.take_events())
            .map_err(SessionError::Store)?;
        Ok(receipt)
    }

    /// Runs the world forward, passing its events to the store.
    pub fn advance(&mut self, until: SimTime) -> Result<u64, SessionError<S::Error>> {
        let mut forward = Forward {
            store: &mut self.store,
            pending: Vec::new(),
            failure: None,
        };
        let ran = self.world.advance(until, &mut forward)?;
        forward.send();
        match forward.failure {
            Some(error) => Err(SessionError::Store(error)),
            None => Ok(ran),
        }
    }

    /// Saves a snapshot of the world as it stands. The only moment a session
    /// writes the whole state out, and it happens only when asked for.
    pub fn checkpoint(&mut self) -> Result<(), SessionError<S::Error>> {
        self.store
            .save_snapshot(self.world.snapshot()?)
            .map_err(SessionError::Store)
    }

    /// Returns the world to how it was at `moment`, and forgets what came
    /// after. The world is rebuilt from the last snapshot at or before that
    /// moment by re-applying the commands recorded since.
    ///
    /// Use [`World::moment`] to mark a point worth returning to, or
    /// [`Moment::end_of`] to name one by time alone.
    pub fn rewind(&mut self, moment: Moment) -> Result<(), SessionError<S::Error>> {
        let snapshot = self
            .store
            .snapshot_before(moment)
            .map_err(SessionError::Store)?
            .ok_or_else(|| {
                SimError::BadSnapshot(format!("no snapshot at or before {}", moment.at))
            })?;
        let mut world = World::restore(&snapshot)?;
        let recorded = self
            .store
            .commands_from(world.commands_applied())
            .map_err(SessionError::Store)?;
        for entry in recorded
            .iter()
            .take_while(|entry| entry.at <= moment.at && entry.index < moment.commands)
        {
            world.advance_to(entry.at)?;
            world.apply(&entry.command)?;
        }
        world.advance_to(moment.at)?;
        // The replay re-created events the store already holds.
        world.take_events();
        self.store
            .forget_after(world.moment(), world.events_emitted())
            .map_err(SessionError::Store)?;
        self.world = world;
        Ok(())
    }
}
