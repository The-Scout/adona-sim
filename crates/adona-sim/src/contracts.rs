//! Contracts: one actor's promise to pay another for something done in
//! the world.
//!
//! An employer offers terms: what is to be done, what it pays when that
//! is done, what it pays up front, what the other side stakes on doing
//! it, and the moment it falls due. Another actor signs. From then on
//! the terms are fixed, and the world itself judges whether they were
//! kept, from what really happened.
//!
//! - **Nothing is promised that is not there.** The employer's money, pay
//!   and advance both, is set aside the moment the offer is made, in the
//!   same account its bids are held in (see [`crate::market`]), and the
//!   contractor's bond is set aside when it signs. Settling a contract
//!   can therefore never fail for want of money. What a contract is
//!   about must exist when it is offered: a place on the map, a ware that
//!   is defined, one particular object.
//! - **The world is not obliged to keep it possible.** The object may be
//!   lost to somebody else, the place may fall to a third party, the day
//!   may come with the thing undone. Each objective says below what
//!   becomes of the contract then.
//! - **What is done is done by commands.** A contract moves no party and
//!   takes no ground. The contractor marches, fights, hauls and hands
//!   over through the same commands as anyone, and the contract only
//!   watches for the outcome.
//!
//! What can be asked for:
//!
//! - [`Objective::Take`]: a place is to pass from the contractor to the
//!   employer. However the contractor comes by it, the contract is met
//!   the moment it hands the place over (see [`World::cede`]). If the
//!   employer gets the place some other way the contract is void.
//! - [`Objective::Keep`]: a place of the employer's is to be the
//!   employer's still when the contract falls due, with a party of the
//!   contractor's holding it at that moment. It fails the moment the
//!   employer loses the place, and is void if the employer gives the
//!   place away.
//! - [`Objective::Deliver`]: so much of a ware is to be handed to the
//!   employer at a place, in one load or several (see
//!   [`World::deliver`]). It is met with the last of it.
//! - [`Objective::Destroy`]: one object is to be destroyed. It is met if
//!   the object falls in a battle where the contractor, at war with
//!   whoever owns it, has a party holding; or if the contractor destroys
//!   it once it is the contractor's own. If it leaves play any other way
//!   the contract is void.
//!
//! How a contract ends decides where the money goes. Met, the contractor
//! is paid and has its bond back. Unmet when due, abandoned, or lost, the
//! employer has its pay back and takes the bond. Void, each side has
//! back what it set aside. In every case the advance stays with whoever
//! signed for it. An offer nobody signed returns everything to the
//! employer when it is taken back, when it falls due, or when what it is
//! about is gone.
//!
//! Nothing here polls. A contract is looked at only by the mechanic that
//! does the thing it is about: a place changing hands, an object leaving
//! play, a delivery. It has one wake booked, for the moment it falls
//! due. A contract that has ended is no longer part of the world; the
//! events it produced are its record.

use crate::agenda::WakeKey;
use crate::catalog::Grade;
use crate::check::{Rule, Violation};
use crate::events::{Ending, EventKind, Reason};
use crate::ids::*;
use crate::ledger::Money;
use crate::market::Ware;
use crate::things::{Body, Holder, Thing};
use crate::time::SimTime;
use crate::world::{Wake, World};
use crate::SimError;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// What a contract asks to have done.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Objective {
    /// The contractor is to hand this place over to the employer.
    Take { place: PlaceId },
    /// This place of the employer's is to be the employer's still when
    /// the contract falls due, with a party of the contractor's holding
    /// it.
    Keep { place: PlaceId },
    /// The contractor is to hand the employer this much of a ware, of
    /// at least this grade, at this place.
    Deliver {
        place: PlaceId,
        ware: Ware,
        at_least: Grade,
        quantity: u64,
    },
    /// This one object is to be destroyed by the contractor, or in a
    /// battle the contractor fights in.
    Destroy { thing: ThingId },
}

/// What the two sides agree to. Fixed from the moment it is offered: to
/// change a term the employer takes the offer back and makes another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Terms {
    pub objective: Objective,
    /// Paid to the contractor when the objective is met.
    pub pay: Money,
    /// Paid to the contractor when it signs, and kept whatever follows.
    #[serde(default)]
    pub advance: Money,
    /// What the contractor sets aside when it signs. It goes to the
    /// employer if the contract fails and back to the contractor
    /// otherwise.
    #[serde(default)]
    pub bond: Money,
    /// The moment the objective must be met by.
    pub due: SimTime,
}

