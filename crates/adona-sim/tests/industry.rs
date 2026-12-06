//! Industry: nothing is made from nothing, and nobody works for free.
//!
//! Like the other tests, everything here stays in memory.

mod common;

use adona_sim::actors::ActorSpec;
use adona_sim::catalog::{
    DesignSpec, Grade, GradeRule, Input, Mass, MethodSpec, Output, RecipeSpec, SlotSpec,
};
use adona_sim::chain::{Chain, ChainSpec, TierSpec};
use adona_sim::deposits::DepositSpec;
use adona_sim::events::{Ending, Event, EventKind, Reason};
use adona_sim::ids::*;
use adona_sim::industry::{JobEnd, Repeat, Shortage};
use adona_sim::ledger::Money;
use adona_sim::limits::{Limits, Resource};
use adona_sim::places::{PeopleSpec, PlaceSpec, Position};
use adona_sim::storage::{MemoryStore, Session};
use adona_sim::things::{Body, Holder, Origin, Thing};
use adona_sim::time::{Calendar, SimTime, Span};
use adona_sim::{Action, Command, SimError, World, WorldBuilder};
use common::{assert_refused, by, job_of, tags, total_money, DAY, YEAR_DAYS};

const HOUR: u64 = 3_600;
const KG: u64 = 1_000;
/// What one worker is paid for a day.
const WAGE: i64 = 4;

/// Ids of everything in a small industrial town, so tests can refer to it
/// by name. One owner, one village, and a ladder of five tiers of metal
/// from the ground to something worth building with.
struct Town {
    owner: ActorId,
    villagers: ActorId,
    rival: ActorId,
    yard: PlaceId,
    digging: MethodId,
    machining: MethodId,
    assembly: MethodId,
    /// Five tiers of metal. Digging takes 100 kg from the ground in six
    /// hours with four workers; each later step turns 100 kg into 80 kg in
    /// four hours with two.
    metal: Chain,
    seam: DepositId,
    rod: DesignId,
    plate: DesignId,
    /// A machine with a slot for a rod and a slot for a plate.
    engine: DesignId,
    pit_design: DesignId,
    make_rod: RecipeId,
    make_plate: RecipeId,
    make_engine: RecipeId,
    /// One line of digging.
    pit: ThingId,
    /// One line of smelting.
    smelter: ThingId,
    /// One line of machining, and a slot for tooling.
    workshop: ThingId,
    /// Tooling that lends whatever it is fitted to one line of assembly.
    spare_jig: ThingId,
}

impl Town {
    fn top(&self) -> CommodityId {
        self.metal.tiers.last().unwrap().commodity
    }
}

fn method(b: &mut WorldBuilder, key: &str) -> MethodId {
    b.method(MethodSpec {
        key: key.into(),
        name: key.into(),
    })
    .unwrap()
}

