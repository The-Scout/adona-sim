//! Faction procurement AI: the planner that consumes [`crate::toe::ToeShortage`].
//!
//! A [`FactionGoal`] is a standing order: "keep this TO&E template filled at
//! this site." Each tick, for every open goal, the world computes real
//! shortages (never a wishlist against fake inventory) and tries two things,
//! in order:
//!
//! 1. If the owner already has an operational factory tooled for the
//!    missing design, and enough real input lots on hand at that factory's
//!    site, start real production toward the shortfall.
//! 2. Otherwise, place a real escrowed buy order for whatever recipe inputs
//!    are short, so the next tick's production attempt has a chance to
//!    succeed — demand becomes a real market order, not a note to self.
//!
//! Nothing here ever spawns an asset or lot directly. Every unit the AI
//! fields still has to come from production or trade, exactly like a player.

use crate::actors::Credits;
use crate::convoys::Route;
use crate::events::EventKind;
use crate::goods::LotState;
use crate::ids::*;
use crate::markets::OrderScope;
use crate::production::RecipeOutputs;
use crate::world::World;
use crate::SimError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Real lots available per (owner, site, commodity), gathered once per
/// `tick_faction_ai` call and reused across every goal/shortage that tick.
type LotsByOwnerSiteCommodity = BTreeMap<(ActorId, LocationId, CommodityId), Vec<(LotId, u64)>>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FactionGoal {
    pub id: FactionGoalId,
    pub owner: ActorId,
    pub template: ToeTemplateId,
    pub site: LocationId,
}

impl World {
    /// Register a standing TO&E goal for a faction. The faction AI phase of
    /// `tick` will try to fill it every day from real production and trade
    /// for as long as the goal exists.
    pub fn set_faction_goal(
        &mut self,
        owner: ActorId,
        template: ToeTemplateId,
        site: LocationId,
    ) -> Result<FactionGoalId, SimError> {
        if !self.actors.contains_key(&owner) {
            return Err(SimError::UnknownActor(owner));
        }
        if !self.toe_templates.contains_key(&template) {
            return Err(SimError::UnknownToeTemplate(template));
        }
        if !self.locations.contains_key(&site) {
            return Err(SimError::UnknownLocation(site));
        }
        let id = FactionGoalId(self.alloc());
        self.faction_goals.insert(
            id,
            FactionGoal {
                id,
                owner,
                template,
                site,
            },
        );
        self.push_event(EventKind::FactionGoalSet {
            goal: id,
            owner,
            template,
            site,
        });
        Ok(id)
    }

    pub fn faction_goal(&self, id: FactionGoalId) -> Option<&FactionGoal> {
        self.faction_goals.get(&id)
    }

    /// Faction planning phase: convert each goal's real TO&E shortage into
    /// real production or real procurement orders. This is the planner the
    /// docket's `ToeShortage` demand signal was always meant to feed.
    pub(crate) fn tick_faction_ai(&mut self) {
        let goals: Vec<FactionGoal> = self.faction_goals.values().cloned().collect();

        // Built once per tick and reused across every goal/shortage this
        // tick, instead of rescanning all lots/buy-orders once per
        // candidate factory or per shortage — that used to scale as
        // O(goals x shortages x total_lots) every single day.
        let mut lots_by_owner_site_commodity: LotsByOwnerSiteCommodity = BTreeMap::new();
        let mut owned_by_owner_commodity: BTreeMap<(ActorId, CommodityId), u64> = BTreeMap::new();
        for (lid, lot) in &self.lots {
            if lot.state != LotState::Active {
                continue;
            }
            *owned_by_owner_commodity
                .entry((lot.owner, lot.commodity))
                .or_insert(0) += lot.quantity;
            if let Some(site) = self.resolve_site(lot.location) {
                lots_by_owner_site_commodity
                    .entry((lot.owner, site, lot.commodity))
                    .or_default()
                    .push((*lid, lot.quantity));
            }
        }
        let mut global_orders_by_owner_commodity: std::collections::BTreeSet<(
            ActorId,
            CommodityId,
        )> = std::collections::BTreeSet::new();
        for o in self.buy_orders.values() {
            if o.scope == OrderScope::Global {
                global_orders_by_owner_commodity.insert((o.buyer, o.commodity));
            }
        }

        for goal in goals {
            let Ok(shortages) = self.toe_shortages(goal.owner, goal.template, goal.site) else {
                continue;
            };
            for shortage in shortages {
                if self.try_produce_toward_shortage(
                    &goal,
                    shortage.design,
                    &lots_by_owner_site_commodity,
                ) {
                    continue;
                }
                self.order_inputs_toward_shortage(
                    &goal,
                    shortage.design,
                    &owned_by_owner_commodity,
                    &global_orders_by_owner_commodity,
                );
            }
        }
    }

