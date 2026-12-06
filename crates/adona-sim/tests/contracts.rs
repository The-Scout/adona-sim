//! Contracts: pay set aside for something done in the world, and the
//! world judging whether it was.

mod common;

use adona_sim::catalog::Grade;
use adona_sim::contracts::{Objective, Outcome, Terms};
use adona_sim::events::{Ending, EventKind, Reason};
use adona_sim::ids::*;
use adona_sim::ledger::{Money, Share};
use adona_sim::limits::{Limits, Resource};
use adona_sim::market::Ware;
use adona_sim::rules::{Fighting, Rules};
use adona_sim::things::Holder;
use adona_sim::time::{SimTime, Span};
use adona_sim::{Action, Receipt, SimError, World};
use common::field::{at_war, field_with, hold, order, until, Field};
use common::{assert_refused, by, party_of, thing_of, total_money, DAY};

/// From the hill to the keep: 30 km at two metres a second.
const MARCH: u64 = 15_000;

/// Claims take three days and nobody fights, so that two sides can both
/// hold a place and stay there.
fn no_fighting() -> Rules {
    Rules {
        claim_after: Some(Span(3 * DAY)),
        ..Rules::default()
    }
}

fn terms(objective: Objective, pay: i64, advance: i64, bond: i64, due_days: u64) -> Terms {
    Terms {
        objective,
        pay: Money(pay),
        advance: Money(advance),
        bond: Money(bond),
        due: SimTime(due_days * DAY),
    }
}

fn propose(world: &mut World, employer: ActorId, to: Option<ActorId>, terms: Terms) -> ContractId {
    let receipt = world
        .apply(&by(employer, Action::Propose { to, terms }))
        .unwrap();
    world.check().unwrap();
    match receipt {
        Receipt::Contract(contract) => contract,
        other => panic!("expected the command to report a contract, got {other:?}"),
    }
}

fn funds(world: &World, actor: ActorId) -> i64 {
    world.funds(actor).unwrap().0
}

fn held(world: &World, actor: ActorId) -> i64 {
    world.held(actor).unwrap().0
}

/// The money that moved on account of contracts, as how much and why.
fn moved(events: &[EventKind]) -> Vec<(i64, Reason)> {
    events
        .iter()
        .filter_map(|event| match event {
            EventKind::MoneyMoved { amount, reason, .. } => Some((amount.0, *reason)),
            _ => None,
        })
        .collect()
}

fn ended(events: &[EventKind]) -> Vec<(ContractId, Outcome)> {
    events
        .iter()
        .filter_map(|event| match event {
            EventKind::ContractEnded { contract, how } => Some((*contract, *how)),
            _ => None,
        })
        .collect()
}

/// Forms a party of `members` at the hill and marches it to the keep.
fn march(world: &mut World, f: &Field, actor: ActorId, members: &[ThingId]) -> PartyId {
    let members = members.to_vec();
    let party = party_of(
        world
            .apply(&by(actor, Action::FormParty { members }))
            .unwrap(),
    );
    let speeds = world.party_speeds(party).unwrap();
    let steps = world
        .fastest_way(&speeds, f.hill, f.keep)
        .unwrap()
        .expect("a road joins them");
    order(world, actor, Action::Travel { party, steps });
    party
}

#[test]
fn an_offer_sets_its_money_aside_until_it_is_taken_back() {
    let (mut world, f) = field_with(no_fighting());
    let supply = total_money(&world);
    let asked = terms(Objective::Keep { place: f.keep }, 300, 100, 50, 10);

    // Blue had a thousand. The pay and the advance are out of its
    // treasury from the moment it offers them.
    world.take_events();
    let contract = propose(&mut world, f.blue, None, asked);
    let events: Vec<EventKind> = world.take_events().into_iter().map(|e| e.kind).collect();
    assert_eq!(
        moved(&events),
        vec![(400, Reason::ContractHeld { contract })]
    );
    let offered = *world.contract(contract).unwrap();
    assert_eq!(
        events.last(),
        Some(&EventKind::ContractOffered { contract: offered })
    );
    assert_eq!((offered.employer, offered.signed), (f.blue, None));
    assert_eq!(offered.terms, asked);
    assert_eq!((funds(&world, f.blue), held(&world, f.blue)), (600, 400));
    // What is set aside cannot be spent on anything else.
    assert!(matches!(
        world.apply(&by(
            f.blue,
            Action::Pay {
                to: f.green,
                amount: Money(700)
            }
        )),
        Err(SimError::InsufficientFunds { .. })
    ));

    // Taken back, all of it is Blue's to spend again and the offer is
    // gone.
    let events = order(&mut world, f.blue, Action::Retract { contract });
    assert_eq!(
        moved(&events),
        vec![(400, Reason::ContractReleased { contract })]
    );
    assert_eq!(ended(&events), vec![(contract, Outcome::Retracted)]);
    assert_eq!((funds(&world, f.blue), held(&world, f.blue)), (1_000, 0));
    assert_eq!(world.contracts().count(), 0);
    assert_eq!(
        world.contract(contract),
        Err(SimError::UnknownContract(contract))
    );
    assert_eq!(total_money(&world), supply);

    // Nothing is left waiting for the day it would have fallen due.
    assert_eq!(until(&mut world, 11 * DAY), vec![]);
}