/// The town with `workers` people living at the yard and `coin` in the
/// owner's treasury.
fn town_builder(workers: u64, coin: i64) -> (WorldBuilder, Town) {
    let mut b = WorldBuilder::new(11, Calendar::new(DAY, YEAR_DAYS).unwrap());
    let money = b.currency("coin").unwrap();
    let digging = method(&mut b, "digging");
    let smelting = method(&mut b, "smelting");
    let machining = method(&mut b, "machining");
    let assembly = method(&mut b, "assembly");

    let step = |name: &str, method, uses, makes, hours, workers| TierSpec {
        name: name.into(),
        method,
        uses,
        makes,
        takes: Span(hours * HOUR),
        workers,
    };
    let metal = b
        .chain(&ChainSpec {
            key: "metal".into(),
            name: "Metal".into(),
            unit: "kg".into(),
            unit_mass: Mass(KG),
            tiers: vec![
                step("Raw", digging, 100, 100, 6, 4),
                step("Crushed", smelting, 100, 80, 4, 2),
                step("Smelted", smelting, 100, 80, 4, 2),
                step("Refined", smelting, 100, 80, 4, 2),
                step("Pure", smelting, 100, 80, 4, 2),
            ],
            tags: tags(&["metal"]),
        })
        .unwrap();
    let top = metal.tiers.last().unwrap().commodity;

    let part = |b: &mut WorldBuilder, key: &str, kilos: u64| {
        b.design(DesignSpec {
            key: key.into(),
            name: key.into(),
            mass: Mass(kilos * KG),
            ..DesignSpec::default()
        })
        .unwrap()
    };
    let rod = part(&mut b, "rod", 20);
    let plate = part(&mut b, "plate", 30);
    let engine = b
        .design(DesignSpec {
            key: "engine".into(),
            name: "Engine".into(),
            mass: Mass(40 * KG),
            slots: vec![
                SlotSpec {
                    key: "rod".into(),
                    accepts: [rod].into(),
                },
                SlotSpec {
                    key: "plate".into(),
                    accepts: [plate].into(),
                },
            ],
            ..DesignSpec::default()
        })
        .unwrap();
    let jig = b
        .design(DesignSpec {
            key: "jig".into(),
            name: "Jig".into(),
            mass: Mass(200 * KG),
            capacity: [(assembly, 1)].into(),
            ..DesignSpec::default()
        })
        .unwrap();
    let facility = |b: &mut WorldBuilder, key: &str, method, slots| {
        b.design(DesignSpec {
            key: key.into(),
            name: key.into(),
            mass: Mass(100_000 * KG),
            capacity: [(method, 1)].into(),
            slots,
            ..DesignSpec::default()
        })
        .unwrap()
    };
    let pit_design = facility(&mut b, "pit", digging, vec![]);
    let smelter_design = facility(&mut b, "smelter", smelting, vec![]);
    let tooling = vec![SlotSpec {
        key: "tooling".into(),
        accepts: [jig].into(),
    }];
    let workshop_design = facility(&mut b, "workshop", machining, tooling);

    let from_top = |key: &str, method, kilos, makes, hours, workers| RecipeSpec {
        key: key.into(),
        name: key.into(),
        method,
        inputs: vec![Input::Goods {
            commodity: top,
            at_least: Grade(0),
            quantity: kilos,
        }],
        outputs: vec![Output::Object { design: makes }],
        grade: GradeRule::LowestInput,
        takes: Span(hours * HOUR),
        workers,
        tags: tags(&[]),
    };
    let make_rod = b
        .recipe(from_top("make-rod", machining, 25, rod, 2, 1))
        .unwrap();
    let make_plate = b
        .recipe(from_top("make-plate", machining, 35, plate, 3, 1))
        .unwrap();
    let make_engine = b
        .recipe(from_top("make-engine", assembly, 45, engine, 5, 3))
        .unwrap();

    let actor = |b: &mut WorldBuilder, key: &str| {
        b.actor(ActorSpec {
            key: key.into(),
            name: key.into(),
            currency: money,
            tags: tags(&[]),
        })
        .unwrap()
    };
    let owner = actor(&mut b, "owner");
    let villagers = actor(&mut b, "villagers");
    let rival = actor(&mut b, "rival");
    if coin > 0 {
        b.issue(owner, Money(coin)).unwrap();
    }
    b.issue(rival, Money(1_000)).unwrap();

    let yard = b
        .place(PlaceSpec {
            key: "yard".into(),
            name: "Yard".into(),
            position: Position { x: 0, y: 0 },
            controller: Some(owner),
            people: Some(PeopleSpec {
                households: villagers,
                workers,
                wage: Money(WAGE),
                living: None,
            }),
            taxes: Default::default(),
            tags: tags(&[]),
        })
        .unwrap();
    let seam = b
        .deposit(DepositSpec {
            place: yard,
            commodity: metal.raw().unwrap(),
            grade: Grade(3),
            quantity: 1_000,
        })
        .unwrap();

    let at_yard = Holder::Place(yard);
    let pit = b.serial(owner, at_yard, pit_design, Grade(1)).unwrap();
    let smelter = b.serial(owner, at_yard, smelter_design, Grade(1)).unwrap();
    let workshop = b.serial(owner, at_yard, workshop_design, Grade(1)).unwrap();
    let spare_jig = b.serial(owner, at_yard, jig, Grade(1)).unwrap();

    let town = Town {
        owner,
        villagers,
        rival,
        yard,
        digging,
        machining,
        assembly,
        metal,
        seam,
        rod,
        plate,
        engine,
        pit_design,
        make_rod,
        make_plate,
        make_engine,
        pit,
        smelter,
        workshop,
        spare_jig,
    };
    (b, town)
}

fn town(workers: u64, coin: i64) -> (World, Town) {
    let (b, town) = town_builder(workers, coin);
    let mut world = b.build().unwrap();
    world.take_events();
    (world, town)
}

fn order(town: &Town, facility: ThingId, recipe: RecipeId, repeat: Repeat) -> Command {
    by(
        town.owner,
        Action::StartJob {
            facility,
            recipe,
            repeat,
        },
    )
}

fn employed(world: &World, town: &Town) -> u64 {
    world.place(town.yard).unwrap().people.unwrap().employed
}

fn held(world: &World, town: &Town, commodity: CommodityId) -> u64 {
    world
        .things()
        .quantity(Holder::Place(town.yard), town.owner, commodity)
}

fn only(world: &World, town: &Town, design: DesignId) -> Thing {
    let mut found = world
        .things()
        .serials(Holder::Place(town.yard), town.owner, design);
    let thing = *found.next().expect("one of the design should be there");
    assert!(found.next().is_none(), "and only one");
    thing
}

/// Mass of everything in play that did not exist when the clock started.
fn mass_made(world: &World) -> u64 {
    world
        .things()
        .iter()
        .filter(|thing| thing.origin != Origin::Seeded)
        // Parts are counted through their hosts by `mass_of`.
        .filter(|thing| !matches!(thing.holder, Holder::Fitted { .. }))
        .map(|thing| world.mass_of(thing.id).unwrap().0)
        .sum()
}

/// Mass that has left the ground at the yard.
fn mass_dug(world: &World, town: &Town) -> u64 {
    world
        .deposits_at(town.yard)
        .map(|deposit| (deposit.initial - deposit.remaining) * KG)
        .sum()
}

// ----- The whole chain ---------------------------------------------------------

