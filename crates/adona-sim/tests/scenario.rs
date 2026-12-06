//! Scenarios: a whole starting world from one piece of data, map and all.
//!
//! The scenario read here is the one shipped in the repository's
//! `scenarios` folder: three made-up leagues on a generated map. It is
//! compiled into the test, so nothing is read from disk when it runs.

mod common;

use adona_sim::events::{Event, EventKind, EventSink, Reason};
use adona_sim::ids::{PartyId, PlaceId, ThingId};
use adona_sim::limits::Resource;
use adona_sim::marshals::{Orders, Strike};
use adona_sim::parties::Whereabouts;
use adona_sim::rounds::Round;
use adona_sim::scenario::ScenarioError;
use adona_sim::stewards::Duty;
use adona_sim::things::Holder;
use adona_sim::time::{SimTime, Span};
use adona_sim::{Action, Command, Scenario, SimError, World};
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

/// The shipped scenario with nobody left to decide anything: no league
/// has standing orders for its forces, and no armoury is told to make
/// more of them. What a test then orders by hand is all that happens.
fn quiet() -> World {
    changed(|scenario| {
        for actor in scenario["actors"].as_array_mut().unwrap() {
            actor.as_object_mut().unwrap().remove("marshal");
        }
        for kind in scenario["kinds"].as_array_mut().unwrap() {
            let Some(stewards) = kind.get_mut("stewards").and_then(Value::as_array_mut) else {
                continue;
            };
            for steward in stewards {
                steward["duties"]
                    .as_array_mut()
                    .unwrap()
                    .retain(|duty| duty["recipe"] != json!("arm"));
            }
        }
    })
    .expect("the scenario builds without its marshals")
}

