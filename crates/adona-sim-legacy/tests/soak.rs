//! Long-run soak: drive a small but complete war economy for years of
//! simulated time and check that it stays consistent, deterministic, and
//! bounded.
//!
//! The scenario tests in `invariants.rs` run for tens of days. That is long
//! enough to prove a rule works once and far too short to notice state that
//! grows with every day the world has existed. This file exists to catch
//! that class of regression: the first version of this test was written
//! after a one-year run showed each day costing thirty times what the first
//! day did, because every yield line minted a new lot record daily and the
//! factory phase rescanned all of them per factory.

use adona_sim_legacy::actors::ActorKind;
use adona_sim_legacy::assets::{AssetKind, AssetOrigin, ComponentCategory, ComponentSlot};
use adona_sim_legacy::content::TieredChainSpec;
use adona_sim_legacy::goods::{LotState, QualityGrade, UnitOfMeasure};
use adona_sim_legacy::ids::{ActorId, LocationId};
use adona_sim_legacy::locations::{LocationKind, MineReserves};
use adona_sim_legacy::production::RecipeOutputs;
use adona_sim_legacy::toe::ToeSlot;
use adona_sim_legacy::World;

const FACTIONS: usize = 3;
const MATERIALS: [&str; 5] = ["Alpha", "Beta", "Gamma", "Delta", "Epsilon"];
const SOAK_DAYS: u64 = 1_000;
const CHECK_EVERY_DAYS: u64 = 100;

/// Three self-sufficient factions around one contested hub: each mines five
/// raw materials at home, refines and converts them into components, and
/// assembles those into mechs that fill formations which march and fight.
/// Every moving part of the daily tick is exercised with no outside input.
fn build_war_economy(seed: u64) -> World {
    let mut w = World::new(seed);

    let chains: Vec<_> = MATERIALS
        .iter()
        .map(|material| {
            w.generate_tiered_material_chain(&TieredChainSpec {
                material_name: (*material).to_string(),
                tier_names: vec!["Crude".into(), "Worked".into(), "Fine".into()],
                unit: UnitOfMeasure::Kilograms,
                base_price: 10,
                component_category: ComponentCategory::MechOrEquipment,
                refine_input_qty: 20,
                refine_output_qty: 16,
                refine_duration_days: 2,
                convert_input_qty: 20,
                convert_duration_days: 1,
            })
        })
        .collect();

    let slots: Vec<ComponentSlot> = MATERIALS
        .iter()
        .zip(&chains)
        .map(|(material, chain)| ComponentSlot {
            name: format!("{material} Slot"),
            accepts: chain.component_defs.clone(),
        })
        .collect();
    let mech = w
        .define_design("Soak Mech", AssetKind::Mech, slots, None, None)
        .unwrap();
    let line = w
        .define_design(
            "Soak Mech Line",
            AssetKind::FactoryTooling,
            vec![],
            None,
            Some(mech),
        )
        .unwrap();
    w.define_recipe(
        "Assemble Soak Mech",
        vec![],
        chains
            .iter()
            .map(|chain| chain.any_tier_requirement(1))
            .collect(),
        RecipeOutputs::SerialAssets {
            design: mech,
            count: 1,
        },
        3,
        Some(line),
    );

    let hub = w.create_location("Hub", LocationKind::Mine, (0, 0));
    let mut homes: Vec<(ActorId, LocationId)> = Vec::new();
    for i in 0..FACTIONS {
        let owner = w.create_actor(&format!("Faction {i}"), ActorKind::Faction, 100_000);
        let home = w.create_location(
            &format!("Home {i}"),
            LocationKind::City,
            (10 * (i as i64 + 1), 0),
        );
        w.set_territory_controller(home, Some(owner)).unwrap();
        w.create_route(home, hub, 2).unwrap();
        w.create_route(hub, home, 2).unwrap();
        for chain in &chains {
            w.add_location_yield(home, chain.commodities[0], 20, MineReserves::Infinite)
                .unwrap();
        }
        for _ in 0..3 {
            operational_factory(&mut w, owner, home);
        }
        let tooling = w
            .seed_asset(
                owner,
                line,
                home,
                QualityGrade::Standard,
                AssetOrigin::SeededHistorical {
                    note: "line".into(),
                },
                None,
            )
            .unwrap();
        let assembly = operational_factory(&mut w, owner, home);
        w.install_tooling(assembly, tooling, 0, 0).unwrap();

        let squad = w.define_toe_template(
            &format!("Squad {i}"),
            "soak",
            vec![ToeSlot {
                role: "line".into(),
                design: mech,
                count: 2,
            }],
        );
        for _ in 0..2 {
            for _ in 0..2 {
                w.seed_asset(
                    owner,
                    mech,
                    home,
                    QualityGrade::Standard,
                    AssetOrigin::SeededHistorical {
                        note: "garrison".into(),
                    },
                    None,
                )
                .unwrap();
            }
            w.try_assemble_formation(owner, squad, "Squad", home)
                .unwrap();
        }
        w.set_faction_goal(owner, squad, home).unwrap();
        homes.push((owner, home));
    }
    assert!(
        w.check_invariants().is_empty(),
        "the soak scenario must start consistent"
    );
    w
}