#[test]
fn ore_becomes_a_finished_machine_through_every_tier() {
    let (mut world, town) = town(20, 1_000);
    let supply = total_money(&world);
    let mut events: Vec<Event> = Vec::new();
    let tiers = &town.metal.tiers;

    // Runs asked for at each tier, sized so the top of the ladder ends
    // with enough for one engine and its two parts: 105 kg.
    let runs = [5u32, 5, 4, 3, 2];
    let mut clock = 0u64;
    for (index, tier) in tiers.iter().enumerate() {
        let facility = if index == 0 { town.pit } else { town.smelter };
        let job = job_of(
            world
                .apply(&order(
                    &town,
                    facility,
                    tier.recipe,
                    Repeat::Times(runs[index]),
                ))
                .unwrap(),
        );
        // While a run is going its workers are spoken for.
        let crew = if index == 0 { 4 } else { 2 };
        assert_eq!(employed(&world, &town), crew);
        assert!(world.is_busy(facility));
        world.check().unwrap();

        let hours = if index == 0 { 6 } else { 4 };
        clock += u64::from(runs[index]) * hours * HOUR;
        world.advance(SimTime(clock), &mut events).unwrap();
        events.append(&mut world.take_events());

        assert!(world.job(job).is_err(), "the job is over and gone");
        assert_eq!(employed(&world, &town), 0);
        assert!(
            mass_made(&world) <= mass_dug(&world, &town),
            "tier {index}: more exists than came out of the ground"
        );
        world.check().unwrap();
    }
    // Every step loses a fifth, and what a step did not use is still there.
    assert_eq!(world.deposit(town.seam).unwrap().remaining, 500);
    let left: Vec<u64> = tiers
        .iter()
        .map(|tier| held(&world, &town, tier.commodity))
        .collect();
    assert_eq!(left, vec![0, 0, 20, 40, 160]);

    // Parts, then the engine. The workshop machines one thing at a time.
    for (recipe, hours) in [(town.make_rod, 2), (town.make_plate, 3)] {
        world
            .apply(&order(&town, town.workshop, recipe, Repeat::Times(1)))
            .unwrap();
        clock += hours * HOUR;
        world.advance(SimTime(clock), &mut events).unwrap();
    }
    // It cannot assemble until it is given the tooling for it.
    assert_refused(
        &mut world,
        order(&town, town.workshop, town.make_engine, Repeat::Times(1)),
        SimError::NoCapacity {
            facility: town.workshop,
            method: town.assembly,
        },
    );
    world
        .apply(&by(
            town.owner,
            Action::Fit {
                part: town.spare_jig,
                host: town.workshop,
                slot: 0,
            },
        ))
        .unwrap();
    world
        .apply(&order(
            &town,
            town.workshop,
            town.make_engine,
            Repeat::Times(1),
        ))
        .unwrap();
    assert_eq!(employed(&world, &town), 3);
    clock += 5 * HOUR;
    world.advance(SimTime(clock), &mut events).unwrap();

    let engine = only(&world, &town, town.engine);
    for (slot, design) in [(0u16, town.rod), (1, town.plate)] {
        let part = only(&world, &town, design).id;
        world
            .apply(&by(
                town.owner,
                Action::Fit {
                    part,
                    host: engine.id,
                    slot,
                },
            ))
            .unwrap();
    }
    events.append(&mut world.take_events());

    // The machine is real: one object, owned, in a place, made here, with
    // its parts in it, and as good as the ore it started as.
    assert_eq!(engine.owner, town.owner);
    assert_eq!(engine.holder, Holder::Place(town.yard));
    assert_eq!(
        engine.origin,
        Origin::Made {
            maker: town.workshop
        }
    );
    assert_eq!(
        engine.body,
        Body::Serial {
            design: town.engine,
            grade: Grade(3)
        }
    );
    assert_eq!(world.things().parts(engine.id).count(), 2);
    assert_eq!(world.mass_of(engine.id).unwrap(), Mass(90 * KG));

    // Nothing appeared from nowhere: 500 kg left the ground, and what now
    // exists is the engine with its parts and the unused metal.
    assert_eq!(mass_dug(&world, &town), 500 * KG);
    assert_eq!(mass_made(&world), (90 + 20 + 40 + 55) * KG);
    assert!(world
        .things()
        .iter()
        .all(|thing| thing.origin != Origin::Seeded || matches!(thing.body, Body::Serial { .. })));

    // Money moved at every step and none was made or lost: each run's
    // workers were paid by the owner, to the households of the place.
    let wages: Vec<i64> = events
        .iter()
        .filter_map(|event| match event.kind {
            EventKind::MoneyMoved {
                amount,
                reason: Reason::Wages { .. },
                ..
            } => Some(amount.0),
            _ => None,
        })
        .collect();
    assert_eq!(wages.len(), 5 + 14 + 3, "one wage bill for every run");
    // Digging: four workers for a quarter of a day. Smelting: two for a
    // sixth, rounded up. Then the rod, the plate and the engine.
    let bill = 5 * 4 + 14 * 2 + 1 + 1 + 3;
    assert_eq!(wages.iter().sum::<i64>(), bill);
    assert_eq!(world.funds(town.owner).unwrap(), Money(1_000 - bill));
    assert_eq!(world.funds(town.villagers).unwrap(), Money(bill));
    assert_eq!(total_money(&world), supply);

    let endings: Vec<JobEnd> = events
        .iter()
        .filter_map(|event| match event.kind {
            EventKind::JobEnded { why, .. } => Some(why),
            _ => None,
        })
        .collect();
    assert_eq!(endings, vec![JobEnd::Completed; 8]);
    assert_eq!(employed(&world, &town), 0);
    assert!(world.agenda().is_empty());
    assert_eq!(world.jobs().count(), 0);
    world.check().unwrap();
}

