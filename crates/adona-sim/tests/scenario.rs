//! Scenarios: a whole starting world from one piece of data, map and all.
//!
//! The scenario read here is the one shipped in the repository's
//! `scenarios` folder: three made-up leagues on a generated map. It is
//! compiled into the test, so nothing is read from disk when it runs.

mod common;

use adona_sim::events::{Event, EventKind, EventSink, Reason};
use adona_sim::limits::Resource;
use adona_sim::scenario::ScenarioError;
use adona_sim::things::Holder;
use adona_sim::time::SimTime;
use adona_sim::{Scenario, SimError, World};
use common::total_money;
use serde_json::{json, Value};

const THREE_LEAGUES: &str = include_str!("../../../scenarios/three_leagues.json");
const DAY: u64 = 86_400;
const YEAR: u64 = 360 * DAY;

fn leagues() -> World {
    let scenario = Scenario::from_json(THREE_LEAGUES).expect("the scenario reads");
    scenario.build().expect("the scenario builds")
}

/// The shipped scenario with one change made to it.
fn changed(change: impl FnOnce(&mut Value)) -> Result<World, ScenarioError> {
    let mut value: Value = serde_json::from_str(THREE_LEAGUES).unwrap();
    change(&mut value);
    Scenario::from_json(&value.to_string())?.build()
}

fn tagged<'a>(
    world: &'a World,
    tag: &'a str,
) -> impl Iterator<Item = &'a adona_sim::places::Place> {
    world.places().filter(move |place| place.tags.contains(tag))
}

#[test]
fn a_scenario_builds_the_world_it_describes() {
    let world = leagues();
    world.check().unwrap();

    // Forty sites laid out and one place put down by hand, with a road
    // along every link and the one spur.
    assert_eq!(world.count(Resource::Places), 41);
    assert!(world.count(Resource::Routes) >= 40);
    let crossing = world.place_by_key("crossing").unwrap();
    assert_eq!(world.place(crossing).unwrap().name, "The Crossing");
    assert_eq!(world.routes_at(crossing).count(), 1);
    assert!(world.route_by_key("crossing.spur").is_some());

    // Each league holds its seat, a quarry next to it, and no more than
    // six sites in all.
    for (league, seat) in [
        ("north", "Northgate"),
        ("east", "Eastmere"),
        ("west", "Westfold"),
    ] {
        let actor = world.actor_by_key(league).unwrap();
        let held: Vec<_> = world
            .places()
            .filter(|place| place.controller == Some(actor))
            .collect();
        assert!((2..=6).contains(&held.len()), "{league}: {}", held.len());
        let capital = held.iter().find(|place| place.name == seat).unwrap();
        assert!(capital.tags.contains("town"));
        assert_eq!(
            held.iter()
                .filter(|place| place.tags.contains("quarry"))
                .count(),
            1
        );
    }
    // The north's second name went to the site nearest its seat, and
    // sites past the end of a list are named for their kind.
    let greyface = world
        .places()
        .find(|place| place.name == "Greyface")
        .unwrap();
    assert!(greyface.tags.contains("quarry"));
    assert!(world.places().any(|place| place.name == "Quarry 1"));

    // Ground beyond every league's reach is nobody's, and some of it is
    // ruins with stone under them.
    let wild = world.places().filter(|place| place.controller.is_none());
    assert!(wild.count() >= 10);
    assert!(tagged(&world, "ruin").all(|ruin| ruin.controller.is_none()));
    assert!(tagged(&world, "ruin").all(|ruin| world.deposits_at(ruin.id).count() == 1));

    // Every town has its own people and firms, works standing, and three
    // sets of standing instructions; every quarry one, and a saw fitted.
    let towns: Vec<_> = tagged(&world, "town").collect();
    let quarries: Vec<_> = tagged(&world, "quarry").collect();
    assert!(towns.len() >= 3);
    for town in &towns {
        let people = town.people.expect("a town has people");
        assert!((560..=640).contains(&people.workers));
        let households = world.actor(people.households).unwrap();
        assert_eq!(households.key, format!("{}.people", town.key));
        assert_eq!(households.name, format!("People of {}", town.name));
        let savings = world.funds(people.households).unwrap().0;
        assert!((25_000..=35_000).contains(&savings));
        let bakers = world.actor_by_key(&format!("{}.bakers", town.key)).unwrap();
        assert_eq!(
            world.actor(bakers).unwrap().name,
            format!("Bakers of {}", town.name)
        );
        assert_eq!(world.funds(bakers).unwrap().0, 200_000);
        assert_eq!(world.things().at(Holder::Place(town.id)).count(), 4);
        assert_eq!(world.deposits_at(town.id).count(), 2);
        assert!(world.steward_at(bakers, town.id).is_some());
        assert!(world
            .steward_at(town.controller.unwrap(), town.id)
            .is_some());
    }
    for quarry in &quarries {
        let face = world.things().at(Holder::Place(quarry.id)).next().unwrap();
        assert_eq!(world.things().parts(face.id).count(), 1);
    }
    assert_eq!(
        world.count(Resource::Stewards),
        (3 * towns.len() + quarries.len()) as u64
    );
    // Rolled amounts differ from town to town.
    let sizes: std::collections::BTreeSet<u64> = towns
        .iter()
        .map(|town| town.people.unwrap().workers)
        .collect();
    assert!(sizes.len() > 1);
}