/// The round that starts from a place, and its second stop.
fn round_from(world: &World, place: PlaceId) -> (&Round, PlaceId) {
    let round = world
        .rounds()
        .find(|round| round.stops[0].place == place)
        .expect("a round starts here");
    (round, round.stops[1].place)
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
    // sets of standing instructions. Every quarry has one, a saw fitted,
    // and a cart on a round to its league's seat.
    let towns: Vec<_> = tagged(&world, "town").collect();
    let quarries: Vec<_> = tagged(&world, "quarry").collect();
    assert!(towns.len() >= 3);
    for town in &towns {
        let people = town.people.expect("a town has people");
        assert!((560..=640).contains(&people.workers));
        let households = world.actor(people.households).unwrap();
        assert_eq!(households.key, format!("{}.people", town.key));
        assert_eq!(households.name, format!("People of {}", town.name));
        // What they began with, and the first week's pay of each watch
        // raised here: twelve people at sixty coin a day, less the
        // twentieth their league takes of wages.
        let watch_pay = 12 * 60 * 7 * 19 / 20;
        let paid = watch_pay * (people.serving / 12) as i64;
        let savings = world.funds(people.households).unwrap().0 - paid;
        assert!((25_000..=35_000).contains(&savings), "{savings}");
        let bakers = world.actor_by_key(&format!("{}.bakers", town.key)).unwrap();
        assert_eq!(
            world.actor(bakers).unwrap().name,
            format!("Bakers of {}", town.name)
        );
        assert_eq!(world.funds(bakers).unwrap().0, 200_000);
        // Five works, and the league's three weeks of bread for the watch.
        assert_eq!(world.things().at(Holder::Place(town.id)).count(), 6);
        assert_eq!(world.deposits_at(town.id).count(), 2);
        assert!(world.steward_at(bakers, town.id).is_some());
        assert!(world
            .steward_at(town.controller.unwrap(), town.id)
            .is_some());
    }
    for quarry in &quarries {
        let league = quarry.controller.unwrap();
        let fitted = world
            .things()
            .at(Holder::Place(quarry.id))
            .filter(|thing| world.things().parts(thing.id).count() == 1);
        assert_eq!(fitted.count(), 1);
        assert_eq!(quarry.people.unwrap().workers, 60);

        let (round, seat) = round_from(&world, quarry.id);
        assert_eq!(round.actor, league);
        assert_eq!(round.stops.len(), 2);
        let party = world.party(round.party).unwrap();
        assert_eq!(party.owner, league);
        assert_eq!(world.things().at(Holder::Party(party.id)).count(), 1);
        // `@seat` was read as the seat of the league the quarry is in.
        let capital = world.place(seat).unwrap();
        assert_eq!(capital.controller, Some(league));
        assert!(capital.tags.contains("town"));
        assert!(
            ["Northgate", "Eastmere", "Westfold"].contains(&capital.name.as_str()),
            "{}",
            capital.name
        );
        // What the quarry has its league buy at the seat was added to
        // the orders the seat already had: one steward there, with the
        // town's six duties and the quarry's two.
        assert_eq!(world.steward_at(league, seat).unwrap().tasks.len(), 8);
        assert_eq!(world.steward_at(league, quarry.id).unwrap().tasks.len(), 4);
    }
    // Every quarry has its stone cart and every post its supply cart.
    let posts = tagged(&world, "post").count();
    assert_eq!(
        world.count(Resource::Rounds),
        (quarries.len() + posts) as u64
    );

    // The three leagues begin at war with one another, each way round,
    // and with nobody else. Every town and post has a watch holding it,
    // so nothing is being taken; the quarries have nobody.
    let leagues: Vec<_> = ["north", "east", "west"]
        .iter()
        .map(|key| world.actor_by_key(key).unwrap())
        .collect();
    assert_eq!(world.count(Resource::Hostilities), 6);
    for a in &leagues {
        for b in &leagues {
            assert_eq!(world.at_war(*a, *b), a != b);
        }
    }
    assert_eq!(world.rules().claim_after, Some(Span(5 * DAY)));
    for place in tagged(&world, "town").chain(tagged(&world, "post")) {
        let holders = world.holders_at(place.id);
        assert_eq!(holders.into_iter().next(), place.controller);
        // Each watch is twelve people. A town's are its own; a post has
        // nobody living at it, and its watch was raised at the seat.
        let watch = world.party(watch_at(&world, place.id)).unwrap();
        let crew = watch.crew.expect("the watch is manned");
        assert_eq!(crew.count, 12);
        let home = world.place(crew.home).unwrap();
        assert_eq!(home.controller, place.controller);
        if place.tags.contains("town") {
            assert_eq!(crew.home, place.id);
        } else {
            assert!(home.tags.contains("town"));
        }
    }
    // Every seat counts its own watch and one for each post it mans.
    let serving: u64 = towns.iter().map(|town| town.people.unwrap().serving).sum();
    let watches = tagged(&world, "town").chain(tagged(&world, "post")).count();
    assert_eq!(serving, 12 * watches as u64);
    assert_eq!(world.rules().pay_every, Some(Span(7 * DAY)));
    // And each uses up seven kilos of bread a week, of which it starts
    // with three weeks' worth where it stands.
    assert_eq!(world.rules().supply_every, Some(Span(7 * DAY)));
    let bread = world.catalog().commodity_by_key("bread").unwrap();
    for place in tagged(&world, "town").chain(tagged(&world, "post")) {
        let watch = watch_at(&world, place.id);
        assert_eq!(world.upkeep_of(watch).unwrap().get(&bread), Some(&7));
        let league = place.controller.unwrap();
        let rations = world
            .things()
            .quantity(Holder::Place(place.id), league, bread);
        assert_eq!(rations, 21);
        // On its own ground it fights a quarter above its strength.
        assert_eq!(world.strength_of(watch).unwrap(), 12);
    }
    let fighting = world.rules().fighting.expect("the leagues can fight");
    assert_eq!(fighting.every, Span(DAY));
    // And taking a place takes what the enemy has there.
    assert!(world.rules().spoils);
    for quarry in &quarries {
        assert!(world.holders_at(quarry.id).is_empty());
    }
    assert_eq!(world.claims().count(), 0);
    // Every garrison stands on its own league's ground: nobody fights.
    assert_eq!(world.battles().count(), 0);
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

    // Each league has left its forces standing orders: a watch on every
    // place, no more than ten under arms, and whatever can be spared
    // sent where it is half as good again as what it expects to meet,
    // with four weeks' bread.
    let watch = world.catalog().design_by_key("watch").unwrap();
    assert_eq!(world.count(Resource::Marshals), 3);
    for league in &leagues {
        let marshal = world.marshal_of(*league).expect("a league has a marshal");
        assert_eq!(marshal.every, Span(DAY));
        assert_eq!(
            marshal.orders,
            Orders {
                design: watch,
                guard: 1,
                most: Some(10),
                strike: Some(Strike {
                    odds: 150,
                    packs: 4,
                    free_ground: false,
                }),
            }
        );
        assert!(marshal.columns.is_empty());
    }

    // Each league starts with the lie of the land. It watches the places
    // it controls and knows every other as it stands on the first day,
    // down to the watch an enemy keeps in its towns.
    let places = world.places().count();
    for key in ["north", "east", "west"] {
        let league = world.actor_by_key(key).unwrap();
        assert_eq!(world.known_to(league).count(), places);
        for place in world.places() {
            let known = world.knows(league, place.id).unwrap().expect("charted");
            assert_eq!(known.watching, place.controller == Some(league));
            assert_eq!((known.at, known.from), (SimTime(0), None));
            assert_eq!(known.controller, place.controller);
        }
        for town in towns.iter().filter(|town| town.controller != Some(league)) {
            let known = world.knows(league, town.id).unwrap().unwrap();
            let theirs = known.forces[&town.controller.unwrap()];
            assert_eq!(theirs.holding.strength, 12);
        }
    }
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

#[derive(Debug, Default)]
struct Tally {
    purchases: i64,
    wages: i64,
    went_without: u64,
    made: u64,
    /// People added where nothing was wanting, and lost where it was.
    grown: u64,
    starved: u64,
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
            EventKind::PeopleChanged { was, now, .. } => {
                self.grown += now.saturating_sub(was);
                self.starved += was.saturating_sub(now);
            }
            _ => {}
        }
    }
}