// ----- What a run needs ----------------------------------------------------------

#[test]
fn a_run_that_cannot_be_supplied_staffed_or_paid_for_does_not_start() {
    // Five workers: enough for one crew of diggers and one more hand.
    let (mut b, town) = town_builder(5, 1_000);
    let at_yard = Holder::Place(town.yard);
    let second_pit = b
        .serial(town.owner, at_yard, town.pit_design, Grade(1))
        .unwrap();
    let rivals_pit = b
        .serial(town.rival, at_yard, town.pit_design, Grade(1))
        .unwrap();
    let mut world = b.build().unwrap();
    world.take_events();
    let dig = town.metal.tiers[0].recipe;
    let crush = town.metal.tiers[1].recipe;

    // Nothing to smelt yet.
    assert_refused(
        &mut world,
        order(&town, town.smelter, crush, Repeat::Times(1)),
        SimError::CannotRun {
            recipe: crush,
            shortage: Shortage::Input { input: 0 },
        },
    );
    // A smelter does not dig.
    assert_refused(
        &mut world,
        order(&town, town.smelter, dig, Repeat::Times(1)),
        SimError::NoCapacity {
            facility: town.smelter,
            method: town.digging,
        },
    );
    // Asking for no runs is asking for nothing.
    assert_refused(
        &mut world,
        order(&town, town.pit, dig, Repeat::Times(0)),
        SimError::NothingToDo,
    );
    // Somebody else's facility, and somebody else's ground.
    assert_refused(
        &mut world,
        by(
            town.rival,
            Action::StartJob {
                facility: town.pit,
                recipe: dig,
                repeat: Repeat::Times(1),
            },
        ),
        SimError::NotOwner {
            actor: town.rival,
            thing: town.pit,
        },
    );
    assert_refused(
        &mut world,
        by(
            town.rival,
            Action::StartJob {
                facility: rivals_pit,
                recipe: dig,
                repeat: Repeat::Times(1),
            },
        ),
        SimError::NotController {
            actor: town.rival,
            place: town.yard,
        },
    );
    // A world with no room for another job says so.
    world.set_limits(Limits {
        jobs: 0,
        ..Limits::default()
    });
    assert_refused(
        &mut world,
        order(&town, town.pit, dig, Repeat::Times(1)),
        SimError::LimitReached {
            what: Resource::Jobs,
            count: 0,
            limit: 0,
        },
    );
    world.set_limits(Limits::default());

    // One crew goes down the first pit. The pit's one line is now taken,
    // and the village has one hand left, not the four a second crew needs.
    world
        .apply(&order(&town, town.pit, dig, Repeat::WhileSupplied))
        .unwrap();
    assert_refused(
        &mut world,
        order(&town, town.pit, dig, Repeat::Times(1)),
        SimError::NoCapacity {
            facility: town.pit,
            method: town.digging,
        },
    );
    assert_refused(
        &mut world,
        order(&town, second_pit, dig, Repeat::Times(1)),
        SimError::CannotRun {
            recipe: dig,
            shortage: Shortage::Workers { needed: 4, free: 1 },
        },
    );
    world.check().unwrap();
}

#[test]
fn nobody_works_for_an_owner_who_cannot_pay() {
    // Three coin: one short of a digging crew's wages for a run.
    let (mut world, town) = town(20, 3);
    let dig = town.metal.tiers[0].recipe;
    assert_refused(
        &mut world,
        order(&town, town.pit, dig, Repeat::Times(1)),
        SimError::CannotRun {
            recipe: dig,
            shortage: Shortage::Wages {
                needed: Money(4),
                held: Money(3),
            },
        },
    );

    // A coin from elsewhere and the crew goes down, once. The job was to
    // keep digging, and it ends saying why it did not.
    world
        .apply(&by(
            town.rival,
            Action::Pay {
                to: town.owner,
                amount: Money(1),
            },
        ))
        .unwrap();
    let job = job_of(
        world
            .apply(&order(&town, town.pit, dig, Repeat::WhileSupplied))
            .unwrap(),
    );
    assert_eq!(world.funds(town.owner).unwrap(), Money(0));
    let mut events: Vec<Event> = Vec::new();
    world.advance(SimTime(3 * DAY), &mut events).unwrap();
    assert_eq!(
        events.last().map(|event| &event.kind),
        Some(&EventKind::JobEnded {
            job,
            facility: town.pit,
            why: JobEnd::Stalled(Shortage::Wages {
                needed: Money(4),
                held: Money(0),
            }),
        })
    );
    assert_eq!(held(&world, &town, town.metal.raw().unwrap()), 100);
    assert_eq!(world.deposit(town.seam).unwrap().remaining, 900);
    assert_eq!(world.funds(town.villagers).unwrap(), Money(4));
    assert_eq!(employed(&world, &town), 0);
    assert!(world.agenda().is_empty());
    world.check().unwrap();
}

