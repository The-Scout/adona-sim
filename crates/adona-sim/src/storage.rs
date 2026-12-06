//! Keeping a world: snapshots, the log of what came from outside, and
//! rewinding.
//!
//! The simulation itself never touches a disk or a database. A host that
//! wants persistence gives it a [`SimStore`], a small interface any backend
//! can implement: a file, a database, a network service. [`MemoryStore`] is
//! the reference implementation and keeps everything in memory.
//!
//! A [`Session`] ties a world to a store. It records every accepted command
//! and ruling, passes events along, and takes a snapshot when the host asks
//! for a checkpoint, and only then. Because the world is deterministic, that
//! is enough to return to any earlier moment exactly: load the last snapshot
//! before it and re-apply what came from outside since.

use crate::command::{Command, Receipt};
use crate::events::{Event, EventSink};
use crate::limits::Resource;
use crate::rulings::Ruling;
use crate::snapshot::Snapshot;
use crate::time::SimTime;
use crate::world::World;
use crate::SimError;
use serde::{Deserialize, Serialize};

/// Something from outside that changed the world. These are the only
/// things a world cannot work out again for itself, so they are what has
/// to be kept to rebuild it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Input {
    /// An actor did something.
    Command(Command),
    /// The host said how something it played out itself went.
    Ruling(Ruling),
}

/// One accepted input, with when it was applied and its position in the
/// world's whole history of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Logged {
    pub index: u64,
    pub at: SimTime,
    pub input: Input,
}

/// A point in a world's history: a time, and how many inputs had been
/// accepted by then. The count is what tells apart the moments just before
/// and just after a command given at the same instant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Moment {
    pub at: SimTime,
    pub inputs: u64,
}

impl Moment {
    /// The moment after everything that happened at `time`, however many
    /// inputs that took.
    pub fn end_of(time: SimTime) -> Moment {
        Moment {
            at: time,
            inputs: u64::MAX,
        }
    }

    /// True if a state at `at` with `inputs` accepted lies at or before
    /// this moment.
    fn includes(&self, at: SimTime, inputs: u64) -> bool {
        at <= self.at && inputs <= self.inputs
    }
}

impl World {
    /// The moment this world is at, for returning to later.
    pub fn moment(&self) -> Moment {
        Moment {
            at: self.now(),
            inputs: self.inputs_applied(),
        }
    }

    /// Takes an input of either kind. What it produced, if it was a
    /// command, is not passed on: this is for replaying a record of
    /// inputs that were accepted once already.
    fn replay(&mut self, input: &Input) -> Result<(), SimError> {
        match input {
            Input::Command(command) => self.apply(command).map(|_| ()),
            Input::Ruling(ruling) => self.rule(ruling),
        }
    }
}

/// What a persistence backend has to be able to do.
pub trait SimStore {
    type Error: std::error::Error + 'static;

    fn save_snapshot(&mut self, snapshot: Snapshot) -> Result<(), Self::Error>;

    /// The most recently saved snapshot taken at or before `moment`.
    fn snapshot_before(&self, moment: Moment) -> Result<Option<Snapshot>, Self::Error>;

    fn log_input(&mut self, entry: Logged) -> Result<(), Self::Error>;

    /// Every logged input whose index is `index` or later, in order.
    fn inputs_from(&self, index: u64) -> Result<Vec<Logged>, Self::Error>;

    fn log_events(&mut self, events: Vec<Event>) -> Result<(), Self::Error>;

    /// Forgets the future after a rewind: snapshots taken after `moment`,
    /// inputs from index `moment.inputs` on, and events from sequence
    /// number `events` on.
    fn forget_after(&mut self, moment: Moment, events: u64) -> Result<(), Self::Error>;
}

/// How much history a [`MemoryStore`] holds on to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Keep {
    /// The most recent events to keep. Older ones are let go.
    pub events: usize,
    /// The most recent inputs (commands and rulings) to keep. A rewind
    /// replays inputs from a snapshot, so when older ones are let go the
    /// snapshots that needed them go too. A session that takes
    /// checkpoints never gets here: each checkpoint lets the inputs
    /// before the oldest kept snapshot go.
    pub inputs: usize,
    /// The most memory, in bytes, to spend on snapshots. When a new one
    /// takes the total past this, the oldest are let go, and with them the
    /// ability to rewind to before the oldest one left.
    pub snapshot_bytes: usize,
}

impl Default for Keep {
    fn default() -> Keep {
        Keep {
            events: 250_000,
            inputs: 250_000,
            snapshot_bytes: 1024 * 1024 * 1024,
        }
    }
}

/// A store that keeps everything in memory and so never touches a disk.
///
/// It is bounded: it keeps the most recent history up to what [`Keep`]
/// allows and lets the oldest go, so a long session cannot grow it until
/// the machine runs out of memory. A backend that should keep everything
/// puts it somewhere cheaper than memory.
#[derive(Debug, Clone)]
pub struct MemoryStore {
    snapshots: Vec<Snapshot>,
    inputs: Vec<Logged>,
    events: Vec<Event>,
    keep: Keep,
}

impl Default for MemoryStore {
    fn default() -> MemoryStore {
        MemoryStore::keeping(Keep::default())
    }
}

impl MemoryStore {
    pub fn keeping(keep: Keep) -> MemoryStore {
        MemoryStore {
            snapshots: Vec::new(),
            inputs: Vec::new(),
            events: Vec::new(),
            keep,
        }
    }

    pub fn snapshots(&self) -> &[Snapshot] {
        &self.snapshots
    }

    pub fn inputs(&self) -> &[Logged] {
        &self.inputs
    }

    pub fn events(&self) -> &[Event] {
        &self.events
    }