#[test]
fn an_offer_nobody_signs_lapses_on_the_day_it_falls_due() {
    let (mut world, f) = field_with(no_fighting());
    let asked = terms(Objective::Keep { place: f.keep }, 300, 100, 0, 10);
    let contract = propose(&mut world, f.blue, Some(f.green), asked);

    assert_eq!(until(&mut world, 10 * DAY - 1), vec![]);
    let events = until(&mut world, 10 * DAY);
    assert_eq!(
        moved(&events),
        vec![(400, Reason::ContractReleased { contract })]
    );
    assert_eq!(ended(&events), vec![(contract, Outcome::Lapsed)]);
    assert_eq!((funds(&world, f.blue), held(&world, f.blue)), (1_000, 0));
    assert_eq!(world.contracts().count(), 0);
}

#[test]
fn keeping_a_place_is_paid_for_on_the_day() {
    let (mut world, f) = field_with(no_fighting());
    let supply = total_money(&world);
    let asked = terms(Objective::Keep { place: f.keep }, 300, 100, 50, 10);
    let contract = propose(&mut world, f.blue, None, asked);

    // Green signs. Its bond is set aside out of what it had, the
    // advance is its to spend, and the terms are fixed.
    let events = order(&mut world, f.green, Action::Sign { contract });
    assert_eq!(
        moved(&events),
        vec![
            (50, Reason::ContractHeld { contract }),
            (100, Reason::ContractAdvance { contract }),
        ]
    );
    assert_eq!(
        events.last(),
        Some(&EventKind::ContractSigned {
            contract,
            by: f.green
        })
    );
    let signed = world.contract(contract).unwrap().signed.unwrap();
    assert_eq!((signed.by, signed.at), (f.green, SimTime(0)));
    assert_eq!((funds(&world, f.green), held(&world, f.green)), (1_050, 50));
    assert_eq!((funds(&world, f.blue), held(&world, f.blue)), (600, 300));

    // Its spear walks to the keep and holds it. Nothing is paid for
    // that: the contract only asks who is there on the day.
    let spear = march(&mut world, &f, f.green, &[f.green_spear]);
    until(&mut world, MARCH);
    let events = order(&mut world, f.green, Action::Hold { party: spear });
    assert_eq!(moved(&events), vec![]);
    assert_eq!(until(&mut world, 10 * DAY - 1), vec![]);

    // On the tenth day the keep is Blue's still and Green is holding
    // it, so Green has the pay and its bond back.
    let events = until(&mut world, 10 * DAY);
    assert_eq!(
        moved(&events),
        vec![
            (300, Reason::ContractPay { contract }),
            (50, Reason::ContractReleased { contract }),
        ]
    );
    assert_eq!(ended(&events), vec![(contract, Outcome::Met)]);
    assert_eq!((funds(&world, f.green), held(&world, f.green)), (1_400, 0));
    assert_eq!((funds(&world, f.blue), held(&world, f.blue)), (600, 0));
    assert_eq!(world.contracts().count(), 0);
    assert_eq!(total_money(&world), supply);
}

#[test]
fn a_contractor_who_is_not_there_on_the_day_loses_its_bond() {
    let (mut world, f) = field_with(no_fighting());
    let asked = terms(Objective::Keep { place: f.keep }, 300, 100, 50, 10);
    let contract = propose(&mut world, f.blue, None, asked);
    order(&mut world, f.green, Action::Sign { contract });

    // Green's spear gets as far as the keep and stands about. Standing
    // about is not holding.
    march(&mut world, &f, f.green, &[f.green_spear]);
    let events = until(&mut world, 10 * DAY);
    assert_eq!(
        moved(&events),
        vec![
            (300, Reason::ContractReleased { contract }),
            (50, Reason::ContractForfeit { contract }),
        ]
    );
    assert_eq!(ended(&events), vec![(contract, Outcome::Unmet)]);
    // Blue is out the advance and up the bond; Green the other way.
    assert_eq!((funds(&world, f.blue), held(&world, f.blue)), (950, 0));
    assert_eq!((funds(&world, f.green), held(&world, f.green)), (1_050, 0));
}