/// Who took a contract on, and when.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signing {
    pub by: ActorId,
    pub at: SimTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contract {
    pub id: ContractId,
    pub employer: ActorId,
    /// The one actor that may sign it, if it was offered to one.
    pub offered_to: Option<ActorId>,
    pub terms: Terms,
    /// `None` while it is an offer nobody has taken up.
    pub signed: Option<Signing>,
    /// How much of a delivery has been handed over so far.
    pub delivered: u64,
    /// The wake booked for the moment it falls due.
    pub wake: WakeKey,
}

/// How a contract ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    /// The employer took the offer back before anyone signed.
    Retracted,
    /// It fell due with nobody having signed.
    Lapsed,
    /// The objective was met.
    Met,
    /// It fell due with the objective not met.
    Unmet,
    /// The contractor gave it up.
    Abandoned,
    /// The place that was to be kept was lost.
    Lost,
    /// What it was about can no longer be done by the contractor, through
    /// no failing of the contractor's.
    Void,
}

impl Outcome {
    /// Whether the contractor loses its bond to the employer.
    fn forfeits(self) -> bool {
        matches!(self, Outcome::Unmet | Outcome::Abandoned | Outcome::Lost)
    }
}

impl World {
    pub fn contract(&self, id: ContractId) -> Result<&Contract, SimError> {
        self.contracts.get(&id).ok_or(SimError::UnknownContract(id))
    }

    /// Every contract that has not ended, offers and signed alike.
    pub fn contracts(&self) -> impl ExactSizeIterator<Item = &Contract> {
        self.contracts.values()
    }

    /// Makes an offer of work. Everything it names must exist, and the
    /// employer must have the pay and the advance to set aside now.
    pub(crate) fn propose(
        &mut self,
        employer: ActorId,
        to: Option<ActorId>,
        terms: Terms,
    ) -> Result<ContractId, SimError> {
        if let Some(to) = to {
            self.actor(to)?;
            if to == employer {
                return Err(SimError::Oneself);
            }
        }
        if !terms.pay.is_positive() {
            return Err(SimError::InvalidDefinition(
                "a contract must pay something when it is met",
            ));
        }
        if terms.advance < Money::ZERO || terms.bond < Money::ZERO {
            return Err(SimError::InvalidDefinition(
                "an advance or a bond cannot be less than nothing",
            ));
        }
        if terms.due <= self.now {
            return Err(SimError::InvalidDefinition(
                "a contract must fall due after it is offered",
            ));
        }
        match terms.objective {
            Objective::Take { place } => {
                if self.place(place)?.controller == Some(employer) {
                    return Err(SimError::InvalidDefinition(
                        "the place to be taken is the employer's already",
                    ));
                }
            }
            Objective::Keep { place } => {
                if self.place(place)?.controller != Some(employer) {
                    return Err(SimError::NotController {
                        actor: employer,
                        place,
                    });
                }
            }
            Objective::Deliver {
                place,
                ware,
                quantity,
                ..
            } => {
                self.place(place)?;
                match ware {
                    Ware::Goods(commodity) => {
                        self.catalog.commodity(commodity)?;
                    }
                    Ware::Object(design) => {
                        self.catalog.design(design)?;
                    }
                }
                if quantity == 0 {
                    return Err(SimError::InvalidDefinition(
                        "a delivery must be of something",
                    ));
                }
            }
            Objective::Destroy { thing } => {
                // A pile can be split and merged, so "this pile" is not
                // one target from one day to the next. An object is.
                if !matches!(self.things.get(thing)?.body, Body::Serial { .. }) {
                    return Err(SimError::NotSerial(thing));
                }
            }
        }

        // Checked here so that nothing below can fail for want of money
        // once the id is taken and the account opened.
        let aside = terms.pay.plus(terms.advance)?;
        let treasury = self.actor(employer)?.treasury;
        let available = self.ledger.balance(treasury)?;
        if available < aside {
            return Err(SimError::InsufficientFunds {
                account: treasury,
                wanted: aside,
                available,
            });
        }
        let id = ContractId(self.ids.take()?);
        let wake = self.agenda.book(terms.due, Wake::Due(id))?;
        let held = self.held_account(employer)?;
        self.pay(treasury, held, aside, Reason::ContractHeld { contract: id })?;
        let contract = Contract {
            id,
            employer,
            offered_to: to,
            terms,
            signed: None,
            delivered: 0,
            wake,
        };
        self.contracts.insert(id, contract);
        match terms.objective {
            Objective::Take { place } | Objective::Keep { place } => {
                self.contracts_at.entry(place).or_default().insert(id);
            }
            Objective::Destroy { thing } => {
                self.contracts_on.entry(thing).or_default().insert(id);
            }
            // Nothing that happens to a place ends a delivery, so there
            // is nothing to look it up by.
            Objective::Deliver { .. } => {}
        }
        self.emit(EventKind::ContractOffered { contract });
        Ok(id)
    }