fn operational_factory(
    w: &mut World,
    owner: ActorId,
    site: LocationId,
) -> adona_sim_legacy::ids::FactoryId {
    let factory = w.create_factory(owner, site, 1).unwrap();
    for category in ComponentCategory::FACTORY_SLOTS {
        let def = w.define_component_def("Plant Sub-System", 1, category);
        let part = w
            .seed_component(
                owner,
                def,
                site,
                QualityGrade::Standard,
                AssetOrigin::SeededHistorical {
                    note: "plant".into(),
                },
            )
            .unwrap();
        w.fit_factory_component(factory, part).unwrap();
    }
    factory
}

fn active_lots(w: &World) -> usize {
    w.lots_iter()
        .filter(|l| l.state == LotState::Active)
        .count()
}

#[test]
fn a_war_economy_stays_consistent_and_bounded_over_years() {
    let mut w = build_war_economy(11);
    let mut battles = 0usize;
    let mut manufactured = 0usize;
    let mut seen_events = 0usize;
    let mut active_at_first_check = 0usize;

    for day in 1..=SOAK_DAYS {
        w.tick();
        if day % CHECK_EVERY_DAYS != 0 {
            continue;
        }
        let violations = w.check_invariants();
        assert!(
            violations.is_empty(),
            "day {day}: {} invariant violations, first: {:?}",
            violations.len(),
            violations.first()
        );
        for e in &w.events()[seen_events..] {
            match &e.kind {
                adona_sim_legacy::events::EventKind::BattleResolved { .. } => battles += 1,
                adona_sim_legacy::events::EventKind::ProductionCompleted {
                    output_assets, ..
                } => manufactured += output_assets.len(),
                _ => {}
            }
        }
        seen_events = w.events().len();
        if day == CHECK_EVERY_DAYS {
            active_at_first_check = active_lots(&w);
        }
    }

    // The world must actually have been doing something for the bound below
    // to mean anything: a dead economy trivially has no growth.
    assert!(
        manufactured > 50,
        "only {manufactured} mechs were manufactured in {SOAK_DAYS} days"
    );
    assert!(
        battles > 50,
        "only {battles} battles were fought in {SOAK_DAYS} days"
    );

    // Live stock is what tick phases walk. Each yield line keeps one open
    // pile, so the number of active lots tracks unprocessed intermediate
    // stock, not elapsed days. Ten times the elapsed time may not mean
    // anything close to ten times the live lots.
    let active_at_end = active_lots(&w);
    assert!(
        active_at_end <= active_at_first_check.max(1) * 4,
        "active lots grew from {active_at_first_check} at day {CHECK_EVERY_DAYS} to {active_at_end} at day {SOAK_DAYS}: live state is growing with elapsed time",
    );
}

#[test]
fn a_long_run_is_reproducible_from_its_seed() {
    let run = |seed: u64| {
        let mut w = build_war_economy(seed);
        for _ in 0..300 {
            w.tick();
        }
        w.state_digest()
    };
    assert_eq!(
        run(7),
        run(7),
        "same seed and same inputs must give the same world after a long run"
    );
    assert_ne!(
        run(7),
        run(8),
        "a different seed must be able to give a different world"
    );
}

/// The specific regression behind this file: a yield line tops up the pile
/// it is already filling instead of minting a new lot record every day, and
/// stops doing so the moment that pile is no longer simply sitting there.
#[test]
fn daily_yields_top_up_one_open_pile_and_never_touch_goods_that_moved_on() {
    let mut w = World::new(3);
    let owner = w.create_actor("Owner", ActorKind::Faction, 0);
    let rival = w.create_actor("Rival", ActorKind::Faction, 0);
    let mine = w.create_location("Mine", LocationKind::Mine, (0, 0));
    let ore = w.define_commodity("Ore", UnitOfMeasure::Kilograms, 1, 1);
    w.set_territory_controller(mine, Some(owner)).unwrap();
    w.add_location_yield(mine, ore, 20, MineReserves::Infinite)
        .unwrap();

    for _ in 0..10 {
        w.tick();
    }
    let piles: Vec<_> = w.lots_iter().filter(|l| l.commodity == ore).collect();
    assert_eq!(
        piles.len(),
        1,
        "ten days of one yield line must be one pile, not ten lot records"
    );
    assert_eq!(piles[0].quantity, 200);
    let first_pile = piles[0].id;
    let yields_logged = w
        .events()
        .iter()
        .filter(|e| {
            matches!(
                e.kind,
                adona_sim_legacy::events::EventKind::MineYield { .. }
            )
        })
        .count();
    assert_eq!(
        yields_logged, 10,
        "every day's addition must still be its own provenance event"
    );

    // Sold on: the pile now belongs to someone else, so the mine starts a
    // new one for its controller rather than adding to the buyer's goods.
    w.transfer_lot(first_pile, rival).unwrap();
    w.tick();
    assert_eq!(
        w.lot(first_pile).unwrap().quantity,
        200,
        "a lot that changed owner must never be topped up"
    );
    let owner_total: u64 = w
        .lots_iter()
        .filter(|l| l.commodity == ore && l.owner == owner)
        .map(|l| l.quantity)
        .sum();
    assert_eq!(owner_total, 20);
    assert!(w.check_invariants().is_empty());
}
