//! Definitions: what kinds of things can exist.
//!
//! The catalog holds no content of its own. A scenario supplies every
//! commodity and design as data, each under a unique string key so data
//! files can refer to one another by name. Tags are free-form labels for the
//! scenario, the AI and the interface to read; the engine attaches no meaning
//! to them. What the engine does act on is spelled out as explicit fields:
//! mass, slots, carrying capacity, speeds and what a design can make.
//!
//! Recipes are definitions too. A recipe says what one run of production
//! uses up and what it makes, and it has to balance: what comes out may
//! not weigh more than what went in. Matter is not created by a typing
//! mistake in a data file.
//!
//! So is a way of living: what a thousand people use up between one
//! shopping day and the next, and how much of their savings they will put
//! up to get it. Which goods those are, and how often people shop, is the
//! scenario's to say.

use crate::check::{Rule, Violation};
use crate::ids::*;
use crate::ledger::Share;
use crate::time::Span;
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

/// A way of making things. Like a mode of travel it carries no rules of
/// its own: it is the name a recipe and a design have to agree on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MethodSpec {
    pub key: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Method {
    pub id: MethodId,
    pub spec: MethodSpec,
}

/// Something one run of a recipe uses up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Input {
    /// Goods the operator has at the facility's place.
    Goods {
        commodity: CommodityId,
        /// The lowest grade that will do.
        at_least: Grade,
        quantity: u64,
    },
    /// One object the operator has at the facility's place, with nothing
    /// fitted to it or stowed in it.
    Object { design: DesignId, at_least: Grade },
    /// Taken out of the ground at the facility's place.
    Ground {
        commodity: CommodityId,
        quantity: u64,
    },
}

/// Something one run of a recipe makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Output {
    Goods {
        commodity: CommodityId,
        quantity: u64,
    },
    Object {
        design: DesignId,
    },
}

/// How good what a recipe makes is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GradeRule {
    /// Always this grade.
    Fixed(Grade),
    /// As good as the worst of what went into the run.
    LowestInput,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecipeSpec {
    pub key: String,
    pub name: String,
    /// What a facility must be capable of to run this.
    pub method: MethodId,
    #[serde(default)]
    pub inputs: Vec<Input>,
    pub outputs: Vec<Output>,
    pub grade: GradeRule,
    /// How long one run takes.
    pub takes: Span,
    /// How many workers one run keeps busy for that time.
    #[serde(default)]
    pub workers: u64,
    #[serde(default)]
    pub tags: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recipe {
    pub id: RecipeId,
    pub spec: RecipeSpec,
}

/// Something a people use up as they live.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Need {
    pub commodity: CommodityId,
    /// The lowest grade that will do.
    #[serde(default)]
    pub at_least: Grade,
    /// Units a thousand people use between one shopping day and the next.
    pub per_thousand: u64,
    /// How much of what they are prepared to spend goes on this need,
    /// relative to their other needs. A need weighted 3 gets three times
    /// the money of a need weighted 1.
    pub weight: u32,
}

/// How a people live. Shared between every place whose people live this
/// way, so a scenario describes it once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LivingSpec {
    pub key: String,
    pub name: String,
    pub needs: Vec<Need>,
    /// How long from one shopping day to the next.
    pub every: Span,
    /// How much of their savings the households will put up on one
    /// shopping day. Less than all of it means they keep something back
    /// for a dearer day.
    pub spends: Share,
    /// By how much their number grows on a shopping day that leaves them
    /// short of nothing, in parts in a million of the people there are.
    /// Zero means they never grow in number.
    #[serde(default)]
    pub grows: u32,
    /// By how much their number shrinks on a shopping day that finds
    /// them with none at all of something they need, in parts in a
    /// million. Going partly short costs that part of it, reckoned by
    /// the need they were shortest of. Zero means want never kills.
    #[serde(default)]
    pub shrinks: u32,
}