    /// Reinforcement phase: try to assemble one additional formation per
    /// standing TO&E goal from whatever real, unassigned assets already
    /// exist at the goal's site. Production only ever creates loose assets
    /// (`tick_factory_auto_production`); without this, manufactured
    /// replacements would sit at home forever instead of ever joining a
    /// formation that can march or fight. `try_assemble_formation` only
    /// succeeds when there are enough real free assets to fill the whole
    /// template, so this is a cheap no-op most ticks — not a planner, just
    /// a standing "assemble what you can, whenever you can."
    pub(crate) fn tick_faction_reinforcement(&mut self) {
        let goals: Vec<FactionGoal> = self.faction_goals.values().cloned().collect();
        let today = self.clock.day;
        for goal in goals {
            let name = format!("Reinforcement Company (day {today})");
            let _ = self.try_assemble_formation(goal.owner, goal.template, &name, goal.site);
        }
    }

    /// Attempt (1): a real, already-tooled, already-stocked factory can run
    /// the recipe right now. Returns true if a job was started.
    fn try_produce_toward_shortage(
        &mut self,
        goal: &FactionGoal,
        design: DesignId,
        lots_by_owner_site_commodity: &LotsByOwnerSiteCommodity,
    ) -> bool {
        let candidate_factories: Vec<FactoryId> = self
            .factories
            .iter()
            .filter(|(_, f)| {
                f.owner == goal.owner && f.is_operational() && self.clock.day >= f.retooling_until
            })
            .map(|(id, _)| *id)
            .collect();

        for factory_id in candidate_factories {
            let factory_site = self.factories[&factory_id].site;
            let Some(tooling) = self.factories[&factory_id].tooling else {
                continue;
            };
            let Some(tooling_design) = self.assets.get(&tooling).map(|a| a.design) else {
                continue;
            };

            let Some((recipe_id, recipe)) = self.recipes.iter().find(|(_, r)| {
                matches!(&r.outputs, RecipeOutputs::SerialAssets { design: d, .. } if *d == design)
                    && r.required_tooling_design == Some(tooling_design)
            }) else {
                continue;
            };

            // Real, active, owner-held lots at the factory's site that
            // could cover the recipe's inputs — read from the snapshot
            // built once for this whole tick, not rescanned per factory.
            let mut offered: Vec<LotId> = Vec::new();
            let mut covered: BTreeMap<CommodityId, u64> = BTreeMap::new();
            for (commodity, _) in &recipe.inputs {
                if let Some(matching) =
                    lots_by_owner_site_commodity.get(&(goal.owner, factory_site, *commodity))
                {
                    covered.insert(*commodity, matching.iter().map(|(_, qty)| qty).sum());
                    offered.extend(matching.iter().map(|(lid, _)| *lid));
                }
            }
            let has_enough = recipe
                .inputs
                .iter()
                .all(|(c, qty)| covered.get(c).copied().unwrap_or(0) >= *qty);
            if !has_enough {
                continue;
            }

            let recipe_id = *recipe_id;
            if let Ok(job) = self.start_production(factory_id, recipe_id, &offered, &[]) {
                self.push_event(EventKind::FactionProcurementStarted { goal: goal.id, job });
                return true;
            }
        }
        false
    }

