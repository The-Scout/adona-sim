//! The world: all state, and the clock that moves it.
//!
//! # How a world is used
//!
//! A [`WorldBuilder`](crate::WorldBuilder) lays out the starting situation.
//! From then on the world changes in exactly three ways:
//!
//! - a [`Command`](crate::Command) from outside, saying what an actor does;
//! - a [`Ruling`](crate::Ruling) from outside, saying how something the
//!   host took in hand and played out itself went;
//! - the passage of time, through [`World::advance`], which runs whatever
//!   the agenda says is due.
//!
//! # Determinism
//!
//! The same starting world, given the same commands and rulings at the
//! same times, produces the same history on every machine. Everything here
//! serves that: whole-number arithmetic only, ordered collections only,
//! chance derived from the seed instead of drawn from a stream, and one id
//! counter. It is what makes a save small (a snapshot plus what came from
//! outside since), rewinding exact, and a multiplayer inventory checkable.
//!
//! # Mechanics and permission are separate
//!
//! The crate-private methods here are mechanics: they keep the world
//! physically and financially consistent, and nothing else. Whether an actor
//! is *allowed* to do something is decided in `command.rs`, before a
//! mechanic is called.

use crate::actors::{Actor, ActorSpec};
use crate::agenda::{Agenda, WakeKey};
use crate::battles::Battle;
use crate::catalog::{Catalog, Mass};
use crate::check::{Rule, Violation};
use crate::contracts::Contract;
use crate::deposits::Deposit;
use crate::dice::Dice;
use crate::events::{Discard, Ending, Event, EventKind, EventSink, Reason};
use crate::holding::Claim;
use crate::ids::*;
use crate::industry::Job;
use crate::knowledge::{Known, Presence};
use crate::ledger::{Ledger, Money, Share};
use crate::limits::{Limits, Resource};
use crate::market::{Book, Order, Stand};
use crate::marshals::Marshal;
use crate::parties::Party;
use crate::places::{People, Place, PlaceSpec};
use crate::rounds::Round;
use crate::routes::Route;
use crate::rules::Rules;
use crate::stewards::Steward;
use crate::tempers::{Grudge, Temper};
use crate::things::{Added, Body, Holder, Origin, Things};
use crate::time::{Calendar, SimTime, Span};
use crate::SimError;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// A process waiting on time. Each variant names the one record that booked
/// it; the handler looks that record up and carries on from there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Wake {
    /// A party reaches the end of the route it is on.
    Arrival(PartyId),
    /// The run a job has in progress finishes.
    Job(JobId),
    /// The people of a place use up what the day takes and shop for the
    /// next.
    Shopping(PlaceId),
    /// A steward looks over what it was left to see to.
    Review(StewardId),
    /// A party on a round has rested, or looks again for a way.
    Round(RoundId),
    /// A place has been held unopposed for long enough to change hands.
    Claim(PlaceId),
    /// A party's crew is due its pay.
    Pay(PartyId),
    /// A party uses up what a supply period takes.
    Supply(PartyId),
    /// The sides fighting over a place do each other a round's harm.
    Battle(PlaceId),
    /// An actor's marshal looks over its forces.
    Marshal(ActorId),
    /// A grudge the first actor bears the second is due to end.
    Calm(ActorId, ActorId),
    /// A contract falls due.
    Due(ContractId),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct World {
    pub(crate) dice: Dice,
    pub(crate) calendar: Calendar,
    pub(crate) now: SimTime,
    pub(crate) ids: Ids,
    pub(crate) events_emitted: u64,
    pub(crate) inputs_applied: u64,
    pub(crate) catalog: Catalog,
    pub(crate) ledger: Ledger,
    pub(crate) actors: BTreeMap<ActorId, Actor>,
    pub(crate) actor_keys: BTreeMap<String, ActorId>,
    pub(crate) places: BTreeMap<PlaceId, Place>,
    pub(crate) place_keys: BTreeMap<String, PlaceId>,
    pub(crate) deposits: BTreeMap<DepositId, Deposit>,
    /// Which deposits are at each place. Derived from `deposits`.
    pub(crate) deposits_at: BTreeMap<PlaceId, BTreeSet<DepositId>>,
    pub(crate) routes: BTreeMap<RouteId, Route>,
    pub(crate) route_keys: BTreeMap<String, RouteId>,
    /// Which routes touch each place. Derived from `routes`.
    pub(crate) routes_at: BTreeMap<PlaceId, BTreeSet<RouteId>>,
    pub(crate) parties: BTreeMap<PartyId, Party>,
    /// Which parties stand at each place. Derived from `parties`.
    pub(crate) parties_at: BTreeMap<PlaceId, BTreeSet<PartyId>>,
    /// Which parties are along each route. Derived from `parties`.
    pub(crate) parties_on: BTreeMap<RouteId, BTreeSet<PartyId>>,
    pub(crate) things: Things,
    pub(crate) jobs: BTreeMap<JobId, Job>,
    /// Which jobs each facility has going. Derived from `jobs`.
    pub(crate) jobs_at: BTreeMap<ThingId, BTreeSet<JobId>>,
    pub(crate) orders: BTreeMap<OrderId, Order>,
    /// The orders arranged for matching. Derived from `orders`.
    #[serde(with = "crate::pairs")]
    pub(crate) books: BTreeMap<Stand, Book>,
    /// Which orders each actor has standing. Derived from `orders`.
    pub(crate) orders_by: BTreeMap<ActorId, BTreeSet<OrderId>>,
    pub(crate) stewards: BTreeMap<StewardId, Steward>,
    /// Which steward an actor has at each place. Derived from `stewards`.
    #[serde(with = "crate::pairs")]
    pub(crate) stewards_by: BTreeMap<(ActorId, PlaceId), StewardId>,
    /// The standing orders each actor has left for its forces.
    #[serde(default)]
    pub(crate) marshals: BTreeMap<ActorId, Marshal>,
    pub(crate) rounds: BTreeMap<RoundId, Round>,
    /// Which round each party is on. Derived from `rounds`.
    pub(crate) rounds_by: BTreeMap<PartyId, RoundId>,
    /// The settings that belong to the world as a whole.
    pub(crate) rules: Rules,
    /// Who has chosen to be hostile to whom. Two actors are at war while
    /// either pair is here.
    pub(crate) hostile: BTreeSet<(ActorId, ActorId)>,
    /// The parties under orders to hold the place they stand at, by
    /// place, with whose each is. The owner is copied from the party so
    /// that who holds a place can be read without visiting every party
    /// there.
    #[serde(with = "crate::pairs")]
    pub(crate) holding: BTreeMap<(PlaceId, PartyId), ActorId>,
    /// What each actor that has a temper minds being done to it.
    #[serde(default)]
    pub(crate) tempers: BTreeMap<ActorId, Temper>,
    /// The hostilities tempers began and have not ended, by who bears
    /// each and against whom.
    #[serde(with = "crate::pairs", default)]
    pub(crate) grudges: BTreeMap<(ActorId, ActorId), Grudge>,
    /// The offers of work that stand and the contracts that are running.
    #[serde(default)]
    pub(crate) contracts: BTreeMap<ContractId, Contract>,
    /// Which contracts are about taking or keeping each place. Derived
    /// from `contracts`.
    #[serde(default)]
    pub(crate) contracts_at: BTreeMap<PlaceId, BTreeSet<ContractId>>,
    /// Which contracts are about destroying each object. Derived from
    /// `contracts`.
    #[serde(default)]
    pub(crate) contracts_on: BTreeMap<ThingId, BTreeSet<ContractId>>,
    /// Places being taken, by place.
    pub(crate) claims: BTreeMap<PlaceId, Claim>,
    /// Places being fought over, by place.
    #[serde(default)]
    pub(crate) battles: BTreeMap<PlaceId, Battle>,
    /// The harm each thing carries from battle. Only things that carry
    /// some are here.
    #[serde(default)]
    pub(crate) harm: BTreeMap<ThingId, u64>,
    /// How each actor knows each place it knows anything of: by watching
    /// it, or by remembering it. The watching half is derived from who
    /// controls what and where parties stand.
    #[serde(with = "crate::pairs", default)]
    pub(crate) known: BTreeMap<(ActorId, PlaceId), Known>,
    /// The forces remembered with a place: who remembers, where, and
    /// whose force it was.
    #[serde(with = "crate::pairs", default)]
    pub(crate) sighted: BTreeMap<(ActorId, PlaceId, ActorId), Presence>,
    pub(crate) agenda: Agenda<Wake>,
    /// How big and busy this world may get on this machine. Not part of
    /// the state for the same reason as the outbox: see [`crate::limits`].
    #[serde(skip)]
    pub(crate) limits: Limits,
    /// Events not yet handed to a sink. Not part of the state: it is not
    /// saved and does not affect the digest.
    #[serde(skip)]
    pub(crate) outbox: Vec<Event>,
}

