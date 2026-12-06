//! Supply: what a party uses up by being in service, and what becomes of
//! one that goes without.

mod common;

use adona_sim::catalog::{DesignSpec, Grade, Keep, Mass, Speed};
use adona_sim::events::{Event, EventKind};
use adona_sim::holding::ClaimEnd;
use adona_sim::ids::*;
use adona_sim::limits::Resource;
use adona_sim::parties::Whereabouts;
use adona_sim::rules::Rules;
use adona_sim::things::Holder;
use adona_sim::time::{SimTime, Span};
use adona_sim::{Action, SimError, World};
use common::{assert_refused, by, party_of, tags, toy_builder, Toy};

const DAY: u64 = 86_400;
/// A guard does 15 m/s: the 40 km from the mine to the town take 2,667
/// seconds and the 30 km on to the port 2,000.
const MINE_TO_PORT: u64 = 2_667 + 2_000;

/// The toy world with a supply day every day and claims that take three.
/// North and South each have a guard, which uses up a hundred kilos of
/// ore a day and can carry a tonne. North's stands at the mine beside
/// North's three tonnes of ore; South's stands at the port with five
/// tonnes of South's own.
struct Camp {
    toy: Toy,
    /// North's guard, loose at the mine.
    guard: ThingId,
    /// South's guard, formed into a party at the port.
    theirs: PartyId,
}

fn camp_with(rules: Rules) -> (World, Camp) {
    let (mut b, toy) = toy_builder();
    b.rules(rules).unwrap();
    let design = b
        .design(DesignSpec {
            key: "guard".into(),
            name: "Guard".into(),
            mass: Mass(2_000_000),
            carries: Mass(1_000_000),
            speeds: [(toy.road, Speed(15_000))].into(),
            upkeep: vec![Keep {
                commodity: toy.ore,
                quantity: 100,
            }],
            tags: tags(&[]),
            ..DesignSpec::default()
        })
        .unwrap();
    let guard = b
        .serial(toy.north, Holder::Place(toy.mine), design, Grade(1))
        .unwrap();
    let other = b
        .serial(toy.south, Holder::Place(toy.port), design, Grade(1))
        .unwrap();
    b.bulk(toy.south, Holder::Place(toy.port), toy.ore, Grade(1), 5_000)
        .unwrap();
    let theirs = b.party(toy.south, toy.port, &[other]).unwrap();
    let mut world = b.build().unwrap();
    world.take_events();
    (world, Camp { toy, guard, theirs })
}

fn camp() -> (World, Camp) {
    camp_with(Rules {
        supply_every: Some(Span(DAY)),
        claim_after: Some(Span(3 * DAY)),
        ..Rules::default()
    })
}

fn form(world: &mut World, actor: ActorId, members: Vec<ThingId>) -> PartyId {
    party_of(
        world
            .apply(&by(actor, Action::FormParty { members }))
            .unwrap(),
    )
}

/// Gives a command and returns what it did.
fn order(world: &mut World, actor: ActorId, action: Action) -> Vec<EventKind> {
    world.take_events();
    world.apply(&by(actor, action)).unwrap();
    world.check().unwrap();
    world
        .take_events()
        .into_iter()
        .map(|event| event.kind)
        .collect()
}

/// Runs the world on and returns what happened as time passed.
fn until(world: &mut World, seconds: u64) -> Vec<EventKind> {
    world.take_events();
    let mut events: Vec<Event> = Vec::new();
    world.advance(SimTime(seconds), &mut events).unwrap();
    world.check().unwrap();
    events.into_iter().map(|event| event.kind).collect()
}

/// The same, leaving out goods being used up: South's guard at the port
/// eats every day and is not what these tests are about.
fn news(world: &mut World, seconds: u64) -> Vec<EventKind> {
    until(world, seconds)
        .into_iter()
        .filter(|event| !matches!(event, EventKind::PileReduced { .. }))
        .collect()
}

fn travel(world: &World, party: PartyId, from: PlaceId, to: PlaceId) -> Action {
    let speeds = world.party_speeds(party).unwrap();
    let steps = world
        .fastest_way(&speeds, from, to)
        .unwrap()
        .expect("there is a way");
    Action::Travel { party, steps }
}

fn lying(world: &World, camp: &Camp, place: PlaceId, actor: ActorId) -> u64 {
    world
        .things()
        .quantity(Holder::Place(place), actor, camp.toy.ore)
}

fn aboard(world: &World, camp: &Camp) -> u64 {
    world
        .things()
        .quantity(Holder::Inside(camp.guard), camp.toy.north, camp.toy.ore)
}

/// Loads `kilos` of North's ore at the mine into North's guard.
fn load(world: &mut World, camp: &Camp, kilos: u64) {
    let stow = Action::Stow {
        thing: camp.toy.north_ore,
        quantity: Some(kilos),
        into: camp.guard,
    };
    world.apply(&by(camp.toy.north, stow)).unwrap();
}

