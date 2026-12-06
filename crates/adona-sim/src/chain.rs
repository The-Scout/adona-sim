//! A generator for tiered chains of production.
//!
//! Many settings grade a material in steps: something is dug up raw, then
//! worked into a better form, and that into a better one again. Written out
//! by hand that is one commodity and one recipe per step, all alike. This
//! builds the whole ladder from one description and hands back the ids of
//! everything it defined, so a scenario can point deposits, facilities and
//! further recipes at any rung.
//!
//! How many tiers there are, what they are called and what each step costs
//! are the caller's data. Nothing here knows about any particular setting.

use crate::build::WorldBuilder;
use crate::catalog::Grade;
use crate::catalog::{CommoditySpec, GradeRule, Input, Mass, Output, RecipeSpec};
use crate::ids::*;
use crate::time::Span;
use crate::SimError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// One rung of the ladder: a form of the material, and how one run makes
/// it from the rung below. The first rung is made from the ground.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TierSpec {
    /// What this tier is called, such as "Raw" or "Refined".
    pub name: String,
    /// The method a facility needs to make it.
    pub method: MethodId,
    /// Units of the tier below, or of the ground, that one run uses.
    pub uses: u64,
    /// Units of this tier that one run makes.
    pub makes: u64,
    pub takes: Span,
    #[serde(default)]
    pub workers: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChainSpec {
    /// Prefix for the keys of everything generated: tier `n` of a chain
    /// keyed `iron` is the commodity `iron.n`, made by the recipe
    /// `iron.n.make`.
    pub key: String,
    /// The material's name; each commodity is named for its tier and this.
    pub name: String,
    pub unit: String,
    /// Mass of one unit, the same at every tier.
    pub unit_mass: Mass,
    /// The tiers, lowest first.
    pub tiers: Vec<TierSpec>,
    /// Tags put on every commodity generated.
    #[serde(default)]
    pub tags: BTreeSet<String>,
}

/// One generated tier: the commodity, and the recipe that makes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tier {
    pub commodity: CommodityId,
    pub recipe: RecipeId,
}

/// What a chain defined, lowest tier first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chain {
    pub tiers: Vec<Tier>,
}

impl Chain {
    /// The commodity deposits of this material hold.
    pub fn raw(&self) -> Option<CommodityId> {
        self.tiers.first().map(|tier| tier.commodity)
    }
}

impl WorldBuilder {
    /// Defines a commodity and a recipe for every tier of `spec`.
    ///
    /// Each step keeps the grade of what went into it, so the quality of a
    /// deposit carries all the way up the ladder. Because every tier has
    /// the same unit mass, a step that would make more units than it uses
    /// is refused, like any recipe that makes mass from nothing.
    pub fn chain(&mut self, spec: &ChainSpec) -> Result<Chain, SimError> {
        if spec.tiers.is_empty() {
            return Err(SimError::InvalidDefinition("a chain needs a tier"));
        }
        let mut tiers: Vec<Tier> = Vec::with_capacity(spec.tiers.len());
        for (index, tier) in spec.tiers.iter().enumerate() {
            let commodity = self.commodity(CommoditySpec {
                key: format!("{}.{index}", spec.key),
                name: format!("{} {}", tier.name, spec.name),
                unit: spec.unit.clone(),
                unit_mass: spec.unit_mass,
                tags: spec.tags.clone(),
            })?;
            let input = match tiers.last() {
                Some(below) => Input::Goods {
                    commodity: below.commodity,
                    at_least: Grade::default(),
                    quantity: tier.uses,
                },
                None => Input::Ground {
                    commodity,
                    quantity: tier.uses,
                },
            };
            let recipe = self.recipe(RecipeSpec {
                key: format!("{}.{index}.make", spec.key),
                name: format!("Make {} {}", tier.name, spec.name),
                method: tier.method,
                inputs: vec![input],
                outputs: vec![Output::Goods {
                    commodity,
                    quantity: tier.makes,
                }],
                grade: GradeRule::LowestInput,
                takes: tier.takes,
                workers: tier.workers,
                tags: BTreeSet::new(),
            })?;
            tiers.push(Tier { commodity, recipe });
        }
        Ok(Chain { tiers })
    }
}