#[test]
fn people_working_their_own_ground_pay_themselves_nothing() {
    let (mut b, town) = town_builder(20, 0);
    // A second village that owns and controls its own pit.
    let commune = b
        .place(PlaceSpec {
            key: "commune".into(),
            name: "Commune".into(),
            position: Position { x: 5_000, y: 0 },
            controller: Some(town.villagers),
            people: Some(PeopleSpec {
                households: town.villagers,
                workers: 10,
                wage: Money(WAGE),
                living: None,
            }),
            taxes: Default::default(),
            tags: tags(&[]),
        })
        .unwrap();
    b.deposit(DepositSpec {
        place: commune,
        commodity: town.metal.raw().unwrap(),
        grade: Grade(1),
        quantity: 300,
    })
    .unwrap();
    let own_pit = b
        .serial(
            town.villagers,
            Holder::Place(commune),
            town.pit_design,
            Grade(1),
        )
        .unwrap();
    let mut world = b.build().unwrap();
    world.take_events();

    // They have no coin at all and need none to work for themselves.
    world
        .apply(&by(
            town.villagers,
            Action::StartJob {
                facility: own_pit,
                recipe: town.metal.tiers[0].recipe,
                repeat: Repeat::Times(2),
            },
        ))
        .unwrap();
    let mut events: Vec<Event> = Vec::new();
    world.advance(SimTime(DAY), &mut events).unwrap();
    assert!(!events
        .iter()
        .any(|event| matches!(event.kind, EventKind::MoneyMoved { .. })));
    assert_eq!(
        world.things().quantity(
            Holder::Place(commune),
            town.villagers,
            town.metal.raw().unwrap()
        ),
        200
    );
    world.check().unwrap();
}

#[test]
fn a_job_runs_until_its_supplies_give_out_and_says_what_was_missing() {
    let (mut b, town) = town_builder(20, 1_000);
    let raw = town.metal.raw().unwrap();
    // 250 kg of raw metal on hand: two runs of crushing and half a third.
    b.bulk(town.owner, Holder::Place(town.yard), raw, Grade(2), 250)
        .unwrap();
    let mut world = b.build().unwrap();
    world.take_events();
    let crush = town.metal.tiers[1].recipe;
    let crushed = town.metal.tiers[1].commodity;

    let job = job_of(
        world
            .apply(&order(&town, town.smelter, crush, Repeat::WhileSupplied))
            .unwrap(),
    );
    // The first run's metal went into the smelter when it started.
    assert_eq!(held(&world, &town, raw), 150);
    assert_eq!(held(&world, &town, crushed), 0);

    let mut events = world.take_events();
    world.advance(SimTime(DAY), &mut events).unwrap();
    assert_eq!(held(&world, &town, raw), 50);
    assert_eq!(held(&world, &town, crushed), 160);
    assert_eq!(world.funds(town.villagers).unwrap(), Money(2 * 2));
    assert_eq!(
        events.last().map(|event| &event.kind),
        Some(&EventKind::JobEnded {
            job,
            facility: town.smelter,
            why: JobEnd::Stalled(Shortage::Input { input: 0 }),
        })
    );
    // What was used up left play with the reason on it.
    let used: u64 = events
        .iter()
        .filter_map(|event| match event.kind {
            EventKind::PileReduced {
                quantity,
                cause: Ending::Consumed { job: by_job },
                ..
            } if by_job == job => Some(quantity),
            _ => None,
        })
        .sum();
    assert_eq!(used, 200);
    assert!(
        world.agenda().is_empty(),
        "a stalled job does not keep waking"
    );
    assert!(!world.is_busy(town.smelter));

    // Crushed metal carries the grade of what went in, and is the
    // smelter's make: one pile, however many runs.
    let piles: Vec<_> = world
        .things()
        .piles(Holder::Place(town.yard), town.owner, crushed)
        .collect();
    assert_eq!(piles.len(), 1);
    assert_eq!(
        piles[0].body,
        Body::Bulk {
            commodity: crushed,
            quantity: 160,
            grade: Grade(2)
        }
    );
    assert_eq!(
        piles[0].origin,
        Origin::Made {
            maker: town.smelter
        }
    );
    world.check().unwrap();
}

// ----- Grades and what gets used ---------------------------------------------------