#[test]
fn a_built_scenario_runs_on_its_own() {
    let mut world = quiet();
    let supply = total_money(&world);
    let towns = tagged(&world, "town").count() as i64;
    let living = |world: &World| -> u64 {
        world
            .places()
            .filter_map(|place| place.people)
            .map(|people| people.workers)
            .sum()
    };
    let began = living(&world);

    let mut first = Tally::default();
    world.advance(SimTime(YEAR), &mut first).unwrap();
    world.check().unwrap();
    assert_eq!(total_money(&world), supply);
    assert_eq!(world.inputs_applied(), 0);

    let mut second = Tally::default();
    world.advance(SimTime(2 * YEAR), &mut second).unwrap();
    world.check().unwrap();
    assert_eq!(total_money(&world), supply);

    // Every town feeds and clothes itself once its first harvest is in,
    // and its money keeps going round: in a year each town spends on
    // goods many times what its people and firms started with.
    assert!(first.went_without > 0);
    // People who want for nothing grow in number until something runs
    // short, so a second year without any want at all is not to be had:
    // a quarry outgrows what its cart brings and is cut back. It comes
    // to next to nothing beside the first year's.
    assert!(
        second.went_without * 100 < first.went_without,
        "{} and {}",
        second.went_without,
        first.went_without
    );
    assert!(second.grown > 10 * second.starved.max(1), "{second:?}");
    // About two in a hundred a year, less what the first weeks cost.
    let now = living(&world);
    assert_eq!(
        now,
        began + first.grown + second.grown - first.starved - second.starved
    );
    assert!(now > began && now < began + began / 20, "{began} to {now}");
    assert!(second.purchases > towns * 5_000_000, "{}", second.purchases);
    assert!(second.wages > towns * 5_000_000);
    assert!(second.made > 0);

    // With nobody giving an order, each quarry's dressed stone is carted
    // to its league's seat, and bread and cloth bought there come back
    // for its people. The stone cut in two years is nearly all at the
    // seat, and little is left lying at the face.
    let dressed = world.catalog().commodity_by_key("stone.1").unwrap();
    let bread = world.catalog().commodity_by_key("bread").unwrap();
    for quarry in tagged(&world, "quarry") {
        let league = quarry.controller.unwrap();
        let (_, seat) = round_from(&world, quarry.id);
        let lying = |place: PlaceId, commodity| {
            world
                .things()
                .quantity(Holder::Place(place), league, commodity)
        };
        let carted = lying(seat, dressed);
        assert!((250_000..=288_000).contains(&carted), "{carted}");
        assert!(lying(quarry.id, dressed) <= 2_000);
        // It is kept supplied and not buried: never more bread there
        // than the round is told to fill it to.
        assert!(lying(quarry.id, bread) <= 72);
        // What its people are paid comes back for what they buy, where
        // wages with nothing to spend them on would only pile up.
        let savings = world.funds(quarry.people.unwrap().households).unwrap().0;
        assert!(savings < 10_000, "{savings}");
    }
    // No league has run dry or swallowed everything.
    for league in ["north", "east", "west"] {
        let funds = world.funds(world.actor_by_key(league).unwrap()).unwrap().0;
        assert!(funds > 100_000 && funds < supply / 2, "{league}: {funds}");
    }
}

