//! Tunable simulation-outcome numbers.
//!
//! Nothing here is a genuine invariant of the simulation's mechanics
//! (contrast `assets::MECH_COMPONENT_SLOTS`, which is a structural rule the
//! component-slot system depends on) — every field is a balance knob a
//! scenario/content author should be able to retune without recompiling
//! `adona-sim`, per this project's data-driven rule. [`BalanceConfig::default`]
//! reproduces ADONA's own original numbers; `adona-game`'s world seed (or any
//! other consumer) can override any of it via [`World::new_with_balance`].

use crate::assets::AssetKind;
use crate::goods::QualityGrade;
use serde::{Deserialize, Serialize};

/// Combat power-per-kind, quality scaling, and battle-resolution percentages
/// — every number `combat.rs` uses to decide who wins a fight.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CombatBalance {
    pub mech_power: u64,
    pub vehicle_power: u64,
    pub weapon_power: u64,
    pub equipment_power: u64,
    pub factory_tooling_power: u64,
    pub cargo_container_power: u64,

    pub salvage_quality_pct: u64,
    pub poor_quality_pct: u64,
    pub standard_quality_pct: u64,
    pub fine_quality_pct: u64,
    pub exceptional_quality_pct: u64,

    /// Flat home-ground edge applied to whichever side `resolve_battle` is
    /// told is the defender.
    pub defender_bonus_pct: u64,
    /// Extra defender bonus per day the site has been continuously held.
    pub entrenchment_bonus_pct_per_day: u64,
    /// Cap on the entrenchment bonus.
    pub entrenchment_bonus_pct_max: u64,
    /// Fraction of engaged units the losing side loses.
    pub loser_attrition_pct: u64,
    /// Fraction of engaged units the winning side loses even so.
    pub winner_attrition_pct: u64,
    /// Of the losing side's lost units, the fraction captured rather than destroyed.
    pub capture_fraction_pct: u64,
}

impl CombatBalance {
    pub fn power_by_kind(&self, kind: AssetKind) -> u64 {
        match kind {
            AssetKind::Mech => self.mech_power,
            AssetKind::Vehicle => self.vehicle_power,
            AssetKind::Weapon => self.weapon_power,
            AssetKind::Equipment => self.equipment_power,
            AssetKind::FactoryTooling => self.factory_tooling_power,
            AssetKind::CargoContainer => self.cargo_container_power,
        }
    }

    pub fn quality_multiplier_pct(&self, grade: QualityGrade) -> u64 {
        match grade {
            QualityGrade::Salvage => self.salvage_quality_pct,
            QualityGrade::Poor => self.poor_quality_pct,
            QualityGrade::Standard => self.standard_quality_pct,
            QualityGrade::Fine => self.fine_quality_pct,
            QualityGrade::Exceptional => self.exceptional_quality_pct,
        }
    }
}

impl Default for CombatBalance {
    fn default() -> Self {
        CombatBalance {
            mech_power: 100,
            vehicle_power: 40,
            weapon_power: 20,
            equipment_power: 10,
            factory_tooling_power: 0,
            cargo_container_power: 0,
            salvage_quality_pct: 70,
            poor_quality_pct: 85,
            standard_quality_pct: 100,
            fine_quality_pct: 115,
            exceptional_quality_pct: 130,
            defender_bonus_pct: 120,
            entrenchment_bonus_pct_per_day: 2,
            entrenchment_bonus_pct_max: 60,
            loser_attrition_pct: 35,
            winner_attrition_pct: 10,
            capture_fraction_pct: 30,
        }
    }
}

/// Civilian unrest and population growth/decline rates `tick_population` uses.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PopulationBalance {
    /// Unrest gained (percentage points) on a tick with an unmet civilian need.
    pub unrest_gain_on_shortfall_pct: u32,
    /// Unrest lost (percentage points) on a tick with no shortfall.
    pub unrest_decay_on_content_pct: u32,
    /// Unrest above this threshold switches population from growing to declining.
    pub unrest_decline_threshold_pct: u32,
    /// Daily population growth in basis points while unrest is at/below the threshold.
    pub growth_bp_when_content: i64,
    /// Daily population growth (negative = decline) in basis points above the threshold.
    pub growth_bp_when_declining: i64,
}

impl Default for PopulationBalance {
    fn default() -> Self {
        PopulationBalance {
            unrest_gain_on_shortfall_pct: 10,
            unrest_decay_on_content_pct: 5,
            unrest_decline_threshold_pct: 30,
            growth_bp_when_content: 5,
            growth_bp_when_declining: -20,
        }
    }
}

/// Output quality-roll thresholds `roll_output_quality` uses.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProductionBalance {
    /// A percentile roll strictly below this yields `QualityGrade::Poor`.
    pub poor_roll_below_pct: u8,
    /// A percentile roll at or above this yields `QualityGrade::Fine`.
    pub fine_roll_at_or_above_pct: u8,
}

impl Default for ProductionBalance {
    fn default() -> Self {
        ProductionBalance {
            poor_roll_below_pct: 10,
            fine_roll_at_or_above_pct: 90,
        }
    }
}

/// Every tunable simulation-outcome number in one caller-supplied config,
/// the config-struct-in pattern this project's modularity rule requires for
/// anything that isn't a genuine structural invariant.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct BalanceConfig {
    pub combat: CombatBalance,
    pub population: PopulationBalance,
    pub production: ProductionBalance,
}