    /// The employer takes back an offer nobody has signed.
    pub(crate) fn retract(&mut self, actor: ActorId, id: ContractId) -> Result<(), SimError> {
        let contract = *self.contract(id)?;
        if contract.employer != actor {
            return Err(SimError::NotYourContract {
                actor,
                contract: id,
            });
        }
        if contract.signed.is_some() {
            return Err(SimError::AlreadySigned(id));
        }
        self.end_contract(id, Outcome::Retracted)
    }

    /// An actor takes an offer up. Its bond is set aside and the advance
    /// is its to spend.
    pub(crate) fn sign(&mut self, actor: ActorId, id: ContractId) -> Result<(), SimError> {
        let contract = *self.contract(id)?;
        if contract.signed.is_some() {
            return Err(SimError::AlreadySigned(id));
        }
        if contract.employer == actor {
            return Err(SimError::Oneself);
        }
        if contract.offered_to.is_some_and(|only| only != actor) {
            return Err(SimError::NotYourContract {
                actor,
                contract: id,
            });
        }
        let treasury = self.actor(actor)?.treasury;
        let employer_held = self.held_account(contract.employer)?;
        // Pay, advance and bond all pass between the two, so they must
        // keep their money in the same currency.
        if self.ledger.account(treasury)?.currency != self.ledger.account(employer_held)?.currency {
            return Err(SimError::CurrencyMismatch);
        }
        let Terms { advance, bond, .. } = contract.terms;
        // Asked before the advance arrives: the bond is the contractor's
        // own stake, not the employer's money handed back.
        let available = self.ledger.balance(treasury)?;
        if available < bond {
            return Err(SimError::InsufficientFunds {
                account: treasury,
                wanted: bond,
                available,
            });
        }
        if bond.is_positive() {
            let held = self.held_account(actor)?;
            self.pay(treasury, held, bond, Reason::ContractHeld { contract: id })?;
        }
        if advance.is_positive() {
            self.pay(
                employer_held,
                treasury,
                advance,
                Reason::ContractAdvance { contract: id },
            )?;
        }
        if let Some(record) = self.contracts.get_mut(&id) {
            record.signed = Some(Signing {
                by: actor,
                at: self.now,
            });
        }
        self.emit(EventKind::ContractSigned {
            contract: id,
            by: actor,
        });
        Ok(())
    }

    /// The contractor gives a contract up, and loses its bond.
    pub(crate) fn abandon(&mut self, actor: ActorId, id: ContractId) -> Result<(), SimError> {
        self.signed_by(actor, id)?;
        self.end_contract(id, Outcome::Abandoned)
    }

    /// The contract, provided `actor` is the one who signed it.
    fn signed_by(&self, actor: ActorId, id: ContractId) -> Result<Contract, SimError> {
        let contract = *self.contract(id)?;
        match contract.signed {
            None => Err(SimError::NotSigned(id)),
            Some(signing) if signing.by != actor => Err(SimError::NotYourContract {
                actor,
                contract: id,
            }),
            Some(_) => Ok(contract),
        }
    }

