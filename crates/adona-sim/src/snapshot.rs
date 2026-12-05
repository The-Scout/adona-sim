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

use crate::time::SimTime;
use crate::world::World;
use crate::SimError;
use serde::{Deserialize, Serialize};
use std::io;

/// Bumped whenever the saved layout changes, so an old snapshot is
/// recognised instead of misread.
pub const SNAPSHOT_FORMAT: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub format: u32,
    pub at: SimTime,
    /// How many commands the world had accepted when this was taken. Replay
    /// continues from the command with this index.
    pub commands_applied: u64,
    pub digest: u64,
    pub bytes: Vec<u8>,
}

/// FNV-1a, fed as the state is written out, so taking a digest does not
/// need the state held in memory a second time as bytes.
struct Fnv(u64);

impl Fnv {
    fn new() -> Fnv {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
}

impl io::Write for Fnv {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        for byte in bytes {
            self.0 ^= u64::from(*byte);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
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
    hasher.0
}

impl World {
    /// A fingerprint of the entire state.
    pub fn digest(&self) -> Result<u64, SimError> {
        let mut hasher = Fnv::new();
        serde_json::to_writer(&mut hasher, self)
            .map_err(|error| SimError::BadSnapshot(error.to_string()))?;
        Ok(hasher.0)
    }

    pub fn snapshot(&self) -> Result<Snapshot, SimError> {
        let bytes =
            serde_json::to_vec(self).map_err(|error| SimError::BadSnapshot(error.to_string()))?;
        Ok(Snapshot {
            format: SNAPSHOT_FORMAT,
            at: self.now,
            commands_applied: self.commands_applied,
            digest: fingerprint(&bytes),
            bytes,
        })
    }

    pub fn restore(snapshot: &Snapshot) -> Result<World, SimError> {
        if snapshot.format != SNAPSHOT_FORMAT {
            return Err(SimError::BadSnapshot(format!(
                "format {} is not the supported format {SNAPSHOT_FORMAT}",
                snapshot.format
            )));
        }
        if fingerprint(&snapshot.bytes) != snapshot.digest {
            return Err(SimError::BadSnapshot(
                "the bytes do not match the digest".to_string(),
            ));
        }
        let world: World = serde_json::from_slice(&snapshot.bytes)
            .map_err(|error| SimError::BadSnapshot(error.to_string()))?;
        if world.digest()? != snapshot.digest {
            return Err(SimError::BadSnapshot(
                "the state does not read back to what was saved".to_string(),
            ));
        }
        world.check().map_err(SimError::Broken)?;
        Ok(world)
    }
}