#[test]
fn the_worst_that_will_do_is_used_first_and_sets_the_grade() {
    let (mut b, town) = town_builder(20, 1_000);
    let top = town.top();
    let at_yard = Holder::Place(town.yard);
    let poor = b.bulk(town.owner, at_yard, top, Grade(1), 30).unwrap();
    let fine = b.bulk(town.owner, at_yard, top, Grade(5), 100).unwrap();
    // A recipe that will not take anything below grade 2, and one that
    // turns a rod back into a little metal.
    let careful_rod = b
        .recipe(RecipeSpec {
            key: "careful-rod".into(),
            name: "Careful rod".into(),
            method: town.machining,
            inputs: vec![Input::Goods {
                commodity: top,
                at_least: Grade(2),
                quantity: 25,
            }],
            outputs: vec![Output::Object { design: town.rod }],
            grade: GradeRule::LowestInput,
            takes: Span(2 * HOUR),
            workers: 1,
            tags: tags(&[]),
        })
        .unwrap();
    let recast = b
        .recipe(RecipeSpec {
            key: "recast".into(),
            name: "Recast".into(),
            method: town.machining,
            inputs: vec![Input::Object {
                design: town.rod,
                at_least: Grade(0),
            }],
            outputs: vec![Output::Goods {
                commodity: top,
                quantity: 15,
            }],
            grade: GradeRule::Fixed(Grade(0)),
            takes: Span(HOUR),
            workers: 1,
            tags: tags(&[]),
        })
        .unwrap();
    let mut world = b.build().unwrap();
    world.take_events();
    let quantity = |world: &World, pile| world.things().get(pile).map_or(0, |pile| pile.quantity());

    // A plate needs 35 kg: all 30 of the poor metal and 5 of the fine. The
    // plate is as good as the worst of it.
    world
        .apply(&order(
            &town,
            town.workshop,
            town.make_plate,
            Repeat::Times(1),
        ))
        .unwrap();
    assert_eq!(quantity(&world, poor), 0);
    assert_eq!(quantity(&world, fine), 95);
    world.advance_to(SimTime(3 * HOUR)).unwrap();
    assert_eq!(
        only(&world, &town, town.plate).body,
        Body::Serial {
            design: town.plate,
            grade: Grade(1)
        }
    );

    // The careful recipe takes only what is good enough.
    world
        .apply(&order(&town, town.workshop, careful_rod, Repeat::Times(1)))
        .unwrap();
    world.advance_to(SimTime(5 * HOUR)).unwrap();
    let rod = only(&world, &town, town.rod);
    assert_eq!(
        rod.body,
        Body::Serial {
            design: town.rod,
            grade: Grade(5)
        }
    );
    assert_eq!(quantity(&world, fine), 70);

    // An object can be an input too. It leaves play whole, and a recipe
    // with a fixed grade makes that grade whatever went in.
    let mut events = world.take_events();
    world
        .apply(&order(&town, town.workshop, recast, Repeat::Times(1)))
        .unwrap();
    assert!(world.things().get(rod.id).is_err());
    world.advance(SimTime(6 * HOUR), &mut events).unwrap();
    events.append(&mut world.take_events());
    assert!(events.iter().any(|event| matches!(
        &event.kind,
        EventKind::ThingRetired { thing, cause: Ending::Consumed { .. } } if thing.id == rod.id
    )));
    let scrap: Vec<_> = world
        .things()
        .piles(Holder::Place(town.yard), town.owner, top)
        .filter(|pile| {
            matches!(
                pile.body,
                Body::Bulk {
                    grade: Grade(0),
                    ..
                }
            )
        })
        .collect();
    assert_eq!(scrap.len(), 1);
    assert_eq!(scrap[0].quantity(), 15);
    // With no rod left, the recipe has nothing to work on.
    assert_refused(
        &mut world,
        order(&town, town.workshop, recast, Repeat::Times(1)),
        SimError::CannotRun {
            recipe: recast,
            shortage: Shortage::Input { input: 0 },
        },
    );
    world.check().unwrap();
}

// ----- Facilities at work -----------------------------------------------------------

#[test]
fn a_facility_at_work_stays_put_and_losing_it_loses_the_run() {
    let (mut b, town) = town_builder(20, 1_000);
    let raw = town.metal.raw().unwrap();
    b.bulk(town.owner, Holder::Place(town.yard), raw, Grade(2), 500)
        .unwrap();
    let mut world = b.build().unwrap();
    world.take_events();
    let crush = town.metal.tiers[1].recipe;
    let job = job_of(
        world
            .apply(&order(&town, town.smelter, crush, Repeat::WhileSupplied))
            .unwrap(),
    );

    // It cannot be handed to anyone while a run is in it.
    assert_refused(
        &mut world,
        by(
            town.owner,
            Action::Give {
                thing: town.smelter,
                quantity: None,
                to: town.rival,
            },
        ),
        SimError::Busy(town.smelter),
    );

    // Destroyed two hours into a four-hour run: the run is lost with it.
    world.advance_to(SimTime(2 * HOUR)).unwrap();
    let mut events = world.take_events();
    world
        .apply(&by(
            town.owner,
            Action::Destroy {
                thing: town.smelter,
                quantity: None,
            },
        ))
        .unwrap();
    events.append(&mut world.take_events());
    assert!(events.iter().any(|event| event.kind
        == EventKind::JobEnded {
            job,
            facility: town.smelter,
            why: JobEnd::Aborted,
        }));
    assert!(world.things().get(town.smelter).is_err());
    assert!(world.job(job).is_err());
    assert_eq!(employed(&world, &town), 0, "the crew goes home");
    assert!(world.agenda().is_empty(), "and nothing is left waiting");

    // The metal that was in the smelter is gone and nothing came of it.
    // The crew keeps the wages it was paid when the run began.
    world.advance_to(SimTime(DAY)).unwrap();
    assert_eq!(held(&world, &town, raw), 400);
    assert_eq!(held(&world, &town, town.metal.tiers[1].commodity), 0);
    assert_eq!(world.funds(town.villagers).unwrap(), Money(2));
    world.check().unwrap();
}

