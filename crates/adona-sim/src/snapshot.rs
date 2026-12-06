//! Snapshots and digests.
//!
//! A snapshot is the whole state of a world at one instant, as bytes. A
//! digest is a short fingerprint of that state: two worlds with the same
//! digest are, for every practical purpose, the same world. Comparing
//! digests is how determinism is tested and how a host can tell that a
//! restored or replayed world is the one it expected.
//!
//! Restoring does not trust the bytes. It verifies the fingerprint, checks
//! that the state reads back to the same fingerprint, and runs the full
//! consistency check, so a damaged or doctored snapshot is refused rather
//! than loaded.

use crate::limits::{Limits, Resource};
use crate::time::SimTime;
use crate::world::World;
use crate::SimError;
use serde::{Deserialize, Serialize};
use std::io;

/// Bumped whenever the saved layout changes, so an old snapshot is
/// recognised instead of misread.
pub const SNAPSHOT_FORMAT: u32 = 15;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub format: u32,
    pub at: SimTime,
    /// How many commands and rulings the world had accepted when this was
    /// taken. Replay continues from the one with this index.
    pub inputs_applied: u64,
    pub digest: u64,
    pub bytes: Vec<u8>,
}

/// FNV-1a, fed as the state is written out, so taking a digest does not
/// need the state held in memory a second time as bytes. It counts what
/// passes through as well, which is how a snapshot's size is known before
/// it is built.
struct Fnv {
    hash: u64,
    written: u64,
}

impl Fnv {
    fn new() -> Fnv {
        Fnv {
            hash: 0xcbf2_9ce4_8422_2325,
            written: 0,
        }
    }
}

impl io::Write for Fnv {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        for byte in bytes {
            self.hash ^= u64::from(*byte);
            self.hash = self.hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        let more = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        self.written = self.written.saturating_add(more);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn fingerprint(bytes: &[u8]) -> u64 {
    let mut hasher = Fnv::new();
    // Writing to the hasher cannot fail; see its `write` above.
    let _ = io::Write::write(&mut hasher, bytes);
    hasher.hash
}

impl World {
    /// A fingerprint of the entire state.
    pub fn digest(&self) -> Result<u64, SimError> {
        let mut hasher = Fnv::new();
        serde_json::to_writer(&mut hasher, self)
            .map_err(|error| SimError::BadSnapshot(error.to_string()))?;
        Ok(hasher.hash)
    }

    /// The whole state as bytes. Refused with
    /// [`SimError::LimitReached`] if it would be larger than the world's
    /// snapshot limit, before any of it is held in memory or handed to a
    /// store to write.
    pub fn snapshot(&self) -> Result<Snapshot, SimError> {
        // A first pass measures and fingerprints the state without keeping
        // it, so an oversized snapshot costs no memory and the buffer for
        // a permitted one is allocated once at its exact size.
        let mut measure = Fnv::new();
        serde_json::to_writer(&mut measure, self)
            .map_err(|error| SimError::BadSnapshot(error.to_string()))?;
        if measure.written > self.limits.snapshot_bytes {
            return Err(SimError::LimitReached {
                what: Resource::SnapshotBytes,
                count: measure.written,
                limit: self.limits.snapshot_bytes,
            });
        }
        let mut bytes = Vec::with_capacity(usize::try_from(measure.written).unwrap_or(0));
        serde_json::to_writer(&mut bytes, self)
            .map_err(|error| SimError::BadSnapshot(error.to_string()))?;
        Ok(Snapshot {
            format: SNAPSHOT_FORMAT,
            at: self.now,
            inputs_applied: self.inputs_applied,
            digest: measure.hash,
            bytes,
        })
    }

    /// Reads a world back under the default [`Limits`].
    pub fn restore(snapshot: &Snapshot) -> Result<World, SimError> {
        World::restore_within(snapshot, Limits::default())
    }

    /// Reads a world back and gives it `limits`. A snapshot too large for
    /// them, or holding a world larger than they allow, is refused with
    /// [`SimError::LimitReached`]: a save made on a bigger machine fails to
    /// load here with a clear reason instead of filling this one's memory.
    pub fn restore_within(snapshot: &Snapshot, limits: Limits) -> Result<World, SimError> {
        if snapshot.format != SNAPSHOT_FORMAT {
            return Err(SimError::BadSnapshot(format!(
                "format {} is not the supported format {SNAPSHOT_FORMAT}",
                snapshot.format
            )));
        }
        // Checked before reading, because the world built from the bytes is
        // several times their size.
        let size = u64::try_from(snapshot.bytes.len()).unwrap_or(u64::MAX);
        if size > limits.snapshot_bytes {
            return Err(SimError::LimitReached {
                what: Resource::SnapshotBytes,
                count: size,
                limit: limits.snapshot_bytes,
            });
        }
        if fingerprint(&snapshot.bytes) != snapshot.digest {
            return Err(SimError::BadSnapshot(
                "the bytes do not match the digest".to_string(),
            ));
        }
        let mut world: World = serde_json::from_slice(&snapshot.bytes)
            .map_err(|error| SimError::BadSnapshot(error.to_string()))?;
        world.set_limits(limits);
        world.fits_limits()?;
        if world.digest()? != snapshot.digest {
            return Err(SimError::BadSnapshot(
                "the state does not read back to what was saved".to_string(),
            ));
        }
        world.check().map_err(SimError::Broken)?;
        Ok(world)
    }
}