#[test]
fn losing_the_place_fails_a_contract_to_keep_it() {
    let (mut world, f) = field_with(no_fighting());
    let asked = terms(Objective::Keep { place: f.keep }, 300, 0, 50, 10);
    let contract = propose(&mut world, f.blue, None, asked);
    order(&mut world, f.green, Action::Sign { contract });
    // A second offer, to keep the same place, that nobody takes up.
    let unsigned = propose(&mut world, f.blue, None, asked);

    // Red, at war with Blue, holds the keep with nobody to stop it, and
    // after three days it is Red's. The contract fails at that moment,
    // seven days before it was due; the offer has nothing left to be
    // about.
    hold(&mut world, f.red, &[f.red_second]);
    let events = until(&mut world, 3 * DAY);
    assert!(events.contains(&EventKind::PlaceTaken {
        place: f.keep,
        from: Some(f.blue),
        by: f.red,
    }));
    assert_eq!(
        ended(&events),
        vec![(contract, Outcome::Lost), (unsigned, Outcome::Void)]
    );
    assert_eq!(
        moved(&events),
        vec![
            (300, Reason::ContractReleased { contract }),
            (50, Reason::ContractForfeit { contract }),
            (300, Reason::ContractReleased { contract: unsigned }),
        ]
    );
    assert_eq!((funds(&world, f.blue), held(&world, f.blue)), (1_050, 0));
    assert_eq!((funds(&world, f.green), held(&world, f.green)), (950, 0));
    assert_eq!(until(&mut world, 11 * DAY), vec![]);
}

#[test]
fn an_employer_that_gives_the_place_away_cannot_claim_the_bond() {
    let (mut world, f) = field_with(no_fighting());
    let asked = terms(Objective::Keep { place: f.keep }, 300, 100, 50, 10);
    let contract = propose(&mut world, f.blue, None, asked);
    order(&mut world, f.green, Action::Sign { contract });

    // Blue hands the keep to Red of its own accord. Green did not lose
    // it, so Green has its bond back, and keeps the advance.
    let events = order(
        &mut world,
        f.blue,
        Action::Cede {
            place: f.keep,
            to: f.red,
        },
    );
    assert_eq!(ended(&events), vec![(contract, Outcome::Void)]);
    assert_eq!(
        moved(&events),
        vec![
            (300, Reason::ContractReleased { contract }),
            (50, Reason::ContractReleased { contract }),
        ]
    );
    assert_eq!(world.place(f.keep).unwrap().controller, Some(f.red));
    assert_eq!((funds(&world, f.blue), held(&world, f.blue)), (900, 0));
    assert_eq!((funds(&world, f.green), held(&world, f.green)), (1_100, 0));
}

#[test]
fn taking_a_place_is_met_by_handing_it_over() {
    let (mut world, f) = field_with(no_fighting());
    let supply = total_money(&world);
    let asked = terms(Objective::Take { place: f.hill }, 200, 0, 0, 5);
    let contract = propose(&mut world, f.blue, None, asked);
    order(&mut world, f.green, Action::Sign { contract });

    // The hill is nobody's, so it is Green's the moment its spear holds
    // it. That is not what Blue is paying for.
    let spear = hold(&mut world, f.green, &[f.green_spear]);
    assert_eq!(world.place(f.hill).unwrap().controller, Some(f.green));
    assert_eq!(world.contracts().count(), 1);

    // Nobody but whoever controls a place can give it away.
    assert_refused(
        &mut world,
        by(
            f.blue,
            Action::Cede {
                place: f.hill,
                to: f.blue,
            },
        ),
        SimError::NotController {
            actor: f.blue,
            place: f.hill,
        },
    );
    assert_refused(
        &mut world,
        by(
            f.green,
            Action::Cede {
                place: f.hill,
                to: f.green,
            },
        ),
        SimError::Oneself,
    );

    // Green hands it over, and is paid.
    let events = order(
        &mut world,
        f.green,
        Action::Cede {
            place: f.hill,
            to: f.blue,
        },
    );
    assert_eq!(
        events,
        vec![
            EventKind::PlaceTaken {
                place: f.hill,
                from: Some(f.green),
                by: f.blue,
            },
            EventKind::MoneyMoved {
                from: world.actor(f.blue).unwrap().held.unwrap(),
                to: world.actor(f.green).unwrap().treasury,
                amount: Money(200),
                reason: Reason::ContractPay { contract },
            },
            EventKind::ContractEnded {
                contract,
                how: Outcome::Met
            },
        ]
    );
    assert_eq!(world.place(f.hill).unwrap().controller, Some(f.blue));
    assert_eq!(
        (funds(&world, f.green), funds(&world, f.blue)),
        (1_200, 800)
    );
    // Green's spear is still holding there, for a friend now, and what
    // stands there is still whose it was.
    assert!(world.is_holding(spear));
    assert_eq!(world.things().get(f.green_spear).unwrap().owner, f.green);
    assert_eq!(world.claims().count(), 0);
    assert_eq!(total_money(&world), supply);
}