#[test]
fn leagues_left_to_themselves_go_to_war() {
    let mut world = leagues();
    let supply = total_money(&world);
    let mut events: Vec<Event> = Vec::new();
    world.advance(SimTime(100 * DAY), &mut events).unwrap();
    world.check().unwrap();
    // Nobody gave an order, and no money was made or lost by any of it.
    assert_eq!(world.inputs_applied(), 0);
    assert_eq!(total_money(&world), supply);

    let name = |place: PlaceId| world.place(place).unwrap().name.clone();
    let league = |actor| world.actor(actor).unwrap().key.clone();
    let mut sent = 0;
    let mut turned_back = 0;
    let mut reliefs: Vec<(String, String)> = Vec::new();
    let mut taken: Vec<(String, String, String)> = Vec::new();
    for event in &events {
        match event.kind {
            EventKind::ColumnSent { party, to, .. } => {
                sent += 1;
                // Where a league sent one of its own places a guard.
                let Some(owner) = events.iter().find_map(|formed| match formed.kind {
                    EventKind::PartyFormed {
                        party: this, owner, ..
                    } if this == party => Some(owner),
                    _ => None,
                }) else {
                    continue;
                };
                if tagged(&world, "quarry").any(|quarry| quarry.id == to) && reliefs.len() < 3 {
                    reliefs.push((league(owner), name(to)));
                }
            }
            EventKind::ColumnTurnedBack { .. } => turned_back += 1,
            EventKind::PlaceTaken {
                place,
                from: Some(from),
                by,
            } => taken.push((name(place), league(from), league(by))),
            _ => {}
        }
    }
    let told = |rows: &[(&str, &str)]| -> Vec<(String, String)> {
        rows.iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    };
    // The first watch each armoury turns out goes to that league's own
    // quarry, which had no guard.
    assert_eq!(
        reliefs,
        told(&[
            ("north", "Greyface"),
            ("west", "Quarry 2"),
            ("east", "Quarry 1")
        ])
    );
    // The next ones go after each other's quarries, find them guarded
    // now, and come home again without a fight.
    assert!(turned_back >= 3, "{turned_back}");
    assert!(sent > turned_back);
    // Once two can go together they are sent where one watch was seen,
    // and three places change hands inside the first hundred days: the
    // East loses its seat and its quarry, and takes the North's quarry.
    let taken: Vec<(&str, &str, &str)> = taken
        .iter()
        .map(|(place, from, by)| (place.as_str(), from.as_str(), by.as_str()))
        .collect();
    assert_eq!(
        taken,
        vec![
            ("Quarry 1", "east", "west"),
            ("Eastmere", "east", "north"),
            ("Greyface", "north", "east"),
        ]
    );
}