    /// The contractor hands the employer goods lying loose at the place
    /// a delivery is for. `quantity` picks part of a pile; `None` means
    /// as much of it as the contract still wants. Returns the record the
    /// goods are in afterwards. The last of what was asked for meets the
    /// contract.
    ///
    /// The caller has seen that the thing is the contractor's own and
    /// free to be handed over, and says where it lies.
    pub(crate) fn deliver(
        &mut self,
        actor: ActorId,
        id: ContractId,
        thing: ThingId,
        lying: Holder,
        quantity: Option<u64>,
    ) -> Result<ThingId, SimError> {
        let contract = self.signed_by(actor, id)?;
        let wrong = SimError::NotWhatWasAsked {
            contract: id,
            thing,
        };
        let Objective::Deliver {
            place,
            ware,
            at_least,
            quantity: asked,
        } = contract.terms.objective
        else {
            return Err(wrong);
        };
        if lying != Holder::Place(place) {
            return Err(wrong);
        }
        let (is, grade, have) = match self.things.get(thing)?.body {
            Body::Bulk {
                commodity,
                quantity,
                grade,
            } => (Ware::Goods(commodity), grade, quantity),
            Body::Serial { design, grade } => (Ware::Object(design), grade, 1),
        };
        if is != ware || grade < at_least {
            return Err(wrong);
        }
        // An invariant of a live delivery: it ends with the last unit.
        let wanted = asked.saturating_sub(contract.delivered);
        let handing = quantity.unwrap_or(have.min(wanted));
        if handing == 0 {
            return Err(SimError::NothingToDo);
        }
        if handing > have {
            return Err(SimError::InsufficientQuantity {
                thing,
                wanted: handing,
                available: have,
            });
        }
        if handing > wanted {
            return Err(SimError::OverDelivery {
                contract: id,
                wanted,
                offered: handing,
            });
        }
        // The whole of a record moves as itself; only a part needs
        // splitting off, and an object has no parts to split.
        let part = (handing < have).then_some(handing);
        let now_in = self.hand_over(thing, part, contract.employer, Holder::Place(place))?;
        let delivered = contract
            .delivered
            .checked_add(handing)
            .ok_or(SimError::Overflow)?;
        if let Some(record) = self.contracts.get_mut(&id) {
            record.delivered = delivered;
        }
        self.emit(EventKind::Delivered {
            contract: id,
            thing: now_in,
            quantity: handing,
        });
        if delivered == asked {
            self.end_contract(id, Outcome::Met)?;
        }
        Ok(now_in)
    }

    /// Whoever controls a place gives it to another actor. What stands
    /// there stays whose it was. This is how ground changes hands by
    /// agreement, and what meets a contract to take a place.
    pub(crate) fn cede(
        &mut self,
        actor: ActorId,
        place: PlaceId,
        to: ActorId,
    ) -> Result<(), SimError> {
        self.actor(to)?;
        if self.place(place)?.controller != Some(actor) {
            return Err(SimError::NotController { actor, place });
        }
        if to == actor {
            return Err(SimError::Oneself);
        }
        // An employer that gives away what it was paying to have kept
        // has not been failed by anyone. Seen to before the place
        // passes, because afterwards it looks like any other loss.
        let kept: Vec<ContractId> = self
            .contracts_at
            .get(&place)
            .into_iter()
            .flatten()
            .copied()
            .filter(|id| {
                self.contracts.get(id).is_some_and(|contract| {
                    contract.employer == actor
                        && matches!(contract.terms.objective, Objective::Keep { .. })
                })
            })
            .collect();
        for id in kept {
            self.end_contract(id, Outcome::Void)?;
        }
        self.take_place(place, to)?;
        // Whoever was holding it for the one may now be holding it
        // against the other.
        self.reckon(place)
    }

    /// A place has passed from one controller to another. Contracts
    /// about it are judged by that.
    pub(crate) fn place_passed(
        &mut self,
        place: PlaceId,
        from: Option<ActorId>,
        to: ActorId,
    ) -> Result<(), SimError> {
        let Some(about) = self.contracts_at.get(&place) else {
            return Ok(());
        };
        // Collected first because ending one changes the index.
        let about: Vec<ContractId> = about.iter().copied().collect();
        for id in about {
            let contract = *self.contract(id)?;
            let contractor = contract.signed.map(|signing| signing.by);
            let how = match contract.terms.objective {
                Objective::Take { .. } if to == contract.employer => {
                    Some(if contractor.is_some() && from == contractor {
                        Outcome::Met
                    } else {
                        // The employer has it without the contractor's
                        // doing, so there is nothing left to hand over.
                        Outcome::Void
                    })
                }
                Objective::Keep { .. } if from == Some(contract.employer) => {
                    Some(if contractor.is_some() {
                        Outcome::Lost
                    } else {
                        Outcome::Void
                    })
                }
                _ => None,
            };
            if let Some(how) = how {
                self.end_contract(id, how)?;
            }
        }
        Ok(())
    }