    fn snapshot_bytes(&self) -> usize {
        self.snapshots.iter().fold(0usize, |total, snapshot| {
            total.saturating_add(snapshot.bytes.len())
        })
    }
}

impl SimStore for MemoryStore {
    type Error = std::convert::Infallible;

    fn save_snapshot(&mut self, snapshot: Snapshot) -> Result<(), Self::Error> {
        self.snapshots.push(snapshot);
        // The newest snapshot always stays, whatever its size: without it
        // there would be nothing to come back to.
        while self.snapshots.len() > 1 && self.snapshot_bytes() > self.keep.snapshot_bytes {
            self.snapshots.remove(0);
        }
        // Inputs from before the oldest snapshot can never be replayed
        // again, so they go with it.
        if let Some(oldest) = self.snapshots.first() {
            let from = oldest.inputs_applied;
            self.inputs.retain(|entry| entry.index >= from);
        }
        Ok(())
    }

    fn snapshot_before(&self, moment: Moment) -> Result<Option<Snapshot>, Self::Error> {
        // Snapshots are saved in order, so the last match is the latest.
        Ok(self
            .snapshots
            .iter()
            .rev()
            .find(|snapshot| moment.includes(snapshot.at, snapshot.inputs_applied))
            .cloned())
    }

    fn log_input(&mut self, entry: Logged) -> Result<(), Self::Error> {
        self.inputs.push(entry);
        let slack = self.keep.inputs / 4;
        if self.inputs.len() > self.keep.inputs.saturating_add(slack) {
            // The subtraction cannot underflow: the length is over `keep`.
            let excess = self.inputs.len() - self.keep.inputs;
            if let Some(last_dropped) = excess.checked_sub(1).and_then(|i| self.inputs.get(i)) {
                // A snapshot is only good for rewinding while every input
                // applied since it was taken is still here to replay.
                let gone = last_dropped.index;
                self.snapshots
                    .retain(|snapshot| snapshot.inputs_applied > gone);
            }
            self.inputs.drain(..excess);
        }
        Ok(())
    }

    fn inputs_from(&self, index: u64) -> Result<Vec<Logged>, Self::Error> {
        Ok(self
            .inputs
            .iter()
            .filter(|entry| entry.index >= index)
            .cloned()
            .collect())
    }

    fn log_events(&mut self, mut events: Vec<Event>) -> Result<(), Self::Error> {
        self.events.append(&mut events);
        // Trimming waits until a quarter over, so the cost of shifting the
        // kept events down is paid once per many batches, not on each.
        let slack = self.keep.events / 4;
        if self.events.len() > self.keep.events.saturating_add(slack) {
            // The subtraction cannot underflow: the length is over `keep`.
            let excess = self.events.len() - self.keep.events;
            self.events.drain(..excess);
        }
        Ok(())
    }

    fn forget_after(&mut self, moment: Moment, events: u64) -> Result<(), Self::Error> {
        self.snapshots
            .retain(|snapshot| moment.includes(snapshot.at, snapshot.inputs_applied));
        self.inputs.retain(|entry| entry.index < moment.inputs);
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

/// Advances to `until` however many calls that takes. A rewind has to
/// finish to be of any use, so it works through the per-call budget in
/// slices; how long that can take is bounded by the history since the
/// snapshot it started from, which the host controls with checkpoints.
/// Every other limit still stops it.
fn catch_up(world: &mut World, until: SimTime) -> Result<(), SimError> {
    loop {
        match world.advance_to(until) {
            Ok(_) => return Ok(()),
            Err(SimError::LimitReached {
                what: Resource::WakesPerAdvance,
                ..
            }) => continue,
            Err(error) => return Err(error),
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
        let index = self.world.inputs_applied();
        let receipt = self.world.apply(&command)?;
        self.record(index, Input::Command(command))?;
        Ok(receipt)
    }

    /// Gives the world a ruling and, if it was accepted, records it.
    pub fn rule(&mut self, ruling: Ruling) -> Result<(), SessionError<S::Error>> {
        let index = self.world.inputs_applied();
        self.world.rule(&ruling)?;
        self.record(index, Input::Ruling(ruling))
    }

    /// Records an input the world has just accepted, and what it did.
    fn record(&mut self, index: u64, input: Input) -> Result<(), SessionError<S::Error>> {
        let entry = Logged {
            index,
            at: self.world.now(),
            input,
        };
        self.store.log_input(entry).map_err(SessionError::Store)?;
        self.store
            .log_events(self.world.take_events())
            .map_err(SessionError::Store)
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
    /// moment by re-applying the inputs recorded since.
    ///
    /// Use [`World::moment`] to mark a point worth returning to, or
    /// [`Moment::end_of`] to name one by time alone.
    pub fn rewind(&mut self, moment: Moment) -> Result<(), SessionError<S::Error>> {
        let snapshot = self
            .store
            .snapshot_before(moment)
            .map_err(SessionError::Store)?
            .ok_or(SimError::HistoryGone(moment.at))?;
        // Limits belong to this machine, not to the saved world.
        let mut world = World::restore_within(&snapshot, self.world.limits())?;
        let recorded = self
            .store
            .inputs_from(world.inputs_applied())
            .map_err(SessionError::Store)?;
        for entry in recorded
            .iter()
            .take_while(|entry| entry.at <= moment.at && entry.index < moment.inputs)
        {
            catch_up(&mut world, entry.at)?;
            world.replay(&entry.input)?;
            // Replayed events are copies of ones the store already holds.
            world.take_events();
        }
        catch_up(&mut world, moment.at)?;
        // The replay re-created events the store already holds.
        world.take_events();
        self.store
            .forget_after(world.moment(), world.events_emitted())
            .map_err(SessionError::Store)?;
        self.world = world;
        Ok(())
    }
}