#[test]
fn tooling_lends_its_capacity_and_taking_it_off_ends_the_job() {
    let (mut b, town) = town_builder(20, 1_000);
    b.bulk(
        town.owner,
        Holder::Place(town.yard),
        town.top(),
        Grade(2),
        500,
    )
    .unwrap();
    let mut world = b.build().unwrap();
    world.take_events();
    assert_eq!(world.capacity(town.workshop, town.assembly), Ok(0));
    assert_eq!(world.capacity(town.workshop, town.machining), Ok(1));

    let fit = by(
        town.owner,
        Action::Fit {
            part: town.spare_jig,
            host: town.workshop,
            slot: 0,
        },
    );
    world.apply(&fit).unwrap();
    assert_eq!(world.capacity(town.workshop, town.assembly), Ok(1));

    // Machining and assembly are different lines and run side by side.
    let engines = job_of(
        world
            .apply(&order(
                &town,
                town.workshop,
                town.make_engine,
                Repeat::WhileSupplied,
            ))
            .unwrap(),
    );
    world
        .apply(&order(
            &town,
            town.workshop,
            town.make_rod,
            Repeat::Times(1),
        ))
        .unwrap();
    assert_eq!(world.jobs_at(town.workshop).count(), 2);
    assert_eq!(employed(&world, &town), 3 + 1);

    // The jig comes off mid-run. The engine being built is finished, since
    // its metal and its crew were already committed, and no other is begun.
    world.advance_to(SimTime(HOUR)).unwrap();
    world
        .apply(&by(
            town.owner,
            Action::Unfit {
                part: town.spare_jig,
            },
        ))
        .unwrap();
    let mut events = world.take_events();
    world.advance(SimTime(DAY), &mut events).unwrap();
    assert_eq!(
        world
            .things()
            .serials(Holder::Place(town.yard), town.owner, town.engine)
            .count(),
        1
    );
    assert!(events.iter().any(|event| event.kind
        == EventKind::JobEnded {
            job: engines,
            facility: town.workshop,
            why: JobEnd::Stalled(Shortage::Capacity),
        }));
    assert_eq!(employed(&world, &town), 0);
    world.check().unwrap();
}

// ----- Definitions --------------------------------------------------------------------

#[test]
fn a_recipe_cannot_make_matter_and_other_bad_definitions_are_refused() {
    let (mut b, town) = town_builder(20, 1_000);
    let top = town.top();
    let recipe = |key: &str, inputs, outputs, grade, takes| RecipeSpec {
        key: key.into(),
        name: key.into(),
        method: town.machining,
        inputs,
        outputs,
        grade,
        takes: Span(takes),
        workers: 1,
        tags: tags(&[]),
    };
    let metal_in = |quantity| Input::Goods {
        commodity: top,
        at_least: Grade(0),
        quantity,
    };
    fn invalid<T>(why: &'static str) -> Result<T, SimError> {
        Err(SimError::InvalidDefinition(why))
    }

    // 19 kg of metal does not make a 20 kg rod.
    assert_eq!(
        b.recipe(recipe(
            "thin-air",
            vec![metal_in(19)],
            vec![Output::Object { design: town.rod }],
            GradeRule::LowestInput,
            HOUR
        )),
        invalid("a recipe's outputs weigh more than its inputs")
    );
    assert_eq!(
        b.recipe(recipe(
            "from-nothing",
            vec![],
            vec![Output::Goods {
                commodity: top,
                quantity: 1
            }],
            GradeRule::Fixed(Grade(1)),
            HOUR
        )),
        invalid("a recipe's outputs weigh more than its inputs")
    );
    assert_eq!(
        b.recipe(recipe(
            "pointless",
            vec![metal_in(10)],
            vec![],
            GradeRule::LowestInput,
            HOUR
        )),
        invalid("a recipe must make something")
    );
    assert_eq!(
        b.recipe(recipe(
            "instant",
            vec![metal_in(25)],
            vec![Output::Object { design: town.rod }],
            GradeRule::LowestInput,
            0
        )),
        invalid("a recipe must take time")
    );
    assert_eq!(
        b.recipe(recipe(
            "empty-handed",
            vec![metal_in(0)],
            vec![Output::Object { design: town.rod }],
            GradeRule::LowestInput,
            HOUR
        )),
        invalid("a recipe's quantities must be above zero")
    );
    let mut unknown = recipe(
        "unknown-method",
        vec![metal_in(25)],
        vec![Output::Object { design: town.rod }],
        GradeRule::LowestInput,
        HOUR,
    );
    unknown.method = MethodId(9_999_999);
    assert_eq!(
        b.recipe(unknown),
        Err(SimError::UnknownMethod(MethodId(9_999_999)))
    );
    assert_eq!(
        b.recipe(recipe(
            "make-rod",
            vec![metal_in(25)],
            vec![Output::Object { design: town.rod }],
            GradeRule::LowestInput,
            HOUR
        )),
        Err(SimError::DuplicateKey("make-rod".into()))
    );

    // A ladder cannot gain on the way up either.
    let greedy = ChainSpec {
        key: "greedy".into(),
        name: "Greedy".into(),
        unit: "kg".into(),
        unit_mass: Mass(KG),
        tiers: vec![TierSpec {
            name: "Raw".into(),
            method: town.digging,
            uses: 100,
            makes: 101,
            takes: Span(HOUR),
            workers: 1,
        }],
        tags: tags(&[]),
    };
    assert_eq!(
        b.chain(&greedy),
        invalid("a recipe's outputs weigh more than its inputs")
    );

    // Refusals leave nothing behind that breaks the world.
    b.build().unwrap().check().unwrap();
}