impl World {
    pub(crate) fn empty(seed: u64, calendar: Calendar) -> World {
        World {
            dice: Dice::new(seed),
            calendar,
            now: SimTime::START,
            ids: Ids::new(),
            events_emitted: 0,
            inputs_applied: 0,
            catalog: Catalog::default(),
            ledger: Ledger::default(),
            actors: BTreeMap::new(),
            actor_keys: BTreeMap::new(),
            places: BTreeMap::new(),
            place_keys: BTreeMap::new(),
            deposits: BTreeMap::new(),
            deposits_at: BTreeMap::new(),
            routes: BTreeMap::new(),
            route_keys: BTreeMap::new(),
            routes_at: BTreeMap::new(),
            parties: BTreeMap::new(),
            parties_at: BTreeMap::new(),
            parties_on: BTreeMap::new(),
            things: Things::default(),
            jobs: BTreeMap::new(),
            jobs_at: BTreeMap::new(),
            orders: BTreeMap::new(),
            books: BTreeMap::new(),
            orders_by: BTreeMap::new(),
            stewards: BTreeMap::new(),
            stewards_by: BTreeMap::new(),
            marshals: BTreeMap::new(),
            rounds: BTreeMap::new(),
            rounds_by: BTreeMap::new(),
            rules: Rules::default(),
            hostile: BTreeSet::new(),
            tempers: BTreeMap::new(),
            grudges: BTreeMap::new(),
            contracts: BTreeMap::new(),
            contracts_at: BTreeMap::new(),
            contracts_on: BTreeMap::new(),
            holding: BTreeMap::new(),
            claims: BTreeMap::new(),
            battles: BTreeMap::new(),
            harm: BTreeMap::new(),
            known: BTreeMap::new(),
            sighted: BTreeMap::new(),
            agenda: Agenda::default(),
            limits: Limits::default(),
            outbox: Vec::new(),
        }
    }