#[test]
fn the_same_scenario_always_builds_the_same_world() {
    let digest = leagues().digest().unwrap();
    assert_eq!(leagues().digest().unwrap(), digest);
    let other = changed(|scenario| scenario["seed"] = json!(7)).unwrap();
    assert_ne!(other.digest().unwrap(), digest);

    // What was read can be written out and read back the same.
    let scenario = Scenario::from_json(THREE_LEAGUES).unwrap();
    let written = serde_json::to_string(&scenario).unwrap();
    assert_eq!(Scenario::from_json(&written).unwrap(), scenario);
}

#[derive(Default)]
struct Tally {
    purchases: i64,
    wages: i64,
    went_without: u64,
    made: u64,
}

impl EventSink for Tally {
    fn event(&mut self, event: Event) {
        match event.kind {
            EventKind::MoneyMoved { amount, reason, .. } => match reason {
                Reason::Purchase { .. } => self.purchases += amount.0,
                Reason::Wages { .. } => self.wages += amount.0,
                _ => {}
            },
            EventKind::WentShort { wanted, got, .. } => self.went_without += wanted - got,
            EventKind::Made { quantity, .. } => self.made += quantity,
            _ => {}
        }
    }
}

#[test]
fn a_built_scenario_runs_on_its_own() {
    let mut world = leagues();
    let supply = total_money(&world);
    let towns = tagged(&world, "town").count() as i64;

    let mut first = Tally::default();
    world.advance(SimTime(YEAR), &mut first).unwrap();
    world.check().unwrap();
    assert_eq!(total_money(&world), supply);
    assert_eq!(world.commands_applied(), 0);

    let mut second = Tally::default();
    world.advance(SimTime(2 * YEAR), &mut second).unwrap();
    world.check().unwrap();
    assert_eq!(total_money(&world), supply);

    // Every town feeds and clothes itself once its first harvest is in,
    // and its money keeps going round: in a year each town spends on
    // goods many times what its people and firms started with.
    assert!(first.went_without > 0);
    assert_eq!(second.went_without, 0);
    assert!(second.purchases > towns * 5_000_000, "{}", second.purchases);
    assert!(second.wages > towns * 5_000_000);
    assert!(second.made > 0);

    // The quarries cut stone to stock and then stand idle: nobody buys
    // it yet, and they do not dig for the sake of digging.
    for quarry in tagged(&world, "quarry") {
        let league = quarry.controller.unwrap();
        let stone: u64 = world
            .things()
            .owned_at(Holder::Place(quarry.id), league)
            .map(|thing| thing.quantity())
            .sum();
        // The face itself counts for one.
        assert!((3_000..=6_500).contains(&stone), "{stone}");
    }
    // No league has run dry or swallowed everything.
    for league in ["north", "east", "west"] {
        let funds = world.funds(world.actor_by_key(league).unwrap()).unwrap().0;
        assert!(funds > 100_000 && funds < supply / 2, "{league}: {funds}");
    }
}