/// The unit [`LivingSpec::grows`] and [`LivingSpec::shrinks`] count in.
/// A shopping day's change is a small part of a people, far smaller than
/// a [`Share`] can say, and it is kept as a tally of millionths of a
/// person until it comes to somebody.
pub const MILLION: u32 = 1_000_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Living {
    pub id: LivingId,
    pub spec: LivingSpec,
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
    /// How many runs of each method it can have going at once. Empty means
    /// it makes nothing. A part with capacity lends it to whatever it is
    /// fitted to, which is how tooling works.
    #[serde(default)]
    pub capacity: BTreeMap<MethodId, u32>,
    /// How many people it takes to work one of these as a member of a
    /// party. Zero means it works itself. See [`crate::crews`].
    #[serde(default)]
    pub crew: u64,
    /// What one of these uses up in every supply period while it is a
    /// member of a party. See [`crate::supply`].
    #[serde(default)]
    pub upkeep: Vec<Keep>,
    /// The harm one of these does to the enemy in each round of a battle
    /// it fights in. Zero means it cannot fight. See [`crate::battles`].
    #[serde(default)]
    pub strength: u64,
    /// The harm it takes to destroy one of these. Zero means it falls to
    /// the first harm that reaches it.
    #[serde(default)]
    pub toughness: u64,
    #[serde(default)]
    pub tags: BTreeSet<String>,
}