    /// An object has left play. Contracts to destroy it are met if the
    /// contractor did it and void if not.
    pub(crate) fn target_ended(&mut self, gone: &Thing, cause: Ending) -> Result<(), SimError> {
        let Some(about) = self.contracts_on.get(&gone.id) else {
            return Ok(());
        };
        // Collected first because ending one changes the index.
        let about: Vec<ContractId> = about.iter().copied().collect();
        for id in about {
            let signed = self.contract(id)?.signed;
            let did_it = signed.is_some_and(|signing| match cause {
                // Everyone holding when the blows landed took part, even
                // a party that fell to the same blows: parties are
                // disbanded only once the whole round has landed.
                Ending::Fell { place } => {
                    self.at_war(signing.by, gone.owner)
                        && self
                            .holding
                            .range((place, PartyId(0))..=(place, PartyId(u64::MAX)))
                            .any(|(_, holder)| *holder == signing.by)
                }
                Ending::Destroyed => gone.owner == signing.by,
                Ending::Joined { .. }
                | Ending::Consumed { .. }
                | Ending::Used { .. }
                | Ending::Supplied { .. } => false,
            });
            let how = if did_it { Outcome::Met } else { Outcome::Void };
            self.end_contract(id, how)?;
        }
        Ok(())
    }

    /// A contract falls due.
    pub(crate) fn run_due(&mut self, id: ContractId, key: WakeKey) -> Result<(), SimError> {
        let contract = match self.contracts.get(&id) {
            Some(contract) if contract.wake == key => *contract,
            // A contract cancels its wake when it ends early, so any
            // other wake means the agenda and the contracts disagree.
            _ => {
                return Err(SimError::Broken(vec![Violation::new(
                    Rule::AgendaMatchesProcesses,
                    format!("{id} fell due and is not a contract waiting to"),
                )]))
            }
        };
        let how = match (contract.signed, contract.terms.objective) {
            (None, _) => Outcome::Lapsed,
            // It is the employer's still, or it would have ended the
            // moment it was lost. What is left to ask is whether the
            // contractor is there.
            (Some(signing), Objective::Keep { place }) => {
                let there = self
                    .holding
                    .range((place, PartyId(0))..=(place, PartyId(u64::MAX)))
                    .any(|(_, holder)| *holder == signing.by);
                if there {
                    Outcome::Met
                } else {
                    Outcome::Unmet
                }
            }
            (Some(_), _) => Outcome::Unmet,
        };
        self.wind_up(contract, how)
    }

    /// Ends a contract before it falls due.
    fn end_contract(&mut self, id: ContractId, how: Outcome) -> Result<(), SimError> {
        let contract = *self.contract(id)?;
        self.agenda.cancel(contract.wake);
        self.wind_up(contract, how)
    }

    /// Takes a contract out of the world and sends what was set aside
    /// for it where its outcome says.
    fn wind_up(&mut self, contract: Contract, how: Outcome) -> Result<(), SimError> {
        let id = contract.id;
        self.contracts.remove(&id);
        match contract.terms.objective {
            Objective::Take { place } | Objective::Keep { place } => {
                if let Some(about) = self.contracts_at.get_mut(&place) {
                    about.remove(&id);
                    if about.is_empty() {
                        self.contracts_at.remove(&place);
                    }
                }
            }
            Objective::Destroy { thing } => {
                if let Some(about) = self.contracts_on.get_mut(&thing) {
                    about.remove(&id);
                    if about.is_empty() {
                        self.contracts_on.remove(&thing);
                    }
                }
            }
            Objective::Deliver { .. } => {}
        }

        let (pledged, staked) = set_aside(&contract)?;
        let employer = self.actor(contract.employer)?.treasury;
        let employer_held = self.held_account(contract.employer)?;
        match (contract.signed, how) {
            (Some(signing), Outcome::Met) => {
                let contractor = self.actor(signing.by)?.treasury;
                self.pay(
                    employer_held,
                    contractor,
                    pledged,
                    Reason::ContractPay { contract: id },
                )?;
            }
            _ => self.pay(
                employer_held,
                employer,
                pledged,
                Reason::ContractReleased { contract: id },
            )?,
        }
        if let (Some(signing), true) = (contract.signed, staked.is_positive()) {
            let contractor = self.actor(signing.by)?.treasury;
            let contractor_held = self.held_account(signing.by)?;
            if how.forfeits() {
                self.pay(
                    contractor_held,
                    employer,
                    staked,
                    Reason::ContractForfeit { contract: id },
                )?;
            } else {
                self.pay(
                    contractor_held,
                    contractor,
                    staked,
                    Reason::ContractReleased { contract: id },
                )?;
            }
        }
        self.emit(EventKind::ContractEnded { contract: id, how });
        Ok(())
    }

