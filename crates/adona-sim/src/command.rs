//! Commands: how anyone acts in the world.
//!
//! A command says which actor is acting and what they do. The player's
//! company, a faction's planning, an admin tool and a mod all go through
//! this one door, under the same rules. That is what makes the list of
//! accepted commands, with their times, a complete account of everything
//! that was decided, and so enough to rebuild the world from a snapshot.
//!
//! The one other thing that comes from outside is not a decision: a host
//! that played a battle out itself saying how it went. That is a
//! [`Ruling`](crate::rulings::Ruling), kept apart so that nothing an
//! actor can ask for reaches it, and recorded alongside the commands.
//!
//! A command either happens completely or is refused with the world
//! untouched. This module decides whether the actor *may* do the thing; the
//! mechanics it calls decide whether the thing is physically and financially
//! possible.

use crate::catalog::Grade;
use crate::contracts;
use crate::events::{Ending, EventKind, Reason};
use crate::ids::*;
use crate::industry::Repeat;
use crate::ledger::Money;
use crate::limits::Resource;
use crate::market::{Closing, Placed, Terms, Ware};
use crate::marshals::Orders;
use crate::parties::Whereabouts;
use crate::places::Taxes;
use crate::rounds::Stop;
use crate::routes::Step;
use crate::stewards::Duty;
use crate::tempers::Temper;
use crate::things::Holder;
use crate::time::Span;
use crate::world::World;
use crate::SimError;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Command {
    pub actor: ActorId,
    pub action: Action,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    /// Pay another actor from the treasury.
    Pay { to: ActorId, amount: Money },
    /// Make another actor the owner of a thing. The thing stays where it is.
    /// `quantity` picks part of a pile; `None` means all of it.
    Give {
        thing: ThingId,
        quantity: Option<u64>,
        to: ActorId,
    },
    /// Load a thing into a container that is in the same place.
    Stow {
        thing: ThingId,
        quantity: Option<u64>,
        into: ThingId,
    },
    /// Unload a thing from its container onto the ground the container is on.
    Unstow {
        thing: ThingId,
        quantity: Option<u64>,
    },
    /// Fit a part to a slot of a host that is in the same place.
    Fit {
        part: ThingId,
        host: ThingId,
        slot: u16,
    },
    /// Remove a fitted part and leave it where its host is.
    Unfit { part: ThingId },
    /// Destroy one's own goods.
    Destroy {
        thing: ThingId,
        quantity: Option<u64>,
    },
    /// Give one's own facility a job: run a recipe, once or repeatedly.
    /// The first run starts now and must be supplied, staffed and paid for.
    StartJob {
        facility: ThingId,
        recipe: RecipeId,
        repeat: Repeat,
    },
    /// Stop a job once the run it has in progress is finished.
    StopJob { job: JobId },
    /// Set one's own goods out for sale at the place where they lie, for
    /// no less than `price` a unit. `quantity` picks part of a pile;
    /// `None` means all of it, or the one object. What standing bids will
    /// take is sold at once at their prices; the rest stands as an offer.
    Offer {
        thing: ThingId,
        quantity: Option<u64>,
        price: Money,
    },
    /// Bid for goods or objects at a place, of at least this grade, for no
    /// more than `price` a unit. The actor need not be there. What is on
    /// offer cheaply enough is bought at once at the sellers' prices; the
    /// money for the rest is set aside and the bid stands. What is bought
    /// stays at the place until it is carried away.
    Bid {
        place: PlaceId,
        ware: Ware,
        at_least: Grade,
        quantity: u64,
        price: Money,
    },
    /// Sell one's own goods at once to whoever is bidding at the place
    /// where they lie, for no less than `price` a unit and at the bidders'
    /// prices. What the bids will not take stays where it is, and nothing
    /// is left standing on the market.
    Sell {
        thing: ThingId,
        quantity: Option<u64>,
        price: Money,
    },
    /// Take back one's own offer or bid. The goods or the money that were
    /// set aside for it are free again.
    Withdraw { order: OrderId },
    /// Leave standing instructions with a steward at a place, replacing
    /// any left there before. The steward looks things over every `every`
    /// and sees to the duties in the order given. An empty list ends the
    /// instructions there.
    Instruct {
        place: PlaceId,
        every: Span,
        duties: Vec<Duty>,
    },
    /// Change what the controller of a place takes of the money that
    /// changes hands there.
    SetTaxes { place: PlaceId, taxes: Taxes },
    /// Put one's own party, standing at a place, on a round of stops,
    /// replacing any it was on. At each stop it sets down what it
    /// carries of the round's goods, rests, takes up what that stop
    /// sends on, and leaves for the next; after the last comes the first.
    /// An empty list ends the round.
    SetRound { party: PartyId, stops: Vec<Stop> },
    /// Form a party from things standing loose at one place. Each must be
    /// able to move itself; what they carry comes along.
    FormParty { members: Vec<ThingId> },
    /// Add a thing at the party's place to the party.
    JoinParty { party: PartyId, thing: ThingId },
    /// Take a member out of its party and leave it at the party's place.
    LeaveParty { thing: ThingId },
    /// Send a party on a journey, replacing any it is already on. Out on a
    /// route, the first step must be that route, onward or back.
    Travel { party: PartyId, steps: Vec<Step> },
    /// Stop a moving party where it is and drop the rest of its journey.
    Halt { party: PartyId },
    /// Man a party with people of the place it stands at: as many as its
    /// members take. They are paid from then on, and are not there to be
    /// hired until they are sent home.
    Muster { party: PartyId },
    /// Send a party's crew home. The party stops and holds nothing.
    Discharge { party: PartyId },
    /// Have a party hold the place it stands at, until it is stood down
    /// or leaves. Holding is what takes ground and what keeps it.
    Hold { party: PartyId },
    /// Have a party stop holding the place it stands at.
    StandDown { party: PartyId },
    /// Take everything an enemy has lying loose or on offer at a place
    /// one controls. Not while they have a party holding it.
    Seize { place: PlaceId, from: ActorId },
    /// Become hostile to another actor, or stop being so. Two actors are
    /// at war while either is hostile to the other.
    SetStance { toward: ActorId, hostile: bool },
    /// Tell another actor what one knows of a place. They then know it
    /// as of the same moment, unless they know better already.
    Tell { to: ActorId, place: PlaceId },
    /// Leave standing orders for one's forces with a marshal, replacing
    /// any left before. The marshal looks things over every `every`.
    /// `None` ends the orders; parties stay as they are.
    Marshal { every: Span, orders: Option<Orders> },
    /// Say what done to one makes one hostile to whoever did it, and for
    /// how long, replacing anything said before. `None` takes it back;
    /// hostilities it began stay as one's own choice.
    Temper { temper: Option<Temper> },
    /// Offer work on these terms, to one actor or to whoever signs
    /// first. The pay and the advance are set aside now. To change a
    /// term, take the offer back and make another.
    Propose {
        to: Option<ActorId>,
        terms: contracts::Terms,
    },
    /// Take back one's own offer of work, while nobody has signed it.
    Retract { contract: ContractId },
    /// Take up an offer of work. The bond it asks for is set aside, the
    /// advance is paid, and its terms are fixed.
    Sign { contract: ContractId },
    /// Give up a contract one has signed, and lose the bond.
    Abandon { contract: ContractId },
    /// Hand the employer one's own goods, lying at the place a contract
    /// wants them delivered. `quantity` picks part of a pile; `None`
    /// means as much of it as the contract still wants.
    Deliver {
        contract: ContractId,
        thing: ThingId,
        quantity: Option<u64>,
    },
    /// Give a place one controls to another actor. What stands there
    /// stays whose it was.
    Cede { place: PlaceId, to: ActorId },
}