#[test]
fn the_employer_coming_by_the_place_another_way_voids_the_contract() {
    let (mut world, f) = field_with(no_fighting());
    let asked = terms(Objective::Take { place: f.hill }, 200, 60, 40, 5);
    let contract = propose(&mut world, f.blue, None, asked);
    order(&mut world, f.green, Action::Sign { contract });

    // Blue's own spear holds the hill before Green has done anything.
    // There is nothing left for Green to hand over, through no failing
    // of Green's: each has back what it set aside, and the advance
    // stays where it went.
    let members = vec![f.blue_spear];
    let party = party_of(
        world
            .apply(&by(f.blue, Action::FormParty { members }))
            .unwrap(),
    );
    let events = order(&mut world, f.blue, Action::Hold { party });
    assert_eq!(ended(&events), vec![(contract, Outcome::Void)]);
    assert_eq!(
        moved(&events),
        vec![
            (200, Reason::ContractReleased { contract }),
            (40, Reason::ContractReleased { contract }),
        ]
    );
    assert_eq!(world.place(f.hill).unwrap().controller, Some(f.blue));
    assert_eq!(world.contracts().count(), 0);
    assert_eq!((funds(&world, f.blue), held(&world, f.blue)), (940, 0));
    assert_eq!((funds(&world, f.green), held(&world, f.green)), (1_060, 0));
}

/// Red's ore at the keep, unloaded, with `share` of it given to Green.
fn ore_for_green(world: &mut World, f: &Field, share: u64) -> ThingId {
    let ore = world
        .things()
        .at(Holder::Inside(f.red_levy))
        .next()
        .expect("the levy carries ore")
        .id;
    let unloaded = thing_of(
        world
            .apply(&by(
                f.red,
                Action::Unstow {
                    thing: ore,
                    quantity: None,
                },
            ))
            .unwrap(),
    );
    thing_of(
        world
            .apply(&by(
                f.red,
                Action::Give {
                    thing: unloaded,
                    quantity: Some(share),
                    to: f.green,
                },
            ))
            .unwrap(),
    )
}

#[test]
fn a_delivery_is_met_by_the_last_of_it() {
    let (mut world, f) = field_with(no_fighting());
    let supply = total_money(&world);
    let wanted = Objective::Deliver {
        place: f.keep,
        ware: Ware::Goods(f.ore),
        at_least: Grade(1),
        quantity: 300,
    };
    let contract = propose(&mut world, f.blue, None, terms(wanted, 150, 0, 0, 5));
    order(&mut world, f.green, Action::Sign { contract });
    let pile = ore_for_green(&mut world, &f, 400);
    let deliver = |thing: ThingId, quantity: Option<u64>| Action::Deliver {
        contract,
        thing,
        quantity,
    };

    // A first load of a hundred.
    let events = order(&mut world, f.green, deliver(pile, Some(100)));
    let blues = match events.last() {
        Some(EventKind::Delivered {
            contract: for_it,
            thing,
            quantity: 100,
        }) if *for_it == contract => *thing,
        other => panic!("expected a delivery of a hundred, got {other:?}"),
    };
    let record = *world.things().get(blues).unwrap();
    assert_eq!(
        (record.owner, record.holder),
        (f.blue, Holder::Place(f.keep))
    );
    assert_eq!(record.quantity(), 100);
    assert_eq!(world.contract(contract).unwrap().delivered, 100);
    assert_eq!(moved(&events), vec![]);

    // Not more than is still wanted, not Green's spear, and not Red's
    // ore: only what the contract asks for, from whoever signed it.
    assert_refused(
        &mut world,
        by(f.green, deliver(pile, Some(250))),
        SimError::OverDelivery {
            contract,
            wanted: 200,
            offered: 250,
        },
    );
    assert_refused(
        &mut world,
        by(f.green, deliver(pile, Some(301))),
        SimError::InsufficientQuantity {
            thing: pile,
            wanted: 301,
            available: 300,
        },
    );
    assert_refused(
        &mut world,
        by(f.blue, deliver(blues, None)),
        SimError::NotYourContract {
            actor: f.blue,
            contract,
        },
    );
    assert_refused(
        &mut world,
        by(f.green, deliver(f.blue_second, None)),
        SimError::NotOwner {
            actor: f.green,
            thing: f.blue_second,
        },
    );

    // With no amount named, as much goes as is still wanted: two
    // hundred of Green's three. That is the last of it, and Green is
    // paid.
    let events = order(&mut world, f.green, deliver(pile, None));
    assert_eq!(
        moved(&events),
        vec![(150, Reason::ContractPay { contract })]
    );
    assert_eq!(ended(&events), vec![(contract, Outcome::Met)]);
    assert_eq!(world.things().get(blues).unwrap().quantity(), 300);
    assert_eq!(world.things().get(pile).unwrap().quantity(), 100);
    assert_eq!(world.things().get(pile).unwrap().owner, f.green);
    assert_eq!(
        (funds(&world, f.green), funds(&world, f.blue)),
        (1_150, 850)
    );
    assert_eq!(total_money(&world), supply);
}