    // ----- Reading the world -------------------------------------------

    pub fn now(&self) -> SimTime {
        self.now
    }

    pub fn calendar(&self) -> &Calendar {
        &self.calendar
    }

    pub fn dice(&self) -> Dice {
        self.dice
    }

    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    pub fn ledger(&self) -> &Ledger {
        &self.ledger
    }

    pub fn things(&self) -> &Things {
        &self.things
    }

    pub fn agenda(&self) -> &Agenda<Wake> {
        &self.agenda
    }

    pub fn actor(&self, id: ActorId) -> Result<&Actor, SimError> {
        self.actors.get(&id).ok_or(SimError::UnknownActor(id))
    }

    pub fn actor_by_key(&self, key: &str) -> Option<ActorId> {
        self.actor_keys.get(key).copied()
    }

    pub fn actors(&self) -> impl Iterator<Item = &Actor> {
        self.actors.values()
    }

    pub fn place(&self, id: PlaceId) -> Result<&Place, SimError> {
        self.places.get(&id).ok_or(SimError::UnknownPlace(id))
    }

    pub fn place_by_key(&self, key: &str) -> Option<PlaceId> {
        self.place_keys.get(key).copied()
    }

    pub fn places(&self) -> impl Iterator<Item = &Place> {
        self.places.values()
    }

    pub fn deposit(&self, id: DepositId) -> Result<&Deposit, SimError> {
        self.deposits.get(&id).ok_or(SimError::UnknownDeposit(id))
    }

    pub fn deposits(&self) -> impl Iterator<Item = &Deposit> {
        self.deposits.values()
    }

    /// What an actor's treasury holds.
    pub fn funds(&self, actor: ActorId) -> Result<Money, SimError> {
        self.ledger.balance(self.actor(actor)?.treasury)
    }

    /// How many events this world has produced in its whole history.
    pub fn events_emitted(&self) -> u64 {
        self.events_emitted
    }

    /// How many commands and rulings this world has accepted in its whole
    /// history: everything that came from outside.
    pub fn inputs_applied(&self) -> u64 {
        self.inputs_applied
    }

    /// The mass of a thing with everything fitted to and stowed in it.
    pub fn mass_of(&self, thing: ThingId) -> Result<Mass, SimError> {
        let mut total = Mass::ZERO;
        // An explicit stack instead of recursion, so deep nesting in a
        // scenario's data cannot overflow the call stack.
        let mut pending = vec![thing];
        while let Some(id) = pending.pop() {
            match self.things.get(id)?.body {
                Body::Bulk {
                    commodity,
                    quantity,
                    ..
                } => {
                    let unit = self.catalog.commodity(commodity)?.spec.unit_mass;
                    total = total.plus(unit.times(quantity)?)?;
                }
                Body::Serial { design, .. } => {
                    total = total.plus(self.catalog.design(design)?.spec.mass)?;
                    pending.extend(self.things.parts(id).map(|part| part.id));
                    pending.extend(self.things.at(Holder::Inside(id)).map(|cargo| cargo.id));
                }
            }
        }
        Ok(total)
    }

    /// The mass of everything stowed in a container.
    pub fn load_of(&self, container: ThingId) -> Result<Mass, SimError> {
        let mut total = Mass::ZERO;
        for cargo in self.things.at(Holder::Inside(container)) {
            total = total.plus(self.mass_of(cargo.id)?)?;
        }
        Ok(total)
    }