#[test]
fn a_party_uses_up_what_it_carries_first_and_then_what_lies_where_it_stands() {
    let (mut world, camp) = camp();
    let (north, mine) = (camp.toy.north, camp.toy.mine);
    // A guard standing loose uses nothing: only service costs.
    until(&mut world, 2 * DAY);
    assert_eq!(lying(&world, &camp, mine, north), 3_000);

    load(&mut world, &camp, 150);
    let party = form(&mut world, north, vec![camp.guard]);
    assert_eq!(
        world.upkeep_of(party).unwrap(),
        [(camp.toy.ore, 100)].into_iter().collect()
    );

    // Its first supply day is a day after it formed. A hundred kilos
    // come out of what it carries.
    until(&mut world, 3 * DAY - 1);
    assert_eq!(aboard(&world, &camp), 150);
    until(&mut world, 3 * DAY);
    assert_eq!(aboard(&world, &camp), 50);
    assert_eq!(lying(&world, &camp, mine, north), 2_850);

    // The next day the fifty it has left, and fifty off the ground.
    until(&mut world, 4 * DAY);
    assert_eq!(aboard(&world, &camp), 0);
    assert_eq!(lying(&world, &camp, mine, north), 2_800);

    // South's ore is not North's to use, and South's guard at the port
    // has been eating its own.
    assert_eq!(lying(&world, &camp, camp.toy.port, camp.toy.south), 4_600);
    assert!(world.is_supplied(party));
}

#[test]
fn a_party_that_goes_without_holds_nothing_until_it_is_supplied_again() {
    let (mut world, camp) = camp();
    let (north, south, town) = (camp.toy.north, camp.toy.south, camp.toy.town);
    order(
        &mut world,
        north,
        Action::SetStance {
            toward: south,
            hostile: true,
        },
    );

    // North's guard goes to South's town with a day and a half of ore
    // aboard and holds it. Nobody of South's is there, so a claim runs.
    load(&mut world, &camp, 150);
    let party = form(&mut world, north, vec![camp.guard]);
    let march = travel(&world, party, camp.toy.mine, town);
    world.apply(&by(north, march)).unwrap();
    until(&mut world, 2_667);
    order(&mut world, north, Action::Hold { party });
    assert_eq!(world.claim_at(town).unwrap().by, north);

    // Day one it is supplied. Day two it has fifty kilos where it uses
    // a hundred: it uses none, says so, and its hold and its claim are
    // over, a day short of taking the town.
    until(&mut world, DAY);
    assert_eq!(aboard(&world, &camp), 50);
    let events = news(&mut world, 2 * DAY);
    assert_eq!(
        events,
        vec![
            EventKind::PartyOutOfSupply {
                party,
                commodity: camp.toy.ore,
                wanted: 100,
                had: 50
            },
            EventKind::PartyStoodDown { party, place: town },
            EventKind::ClaimLapsed {
                place: town,
                by: north,
                why: ClaimEnd::Withdrawn
            },
        ]
    );
    assert_eq!(aboard(&world, &camp), 50);
    assert!(!world.is_supplied(party));
    assert_refused(
        &mut world,
        by(north, Action::Hold { party }),
        SimError::OutOfSupply(party),
    );
    // It says so once, however long it goes on.
    let events = news(&mut world, 6 * DAY);
    assert_eq!(events, vec![]);
    assert_eq!(world.place(town).unwrap().controller, Some(south));

    // It can still move. Back at the mine, the next supply day finds
    // ore on the ground and it is fit to hold again.
    let home = travel(&world, party, town, camp.toy.mine);
    world.apply(&by(north, home)).unwrap();
    let events = until(&mut world, 7 * DAY);
    assert!(events.contains(&EventKind::PartyResupplied { party }));
    assert_eq!(aboard(&world, &camp), 0);
    assert_eq!(lying(&world, &camp, camp.toy.mine, north), 2_800);
    order(&mut world, north, Action::Hold { party });
}

#[test]
fn an_enemy_takes_what_an_unsupplied_garrison_can_no_longer_hold() {
    let (mut world, camp) = camp();
    let (north, south, port) = (camp.toy.north, camp.toy.south, camp.toy.port);
    // North's guard reaches the port first with a day's ore and holds
    // it, which makes the port North's. South's guard, which has plenty,
    // holds too and can do nothing while North's holds.
    load(&mut world, &camp, 100);
    let party = form(&mut world, north, vec![camp.guard]);
    let march = travel(&world, party, camp.toy.mine, port);
    world.apply(&by(north, march)).unwrap();
    until(&mut world, MINE_TO_PORT);
    order(&mut world, north, Action::Hold { party });
    assert_eq!(world.place(port).unwrap().controller, Some(north));
    order(
        &mut world,
        south,
        Action::SetStance {
            toward: north,
            hostile: true,
        },
    );
    order(&mut world, south, Action::Hold { party: camp.theirs });
    assert_eq!(world.claims().count(), 0);

    // On the second day North's guard has nothing left. South's claim
    // starts that moment and the port is South's three days later.
    until(&mut world, 2 * DAY);
    assert!(!world.is_holding(party));
    assert_eq!(world.claim_at(port).unwrap().by, south);
    until(&mut world, 5 * DAY);
    assert_eq!(world.place(port).unwrap().controller, Some(south));
}