#[test]
fn only_what_was_asked_for_where_it_was_asked_for_is_a_delivery() {
    let (mut world, f) = field_with(no_fighting());
    let ore_at = |place: PlaceId, at_least: u8| Objective::Deliver {
        place,
        ware: Ware::Goods(f.ore),
        at_least: Grade(at_least),
        quantity: 300,
    };
    let better = propose(
        &mut world,
        f.blue,
        None,
        terms(ore_at(f.keep, 2), 150, 0, 0, 5),
    );
    let elsewhere = propose(
        &mut world,
        f.blue,
        None,
        terms(ore_at(f.hill, 1), 150, 0, 0, 5),
    );
    let keeping = propose(
        &mut world,
        f.blue,
        None,
        terms(Objective::Keep { place: f.keep }, 150, 0, 0, 5),
    );
    let pile = ore_for_green(&mut world, &f, 400);
    let deliver = |contract: ContractId, thing: ThingId| Action::Deliver {
        contract,
        thing,
        quantity: None,
    };

    // Nobody has signed, so there is nobody to deliver.
    assert_refused(
        &mut world,
        by(f.green, deliver(better, pile)),
        SimError::NotSigned(better),
    );
    for contract in [better, elsewhere, keeping] {
        order(&mut world, f.green, Action::Sign { contract });
    }
    // The ore is of the first grade and lies at the keep. One contract
    // wants better, one wants it at the hill, and one is not for a
    // delivery at all.
    for contract in [better, elsewhere, keeping] {
        assert_refused(
            &mut world,
            by(f.green, deliver(contract, pile)),
            SimError::NotWhatWasAsked {
                contract,
                thing: pile,
            },
        );
    }
    // Nor is a spear ore.
    assert_refused(
        &mut world,
        by(f.green, deliver(better, f.green_spear)),
        SimError::NotWhatWasAsked {
            contract: better,
            thing: f.green_spear,
        },
    );
}

/// A round a day with nothing for being on one's own ground, so that
/// like fights like evenly.
fn even_fighting() -> Rules {
    Rules {
        claim_after: Some(Span(3 * DAY)),
        fighting: Some(Fighting {
            every: Span(DAY),
            home_edge: Share(0),
            crew_lost: Share(0),
            dice: None,
        }),
        ..Rules::default()
    }
}

#[test]
fn destroying_an_object_is_met_when_it_falls_in_the_contractors_fight() {
    let (mut world, f) = field_with(even_fighting());
    let supply = total_money(&world);
    let target = Objective::Destroy { thing: f.red_spear };
    let contract = propose(&mut world, f.blue, None, terms(target, 200, 0, 50, 10));
    order(&mut world, f.green, Action::Sign { contract });

    // Red's spear holds the hill and Green's holds it too. They are at
    // war and evenly matched: ten harm a day each against forty, so on
    // the fourth day both fall to the same blows.
    hold(&mut world, f.red, &[f.red_spear]);
    hold(&mut world, f.green, &[f.green_spear]);
    assert_eq!(ended(&until(&mut world, 4 * DAY - 1)), vec![]);
    let events = until(&mut world, 4 * DAY);
    assert!(world.things().get(f.red_spear).is_err());
    assert!(world.things().get(f.green_spear).is_err());

    // Green was in the fight that destroyed it, which is what Blue was
    // paying for, whichever of the two is counted as falling first.
    assert_eq!(ended(&events), vec![(contract, Outcome::Met)]);
    assert_eq!(
        moved(&events),
        vec![
            (200, Reason::ContractPay { contract }),
            (50, Reason::ContractReleased { contract }),
        ]
    );
    assert_eq!((funds(&world, f.green), held(&world, f.green)), (1_200, 0));
    assert_eq!(total_money(&world), supply);
}