#[test]
fn a_league_with_a_temper_is_left_alone_until_it_is_crossed() {
    // Only North and West are at war. East minds being made war on and
    // having its ground held, and is otherwise as it ships: an armoury,
    // and a marshal with leave to strike.
    let mut world = changed(|scenario| {
        scenario["wars"] = json!([["north", "west"]]);
        for actor in scenario["actors"].as_array_mut().unwrap() {
            if actor["key"] == json!("east") {
                actor["temper"] = json!({ "war": true, "holding": true });
            }
        }
    })
    .expect("the scenario builds with a temper in it");
    let supply = total_money(&world);
    let east = world.actor_by_key("east").unwrap();
    let west = world.actor_by_key("west").unwrap();
    assert!(world.temper_of(east).is_some());
    let holds = |world: &World, actor| -> Vec<PlaceId> {
        world
            .places()
            .filter(|place| place.controller == Some(actor))
            .map(|place| place.id)
            .collect()
    };
    let easts = holds(&world, east);
    let easts_columns = |world: &World, events: &[Event]| -> Vec<PlaceId> {
        events
            .iter()
            .filter_map(|event| match event.kind {
                EventKind::ColumnSent { party, to, .. }
                    if world.party(party).is_ok_and(|party| party.owner == east) =>
                {
                    Some(to)
                }
                _ => None,
            })
            .collect()
    };

    // Two hundred days of its neighbours' war. East raises its watches
    // and guards what is its own, and that is all: nothing of East's
    // goes anywhere that is not East's, nobody comes for East, and it
    // holds at the end exactly what it held at the start.
    let mut events: Vec<Event> = Vec::new();
    world.advance(SimTime(200 * DAY), &mut events).unwrap();
    world.check().unwrap();
    assert!(events
        .iter()
        .any(|event| matches!(event.kind, EventKind::BattleBegun { .. })));
    let sent = easts_columns(&world, &events);
    assert!(!sent.is_empty());
    assert!(sent.iter().all(|to| easts.contains(to)), "{sent:?}");
    assert!(!world.at_war(east, west));
    assert_eq!(holds(&world, east), easts);

    // West makes war on East. East is hostile to West from that moment,
    // by nobody's order.
    let wests = holds(&world, west);
    let declare = Command {
        actor: west,
        action: Action::SetStance {
            toward: east,
            hostile: true,
        },
    };
    world.apply(&declare).unwrap();
    assert!(world.is_hostile(east, west));
    assert_eq!(world.grudges().collect::<Vec<_>>(), vec![(east, west)]);

    // And what East can spare marches on what West holds.
    let mut events: Vec<Event> = Vec::new();
    world.advance(SimTime(300 * DAY), &mut events).unwrap();
    world.check().unwrap();
    let sent = easts_columns(&world, &events);
    assert!(sent.iter().any(|to| wests.contains(to)), "{sent:?}");
    assert_eq!(total_money(&world), supply);
}

/// The quarry face at a quarry: the one thing there with a part fitted.
fn face_at(world: &World, quarry: PlaceId) -> ThingId {
    world
        .things()
        .at(Holder::Place(quarry))
        .find(|thing| world.things().parts(thing.id).count() == 1)
        .expect("a quarry has a face")
        .id
}

/// The watch holding a place, which is its controller's.
fn watch_at(world: &World, place: PlaceId) -> PartyId {
    world
        .parties_at(place)
        .find(|party| world.is_holding(party.id))
        .expect("a watch holds the place")
        .id
}