    /// Attempt (2): no factory can run yet — place real buy orders for
    /// whatever recipe inputs are short, so a future tick can produce.
    /// Skips commodities the faction already has an open global order for,
    /// mirroring civilian demand's one-order-at-a-time discipline.
    fn order_inputs_toward_shortage(
        &mut self,
        goal: &FactionGoal,
        design: DesignId,
        owned_by_owner_commodity: &BTreeMap<(ActorId, CommodityId), u64>,
        global_orders_by_owner_commodity: &std::collections::BTreeSet<(ActorId, CommodityId)>,
    ) {
        let Some((_, recipe)) = self
            .recipes
            .iter()
            .find(|(_, r)| matches!(&r.outputs, RecipeOutputs::SerialAssets { design: d, .. } if *d == design))
            .map(|(id, r)| (*id, r.clone()))
        else {
            return;
        };

        for (commodity, required_qty) in recipe.inputs.clone() {
            let owned = owned_by_owner_commodity
                .get(&(goal.owner, commodity))
                .copied()
                .unwrap_or(0);
            if owned >= required_qty {
                continue;
            }
            if global_orders_by_owner_commodity.contains(&(goal.owner, commodity)) {
                continue;
            }
            let Some(def) = self.commodities.get(&commodity) else {
                continue;
            };
            let reference = self
                .price_index_anywhere(commodity)
                .unwrap_or(def.base_price);
            let limit: Credits = reference.saturating_mul(115) / 100;
            let missing = required_qty.saturating_sub(owned);
            if let Ok(order) =
                self.place_buy_order(goal.owner, OrderScope::Global, commodity, missing, limit)
            {
                self.push_event(EventKind::FactionProcurementOrdered {
                    goal: goal.id,
                    order,
                    commodity,
                });
            }
        }
    }

    /// Best-effort price reference for a commodity across every market that
    /// has ever traded it (used when the faction has no home market yet).
    fn price_index_anywhere(&self, commodity: CommodityId) -> Option<Credits> {
        self.price_index
            .values()
            .filter_map(|by_commodity| by_commodity.get(&commodity))
            .copied()
            .max()
    }

    /// Automatic deployment phase: a formation stationed on ground its own
    /// owner controls marches toward an adjacent site it does *not*
    /// control — contested or enemy-held territory — instead of sitting
    /// still forever. This is the war AI's answer to docket TODO(war):
    /// factions actively press toward contested/enemy ground rather than
    /// only fighting where formations already happen to be. A formation
    /// already standing on contested or enemy ground is left alone; that's
    /// what `tick_faction_war` is for.
    ///
    /// Holding the line: a site with an outgoing route to non-owned ground
    /// is a frontline site, and one formation is always kept there as a
    /// garrison rather than every defender marching off at once — only
    /// formations beyond the first are eligible to advance. Interior sites
    /// (no route to non-owned ground) have nothing to hold, so every
    /// formation there is free to march. Among eligible destinations, the
    /// AI prefers the one held by the fewest real defending assets — pushing
    /// where the enemy is weakest — tie-broken by route id for determinism.
    pub(crate) fn tick_faction_deployment(&mut self) {
        let mut by_site: BTreeMap<(ActorId, LocationId), Vec<FormationId>> = BTreeMap::new();
        for (fid, formation) in &self.formations {
            let Some(at) = formation.current_site() else {
                continue;
            };
            let owner = formation.owner;
            if self.locations.get(&at).and_then(|l| l.controller) != Some(owner) {
                continue;
            }
            by_site.entry((owner, at)).or_default().push(*fid);
        }

        for ((owner, at), mut formations) in by_site {
            formations.sort();
            let mut routes: Vec<Route> = self
                .routes
                .values()
                .filter(|r| r.from == at)
                .cloned()
                .collect();
            routes.sort_by_key(|r| r.id);
            let is_frontline = routes
                .iter()
                .any(|r| self.locations.get(&r.to).and_then(|l| l.controller) != Some(owner));

            // Keep one garrison formation on a frontline site; interior
            // sites have nothing to hold.
            let eligible: Vec<FormationId> = if is_frontline {
                formations.into_iter().skip(1).collect()
            } else {
                formations
            };

            for fid in eligible {
                let target = routes
                    .iter()
                    .filter(|r| self.locations.get(&r.to).and_then(|l| l.controller) != Some(owner))
                    .min_by_key(|r| (self.defending_asset_count(r.to), r.id));
                if let Some(route) = target {
                    let route_id = route.id;
                    let _ = self.order_formation_march(fid, route_id);
                }
            }
        }
    }

    /// Real defending strength at a site: total assets across every
    /// formation stationed there, the same signal the deployment AI itself
    /// can see (no hidden knowledge of enemy strength).
    fn defending_asset_count(&self, site: LocationId) -> usize {
        self.formations
            .values()
            .filter(|f| f.current_site() == Some(site))
            .map(|f| f.assets.len())
            .sum()
    }
}