#[test]
fn an_object_lost_without_the_contractor_voids_the_contract() {
    let (mut world, f) = field_with(at_war());
    let target = |thing: ThingId| Objective::Destroy { thing };
    let spear = propose(
        &mut world,
        f.blue,
        None,
        terms(target(f.red_spear), 200, 30, 50, 10),
    );
    let ram = propose(
        &mut world,
        f.blue,
        None,
        terms(target(f.red_ram), 200, 30, 50, 10),
    );
    let offer = propose(
        &mut world,
        f.blue,
        None,
        terms(target(f.red_ram), 100, 0, 0, 10),
    );
    order(&mut world, f.green, Action::Sign { contract: spear });
    order(&mut world, f.green, Action::Sign { contract: ram });
    assert_eq!((funds(&world, f.green), held(&world, f.green)), (960, 100));
    assert_eq!((funds(&world, f.blue), held(&world, f.blue)), (440, 500));

    // Red scraps its own ram. Nobody did what Blue was paying for, and
    // nobody failed to: both contracts about it are off, signed or not.
    let events = order(
        &mut world,
        f.red,
        Action::Destroy {
            thing: f.red_ram,
            quantity: None,
        },
    );
    assert!(matches!(
        events.first(),
        Some(EventKind::ThingRetired {
            cause: Ending::Destroyed,
            ..
        })
    ));
    assert_eq!(
        ended(&events),
        vec![(ram, Outcome::Void), (offer, Outcome::Void)]
    );
    assert_eq!(
        moved(&events),
        vec![
            (200, Reason::ContractReleased { contract: ram }),
            (50, Reason::ContractReleased { contract: ram }),
            (100, Reason::ContractReleased { contract: offer }),
        ]
    );

    // Blue's own spear, on the hill it holds, kills Red's while Green is
    // nowhere near. On its own ground it does fifteen a day to the ten
    // it takes, so Red's falls on the third day. Void again.
    hold(&mut world, f.blue, &[f.blue_spear]);
    hold(&mut world, f.red, &[f.red_spear]);
    let events = until(&mut world, 3 * DAY);
    assert!(world.things().get(f.red_spear).is_err());
    assert_eq!(ended(&events), vec![(spear, Outcome::Void)]);
    // Green keeps the two advances and has both bonds back.
    assert_eq!((funds(&world, f.green), held(&world, f.green)), (1_060, 0));
    assert_eq!((funds(&world, f.blue), held(&world, f.blue)), (940, 0));
    assert_eq!(world.contracts().count(), 0);
}

#[test]
fn an_object_the_contractor_takes_and_scraps_is_destroyed_by_it() {
    let (mut world, f) = field_with(no_fighting());
    let target = Objective::Destroy {
        thing: f.red_second_ram,
    };
    let contract = propose(&mut world, f.blue, None, terms(target, 200, 0, 0, 10));
    order(&mut world, f.green, Action::Sign { contract });

    // Red makes Green a present of the ram, and Green breaks it up.
    order(
        &mut world,
        f.red,
        Action::Give {
            thing: f.red_second_ram,
            quantity: None,
            to: f.green,
        },
    );
    assert_eq!(world.contracts().count(), 1);
    let events = order(
        &mut world,
        f.green,
        Action::Destroy {
            thing: f.red_second_ram,
            quantity: None,
        },
    );
    assert_eq!(ended(&events), vec![(contract, Outcome::Met)]);
    assert_eq!(funds(&world, f.green), 1_200);
}

