//! Building a world's starting situation.
//!
//! Everything that exists before the clock starts is laid out through a
//! [`WorldBuilder`]: definitions, actors, places, the starting money supply
//! and the goods already in the world. Each method takes a plain description
//! and returns the real id it created, so a scenario loader can wire records
//! together without the builder knowing anything about the scenario.
//!
//! Building is a separate type from the finished [`World`] on purpose. Once
//! `build` hands the world over, the only ways to change it are commands and
//! time, which is what keeps its history replayable. There is no back door
//! for conjuring goods or money into a running world.
//!
//! The builder honours the world's [`Limits`]: a scenario too large for
//! them is refused at the record that goes over, with a message saying
//! which limit, rather than being loaded until memory runs out.

use crate::actors::ActorSpec;
use crate::catalog::{
    CommoditySpec, DesignSpec, Grade, LivingSpec, MethodSpec, ModeSpec, RecipeSpec,
};
use crate::deposits::DepositSpec;
use crate::events::EventKind;
use crate::ids::*;
use crate::industry::Repeat;
use crate::ledger::Money;
use crate::limits::{Limits, Resource};
use crate::market::{Placed, Terms};
use crate::marshals::Orders;
use crate::places::PlaceSpec;
use crate::rounds::Stop;
use crate::routes::RouteSpec;
use crate::rules::Rules;
use crate::stewards::Duty;
use crate::tempers::Temper;
use crate::things::{Body, Holder, Origin};
use crate::time::{Calendar, Span};
use crate::world::World;
use crate::SimError;

#[derive(Debug, Clone)]
pub struct WorldBuilder {
    world: World,
}

impl WorldBuilder {
    /// `seed` decides every roll of chance the world will ever make.
    pub fn new(seed: u64, calendar: Calendar) -> WorldBuilder {
        WorldBuilder {
            world: World::empty(seed, calendar),
        }
    }

    /// The world as laid out so far, for looking things up while building.
    pub fn world(&self) -> &World {
        &self.world
    }

    pub fn currency(&mut self, key: &str) -> Result<CurrencyId, SimError> {
        self.world.room_for(Resource::Definitions)?;
        let id = CurrencyId(self.world.ids.take()?);
        self.world.ledger.add_currency(id, key)?;
        Ok(id)
    }

    pub fn mode(&mut self, spec: ModeSpec) -> Result<ModeId, SimError> {
        self.world.room_for(Resource::Definitions)?;
        let id = ModeId(self.world.ids.take()?);
        self.world.catalog.add_mode(id, spec)?;
        Ok(id)
    }

    pub fn method(&mut self, spec: MethodSpec) -> Result<MethodId, SimError> {
        self.world.room_for(Resource::Definitions)?;
        let id = MethodId(self.world.ids.take()?);
        self.world.catalog.add_method(id, spec)?;
        Ok(id)
    }

    /// Everything a recipe uses and makes must already be defined.
    pub fn recipe(&mut self, spec: RecipeSpec) -> Result<RecipeId, SimError> {
        self.world.room_for(Resource::Definitions)?;
        let id = RecipeId(self.world.ids.take()?);
        self.world.catalog.add_recipe(id, spec)?;
        Ok(id)
    }

    /// The commodities a way of living needs must already be defined.
    pub fn living(&mut self, spec: LivingSpec) -> Result<LivingId, SimError> {
        self.world.room_for(Resource::Definitions)?;
        let id = LivingId(self.world.ids.take()?);
        self.world.catalog.add_living(id, spec)?;
        Ok(id)
    }

    pub fn commodity(&mut self, spec: CommoditySpec) -> Result<CommodityId, SimError> {
        self.world.room_for(Resource::Definitions)?;
        let id = CommodityId(self.world.ids.take()?);
        self.world.catalog.add_commodity(id, spec)?;
        Ok(id)
    }

    /// Designs named in a slot's accept-list must already be defined, so
    /// parts are defined before the things they fit into.
    pub fn design(&mut self, spec: DesignSpec) -> Result<DesignId, SimError> {
        self.world.room_for(Resource::Definitions)?;
        let id = DesignId(self.world.ids.take()?);
        self.world.catalog.add_design(id, spec)?;
        Ok(id)
    }

    /// Sets how large the world may be built and may later grow. Call it
    /// first: the limits apply to everything added afterwards.
    pub fn limits(&mut self, limits: Limits) {
        self.world.set_limits(limits);
    }

    pub fn actor(&mut self, spec: ActorSpec) -> Result<ActorId, SimError> {
        self.world.room_for(Resource::Actors)?;
        self.world.add_actor(spec)
    }

    /// People with a way of living start with their first shopping day
    /// booked.
    pub fn place(&mut self, spec: PlaceSpec) -> Result<PlaceId, SimError> {
        self.world.room_for(Resource::Places)?;
        if spec.people.is_some_and(|people| people.living.is_some()) {
            self.world.room_for(Resource::BookedWakes)?;
        }
        self.world.add_place(spec)
    }

    pub fn route(&mut self, spec: RouteSpec) -> Result<RouteId, SimError> {
        self.world.room_for(Resource::Routes)?;
        self.world.add_route(spec)
    }

    /// Forms a party out of things already placed at `place`.
    pub fn party(
        &mut self,
        owner: ActorId,
        place: PlaceId,
        members: &[ThingId],
    ) -> Result<PartyId, SimError> {
        self.world.room_for(Resource::Parties)?;
        self.world.form_party(owner, place, members)
    }

    pub fn deposit(&mut self, spec: DepositSpec) -> Result<DepositId, SimError> {
        self.world.room_for(Resource::Deposits)?;
        self.world.add_deposit(spec)
    }