/// Goods used up by being in service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Keep {
    pub commodity: CommodityId,
    pub quantity: u64,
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
    methods: BTreeMap<MethodId, Method>,
    method_keys: BTreeMap<String, MethodId>,
    recipes: BTreeMap<RecipeId, Recipe>,
    recipe_keys: BTreeMap<String, RecipeId>,
    livings: BTreeMap<LivingId, Living>,
    living_keys: BTreeMap<String, LivingId>,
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
            .saturating_add(self.methods.len())
            .saturating_add(self.recipes.len())
            .saturating_add(self.livings.len())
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

    pub fn method(&self, id: MethodId) -> Result<&Method, SimError> {
        self.methods.get(&id).ok_or(SimError::UnknownMethod(id))
    }

    pub fn method_by_key(&self, key: &str) -> Option<MethodId> {
        self.method_keys.get(key).copied()
    }

    pub fn methods(&self) -> impl Iterator<Item = &Method> {
        self.methods.values()
    }

    pub fn recipe(&self, id: RecipeId) -> Result<&Recipe, SimError> {
        self.recipes.get(&id).ok_or(SimError::UnknownRecipe(id))
    }

    pub fn recipe_by_key(&self, key: &str) -> Option<RecipeId> {
        self.recipe_keys.get(key).copied()
    }

    pub fn recipes(&self) -> impl Iterator<Item = &Recipe> {
        self.recipes.values()
    }

    pub fn living(&self, id: LivingId) -> Result<&Living, SimError> {
        self.livings.get(&id).ok_or(SimError::UnknownLiving(id))
    }

    pub fn living_by_key(&self, key: &str) -> Option<LivingId> {
        self.living_keys.get(key).copied()
    }

    pub fn livings(&self) -> impl Iterator<Item = &Living> {
        self.livings.values()
    }

    /// What is wrong with a way of living, if anything is. Asked when one
    /// is defined and again by the consistency check.
    fn living_fault(&self, spec: &LivingSpec) -> Option<&'static str> {
        if spec.needs.is_empty() {
            return Some("a way of living must need something");
        }
        if spec.every.is_zero() {
            return Some("shopping days must be a positive time apart");
        }
        if spec.spends == Share::NONE || !spec.spends.is_valid() {
            return Some(
                "households must be prepared to spend some of their savings, and no more than all",
            );
        }
        if spec.grows > MILLION || spec.shrinks > MILLION {
            return Some("a people cannot more than double, or lose more than all, in a day");
        }
        let mut seen = BTreeSet::new();
        for need in &spec.needs {
            if self.commodity(need.commodity).is_err() {
                return Some("a need names a commodity that is not defined");
            }
            if need.per_thousand == 0 || need.weight == 0 {
                return Some("a need's quantity and weight must be above zero");
            }
            if !seen.insert(need.commodity) {
                return Some("a way of living lists the same commodity twice");
            }
        }
        None
    }

    pub(crate) fn add_living(&mut self, id: LivingId, spec: LivingSpec) -> Result<(), SimError> {
        if spec.key.is_empty() {
            return Err(SimError::InvalidDefinition("a way of living needs a key"));
        }
        if self.living_keys.contains_key(&spec.key) {
            return Err(SimError::DuplicateKey(spec.key));
        }
        if let Some(fault) = self.living_fault(&spec) {
            return Err(SimError::InvalidDefinition(fault));
        }
        // Same reason for the clone as in `add_commodity`.
        self.living_keys.insert(spec.key.clone(), id);
        self.livings.insert(id, Living { id, spec });
        Ok(())
    }

    pub(crate) fn add_method(&mut self, id: MethodId, spec: MethodSpec) -> Result<(), SimError> {
        if spec.key.is_empty() {
            return Err(SimError::InvalidDefinition("a method needs a key"));
        }
        if self.method_keys.contains_key(&spec.key) {
            return Err(SimError::DuplicateKey(spec.key));
        }
        // Same reason for the clone as in `add_commodity`.
        self.method_keys.insert(spec.key.clone(), id);
        self.methods.insert(id, Method { id, spec });
        Ok(())
    }

    /// What one run's inputs and outputs weigh, in grams. Wide enough that
    /// no recipe can overflow it.
    fn recipe_masses(&self, spec: &RecipeSpec) -> Result<(u128, u128), SimError> {
        let goods = |commodity: CommodityId, quantity: u64| -> Result<u128, SimError> {
            let unit = self.commodity(commodity)?.spec.unit_mass.0;
            // Two u64 values multiplied always fit in a u128.
            Ok(u128::from(unit) * u128::from(quantity))
        };
        let mut mass_in: u128 = 0;
        for input in &spec.inputs {
            let mass = match *input {
                Input::Goods {
                    commodity,
                    quantity,
                    ..
                }
                | Input::Ground {
                    commodity,
                    quantity,
                } => goods(commodity, quantity)?,
                Input::Object { design, .. } => u128::from(self.design(design)?.spec.mass.0),
            };
            mass_in = mass_in.checked_add(mass).ok_or(SimError::Overflow)?;
        }
        let mut mass_out: u128 = 0;
        for output in &spec.outputs {
            let mass = match *output {
                Output::Goods {
                    commodity,
                    quantity,
                } => goods(commodity, quantity)?,
                Output::Object { design } => u128::from(self.design(design)?.spec.mass.0),
            };
            mass_out = mass_out.checked_add(mass).ok_or(SimError::Overflow)?;
        }
        Ok((mass_in, mass_out))
    }

    pub(crate) fn add_recipe(&mut self, id: RecipeId, spec: RecipeSpec) -> Result<(), SimError> {
        if spec.key.is_empty() {
            return Err(SimError::InvalidDefinition("a recipe needs a key"));
        }
        if self.recipe_keys.contains_key(&spec.key) {
            return Err(SimError::DuplicateKey(spec.key));
        }
        self.method(spec.method)?;
        if spec.outputs.is_empty() {
            return Err(SimError::InvalidDefinition("a recipe must make something"));
        }
        if spec.takes.is_zero() {
            return Err(SimError::InvalidDefinition("a recipe must take time"));
        }
        if u16::try_from(spec.inputs.len()).is_err() || u16::try_from(spec.outputs.len()).is_err() {
            return Err(SimError::InvalidDefinition(
                "a recipe has too many inputs or outputs to number",
            ));
        }
        let no_quantity = spec.inputs.iter().any(|input| {
            matches!(
                input,
                Input::Goods { quantity: 0, .. } | Input::Ground { quantity: 0, .. }
            )
        }) || spec
            .outputs
            .iter()
            .any(|output| matches!(output, Output::Goods { quantity: 0, .. }));
        if no_quantity {
            return Err(SimError::InvalidDefinition(
                "a recipe's quantities must be above zero",
            ));
        }
        if spec.grade == GradeRule::LowestInput && spec.inputs.is_empty() {
            return Err(SimError::InvalidDefinition(
                "a recipe with no inputs has no input grade to take",
            ));
        }
        // Looks every commodity and design up as well, so a recipe cannot
        // name something that does not exist.
        let (mass_in, mass_out) = self.recipe_masses(&spec)?;
        if mass_out > mass_in {
            return Err(SimError::InvalidDefinition(
                "a recipe's outputs weigh more than its inputs",
            ));
        }
        // Same reason for the clone as in `add_commodity`.
        self.recipe_keys.insert(spec.key.clone(), id);
        self.recipes.insert(id, Recipe { id, spec });
        Ok(())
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
        for (method, lines) in &spec.capacity {
            self.method(*method)?;
            if *lines == 0 {
                return Err(SimError::InvalidDefinition("a capacity must be above zero"));
            }
        }
        let mut kept = BTreeSet::new();
        for keep in &spec.upkeep {
            self.commodity(keep.commodity)?;
            if keep.quantity == 0 || !kept.insert(keep.commodity) {
                return Err(SimError::InvalidDefinition(
                    "upkeep lists each kind of goods once, in a quantity above zero",
                ));
            }
        }
        // Same reason for the clone as in `add_commodity`.
        self.design_keys.insert(spec.key.clone(), id);
        self.designs.insert(id, Design { id, spec });
        Ok(())
    }

    pub(crate) fn find_violations(&self, out: &mut Vec<Violation>) {
        for living in self.livings.values() {
            if self.living_keys.get(&living.spec.key) != Some(&living.id) {
                out.push(Violation::new(
                    Rule::IndexesAgree,
                    format!(
                        "key {:?} does not lead back to {}",
                        living.spec.key, living.id
                    ),
                ));
            }
            if let Some(fault) = self.living_fault(&living.spec) {
                out.push(Violation::new(
                    Rule::ReferencesResolve,
                    format!("{}: {fault}", living.id),
                ));
            }
        }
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
        for design in self.designs.values() {
            for (method, lines) in &design.spec.capacity {
                if !self.methods.contains_key(method) || *lines == 0 {
                    out.push(Violation::new(
                        Rule::ReferencesResolve,
                        format!("{} has an unusable capacity for {method}", design.id),
                    ));
                }
            }
        }
        for method in self.methods.values() {
            if self.method_keys.get(&method.spec.key) != Some(&method.id) {
                out.push(Violation::new(
                    Rule::IndexesAgree,
                    format!(
                        "key {:?} does not lead back to {}",
                        method.spec.key, method.id
                    ),
                ));
            }
        }
        for recipe in self.recipes.values() {
            if self.recipe_keys.get(&recipe.spec.key) != Some(&recipe.id) {
                out.push(Violation::new(
                    Rule::IndexesAgree,
                    format!(
                        "key {:?} does not lead back to {}",
                        recipe.spec.key, recipe.id
                    ),
                ));
            }
            if !self.methods.contains_key(&recipe.spec.method) {
                out.push(Violation::new(
                    Rule::ReferencesResolve,
                    format!("{} calls for unknown {}", recipe.id, recipe.spec.method),
                ));
            }
            match self.recipe_masses(&recipe.spec) {
                Ok((mass_in, mass_out)) if mass_out <= mass_in => {}
                Ok(_) => out.push(Violation::new(
                    Rule::RecipesBalance,
                    format!("{} makes more mass than it uses", recipe.id),
                )),
                Err(_) => out.push(Violation::new(
                    Rule::ReferencesResolve,
                    format!("{} names something that is not defined", recipe.id),
                )),
            }
        }
        if self.commodity_keys.len() != self.commodities.len()
            || self.design_keys.len() != self.designs.len()
            || self.mode_keys.len() != self.modes.len()
            || self.method_keys.len() != self.methods.len()
            || self.recipe_keys.len() != self.recipes.len()
        {
            out.push(Violation::new(
                Rule::IndexesAgree,
                "the catalog's key maps and definitions differ in size".to_string(),
            ));
        }
    }
}