impl Action {
    /// The kinds of record this action can add to the world. Asked before
    /// a command runs so that a world at one of its limits refuses only
    /// what would grow it: paying, destroying, halting and the like still
    /// work.
    fn may_add(&self) -> &'static [Resource] {
        match self {
            // Taking part of a pile can leave a second record behind.
            Action::Give {
                quantity: Some(_), ..
            }
            | Action::Stow {
                quantity: Some(_), ..
            }
            | Action::Unstow {
                quantity: Some(_), ..
            } => &[Resource::Things],
            // A party is its owner's eyes where it stands. Forming one,
            // or moving one off, can change what its owner knows of the
            // place; so can work that takes free ground.
            Action::FormParty { .. } => &[
                Resource::Parties,
                Resource::BookedWakes,
                Resource::Sightings,
            ],
            Action::Travel { .. } => &[Resource::BookedWakes, Resource::Sightings],
            Action::StartJob { .. } => {
                &[Resource::Jobs, Resource::BookedWakes, Resource::Sightings]
            }
            Action::Tell { .. } => &[Resource::Sightings],
            // A trade can leave the buyer with a new pile, and what does
            // not trade stands as a new order.
            Action::Offer { .. } | Action::Bid { .. } => &[Resource::Orders, Resource::Things],
            // Goods coming back off a stall can become a new pile, and so
            // can goods sold or a withdrawn bid's worth returned.
            Action::Withdraw { .. } | Action::Sell { .. } => &[Resource::Things],
            // Room for the steward itself is seen to where it is known
            // whether there is one already.
            Action::Instruct { .. }
            | Action::SetRound { .. }
            | Action::Marshal { .. }
            | Action::Temper { .. } => &[],
            // A party that uses supplies books its supply day when it
            // gains its first member that does.
            Action::JoinParty { .. } => &[Resource::BookedWakes],
            // Any change to who holds a place, or who is at war, can set
            // a claim running, and a claim books a wake.
            Action::Hold { .. }
            | Action::StandDown { .. }
            | Action::Muster { .. }
            | Action::Discharge { .. }
            | Action::SetStance { hostile: false, .. } => &[Resource::BookedWakes],
            // An offer is a record with the day it falls due booked.
            Action::Propose { .. } => &[Resource::Contracts, Resource::BookedWakes],
            // Part of a pile handed over can leave a second record.
            Action::Deliver { .. } => &[Resource::Things],
            // Whoever gives a place up may stop watching it, and those
            // holding it for the one may start a claim against the other.
            Action::Cede { .. } => &[Resource::BookedWakes, Resource::Sightings],
            // The last member to leave ends the party, and with it its
            // owner's watch on the place.
            Action::LeaveParty { .. } => &[Resource::BookedWakes, Resource::Sightings],
            Action::SetStance { hostile: true, .. } => {
                &[Resource::Hostilities, Resource::BookedWakes]
            }
            Action::Pay { .. }
            | Action::Give { quantity: None, .. }
            | Action::Stow { quantity: None, .. }
            | Action::Unstow { quantity: None, .. }
            | Action::Fit { .. }
            | Action::Unfit { .. }
            | Action::Destroy { .. }
            | Action::StopJob { .. }
            | Action::SetTaxes { .. }
            | Action::Seize { .. }
            | Action::Retract { .. }
            | Action::Sign { .. }
            | Action::Abandon { .. }
            | Action::Halt { .. } => &[],
        }
    }
}