// ----- Long runs and replay --------------------------------------------------------------

/// The town with two pits and its smelter set to work until supplies run
/// out, and enough in the ground and in the bank for years. Two pits bring
/// up 800 kg a day and the smelter takes 600, so it never goes short.
fn busy_town() -> (World, Town) {
    let (mut b, town) = town_builder(20, 1_000_000);
    let raw = town.metal.raw().unwrap();
    let at_yard = Holder::Place(town.yard);
    b.deposit(DepositSpec {
        place: town.yard,
        commodity: raw,
        grade: Grade(2),
        quantity: 5_000_000,
    })
    .unwrap();
    // Something for the smelter to start on while the first ore comes up.
    b.bulk(town.owner, at_yard, raw, Grade(3), SEEDED_RAW)
        .unwrap();
    let second_pit = b
        .serial(town.owner, at_yard, town.pit_design, Grade(1))
        .unwrap();
    for pit in [town.pit, second_pit] {
        b.job(pit, town.metal.tiers[0].recipe, Repeat::WhileSupplied)
            .unwrap();
    }
    b.job(
        town.smelter,
        town.metal.tiers[1].recipe,
        Repeat::WhileSupplied,
    )
    .unwrap();
    let mut world = b.build().unwrap();
    world.take_events();
    (world, town)
}

/// Raw metal the busy town starts with, in kg.
const SEEDED_RAW: u64 = 1_000;

#[test]
fn industry_restores_and_rewinds_exactly_with_runs_in_progress() {
    let (mut straight, _) = busy_town();
    straight.advance_to(SimTime(30 * DAY + 5 * HOUR)).unwrap();

    // Saved at an awkward moment, part-way through runs, and carried on
    // from the save.
    let (mut saved, town) = busy_town();
    saved.advance_to(SimTime(9 * DAY + 3_333)).unwrap();
    assert_eq!(saved.jobs().count(), 3);
    assert_eq!(employed(&saved, &town), 4 + 4 + 2);
    let mut restored = World::restore(&saved.snapshot().unwrap()).unwrap();
    assert_eq!(restored.digest().unwrap(), saved.digest().unwrap());
    restored.advance_to(SimTime(30 * DAY + 5 * HOUR)).unwrap();
    assert_eq!(restored.digest().unwrap(), straight.digest().unwrap());

    // And a session rewinds through them.
    let (world, town) = busy_town();
    let mut session = Session::begin(world, MemoryStore::default()).unwrap();
    session.advance(SimTime(12 * DAY + 77)).unwrap();
    let mark = session.world().moment();
    let digest = session.world().digest().unwrap();
    session
        .apply(by(
            town.rival,
            Action::Pay {
                to: town.owner,
                amount: Money(5),
            },
        ))
        .unwrap();
    session.advance(SimTime(20 * DAY)).unwrap();
    session.rewind(mark).unwrap();
    assert_eq!(session.world().digest().unwrap(), digest);
    session.world().check().unwrap();
}

#[test]
fn years_of_industry_conserve_money_and_matter_and_leave_no_clutter() {
    let (mut world, town) = busy_town();
    let supply = total_money(&world);
    let raw = town.metal.raw().unwrap();
    let crushed = town.metal.tiers[1].commodity;
    let years = 5;
    let mut records_after_first_year = 0;
    for year in 1..=years {
        world.advance_to(SimTime(year * YEAR_DAYS * DAY)).unwrap();
        world
            .check()
            .unwrap_or_else(|violations| panic!("year {year}: {violations:?}"));
        assert_eq!(total_money(&world), supply, "money appeared or vanished");
        assert!(
            mass_made(&world) <= mass_dug(&world, &town) + SEEDED_RAW * KG,
            "year {year}: more exists than was dug or there to begin with"
        );
        if year == 1 {
            records_after_first_year = world.things().len();
        }
    }

    // Each pit finishes four runs a day and the smelter six. At the stroke
    // of the last day each has also just begun its next run, which has
    // taken its inputs and paid its crew but made nothing yet.
    let days = years * YEAR_DAYS;
    let (digs, smelts) = (2 * (4 * days + 1), 6 * days + 1);
    assert_eq!(held(&world, &town, crushed), 6 * days * 80);
    assert_eq!(
        held(&world, &town, raw),
        SEEDED_RAW + 2 * 4 * days * 100 - smelts * 100
    );
    assert_eq!(mass_dug(&world, &town), digs * 100 * KG);
    assert_eq!(
        world.funds(town.villagers).unwrap(),
        Money(i64::try_from(digs * 4 + smelts * 2).unwrap())
    );
    assert_eq!(
        world.things().len(),
        records_after_first_year,
        "the number of records must follow what exists, not how long the world has run"
    );
    assert!(world.things().len() < 12);
    assert_eq!(world.jobs().count(), 3);
    assert_eq!(world.agenda().len(), 3, "one wake per job and no more");
}