#[test]
fn giving_a_contract_up_costs_the_bond() {
    let (mut world, f) = field_with(no_fighting());
    let asked = terms(Objective::Take { place: f.hill }, 200, 0, 80, 5);
    let contract = propose(&mut world, f.blue, None, asked);

    // Only whoever signed can give it up, and nobody has.
    assert_refused(
        &mut world,
        by(f.green, Action::Abandon { contract }),
        SimError::NotSigned(contract),
    );
    order(&mut world, f.green, Action::Sign { contract });
    assert_refused(
        &mut world,
        by(f.blue, Action::Abandon { contract }),
        SimError::NotYourContract {
            actor: f.blue,
            contract,
        },
    );
    // Signed, it is no longer the employer's to take back.
    assert_refused(
        &mut world,
        by(f.blue, Action::Retract { contract }),
        SimError::AlreadySigned(contract),
    );

    let events = order(&mut world, f.green, Action::Abandon { contract });
    assert_eq!(
        moved(&events),
        vec![
            (200, Reason::ContractReleased { contract }),
            (80, Reason::ContractForfeit { contract }),
        ]
    );
    assert_eq!(ended(&events), vec![(contract, Outcome::Abandoned)]);
    assert_eq!(
        (funds(&world, f.blue), funds(&world, f.green)),
        (1_080, 920)
    );
    assert_eq!(until(&mut world, 6 * DAY), vec![]);
}

#[test]
fn terms_nobody_could_keep_are_refused() {
    let (mut world, f) = field_with(no_fighting());
    let keep = Objective::Keep { place: f.keep };
    let refused = |world: &mut World, actor: ActorId, to, terms, why| {
        assert_refused(world, by(actor, Action::Propose { to, terms }), why);
    };
    let invalid = SimError::InvalidDefinition;

    // Pay there must be, and neither an advance nor a bond below
    // nothing.
    refused(
        &mut world,
        f.blue,
        None,
        terms(keep, 0, 100, 0, 5),
        invalid("a contract must pay something when it is met"),
    );
    for (advance, bond) in [(-1, 0), (0, -1)] {
        refused(
            &mut world,
            f.blue,
            None,
            terms(keep, 100, advance, bond, 5),
            invalid("an advance or a bond cannot be less than nothing"),
        );
    }
    // It must fall due in time to come.
    refused(
        &mut world,
        f.blue,
        None,
        terms(keep, 100, 0, 0, 0),
        invalid("a contract must fall due after it is offered"),
    );
    // The money must be there: Blue has a thousand.
    assert!(matches!(
        world.apply(&by(
            f.blue,
            Action::Propose {
                to: None,
                terms: terms(keep, 900, 101, 0, 5)
            }
        )),
        Err(SimError::InsufficientFunds { .. })
    ));
    // Nobody offers itself work.
    refused(
        &mut world,
        f.blue,
        Some(f.blue),
        terms(keep, 100, 0, 0, 5),
        SimError::Oneself,
    );
    // What it is about must be real, and be the kind of thing asked.
    refused(
        &mut world,
        f.green,
        None,
        terms(keep, 100, 0, 0, 5),
        SimError::NotController {
            actor: f.green,
            place: f.keep,
        },
    );
    refused(
        &mut world,
        f.blue,
        None,
        terms(Objective::Take { place: f.keep }, 100, 0, 0, 5),
        invalid("the place to be taken is the employer's already"),
    );
    refused(
        &mut world,
        f.blue,
        None,
        terms(
            Objective::Take {
                place: PlaceId(9_999),
            },
            100,
            0,
            0,
            5,
        ),
        SimError::UnknownPlace(PlaceId(9_999)),
    );
    let nothing = Objective::Deliver {
        place: f.keep,
        ware: Ware::Goods(f.ore),
        at_least: Grade(0),
        quantity: 0,
    };
    refused(
        &mut world,
        f.blue,
        None,
        terms(nothing, 100, 0, 0, 5),
        invalid("a delivery must be of something"),
    );
    let ore = world
        .things()
        .at(Holder::Inside(f.red_levy))
        .next()
        .unwrap()
        .id;
    refused(
        &mut world,
        f.blue,
        None,
        terms(Objective::Destroy { thing: ore }, 100, 0, 0, 5),
        SimError::NotSerial(ore),
    );
    refused(
        &mut world,
        f.blue,
        None,
        terms(
            Objective::Destroy {
                thing: ThingId(9_999),
            },
            100,
            0,
            0,
            5,
        ),
        SimError::UnknownThing(ThingId(9_999)),
    );
    assert_eq!(world.contracts().count(), 0);
    assert_eq!(held(&world, f.blue), 0);
}