/// What an accepted command produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Receipt {
    Done,
    /// The record the goods concerned are in now.
    Thing(ThingId),
    /// The party that was formed.
    Party(PartyId),
    /// The job that was started.
    Job(JobId),
    /// What became of an offer or a bid.
    Order(Placed),
    /// The steward that has the instructions.
    Steward(StewardId),
    /// The round the party was put on.
    Round(RoundId),
    /// The offer of work that was made.
    Contract(ContractId),
}

/// Where something is for the purpose of "are these together?".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Spot {
    Place(PlaceId),
    /// Out on a route with this party. Only things travelling with the same
    /// party are together there.
    OnTheRoad(PartyId),
}

impl World {
    pub fn apply(&mut self, command: &Command) -> Result<Receipt, SimError> {
        let actor = command.actor;
        self.actor(actor)?;
        // Every command produces events; refuse to pile more onto a host
        // that is not collecting them.
        self.room_for(Resource::PendingEvents)?;
        for what in command.action.may_add() {
            self.room_for(*what)?;
        }
        let receipt = match &command.action {
            Action::Pay { to, amount } => {
                let from = self.actor(actor)?.treasury;
                let to = self.actor(*to)?.treasury;
                self.pay(from, to, *amount, Reason::Payment)?;
                Receipt::Done
            }
            Action::Give {
                thing,
                quantity,
                to,
            } => {
                let holder = self.owned_loose(actor, *thing)?;
                Receipt::Thing(self.hand_over(*thing, *quantity, *to, holder)?)
            }
            Action::Stow {
                thing,
                quantity,
                into,
            } => {
                let from = self.owned_loose(actor, *thing)?;
                let container = self.owned(actor, *into)?;
                self.off_market(*into)?;
                if self.spot(from)? != self.spot(container)? {
                    return Err(SimError::NotTogether);
                }
                Receipt::Thing(self.hand_over(*thing, *quantity, actor, Holder::Inside(*into))?)
            }
            Action::Unstow { thing, quantity } => {
                let record = *self.things.get(*thing)?;
                let Holder::Inside(container) = record.holder else {
                    return Err(SimError::NotHeldByThing(*thing));
                };
                self.off_market(*thing)?;
                // Either party may unload: the cargo's owner, or whoever
                // owns the container it is sitting in.
                if record.owner != actor && self.things.get(container)?.owner != actor {
                    return Err(SimError::NotOwner {
                        actor,
                        thing: *thing,
                    });
                }
                let ground = self.ground(record.holder)?;
                Receipt::Thing(self.hand_over(*thing, *quantity, record.owner, ground)?)
            }
            Action::Fit { part, host, slot } => {
                let from = self.owned_loose(actor, *part)?;
                let host_holder = self.owned(actor, *host)?;
                self.off_market(*host)?;
                if self.spot(from)? != self.spot(host_holder)? {
                    return Err(SimError::NotTogether);
                }
                let slot = Holder::Fitted {
                    host: *host,
                    slot: *slot,
                };
                Receipt::Thing(self.hand_over(*part, None, actor, slot)?)
            }
            Action::Unfit { part } => {
                let holder = self.owned(actor, *part)?;
                if !matches!(holder, Holder::Fitted { .. }) {
                    return Err(SimError::NotHeldByThing(*part));
                }
                self.off_market(*part)?;
                let ground = self.ground(holder)?;
                Receipt::Thing(self.hand_over(*part, None, actor, ground)?)
            }
            Action::Destroy { thing, quantity } => {
                self.owned_loose(actor, *thing)?;
                // Checked before the jobs are ended, so that a refusal
                // leaves them running.
                if quantity.is_none() && self.things.has_dependents(*thing) {
                    return Err(SimError::NotEmpty(*thing));
                }
                // Whatever the thing was making is lost with it.
                self.abort_jobs_at(*thing)?;
                self.remove(*thing, *quantity, Ending::Destroyed)?;
                Receipt::Done
            }
            Action::StartJob {
                facility,
                recipe,
                repeat,
            } => {
                self.owned_loose(actor, *facility)?;
                Receipt::Job(self.start_job(actor, *facility, *recipe, *repeat)?)
            }
            Action::StopJob { job } => {
                let operator = self.job(*job)?.operator;
                if operator != actor {
                    return Err(SimError::NotYourJob { actor, job: *job });
                }
                self.stop_job(*job)?;
                Receipt::Done
            }
            Action::Offer {
                thing,
                quantity,
                price,
            } => {
                self.owned_loose(actor, *thing)?;
                Receipt::Order(self.offer(actor, *thing, *quantity, *price, true)?)
            }
            Action::Sell {
                thing,
                quantity,
                price,
            } => {
                self.owned_loose(actor, *thing)?;
                Receipt::Order(self.offer(actor, *thing, *quantity, *price, false)?)
            }
            Action::SetRound { party, stops } => {
                if stops.is_empty() {
                    self.end_round(actor, *party)?;
                    Receipt::Done
                } else {
                    Receipt::Round(self.set_round(actor, *party, stops)?)
                }
            }
            Action::Instruct {
                place,
                every,
                duties,
            } => {
                if duties.is_empty() {
                    self.dismiss(actor, *place)?;
                    Receipt::Done
                } else {
                    Receipt::Steward(self.instruct(actor, *place, *every, duties)?)
                }
            }
            Action::Bid {
                place,
                ware,
                at_least,
                quantity,
                price,
            } => {
                let terms = Terms {
                    place: *place,
                    ware: *ware,
                    at_least: *at_least,
                    quantity: *quantity,
                    price: *price,
                };
                Receipt::Order(self.bid(actor, terms, false)?)
            }
            Action::Withdraw { order } => {
                if self.order(*order)?.actor != actor {
                    return Err(SimError::NotYourOrder {
                        actor,
                        order: *order,
                    });
                }
                self.close_order(*order, Closing::Withdrawn)?;
                Receipt::Done
            }
            Action::SetTaxes { place, taxes } => {
                let record = self.place(*place)?;
                if record.controller != Some(actor) {
                    return Err(SimError::NotController {
                        actor,
                        place: *place,
                    });
                }
                if !taxes.on_sales.is_valid() || !taxes.on_wages.is_valid() {
                    return Err(SimError::InvalidDefinition(
                        "a tax cannot take more than the whole",
                    ));
                }
                if record.taxes == *taxes {
                    return Err(SimError::NothingToDo);
                }
                if let Some(record) = self.places.get_mut(place) {
                    record.taxes = *taxes;
                }
                self.emit(EventKind::TaxesSet {
                    place: *place,
                    taxes: *taxes,
                });
                Receipt::Done
            }
            Action::FormParty { members } => {
                let Some(first) = members.first() else {
                    return Err(SimError::NothingToDo);
                };
                // The party forms where its first member stands; the
                // mechanic then requires every other member to be there too.
                let Holder::Place(place) = self.owned_loose(actor, *first)? else {
                    return Err(SimError::NotTogether);
                };
                Receipt::Party(self.form_party(actor, place, members)?)
            }
            Action::JoinParty { party, thing } => {
                self.own_party(actor, *party)?;
                self.join_party(*party, *thing)?;
                Receipt::Done
            }
            Action::LeaveParty { thing } => {
                let Holder::Party(party) = self.owned(actor, *thing)? else {
                    return Err(SimError::NotInParty(*thing));
                };
                self.own_party(actor, party)?;
                self.leave_party(*thing)?;
                Receipt::Done
            }
            Action::Travel { party, steps } => {
                self.own_party(actor, *party)?;
                self.set_out(*party, steps)?;
                Receipt::Done
            }
            Action::Halt { party } => {
                self.own_party(actor, *party)?;
                self.halt(*party)?;
                Receipt::Done
            }
            Action::Muster { party } => {
                self.own_party(actor, *party)?;
                let Whereabouts::At(place) = self.party(*party)?.whereabouts else {
                    return Err(SimError::NotAtAPlace);
                };
                self.muster(*party, place)?;
                Receipt::Done
            }
            Action::Discharge { party } => {
                self.own_party(actor, *party)?;
                self.discharge(*party)?;
                Receipt::Done
            }
            Action::Seize { place, from } => {
                self.seize(actor, *place, *from)?;
                Receipt::Done
            }
            Action::Hold { party } => {
                self.own_party(actor, *party)?;
                self.room_to_hold(*party)?;
                self.hold(*party)?;
                Receipt::Done
            }
            Action::StandDown { party } => {
                self.own_party(actor, *party)?;
                self.stand_down(*party)?;
                Receipt::Done
            }
            Action::SetStance { toward, hostile } => {
                self.set_stance(actor, *toward, *hostile)?;
                Receipt::Done
            }
            Action::Tell { to, place } => {
                self.tell(actor, *to, *place)?;
                Receipt::Done
            }
            Action::Marshal { every, orders } => {
                match orders {
                    Some(orders) => self.appoint(actor, *every, *orders)?,
                    None => self.stand_marshal_down(actor)?,
                }
                Receipt::Done
            }
            Action::Temper { temper } => {
                self.set_temper(actor, *temper)?;
                Receipt::Done
            }
            Action::Propose { to, terms } => Receipt::Contract(self.propose(actor, *to, *terms)?),
            Action::Retract { contract } => {
                self.retract(actor, *contract)?;
                Receipt::Done
            }
            Action::Sign { contract } => {
                self.sign(actor, *contract)?;
                Receipt::Done
            }
            Action::Abandon { contract } => {
                self.abandon(actor, *contract)?;
                Receipt::Done
            }
            Action::Deliver {
                contract,
                thing,
                quantity,
            } => {
                let lying = self.owned_loose(actor, *thing)?;
                Receipt::Thing(self.deliver(actor, *contract, *thing, lying, *quantity)?)
            }
            Action::Cede { place, to } => {
                self.cede(actor, *place, *to)?;
                Receipt::Done
            }
        };
        self.inputs_applied = self
            .inputs_applied
            .checked_add(1)
            .ok_or(SimError::Overflow)?;
        Ok(receipt)
    }