    /// Puts starting money into an actor's treasury. This is the scenario's
    /// money supply: after the build, money only moves.
    pub fn issue(&mut self, to: ActorId, amount: Money) -> Result<(), SimError> {
        let account = self.world.actor(to)?.treasury;
        self.world.issue(account, amount)
    }

    /// Places goods that exist at the start.
    pub fn bulk(
        &mut self,
        owner: ActorId,
        holder: Holder,
        commodity: CommodityId,
        grade: Grade,
        quantity: u64,
    ) -> Result<ThingId, SimError> {
        let body = Body::Bulk {
            commodity,
            quantity,
            grade,
        };
        self.world.room_for(Resource::Things)?;
        let added = self.world.put(owner, holder, Origin::Seeded, body)?;
        if !added.is_new {
            self.world.emit(EventKind::PileSeeded {
                thing: added.thing,
                quantity,
            });
        }
        Ok(added.thing)
    }

    /// Places an individual object that exists at the start. To start it
    /// fitted to a host or stowed in a container, pass that as the holder.
    pub fn serial(
        &mut self,
        owner: ActorId,
        holder: Holder,
        design: DesignId,
        grade: Grade,
    ) -> Result<ThingId, SimError> {
        let body = Body::Serial { design, grade };
        self.world.room_for(Resource::Things)?;
        Ok(self.world.put(owner, holder, Origin::Seeded, body)?.thing)
    }

    /// Starts the scenario with a facility already at work for its owner.
    /// The first run is supplied, staffed and paid for like any other, so
    /// what it needs must already be in place.
    pub fn job(
        &mut self,
        facility: ThingId,
        recipe: RecipeId,
        repeat: Repeat,
    ) -> Result<JobId, SimError> {
        let operator = self.world.things().get(facility)?.owner;
        self.world.room_for(Resource::Jobs)?;
        self.world.room_for(Resource::BookedWakes)?;
        self.world.start_job(operator, facility, recipe, repeat)
    }

    /// Starts the scenario with goods already set out for sale by their
    /// owner, at the place where they lie.
    pub fn offer(
        &mut self,
        thing: ThingId,
        quantity: Option<u64>,
        price: Money,
    ) -> Result<Placed, SimError> {
        let owner = self.world.things().get(thing)?.owner;
        self.world.room_for(Resource::Orders)?;
        self.world.room_for(Resource::Things)?;
        self.world.offer(owner, thing, quantity, price, true)
    }

    /// Starts the scenario with a bid already standing. The bidder's
    /// money must already have been issued.
    pub fn bid(&mut self, actor: ActorId, terms: Terms) -> Result<Placed, SimError> {
        self.world.room_for(Resource::Orders)?;
        self.world.room_for(Resource::Things)?;
        self.world.bid(actor, terms, false)
    }

    /// Starts the scenario with standing instructions already left by an
    /// actor at a place. The first review comes one interval after the
    /// start.
    pub fn steward(
        &mut self,
        actor: ActorId,
        place: PlaceId,
        every: Span,
        duties: &[Duty],
    ) -> Result<StewardId, SimError> {
        self.world.instruct(actor, place, every, duties)
    }

    /// Starts the scenario with standing orders already left by an
    /// actor for its forces. The first review comes one interval after
    /// the start.
    pub fn marshal(&mut self, actor: ActorId, every: Span, orders: Orders) -> Result<(), SimError> {
        self.world.appoint(actor, every, orders)
    }

    /// Starts the scenario with an actor that minds what is done to it.
    /// Give it before anyone is made hostile or told to hold, if those
    /// are to count.
    pub fn temper(&mut self, actor: ActorId, temper: Temper) -> Result<(), SimError> {
        self.world.set_temper(actor, Some(temper))
    }

    /// Sets the rules the world as a whole runs by. Call it before
    /// anything is told to hold ground: a rule applies to what happens
    /// after it is set.
    pub fn rules(&mut self, rules: Rules) -> Result<(), SimError> {
        rules.validate()?;
        self.world.rules = rules;
        Ok(())
    }

    /// Starts the scenario with `actor` hostile to `toward`. For a war
    /// both sides mean, say it both ways.
    pub fn hostile(&mut self, actor: ActorId, toward: ActorId) -> Result<(), SimError> {
        self.world.set_stance(actor, toward, true)
    }

    /// Starts the scenario with `actor` knowing `place` as it stands at
    /// this point in the building, so call it once everything there is
    /// in place. An actor needs no telling about a place it controls or
    /// has a party at.
    pub fn acquaint(&mut self, actor: ActorId, place: PlaceId) -> Result<(), SimError> {
        self.world.room_for(Resource::Sightings)?;
        self.world.acquaint(actor, place)
    }

    /// Starts the scenario with a party manned by people of `home`,
    /// wherever the party itself stands.
    pub fn muster(&mut self, party: PartyId, home: PlaceId) -> Result<(), SimError> {
        self.world.muster(party, home)
    }

    /// Starts the scenario with a party holding the place it stands at.
    pub fn hold(&mut self, party: PartyId) -> Result<(), SimError> {
        self.world.hold(party)
    }

    /// Starts the scenario with a party already on a round of stops.
    pub fn round(&mut self, party: PartyId, stops: &[Stop]) -> Result<RoundId, SimError> {
        let owner = self.world.party(party)?.owner;
        self.world.set_round(owner, party, stops)
    }

    /// Finishes the build. Fails if the starting situation breaks any of the
    /// world's promises.
    pub fn build(self) -> Result<World, SimError> {
        self.world.check().map_err(SimError::Broken)?;
        Ok(self.world)
    }
}