#[test]
fn only_who_an_offer_is_for_can_sign_it_and_only_once() {
    let (mut world, f) = field_with(no_fighting());
    let asked = terms(Objective::Keep { place: f.keep }, 300, 0, 1_001, 10);
    let dear = propose(&mut world, f.blue, None, asked);
    let asked = terms(Objective::Keep { place: f.keep }, 300, 0, 50, 10);
    let greens = propose(&mut world, f.blue, Some(f.green), asked);
    let sign = |contract| Action::Sign { contract };

    assert_refused(&mut world, by(f.blue, sign(greens)), SimError::Oneself);
    assert_refused(
        &mut world,
        by(f.red, sign(greens)),
        SimError::NotYourContract {
            actor: f.red,
            contract: greens,
        },
    );
    assert_refused(
        &mut world,
        by(
            f.blue,
            Action::Retract {
                contract: ContractId(9_999),
            },
        ),
        SimError::UnknownContract(ContractId(9_999)),
    );
    assert_refused(
        &mut world,
        by(f.green, Action::Retract { contract: greens }),
        SimError::NotYourContract {
            actor: f.green,
            contract: greens,
        },
    );
    // A bond has to be money the signer has, before any advance.
    assert!(matches!(
        world.apply(&by(f.green, sign(dear))),
        Err(SimError::InsufficientFunds { .. })
    ));
    order(&mut world, f.green, sign(greens));
    assert_refused(
        &mut world,
        by(f.green, sign(greens)),
        SimError::AlreadySigned(greens),
    );
    // An offer to anyone can be taken up by an enemy of the employer:
    // who to deal with is the employer's business when it makes the
    // offer.
    let asked = terms(Objective::Keep { place: f.keep }, 100, 0, 0, 10);
    let open = propose(&mut world, f.blue, None, asked);
    order(&mut world, f.red, sign(open));
    assert_eq!(world.contract(open).unwrap().signed.unwrap().by, f.red);
}

#[test]
fn contracts_and_the_days_they_fall_due_are_saved() {
    let (mut world, f) = field_with(no_fighting());
    let asked = terms(Objective::Keep { place: f.keep }, 300, 100, 50, 10);
    let signed = propose(&mut world, f.blue, None, asked);
    order(&mut world, f.green, Action::Sign { contract: signed });
    let wanted = Objective::Deliver {
        place: f.keep,
        ware: Ware::Goods(f.ore),
        at_least: Grade(1),
        quantity: 300,
    };
    let part = propose(&mut world, f.blue, None, terms(wanted, 150, 0, 0, 8));
    order(&mut world, f.green, Action::Sign { contract: part });
    let pile = ore_for_green(&mut world, &f, 400);
    order(
        &mut world,
        f.green,
        Action::Deliver {
            contract: part,
            thing: pile,
            quantity: Some(120),
        },
    );
    let target = Objective::Destroy { thing: f.red_spear };
    let offer = propose(
        &mut world,
        f.blue,
        Some(f.green),
        terms(target, 80, 0, 0, 6),
    );
    until(&mut world, DAY);

    let mut restored = World::restore(&world.snapshot().unwrap()).unwrap();
    restored.check().unwrap();
    assert_eq!(restored.digest().unwrap(), world.digest().unwrap());
    assert_eq!(
        restored.contracts().copied().collect::<Vec<_>>(),
        world.contracts().copied().collect::<Vec<_>>()
    );
    assert_eq!(restored.contract(part).unwrap().delivered, 120);
    for copy in [&mut world, &mut restored] {
        let events = until(copy, 10 * DAY);
        assert_eq!(
            ended(&events),
            vec![
                (offer, Outcome::Lapsed),
                (part, Outcome::Unmet),
                (signed, Outcome::Unmet),
            ]
        );
        assert_eq!(copy.contracts().count(), 0);
    }
    assert_eq!(restored.digest().unwrap(), world.digest().unwrap());
}

#[test]
fn a_world_with_no_room_for_another_offer_refuses_it() {
    let (mut world, f) = field_with(no_fighting());
    world.set_limits(Limits {
        contracts: 1,
        ..Limits::default()
    });
    let asked = terms(Objective::Keep { place: f.keep }, 100, 0, 0, 10);
    let first = propose(&mut world, f.blue, None, asked);
    assert_refused(
        &mut world,
        by(
            f.blue,
            Action::Propose {
                to: None,
                terms: asked,
            },
        ),
        SimError::LimitReached {
            what: Resource::Contracts,
            count: 1,
            limit: 1,
        },
    );
    // What is there still works, and when it has ended there is room.
    order(&mut world, f.green, Action::Sign { contract: first });
    order(&mut world, f.green, Action::Abandon { contract: first });
    propose(&mut world, f.blue, None, asked);
}