#[test]
fn a_league_takes_an_enemys_quarry_by_marching_on_it() {
    let mut world = quiet();
    let supply = total_money(&world);
    let north = world.actor_by_key("north").unwrap();
    let east = world.actor_by_key("east").unwrap();
    let northgate = world
        .places()
        .find(|place| place.name == "Northgate")
        .unwrap()
        .id;
    let quarry = tagged(&world, "quarry")
        .find(|place| place.controller == Some(east))
        .unwrap()
        .id;
    let (_, eastmere) = round_from(&world, quarry);
    let dressed = world.catalog().commodity_by_key("stone.1").unwrap();
    let carted = |world: &World| {
        world
            .things()
            .quantity(Holder::Place(eastmere), east, dressed)
    };

    // A year of peace and quiet first, so the quarry is in full swing.
    world.advance_to(SimTime(YEAR)).unwrap();
    let face = face_at(&world, quarry);
    assert_eq!(world.jobs_at(face).count(), 2);

    // Northgate's watch leaves its post and marches on the quarry.
    // Northgate itself is left with nobody holding it, which costs
    // nothing while no enemy comes.
    let watch = watch_at(&world, northgate);
    // It eats on the march and at the quarry, where North has no stores,
    // so it takes what bread North has lying at Northgate with it. With
    // none it would go hungry on the first supply day out, could hold
    // nothing, and the claim would lapse.
    let bread = world.catalog().commodity_by_key("bread").unwrap();
    let company = world
        .things()
        .at(Holder::Party(watch))
        .next()
        .expect("the watch has a member")
        .id;
    let rations: Vec<ThingId> = world
        .things()
        .piles(Holder::Place(northgate), north, bread)
        .map(|pile| pile.id)
        .collect();
    for pile in rations {
        let pack = Command {
            actor: north,
            action: Action::Stow {
                thing: pile,
                quantity: None,
                into: company,
            },
        };
        world.apply(&pack).unwrap();
    }
    let packed = world
        .things()
        .quantity(Holder::Inside(company), north, bread);
    assert!(packed >= 14, "{packed}");
    let speeds = world.party_speeds(watch).unwrap();
    let steps = world
        .fastest_way(&speeds, northgate, quarry)
        .unwrap()
        .expect("the roads join every site");
    let orders = Command {
        actor: north,
        action: Action::Travel {
            party: watch,
            steps,
        },
    };
    world.apply(&orders).unwrap();
    assert!(world.holders_at(northgate).is_empty());
    let mut days = 0;
    while world.party(watch).unwrap().whereabouts != Whereabouts::At(quarry) {
        days += 1;
        assert!(days < 30, "the watch never arrived");
        world.advance_to(SimTime(YEAR + days * DAY)).unwrap();
    }
    world.check().unwrap();

    // Standing in the quarry takes nothing. Holding it starts the claim,
    // because East has nobody there to hold it against them.
    assert_eq!(world.claims().count(), 0);
    let hold = Command {
        actor: north,
        action: Action::Hold { party: watch },
    };
    world.apply(&hold).unwrap();
    let claim = *world.claim_at(quarry).expect("the claim is running");
    assert_eq!(claim.by, north);
    let taken = claim.since.seconds() + 5 * DAY;

    world.advance_to(SimTime(taken - 1)).unwrap();
    assert_eq!(world.place(quarry).unwrap().controller, Some(east));
    assert_eq!(world.things().get(face).unwrap().owner, east);
    // What East's steward at the quarry has been told to do, for later.
    let steward = world.steward_at(east, quarry).expect("East has one");
    let every = steward.every;
    let duties: Vec<Duty> = steward.tasks.iter().map(|task| task.duty).collect();
    let before = carted(&world);
    let mut after: Vec<Event> = Vec::new();
    world
        .advance(SimTime(taken + 20 * DAY), &mut after)
        .unwrap();
    world.check().unwrap();
    assert_eq!(world.place(quarry).unwrap().controller, Some(north));
    assert_eq!(total_money(&world), supply);
    // East knows it has lost the quarry, and to what: North's watch,
    // which is on its own ground there now. West has had nobody near and
    // still thinks the quarry is East's, as it was on the first day.
    let lost = world.knows(east, quarry).unwrap().unwrap();
    assert_eq!(lost.controller, Some(north));
    assert_eq!(lost.forces[&north].holding.strength, 12);
    let west = world.actor_by_key("west").unwrap();
    let stale = world.knows(west, quarry).unwrap().unwrap();
    assert_eq!((stale.at, stale.controller), (SimTime(0), Some(east)));
    assert!(!stale.forces.contains_key(&north));

    // The quarry fell with everything East had standing there: the face
    // with its saw, the stone already cut and the stores. What East's
    // steward there had been told to do went with them, so the steward
    // is North's now, with the same duties.
    assert!(after.iter().any(|event| matches!(
        event.kind,
        EventKind::Seized { place, from, by, .. }
            if place == quarry && from == east && by == north
    )));
    assert!(after.iter().any(|event| matches!(
        event.kind,
        EventKind::StewardHandedOver { place, from, to, .. }
            if place == quarry && from == east && to == north
    )));
    assert!(world.steward_at(east, quarry).is_none());
    let steward = world.steward_at(north, quarry).expect("North has it");
    assert_eq!(steward.every, every);
    let kept: Vec<Duty> = steward.tasks.iter().map(|task| task.duty).collect();
    assert_eq!(kept, duties);
    assert_eq!(world.things().get(face).unwrap().owner, north);
    // The stone reaching Eastmere stops: a load already on the road, and
    // no more.
    let stopped = carted(&world);
    assert!(stopped - before <= 2_000, "{}", stopped - before);

    // The face went on cutting for North, on North's ground, with the
    // same people, and North paid them for it.
    assert!(after.iter().any(|event| matches!(
        event.kind,
        EventKind::JobStarted { facility, operator, .. }
            if facility == face && operator == north
    )));
    let folk = world.place(quarry).unwrap().people.unwrap().households;
    let folk = world.actor(folk).unwrap().treasury;
    let from = world.actor(north).unwrap().treasury;
    assert!(after.iter().any(|event| matches!(
        event.kind,
        EventKind::MoneyMoved { from: payer, to, reason: Reason::Wages { .. }, .. }
            if payer == from && to == folk
    )));
    // It cut until North had the 2,000 kg of dressed stone the steward
    // is to keep in stock, and there it stopped: North has no cart to
    // take any away.
    let mine = |world: &World| {
        world
            .things()
            .quantity(Holder::Place(quarry), north, dressed)
    };
    let full = mine(&world);
    assert!(full >= 2_000, "{full}");
    assert_eq!(world.jobs_at(face).count(), 0);

    // Wages are not bread. The steward sold the quarry's people what
    // bread fell with the quarry, and nothing decides for North that a
    // cart should bring more, so they have money and nothing to buy.
    assert_eq!(
        world.things().quantity(Holder::Place(quarry), north, bread),
        0
    );
    let short = after
        .iter()
        .filter(|event| matches!(event.kind, EventKind::WentShort { place, .. } if place == quarry))
        .count();
    assert!(short > 0);
    // The other leagues' quarries are untouched.
    let west = world.actor_by_key("west").unwrap();
    let theirs = tagged(&world, "quarry")
        .find(|place| place.controller == Some(west))
        .unwrap()
        .id;
    assert_eq!(world.jobs_at(face_at(&world, theirs)).count(), 2);

    // Nothing changes after that: no more stone for East, and none cut
    // for North while its stock stands full.
    world.advance_to(SimTime(taken + 60 * DAY)).unwrap();
    world.check().unwrap();
    assert_eq!(carted(&world), stopped);
    assert_eq!(mine(&world), full);
    assert_eq!(total_money(&world), supply);
}