#[test]
fn a_name_that_leads_nowhere_is_reported_with_where_it_was_written() {
    let refused = changed(|scenario| {
        scenario["recipes"][2]["inputs"][0]["commodity"] = json!("rye");
    });
    assert_eq!(
        refused.unwrap_err(),
        ScenarioError::Unknown {
            what: "commodity",
            key: "rye".into(),
            within: "recipe \"bake\"".into(),
        }
    );

    let refused = changed(|scenario| {
        scenario["kinds"][0]["works"][2]["owner"] = json!("@millers");
    });
    let error = refused.unwrap_err();
    assert!(
        matches!(&error, ScenarioError::Unknown { what: "firm", key, .. } if key == "@millers"),
        "{error}"
    );
    assert!(error.to_string().contains("of kind \"town\""), "{error}");

    let refused = changed(|scenario| {
        scenario["map"]["realms"][1]["seat"] = json!("city");
    });
    assert!(matches!(
        refused.unwrap_err(),
        ScenarioError::Unknown {
            what: "kind of site",
            ..
        }
    ));

    let refused = changed(|scenario| {
        scenario["routes"][0]["b"] = json!("site.400");
    });
    assert!(matches!(
        refused.unwrap_err(),
        ScenarioError::Unknown { what: "place", .. }
    ));
}

#[test]
fn a_scenario_that_cannot_be_meant_is_refused() {
    // A mistyped field is not passed over.
    let refused = changed(|scenario| {
        scenario["kinds"][0]["peeple"] = json!({});
    });
    assert!(matches!(refused.unwrap_err(), ScenarioError::Unreadable(_)));
    assert!(matches!(
        Scenario::from_json("not a scenario"),
        Err(ScenarioError::Unreadable(_))
    ));

    // Works that belong to whoever holds the site cannot stand where
    // nobody does.
    let refused = changed(|scenario| {
        scenario["map"]["wilds"] = json!([{ "kind": "quarry", "weight": 1 }]);
    });
    assert!(matches!(
        refused.unwrap_err(),
        ScenarioError::Invalid { .. }
    ));

    let refused = changed(|scenario| {
        scenario["map"]["ways"][0]["stretch"] = json!(9_000);
    });
    assert!(matches!(
        refused.unwrap_err(),
        ScenarioError::Invalid { .. }
    ));

    let refused = changed(|scenario| {
        scenario["map"]["layout"]["sites"] = json!(2);
    });
    assert!(matches!(
        refused.unwrap_err(),
        ScenarioError::Invalid { .. }
    ));

    // The world's own rules still hold: a recipe that makes more than it
    // takes in is refused by the catalog, and the scenario says which.
    let refused = changed(|scenario| {
        scenario["recipes"][2]["outputs"][0]["quantity"] = json!(400);
    });
    let error = refused.unwrap_err();
    assert!(
        matches!(&error, ScenarioError::Refused { within, .. } if within == "recipe \"bake\""),
        "{error}"
    );

    // And so do its limits: a map too big for them stops before it is
    // laid out.
    let refused = changed(|scenario| {
        scenario["limits"] = json!({ "places": 30 });
    });
    assert_eq!(
        refused.unwrap_err(),
        ScenarioError::Refused {
            error: SimError::LimitReached {
                what: Resource::Places,
                count: 41,
                limit: 30,
            },
            within: "the map".into(),
        }
    );
}