    /// What every actor has set aside against its contracts, for the
    /// check that held money is exactly what is owed (see
    /// [`World::find_market_violations`]).
    pub(crate) fn contract_money(&self) -> BTreeMap<ActorId, i128> {
        let mut owed: BTreeMap<ActorId, i128> = BTreeMap::new();
        for contract in self.contracts.values() {
            // A contract whose sums overflow is reported by its own
            // check; here it simply counts for nothing.
            let Ok((pledged, staked)) = set_aside(contract) else {
                continue;
            };
            *owed.entry(contract.employer).or_default() += i128::from(pledged.0);
            if let Some(signing) = contract.signed {
                if staked.is_positive() {
                    *owed.entry(signing.by).or_default() += i128::from(staked.0);
                }
            }
        }
        owed
    }

    pub(crate) fn find_contract_violations(
        &self,
        out: &mut Vec<Violation>,
        waiting: &mut BTreeMap<WakeKey, Wake>,
    ) {
        let mut at: BTreeMap<PlaceId, BTreeSet<ContractId>> = BTreeMap::new();
        let mut on: BTreeMap<ThingId, BTreeSet<ContractId>> = BTreeMap::new();
        for contract in self.contracts.values() {
            let id = contract.id;
            waiting.insert(contract.wake, Wake::Due(id));
            let Terms {
                objective,
                pay,
                advance,
                bond,
                due,
            } = contract.terms;
            let mut parties = vec![contract.employer];
            parties.extend(contract.offered_to);
            parties.extend(contract.signed.map(|signing| signing.by));
            if parties.iter().any(|actor| !self.actors.contains_key(actor)) {
                out.push(Violation::new(
                    Rule::ReferencesResolve,
                    format!("{id} names an actor that does not exist"),
                ));
            }
            let own = contract
                .signed
                .is_some_and(|signing| signing.by == contract.employer);
            let not_for = match (contract.signed, contract.offered_to) {
                (Some(signing), Some(only)) => signing.by != only,
                _ => false,
            };
            if own || not_for {
                out.push(Violation::new(
                    Rule::ContractsAreKept,
                    format!("{id} was signed by its employer, or by someone it was not offered to"),
                ));
            }
            if !pay.is_positive()
                || advance < Money::ZERO
                || bond < Money::ZERO
                || set_aside(contract).is_err()
                || contract.wake.at != due
            {
                out.push(Violation::new(
                    Rule::ContractsAreKept,
                    format!("{id} has terms no offer could have been made on"),
                ));
            }
            // What it is about is there, and it has not already been
            // decided without anyone noticing.
            let open = match objective {
                Objective::Take { place } => {
                    at.entry(place).or_default().insert(id);
                    self.places
                        .get(&place)
                        .is_some_and(|record| record.controller != Some(contract.employer))
                        && contract.delivered == 0
                }
                Objective::Keep { place } => {
                    at.entry(place).or_default().insert(id);
                    self.places
                        .get(&place)
                        .is_some_and(|record| record.controller == Some(contract.employer))
                        && contract.delivered == 0
                }
                Objective::Deliver {
                    place, quantity, ..
                } => self.places.contains_key(&place) && contract.delivered < quantity,
                Objective::Destroy { thing } => {
                    on.entry(thing).or_default().insert(id);
                    self.things
                        .get(thing)
                        .is_ok_and(|record| matches!(record.body, Body::Serial { .. }))
                        && contract.delivered == 0
                }
            };
            if !open {
                out.push(Violation::new(
                    Rule::ContractsAreKept,
                    format!(
                        "{id} is about something that is gone, or was settled by what happened \
                         and is still standing"
                    ),
                ));
            }
        }
        if at != self.contracts_at || on != self.contracts_on {
            out.push(Violation::new(
                Rule::IndexesAgree,
                "the lists of contracts by what they are about do not match the contracts"
                    .to_string(),
            ));
        }
    }
}

/// What a live contract has set aside: the employer's part, and the
/// contractor's. The advance is the employer's until someone signs and
/// gone from both from then on.
fn set_aside(contract: &Contract) -> Result<(Money, Money), SimError> {
    match contract.signed {
        None => Ok((
            contract.terms.pay.plus(contract.terms.advance)?,
            Money::ZERO,
        )),
        Some(_) => Ok((contract.terms.pay, contract.terms.bond)),
    }
}