#[test]
fn a_garrison_on_its_own_ground_beats_off_an_even_attack() {
    let mut world = quiet();
    let supply = total_money(&world);
    let north = world.actor_by_key("north").unwrap();
    let east = world.actor_by_key("east").unwrap();
    let place = |name: &str| world.places().find(|place| place.name == name).unwrap().id;
    let (northgate, eastmere) = (place("Northgate"), place("Eastmere"));
    let member = |world: &World, party: PartyId| {
        world
            .things()
            .at(Holder::Party(party))
            .next()
            .expect("the watch has a member")
            .id
    };
    let garrison = watch_at(&world, eastmere);
    let defender = member(&world, garrison);
    let watch = watch_at(&world, northgate);
    let company = member(&world, watch);

    // Northgate's watch packs North's bread there and marches on
    // Eastmere, which has a watch of its own.
    let bread = world.catalog().commodity_by_key("bread").unwrap();
    let rations: Vec<ThingId> = world
        .things()
        .piles(Holder::Place(northgate), north, bread)
        .map(|pile| pile.id)
        .collect();
    for pile in rations {
        let pack = Command {
            actor: north,
            action: Action::Stow {
                thing: pile,
                quantity: None,
                into: company,
            },
        };
        world.apply(&pack).unwrap();
    }
    let speeds = world.party_speeds(watch).unwrap();
    let steps = world
        .fastest_way(&speeds, northgate, eastmere)
        .unwrap()
        .expect("the roads join every site");
    let orders = Command {
        actor: north,
        action: Action::Travel {
            party: watch,
            steps,
        },
    };
    world.apply(&orders).unwrap();
    let mut days = 0;
    while world.party(watch).unwrap().whereabouts != Whereabouts::At(eastmere) {
        days += 1;
        assert!(days < 30, "the watch never arrived");
        world.advance_to(SimTime(days * DAY)).unwrap();
    }
    world.check().unwrap();

    // Arriving starts nothing. Holding where an enemy holds is the
    // attack.
    assert_eq!(world.battles().count(), 0);
    let hold = Command {
        actor: north,
        action: Action::Hold { party: watch },
    };
    world.apply(&hold).unwrap();
    let began = world.battle_at(eastmere).expect("they fight").since;
    assert_eq!(world.claims().count(), 0);
    // The same company on either side, but East's is on its own ground,
    // which the scenario makes worth a quarter more.
    assert_eq!(world.strength_of(watch).unwrap(), 10);
    assert_eq!(world.strength_of(garrison).unwrap(), 12);

    // A watch takes 60. After four rounds both still stand; the fifth is
    // the attacker's last, and the garrison is left with 50 of its 60
    // taken.
    world
        .advance_to(SimTime(began.seconds() + 4 * DAY))
        .unwrap();
    assert_eq!(world.harm_of(company), 48);
    assert_eq!(world.harm_of(defender), 40);
    let home = world.place(northgate).unwrap().people.unwrap();
    let mut last: Vec<Event> = Vec::new();
    world
        .advance(SimTime(began.seconds() + 5 * DAY), &mut last)
        .unwrap();
    world.check().unwrap();
    assert!(world.party(watch).is_err());
    assert!(world.things().get(company).is_err());
    assert!(world.battle_at(eastmere).is_none());
    assert!(world.is_holding(garrison));
    assert_eq!(world.harm_of(defender), 50);
    assert_eq!(world.place(eastmere).unwrap().controller, Some(east));
    assert_eq!(total_money(&world), supply);

    // Half of its twelve do not come home to Northgate; the other six
    // are back among its workers.
    assert!(last.iter().any(|event| matches!(
        event.kind,
        EventKind::CrewFell {
            home,
            dead: 6,
            spared: 6,
            ..
        } if home == northgate
    )));
    // Whatever else became of Northgate's numbers that day came of how
    // its people ate, and is told apart.
    let (mut grown, mut starved) = (0, 0);
    for event in &last {
        if let EventKind::PeopleChanged { place, was, now } = event.kind {
            if place == northgate {
                grown += now.saturating_sub(was);
                starved += was.saturating_sub(now);
            }
        }
    }
    let after = world.place(northgate).unwrap().people.unwrap();
    assert_eq!(after.workers + starved, home.workers - 6 + grown);
    assert_eq!(after.serving, home.serving - 12);
    // It packed three weeks' bread and was out for one supply day. The
    // other two weeks' lies at Eastmere where it fell, still North's.
    let left = world
        .things()
        .quantity(Holder::Place(eastmere), north, bread);
    assert_eq!(left, 14);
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

    // A round is made of the kind's own works and stops at real places.
    let refused = changed(|scenario| {
        scenario["kinds"][1]["rounds"][0]["carts"] = json!(["barrow"]);
    });
    let error = refused.unwrap_err();
    assert!(
        matches!(&error, ScenarioError::Unknown { what: "works", key, .. } if key == "barrow"),
        "{error}"
    );
    let refused = changed(|scenario| {
        scenario["kinds"][1]["rounds"][0]["stops"][1]["at"] = json!("nowhere");
    });
    let error = refused.unwrap_err();
    assert!(
        matches!(&error, ScenarioError::Unknown { what: "place", key, .. } if key == "nowhere"),
        "{error}"
    );
    assert!(error.to_string().contains("of kind \"quarry\""), "{error}");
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

    // Ground in no realm has no seat to send anything to.
    let refused = changed(|scenario| {
        scenario["kinds"][3]["works"] = json!([
            { "key": "cart", "owner": "north", "design": "cart" }
        ]);
        scenario["kinds"][3]["rounds"] = json!([{
            "carts": ["cart"],
            "stops": [{ "at": "@here", "rest": 3_600 }, { "at": "@seat", "rest": 3_600 }]
        }]);
    });
    let error = refused.unwrap_err();
    assert!(matches!(error, ScenarioError::Invalid { .. }), "{error}");
    assert!(error.to_string().contains("@seat"), "{error}");

    // An actor has one steward at a place, so two kinds that give it
    // duties there must agree on how often it looks things over.
    let refused = changed(|scenario| {
        scenario["kinds"][1]["stewards"][1]["every"] = json!(43_200);
    });
    let error = refused.unwrap_err();
    assert!(matches!(error, ScenarioError::Invalid { .. }), "{error}");

    // Works are run from where they stand, not from the seat, and a
    // quarry face is not a cart.
    let refused = changed(|scenario| {
        scenario["kinds"][1]["stewards"][1]["duties"] = json!([
            { "duty": "make", "works": "face", "recipe": "stone.0.make", "upto": 3_000 }
        ]);
    });
    let error = refused.unwrap_err();
    assert!(
        matches!(
            &error,
            ScenarioError::Refused { error: SimError::NotTogether, within }
                if within.starts_with("the standing instructions at")
        ),
        "{error}"
    );
    let refused = changed(|scenario| {
        scenario["kinds"][1]["rounds"][0]["carts"] = json!(["face"]);
    });
    let error = refused.unwrap_err();
    assert!(matches!(error, ScenarioError::Refused { .. }), "{error}");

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