#[test]
fn only_parties_with_something_to_use_up_keep_a_supply_day() {
    let (mut world, camp) = camp();
    let north = camp.toy.north;
    // South's guard at the port has the one supply day booked.
    assert_eq!(world.count(Resource::BookedWakes), 1);

    // A truck uses nothing and books nothing.
    let party = form(&mut world, north, vec![camp.toy.north_truck]);
    assert_eq!(world.count(Resource::BookedWakes), 1);
    assert!(world.party(party).unwrap().supply.is_none());

    // The guard joining it starts the clock.
    let joins = Action::JoinParty {
        party,
        thing: camp.guard,
    };
    world.apply(&by(north, joins)).unwrap();
    world.check().unwrap();
    assert_eq!(world.count(Resource::BookedWakes), 2);

    // When the guard leaves again, the next supply day finds nothing to
    // use and is the last.
    world
        .apply(&by(north, Action::LeaveParty { thing: camp.guard }))
        .unwrap();
    until(&mut world, DAY);
    assert!(world.party(party).unwrap().supply.is_none());
    assert_eq!(world.count(Resource::BookedWakes), 1);
    assert_eq!(lying(&world, &camp, camp.toy.mine, north), 3_000);

    // A party that ceases to exist takes its supply day with it.
    let alone = form(&mut world, north, vec![camp.guard]);
    assert_eq!(world.count(Resource::BookedWakes), 2);
    world
        .apply(&by(north, Action::LeaveParty { thing: camp.guard }))
        .unwrap();
    assert!(world.party(alone).is_err());
    assert_eq!(world.count(Resource::BookedWakes), 1);
    until(&mut world, 10 * DAY);
}

#[test]
fn with_the_rule_unset_nothing_is_used_up_in_service() {
    let (mut world, camp) = camp_with(Rules::default());
    let party = form(&mut world, camp.toy.north, vec![camp.guard]);
    assert_eq!(world.count(Resource::BookedWakes), 0);
    until(&mut world, 30 * DAY);
    assert_eq!(lying(&world, &camp, camp.toy.mine, camp.toy.north), 3_000);
    assert!(world.is_supplied(party));
    assert_eq!(
        world.party(party).unwrap().whereabouts,
        Whereabouts::At(camp.toy.mine)
    );
}

#[test]
fn upkeep_that_could_not_be_meant_is_refused() {
    let (mut b, toy) = toy_builder();
    let with = |upkeep: Vec<Keep>| DesignSpec {
        key: "guard".into(),
        name: "Guard".into(),
        mass: Mass(1_000),
        upkeep,
        ..DesignSpec::default()
    };
    let ore = |quantity: u64| Keep {
        commodity: toy.ore,
        quantity,
    };
    assert!(matches!(
        b.design(with(vec![ore(0)])),
        Err(SimError::InvalidDefinition(_))
    ));
    assert!(matches!(
        b.design(with(vec![ore(5), ore(7)])),
        Err(SimError::InvalidDefinition(_))
    ));
    let unknown = Keep {
        commodity: CommodityId(999_999),
        quantity: 1,
    };
    assert_eq!(
        b.design(with(vec![unknown])),
        Err(SimError::UnknownCommodity(CommodityId(999_999)))
    );
    assert!(b.design(with(vec![ore(5)])).is_ok());
}

#[test]
fn supply_restores_exactly() {
    let going = || {
        let (mut world, camp) = camp();
        load(&mut world, &camp, 150);
        let party = form(&mut world, camp.toy.north, vec![camp.guard]);
        let march = travel(&world, party, camp.toy.mine, camp.toy.town);
        world.apply(&by(camp.toy.north, march)).unwrap();
        world
    };
    let mut straight = going();
    straight.advance_to(SimTime(6 * DAY)).unwrap();
    straight.check().unwrap();

    // Saved while supplied, and again after it has run out.
    for moment in [DAY + 60, 3 * DAY + 60] {
        let mut saved = going();
        saved.advance_to(SimTime(moment)).unwrap();
        let mut restored = World::restore(&saved.snapshot().unwrap()).unwrap();
        restored.check().unwrap();
        assert_eq!(restored.digest().unwrap(), saved.digest().unwrap());
        restored.advance_to(SimTime(6 * DAY)).unwrap();
        assert_eq!(restored.digest().unwrap(), straight.digest().unwrap());
    }
}