    // ----- Time -----------------------------------------------------------

    /// Runs the world forward to `until`, handing every event to `sink` as
    /// it happens. Returns how many wakes ran.
    ///
    /// [`SimError::LimitReached`] means a safety limit stopped the run
    /// early. The world is intact and stands at the last instant it
    /// finished; call again to carry on (after raising the limit, unless it
    /// was the per-call work budget, which simply starts afresh).
    ///
    /// Any other error means a process hit a state it should never be in.
    /// The world may then be part-way through the stretch; the caller
    /// should treat it as broken and restore a snapshot.
    pub fn advance(&mut self, until: SimTime, sink: &mut dyn EventSink) -> Result<u64, SimError> {
        if until < self.now {
            return Err(SimError::TimeRunsForward);
        }
        self.flush(sink);
        let mut ran: u64 = 0;
        while let Some(instant) = self.agenda.next_at().filter(|at| *at <= until) {
            // Limits are checked here, between instants, and never inside
            // one. Stopping part-way through the wakes due at one moment
            // would leave some of that moment done and some not, and a
            // command given then would see a world no replay could rebuild.
            // Wakes are always booked for later, so an instant holds a
            // bounded amount of work.
            self.within_limits()?;
            let budget = self.limits.wakes_per_advance;
            if ran >= budget {
                return Err(SimError::LimitReached {
                    what: Resource::WakesPerAdvance,
                    count: ran,
                    limit: budget,
                });
            }
            while let Some((key, wake)) = self.agenda.take_due(instant) {
                self.now = key.at;
                self.run(key, wake)?;
                // Flushing per wake keeps the outbox to one wake's worth
                // of events however long the stretch being advanced is.
                self.flush(sink);
                ran = ran.saturating_add(1);
            }
        }
        self.now = until;
        Ok(ran)
    }

    /// [`World::advance`] for hosts that do not want the events.
    pub fn advance_to(&mut self, until: SimTime) -> Result<u64, SimError> {
        self.advance(until, &mut Discard)
    }

