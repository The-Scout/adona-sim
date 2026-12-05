//! Definitions: what kinds of things can exist.
//!
//! The catalog holds no content of its own. A scenario supplies every
//! commodity and design as data, each under a unique string key so data
//! files can refer to one another by name. Tags are free-form labels for the
//! scenario, the AI and the interface to read; the engine attaches no meaning
//! to them. What the engine does act on is spelled out as explicit fields:
//! mass, slots and carrying capacity.

use crate::check::{Rule, Violation};
use crate::ids::*;
use crate::SimError;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// A mass in grams.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Mass(pub u64);

impl Mass {
    pub const ZERO: Mass = Mass(0);

    pub fn plus(self, other: Mass) -> Result<Mass, SimError> {
        self.0
            .checked_add(other.0)
            .map(Mass)
            .ok_or(SimError::Overflow)
    }

    pub fn times(self, count: u64) -> Result<Mass, SimError> {
        self.0
            .checked_mul(count)
            .map(Mass)
            .ok_or(SimError::Overflow)
    }
}

/// A quality grade. Higher is better; what each step is called and how many
/// there are is the scenario's business.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Grade(pub u8);

/// A speed in millimetres per second. Whole metres per second would be
/// too coarse to tell walking pace from a slow march.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Speed(pub u64);

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModeSpec {
    pub key: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mode {
    pub id: ModeId,
    pub spec: ModeSpec,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommoditySpec {
    pub key: String,
    pub name: String,
    /// What one unit of quantity is called ("kg", "litre", "round").
    pub unit: String,
    pub unit_mass: Mass,
    #[serde(default)]
    pub tags: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Commodity {
    pub id: CommodityId,
    pub spec: CommoditySpec,
}

/// A place on a design where one part of an accepted design can be fitted.
/// Compatibility is an explicit list, never inferred.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotSpec {
    pub key: String,
    pub accepts: BTreeSet<DesignId>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignSpec {
    pub key: String,
    pub name: String,
    /// Mass of the object itself, without parts or cargo.
    pub mass: Mass,
    #[serde(default)]
    pub slots: Vec<SlotSpec>,
    /// How much cargo it can carry. Zero means it is not a container.
    #[serde(default)]
    pub carries: Mass,
    /// How fast it moves under its own power, by mode of travel. Empty
    /// means it has to be carried.
    #[serde(default)]
    pub speeds: BTreeMap<ModeId, Speed>,
    #[serde(default)]
    pub tags: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Design {
    pub id: DesignId,
    pub spec: DesignSpec,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Catalog {
    commodities: BTreeMap<CommodityId, Commodity>,
    commodity_keys: BTreeMap<String, CommodityId>,
    designs: BTreeMap<DesignId, Design>,
    design_keys: BTreeMap<String, DesignId>,
    modes: BTreeMap<ModeId, Mode>,
    mode_keys: BTreeMap<String, ModeId>,
}

impl Catalog {
    pub fn commodity(&self, id: CommodityId) -> Result<&Commodity, SimError> {
        self.commodities
            .get(&id)
            .ok_or(SimError::UnknownCommodity(id))
    }

    pub fn commodity_by_key(&self, key: &str) -> Option<CommodityId> {
        self.commodity_keys.get(key).copied()
    }

    pub fn commodities(&self) -> impl Iterator<Item = &Commodity> {
        self.commodities.values()
    }

    /// How many definitions of every kind the catalog holds.
    pub fn len(&self) -> usize {
        self.commodities
            .len()
            .saturating_add(self.designs.len())
            .saturating_add(self.modes.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn design(&self, id: DesignId) -> Result<&Design, SimError> {
        self.designs.get(&id).ok_or(SimError::UnknownDesign(id))
    }

    pub fn design_by_key(&self, key: &str) -> Option<DesignId> {
        self.design_keys.get(key).copied()
    }

    pub fn designs(&self) -> impl Iterator<Item = &Design> {
        self.designs.values()
    }

    pub fn mode(&self, id: ModeId) -> Result<&Mode, SimError> {
        self.modes.get(&id).ok_or(SimError::UnknownMode(id))
    }

    pub fn mode_by_key(&self, key: &str) -> Option<ModeId> {
        self.mode_keys.get(key).copied()
    }

    pub fn modes(&self) -> impl Iterator<Item = &Mode> {
        self.modes.values()
    }

    pub(crate) fn add_mode(&mut self, id: ModeId, spec: ModeSpec) -> Result<(), SimError> {
        if spec.key.is_empty() {
            return Err(SimError::InvalidDefinition("a mode of travel needs a key"));
        }
        if self.mode_keys.contains_key(&spec.key) {
            return Err(SimError::DuplicateKey(spec.key));
        }
        // Same reason for the clone as in `add_commodity`.
        self.mode_keys.insert(spec.key.clone(), id);
        self.modes.insert(id, Mode { id, spec });
        Ok(())
    }

    pub(crate) fn add_commodity(
        &mut self,
        id: CommodityId,
        spec: CommoditySpec,
    ) -> Result<(), SimError> {
        if spec.key.is_empty() {
            return Err(SimError::InvalidDefinition("a commodity needs a key"));
        }
        if self.commodity_keys.contains_key(&spec.key) {
            return Err(SimError::DuplicateKey(spec.key));
        }
        // The key lives in both maps; one clone is the price of looking a
        // definition up either way.
        self.commodity_keys.insert(spec.key.clone(), id);
        self.commodities.insert(id, Commodity { id, spec });
        Ok(())
    }

    pub(crate) fn add_design(&mut self, id: DesignId, spec: DesignSpec) -> Result<(), SimError> {
        if spec.key.is_empty() {
            return Err(SimError::InvalidDefinition("a design needs a key"));
        }
        if self.design_keys.contains_key(&spec.key) {
            return Err(SimError::DuplicateKey(spec.key));
        }
        if u16::try_from(spec.slots.len()).is_err() {
            return Err(SimError::InvalidDefinition(
                "a design has too many slots to number",
            ));
        }
        let mut slot_keys = BTreeSet::new();
        for slot in &spec.slots {
            if slot.key.is_empty() || !slot_keys.insert(slot.key.as_str()) {
                return Err(SimError::InvalidDefinition(
                    "slot keys must be non-empty and unique",
                ));
            }
            for accepted in &slot.accepts {
                self.design(*accepted)?;
            }
        }
        for (mode, speed) in &spec.speeds {
            self.mode(*mode)?;
            if speed.0 == 0 {
                return Err(SimError::InvalidDefinition("a speed must be above zero"));
            }
        }
        // Same reason for the clone as in `add_commodity`.
        self.design_keys.insert(spec.key.clone(), id);
        self.designs.insert(id, Design { id, spec });
        Ok(())
    }

    pub(crate) fn find_violations(&self, out: &mut Vec<Violation>) {
        for commodity in self.commodities.values() {
            if self.commodity_keys.get(&commodity.spec.key) != Some(&commodity.id) {
                out.push(Violation::new(
                    Rule::IndexesAgree,
                    format!(
                        "key {:?} does not lead back to {}",
                        commodity.spec.key, commodity.id
                    ),
                ));
            }
        }
        for design in self.designs.values() {
            if self.design_keys.get(&design.spec.key) != Some(&design.id) {
                out.push(Violation::new(
                    Rule::IndexesAgree,
                    format!(
                        "key {:?} does not lead back to {}",
                        design.spec.key, design.id
                    ),
                ));
            }
            for slot in &design.spec.slots {
                for accepted in &slot.accepts {
                    if !self.designs.contains_key(accepted) {
                        out.push(Violation::new(
                            Rule::ReferencesResolve,
                            format!(
                                "{} slot {:?} accepts unknown {accepted}",
                                design.id, slot.key
                            ),
                        ));
                    }
                }
            }
        }
        for design in self.designs.values() {
            for (mode, speed) in &design.spec.speeds {
                if !self.modes.contains_key(mode) || speed.0 == 0 {
                    out.push(Violation::new(
                        Rule::ReferencesResolve,
                        format!("{} has an unusable speed for {mode}", design.id),
                    ));
                }
            }
        }
        for mode in self.modes.values() {
            if self.mode_keys.get(&mode.spec.key) != Some(&mode.id) {
                out.push(Violation::new(
                    Rule::IndexesAgree,
                    format!("key {:?} does not lead back to {}", mode.spec.key, mode.id),
                ));
            }
        }
        if self.commodity_keys.len() != self.commodities.len()
            || self.design_keys.len() != self.designs.len()
            || self.mode_keys.len() != self.modes.len()
        {
            out.push(Violation::new(
                Rule::IndexesAgree,
                "the catalog's key maps and definitions differ in size".to_string(),
            ));
        }
    }
}