    /// The holder of a thing, provided `actor` owns it.
    fn owned(&self, actor: ActorId, thing: ThingId) -> Result<Holder, SimError> {
        let record = self.things.get(thing)?;
        if record.owner != actor {
            return Err(SimError::NotOwner { actor, thing });
        }
        Ok(record.holder)
    }

    /// As [`World::owned`], and the thing must be free to be dealt with on
    /// its own. A fitted part goes wherever its host goes and belongs to
    /// whoever owns the host, so it has to come off first; a member of a
    /// party is under that party's orders, so it has to leave first.
    fn owned_loose(&self, actor: ActorId, thing: ThingId) -> Result<Holder, SimError> {
        match self.owned(actor, thing)? {
            Holder::Fitted { .. } => Err(SimError::Fitted(thing)),
            Holder::Party(_) => Err(SimError::InParty(thing)),
            Holder::Stall(_) => Err(SimError::OnOffer(thing)),
            holder => {
                self.off_market(thing)?;
                Ok(holder)
            }
        }
    }

    /// Refuses if the thing is set out for sale, or is part of something
    /// that is. What is on offer is spoken for as it stands: nothing may
    /// be added to it or taken from it until the offer is withdrawn.
    fn off_market(&self, thing: ThingId) -> Result<(), SimError> {
        let holder = self.things.get(thing)?.holder;
        match self.things.site(holder)? {
            Holder::Stall(_) => Err(SimError::OnOffer(thing)),
            _ => Ok(()),
        }
    }

    fn own_party(&self, actor: ActorId, party: PartyId) -> Result<(), SimError> {
        if self.party(party)?.owner != actor {
            return Err(SimError::NotYourParty { actor, party });
        }
        Ok(())
    }

    fn spot(&self, holder: Holder) -> Result<Spot, SimError> {
        match self.things.site(holder)? {
            Holder::Place(place) => Ok(Spot::Place(place)),
            Holder::Party(party) => match self.party(party)?.whereabouts {
                Whereabouts::At(place) => Ok(Spot::Place(place)),
                Whereabouts::Between { .. } => Ok(Spot::OnTheRoad(party)),
            },
            // Anything on a stall is turned away by `off_market` before
            // it gets here, and `site` never returns the other two.
            Holder::Stall(_) | Holder::Inside(_) | Holder::Fitted { .. } => {
                Err(SimError::NotAtAPlace)
            }
        }
    }

    /// The ground under whatever `holder` is part of. There is none out on
    /// a route: things cannot be set down between places.
    fn ground(&self, holder: Holder) -> Result<Holder, SimError> {
        match self.spot(holder)? {
            Spot::Place(place) => Ok(Holder::Place(place)),
            Spot::OnTheRoad(_) => Err(SimError::NotAtAPlace),
        }
    }
}