    /// Takes the events produced since the last advance or the last call.
    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.outbox)
    }

    fn flush(&mut self, sink: &mut dyn EventSink) {
        for event in self.outbox.drain(..) {
            sink.event(event);
        }
    }

    fn run(&mut self, key: WakeKey, wake: Wake) -> Result<(), SimError> {
        match wake {
            Wake::Arrival(party) => self.run_arrival(party, key),
            Wake::Job(job) => self.finish_run(job, key),
            Wake::Shopping(place) => self.run_shopping(place, key),
            Wake::Review(steward) => self.run_review(steward, key),
            Wake::Round(round) => self.run_round(round, key),
            Wake::Claim(place) => self.run_claim(place, key),
            Wake::Pay(party) => self.run_pay(party, key),
            Wake::Supply(party) => self.run_supply(party, key),
            Wake::Battle(place) => self.run_battle(place, key),
            Wake::Marshal(actor) => self.run_marshal(actor, key),
            Wake::Calm(actor, toward) => self.run_calm(actor, toward, key),
            Wake::Due(contract) => self.run_due(contract, key),
        }
    }

    /// Books a wake `after` from now. The delay must be positive: a process
    /// that could wake itself at the current instant could loop forever, and
    /// a strictly later wake is what makes advancing to the present a no-op,
    /// which replaying a log of commands relies on.
    pub(crate) fn book(&mut self, after: Span, wake: Wake) -> Result<WakeKey, SimError> {
        if after.is_zero() {
            return Err(SimError::InvalidDefinition(
                "a process must wait a positive time",
            ));
        }
        self.agenda.book(self.now.after(after)?, wake)
    }

    pub(crate) fn emit(&mut self, kind: EventKind) {
        let seq = self.events_emitted;
        // Saturating rather than checked: reaching 2^64 events is not
        // physically possible, and emitting must not be able to fail.
        self.events_emitted = self.events_emitted.saturating_add(1);
        self.outbox.push(Event {
            seq,
            at: self.now,
            kind,
        });
    }

    // ----- Mechanics: money ---------------------------------------------

    pub(crate) fn issue(&mut self, to: AccountId, amount: Money) -> Result<(), SimError> {
        self.ledger.issue(to, amount)?;
        self.emit(EventKind::MoneyIssued {
            account: to,
            amount,
        });
        Ok(())
    }

    pub(crate) fn pay(
        &mut self,
        from: AccountId,
        to: AccountId,
        amount: Money,
        reason: Reason,
    ) -> Result<(), SimError> {
        self.ledger.transfer(from, to, amount)?;
        self.emit(EventKind::MoneyMoved {
            from,
            to,
            amount,
            reason,
        });
        Ok(())
    }

    /// Takes the controller's share of `amount`, which `payer` has just
    /// been paid at `place`. Nothing moves where nobody is in control,
    /// where the share comes to nothing, or where the controller is the
    /// one who was paid. A controller only taxes money in the currency its
    /// own treasury is kept in.
    pub(crate) fn levy(
        &mut self,
        place: PlaceId,
        payer: AccountId,
        amount: Money,
        share: Share,
    ) -> Result<(), SimError> {
        let Some(controller) = self.place(place)?.controller else {
            return Ok(());
        };
        let to = self.actor(controller)?.treasury;
        let tax = share.of(amount);
        if !tax.is_positive() || to == payer {
            return Ok(());
        }
        if self.ledger.account(to)?.currency != self.ledger.account(payer)?.currency {
            return Ok(());
        }
        self.pay(payer, to, tax, Reason::Tax { place })
    }

    // ----- Mechanics: definitions ---------------------------------------

    pub(crate) fn add_actor(&mut self, spec: ActorSpec) -> Result<ActorId, SimError> {
        if spec.key.is_empty() {
            return Err(SimError::InvalidDefinition("an actor needs a key"));
        }
        if self.actor_keys.contains_key(&spec.key) {
            return Err(SimError::DuplicateKey(spec.key));
        }
        self.ledger.currency(spec.currency)?;
        let id = ActorId(self.ids.take()?);
        let treasury = AccountId(self.ids.take()?);
        self.ledger.open(treasury, id, spec.currency)?;
        // The key is stored twice, once to find the actor and once on it.
        self.actor_keys.insert(spec.key.clone(), id);
        self.actors.insert(
            id,
            Actor {
                id,
                key: spec.key,
                name: spec.name,
                tags: spec.tags,
                treasury,
                held: None,
            },
        );
        Ok(id)
    }

    pub(crate) fn add_place(&mut self, spec: PlaceSpec) -> Result<PlaceId, SimError> {
        if spec.key.is_empty() {
            return Err(SimError::InvalidDefinition("a place needs a key"));
        }
        if self.place_keys.contains_key(&spec.key) {
            return Err(SimError::DuplicateKey(spec.key));
        }
        if let Some(controller) = spec.controller {
            self.actor(controller)?;
        }
        if !spec.taxes.on_sales.is_valid() || !spec.taxes.on_wages.is_valid() {
            return Err(SimError::InvalidDefinition(
                "a tax cannot take more than the whole",
            ));
        }
        let people = match spec.people {
            Some(people) => {
                self.actor(people.households)?;
                if people.wage.0 < 0 {
                    return Err(SimError::InvalidDefinition("a wage cannot be negative"));
                }
                Some(People {
                    households: people.households,
                    workers: people.workers,
                    employed: 0,
                    serving: 0,
                    wage: people.wage,
                    living: people.living,
                    shops: None,
                    tally: 0,
                })
            }
            None => None,
        };
        // Looked up before the place exists, so that a bad reference
        // leaves nothing half-made.
        let shops_every = match people.and_then(|people| people.living) {
            Some(living) => Some(self.catalog.living(living)?.spec.every),
            None => None,
        };
        let id = PlaceId(self.ids.take()?);
        // The key is stored twice, once to find the place and once on it.
        self.place_keys.insert(spec.key.clone(), id);
        self.places.insert(
            id,
            Place {
                id,
                key: spec.key,
                name: spec.name,
                position: spec.position,
                controller: spec.controller,
                people,
                taxes: spec.taxes,
                tags: spec.tags,
            },
        );
        if let Some(every) = shops_every {
            self.book_shopping(id, every)?;
        }
        if let Some(controller) = spec.controller {
            self.look_again(controller, id)?;
        }
        Ok(id)
    }

    // ----- Mechanics: things --------------------------------------------

    /// Decides whether `holder` can take on goods of this `body` and `mass`
    /// for `owner`. `load_already_counted` is true when the goods are in
    /// that holder already and only their owner is changing.
    fn admit(
        &self,
        holder: Holder,
        owner: ActorId,
        body: Body,
        mass: Mass,
        load_already_counted: bool,
    ) -> Result<(), SimError> {
        match holder {
            Holder::Place(place) | Holder::Stall(place) => {
                self.place(place)?;
            }
            Holder::Party(party) => {
                let record = self.party(party)?;
                if record.owner != owner {
                    return Err(SimError::NotYourParty {
                        actor: owner,
                        party,
                    });
                }
                let moves = match body {
                    Body::Serial { design, .. } => {
                        !self.catalog.design(design)?.spec.speeds.is_empty()
                    }
                    Body::Bulk { .. } => false,
                };
                if !moves {
                    return Err(SimError::InvalidDefinition(
                        "only things that move themselves can be members of a party",
                    ));
                }
            }
            Holder::Inside(container) => {
                let Body::Serial { design, .. } = self.things.get(container)?.body else {
                    return Err(SimError::NotAContainer(container));
                };
                let carries = self.catalog.design(design)?.spec.carries;
                if carries == Mass::ZERO {
                    return Err(SimError::NotAContainer(container));
                }
                if !load_already_counted && self.load_of(container)?.plus(mass)? > carries {
                    return Err(SimError::OverCapacity { container });
                }
            }
            Holder::Fitted { host, slot } => {
                let host_record = self.things.get(host)?;
                let Body::Serial {
                    design: host_design,
                    ..
                } = host_record.body
                else {
                    return Err(SimError::NotSerial(host));
                };
                let Body::Serial { design, .. } = body else {
                    return Err(SimError::InvalidDefinition(
                        "a pile cannot be fitted to a slot",
                    ));
                };
                let spec = &self.catalog.design(host_design)?.spec;
                let Some(slot_spec) = spec.slots.get(usize::from(slot)) else {
                    return Err(SimError::NoSuchSlot { host, slot });
                };
                if !slot_spec.accepts.contains(&design) {
                    return Err(SimError::SlotRejects { host, slot, design });
                }
                if host_record.owner != owner {
                    return Err(SimError::NotOwner {
                        actor: owner,
                        thing: host,
                    });
                }
            }
        }
        Ok(())
    }

    fn body_mass(&self, body: Body) -> Result<Mass, SimError> {
        match body {
            Body::Bulk {
                commodity,
                quantity,
                ..
            } => self
                .catalog
                .commodity(commodity)?
                .spec
                .unit_mass
                .times(quantity),
            Body::Serial { design, .. } => Ok(self.catalog.design(design)?.spec.mass),
        }
    }

    /// Brings something new into play. The caller says why by emitting its
    /// own event when the goods joined an existing pile.
    pub(crate) fn put(
        &mut self,
        owner: ActorId,
        holder: Holder,
        origin: Origin,
        body: Body,
    ) -> Result<Added, SimError> {
        self.actor(owner)?;
        let mass = self.body_mass(body)?;
        self.admit(holder, owner, body, mass, false)?;
        let added = self
            .things
            .add(&mut self.ids, self.now, owner, holder, origin, body)?;
        if added.is_new {
            let thing = *self.things.get(added.thing)?;
            self.emit(EventKind::ThingAdded { thing });
        }
        Ok(added)
    }

    /// Changes who owns a thing, what holds it, or both. Returns the record
    /// the goods are in afterwards.
    pub(crate) fn hand_over(
        &mut self,
        thing: ThingId,
        quantity: Option<u64>,
        owner: ActorId,
        holder: Holder,
    ) -> Result<ThingId, SimError> {
        self.actor(owner)?;
        let current = *self.things.get(thing)?;
        // A facility at work stays put and stays its operator's: the run
        // in progress was supplied and staffed where it stands.
        if self.is_busy(thing) {
            return Err(SimError::Busy(thing));
        }
        // Asked first so that putting a thing inside itself is reported as
        // what it is, not as whatever else is also wrong with the attempt.
        if holder
            .host()
            .is_some_and(|host| self.things.is_within(host, thing))
        {
            return Err(SimError::WouldContainItself(thing));
        }
        let (body, mass) = match (current.body, quantity) {
            (
                Body::Bulk {
                    commodity, grade, ..
                },
                Some(moving),
            ) => {
                let part = Body::Bulk {
                    commodity,
                    quantity: moving,
                    grade,
                };
                (part, self.body_mass(part)?)
            }
            _ => (current.body, self.mass_of(thing)?),
        };
        self.admit(holder, owner, body, mass, current.holder == holder)?;
        let done = self
            .things
            .reassign(&mut self.ids, self.now, thing, quantity, owner, holder)?;
        if done.is_new {
            let record = *self.things.get(done.result)?;
            self.emit(EventKind::ThingAdded { thing: record });
        }
        self.emit(EventKind::ThingReassigned {
            from: thing,
            into: done.result,
            quantity: done.quantity,
            owner,
            holder,
        });
        if let Some(absorbed) = done.absorbed {
            self.emit(EventKind::ThingRetired {
                thing: absorbed,
                cause: Ending::Joined { pile: done.result },
            });
        }
        Ok(done.result)
    }

    /// Takes goods out of play for good.
    pub(crate) fn remove(
        &mut self,
        thing: ThingId,
        quantity: Option<u64>,
        cause: Ending,
    ) -> Result<u64, SimError> {
        let taken = self.things.take(thing, quantity)?;
        match taken.gone {
            Some(record) => {
                // Whatever harm it carried from battle goes with it.
                self.harm.remove(&record.id);
                self.emit(EventKind::ThingRetired {
                    thing: record,
                    cause,
                });
                // Someone may have been paid to see it gone (see
                // [`crate::contracts`]).
                self.target_ended(&record, cause)?;
            }
            None => self.emit(EventKind::PileReduced {
                thing,
                quantity: taken.quantity,
                cause,
            }),
        }
        Ok(taken.quantity)
    }

    // ----- The consistency check ----------------------------------------

    /// Proves the world's promises from its state alone. See [`crate::check`].
    pub fn check(&self) -> Result<(), Vec<Violation>> {
        let mut out = Vec::new();
        self.ledger.find_violations(&mut out);
        self.catalog.find_violations(&mut out);
        self.things.find_violations(&mut out);
        self.find_world_violations(&mut out);
        self.find_route_violations(&mut out);
        // Each kind of process says which wakes it is waiting for; the
        // agenda must then hold exactly those and no others.
        let mut waiting: BTreeMap<WakeKey, Wake> = BTreeMap::new();
        self.find_deposit_violations(&mut out);
        self.find_party_violations(&mut out, &mut waiting);
        self.find_industry_violations(&mut out, &mut waiting);
        self.find_market_violations(&mut out);
        self.find_household_violations(&mut out, &mut waiting);
        self.find_steward_violations(&mut out, &mut waiting);
        self.find_round_violations(&mut out, &mut waiting);
        self.find_relation_violations(&mut out);
        self.find_holding_violations(&mut out, &mut waiting);
        self.find_crew_violations(&mut out, &mut waiting);
        self.find_supply_violations(&mut out, &mut waiting);
        self.find_battle_violations(&mut out, &mut waiting);
        self.find_knowledge_violations(&mut out);
        self.find_marshal_violations(&mut out, &mut waiting);
        self.find_temper_violations(&mut out, &mut waiting);
        self.find_contract_violations(&mut out, &mut waiting);
        for (key, wake) in self.agenda.iter() {
            if waiting.remove(&key) != Some(*wake) {
                out.push(Violation::new(
                    Rule::AgendaMatchesProcesses,
                    format!(
                        "{wake:?} is booked at {} but nothing is waiting for it",
                        key.at
                    ),
                ));
            }
        }
        for wake in waiting.values() {
            out.push(Violation::new(
                Rule::AgendaMatchesProcesses,
                format!("{wake:?} is waited for but not booked"),
            ));
        }
        if out.is_empty() {
            Ok(())
        } else {
            Err(out)
        }
    }

    fn find_world_violations(&self, out: &mut Vec<Violation>) {
        let upcoming = self.ids.upcoming();
        let mut seen_ids = BTreeSet::new();
        let mut claim = |raw: u64, what: String, out: &mut Vec<Violation>| {
            if raw >= upcoming {
                out.push(Violation::new(
                    Rule::IdsAreUnique,
                    format!("{what} is ahead of the counter"),
                ));
            }
            if !seen_ids.insert(raw) {
                out.push(Violation::new(
                    Rule::IdsAreUnique,
                    format!("{what} reuses an id"),
                ));
            }
        };

        for actor in self.actors.values() {
            claim(actor.id.0, actor.id.to_string(), out);
            if self.actor_keys.get(&actor.key) != Some(&actor.id) {
                out.push(Violation::new(
                    Rule::IndexesAgree,
                    format!("key {:?} does not lead back to {}", actor.key, actor.id),
                ));
            }
            match self.ledger.account(actor.treasury) {
                Ok(account) if account.holder == actor.id => {}
                _ => out.push(Violation::new(
                    Rule::ReferencesResolve,
                    format!("{} has no treasury account of its own", actor.id),
                )),
            }
        }
        for account in self.ledger.accounts() {
            // An account nobody's record leads to is money nobody can
            // reach.
            let reachable = self.actors.get(&account.holder).is_some_and(|actor| {
                actor.treasury == account.id || actor.held == Some(account.id)
            });
            if !reachable {
                out.push(Violation::new(
                    Rule::ReferencesResolve,
                    format!(
                        "{} is neither its holder's treasury nor its held money",
                        account.id
                    ),
                ));
            }
        }
        for account in self.ledger.accounts() {
            claim(account.id.0, account.id.to_string(), out);
            if !self.actors.contains_key(&account.holder) {
                out.push(Violation::new(
                    Rule::ReferencesResolve,
                    format!("{} is held by unknown {}", account.id, account.holder),
                ));
            }
        }
        for currency in self.ledger.currencies() {
            claim(currency.id.0, currency.id.to_string(), out);
        }
        for commodity in self.catalog.commodities() {
            claim(commodity.id.0, commodity.id.to_string(), out);
        }
        for design in self.catalog.designs() {
            claim(design.id.0, design.id.to_string(), out);
        }
        for place in self.places.values() {
            claim(place.id.0, place.id.to_string(), out);
            if self.place_keys.get(&place.key) != Some(&place.id) {
                out.push(Violation::new(
                    Rule::IndexesAgree,
                    format!("key {:?} does not lead back to {}", place.key, place.id),
                ));
            }
            if let Some(controller) = place.controller {
                if !self.actors.contains_key(&controller) {
                    out.push(Violation::new(
                        Rule::ReferencesResolve,
                        format!("{} is controlled by unknown {controller}", place.id),
                    ));
                }
            }
        }
        for deposit in self.deposits.values() {
            claim(deposit.id.0, deposit.id.to_string(), out);
        }
        for mode in self.catalog.modes() {
            claim(mode.id.0, mode.id.to_string(), out);
        }
        for method in self.catalog.methods() {
            claim(method.id.0, method.id.to_string(), out);
        }
        for recipe in self.catalog.recipes() {
            claim(recipe.id.0, recipe.id.to_string(), out);
        }
        for job in self.jobs.values() {
            claim(job.id.0, job.id.to_string(), out);
        }
        for living in self.catalog.livings() {
            claim(living.id.0, living.id.to_string(), out);
        }
        for order in self.orders.values() {
            claim(order.id.0, order.id.to_string(), out);
        }
        for steward in self.stewards.values() {
            claim(steward.id.0, steward.id.to_string(), out);
        }
        for round in self.rounds.values() {
            claim(round.id.0, round.id.to_string(), out);
        }
        for route in self.routes.values() {
            claim(route.id.0, route.id.to_string(), out);
        }
        for party in self.parties.values() {
            claim(party.id.0, party.id.to_string(), out);
        }
        if self.actor_keys.len() != self.actors.len() || self.place_keys.len() != self.places.len()
        {
            out.push(Violation::new(
                Rule::IndexesAgree,
                "a key map and the records it names differ in size".to_string(),
            ));
        }

        for thing in self.things.iter() {
            claim(thing.id.0, thing.id.to_string(), out);
            if !self.actors.contains_key(&thing.owner) {
                out.push(Violation::new(
                    Rule::ThingsAreSomewhere,
                    format!("{} is owned by unknown {}", thing.id, thing.owner),
                ));
            }
            if let Holder::Place(place) | Holder::Stall(place) = thing.holder {
                if !self.places.contains_key(&place) {
                    out.push(Violation::new(
                        Rule::ThingsAreSomewhere,
                        format!("{} is at unknown {place}", thing.id),
                    ));
                }
            }
            match thing.body {
                Body::Bulk { commodity, .. } => {
                    if self.catalog.commodity(commodity).is_err() {
                        out.push(Violation::new(
                            Rule::ReferencesResolve,
                            format!("{} is a pile of unknown {commodity}", thing.id),
                        ));
                    }
                }
                Body::Serial { design, .. } => {
                    let Ok(definition) = self.catalog.design(design) else {
                        out.push(Violation::new(
                            Rule::ReferencesResolve,
                            format!("{} is of unknown {design}", thing.id),
                        ));
                        continue;
                    };
                    let carries = definition.spec.carries;
                    let has_cargo = self.things.at(Holder::Inside(thing.id)).next().is_some();
                    if has_cargo && self.load_of(thing.id).map_or(true, |load| load > carries) {
                        out.push(Violation::new(
                            Rule::CargoFitsItsContainer,
                            format!("{} carries more than its design allows", thing.id),
                        ));
                    }
                    if let Holder::Fitted { host, slot } = thing.holder {
                        let accepted = self
                            .things
                            .get(host)
                            .ok()
                            .and_then(|record| match record.body {
                                Body::Serial {
                                    design: host_design,
                                    ..
                                } => Some(host_design),
                                Body::Bulk { .. } => None,
                            })
                            .and_then(|host_design| self.catalog.design(host_design).ok())
                            .and_then(|host_def| host_def.spec.slots.get(usize::from(slot)))
                            .is_some_and(|slot_spec| slot_spec.accepts.contains(&design));
                        if !accepted {
                            out.push(Violation::new(
                                Rule::PartsFitTheirSlots,
                                format!("{} does not belong in slot {slot} of {host}", thing.id),
                            ));
                        }
                    }
                }
            }
        }

        // Wakes are always booked strictly ahead and advancing runs every
        // wake up to the present, so nothing may be due now or earlier.
        if let Some(next) = self.agenda.next_at() {
            if next <= self.now {
                out.push(Violation::new(
                    Rule::AgendaMatchesProcesses,
                    format!("a wake is booked for {next}, not after now ({})", self.now),
                ));
            }
        }
    }
}
