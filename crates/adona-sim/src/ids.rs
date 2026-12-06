//! Typed identifiers.
//!
//! Every id in a world comes from one monotonic counter, so the same build
//! steps plus the same ordered commands always allocate the same ids. Ids are
//! never reused: a retired record's id stays resolvable in whatever archive
//! the host keeps. Each kind is its own type so a [`ThingId`] can never be
//! passed where a [`PlaceId`] is expected.

macro_rules! define_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(
            Debug,
            Clone,
            Copy,
            PartialEq,
            Eq,
            PartialOrd,
            Ord,
            Hash,
            serde::Serialize,
            serde::Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(pub u64);

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "{}#{}", stringify!($name), self.0)
            }
        }
    };
}

define_id!(
    /// Anything that can own, owe, decide and be held responsible: a state,
    /// a company, a town's households, a single trader.
    ActorId
);
define_id!(
    /// A site on the map that things can be at.
    PlaceId
);
define_id!(
    /// A definition of a bulk good, measured by quantity.
    CommodityId
);
define_id!(
    /// A definition of one exact model of individual object.
    DesignId
);
define_id!(
    /// One physical record: a pile of a commodity or an individual object.
    ThingId
);
define_id!(
    /// A unit of account. Money in different currencies never mixes.
    CurrencyId
);
define_id!(
    /// A balance of one currency held by one actor.
    AccountId
);
define_id!(
    /// A finite natural stock of a commodity in the ground at a place.
    DepositId
);
define_id!(
    /// A way of travelling that a route offers and a design may be capable
    /// of: by road, by rail, by sea, on foot.
    ModeId
);
define_id!(
    /// A connection between two places that can be travelled.
    RouteId
);
define_id!(
    /// A group of things that moves together under one owner's orders.
    PartyId
);
define_id!(
    /// A way of making things that a recipe calls for and a design may be
    /// capable of: digging, smelting, machining, assembly.
    MethodId
);
define_id!(
    /// A definition of what goes into one run of production and what
    /// comes out.
    RecipeId
);
define_id!(
    /// A facility's standing order to run a recipe.
    JobId
);
define_id!(
    /// An offer to sell or a bid to buy, standing at a place until it is
    /// met or withdrawn.
    OrderId
);
define_id!(
    /// A definition of how a people live: what they use up, and how they
    /// shop for it.
    LivingId
);
define_id!(
    /// The standing instructions an actor has left at one place.
    StewardId
);
define_id!(
    /// A standing order to a party to carry goods round a set of stops.
    RoundId
);
define_id!(
    /// One actor's promise to pay another for something done in the
    /// world, from the moment it is offered until it ends.
    ContractId
);

/// The world's single id counter.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct Ids {
    next: u64,
}

impl Ids {
    pub(crate) fn new() -> Ids {
        // Zero is left unused so a zeroed or defaulted id is never valid.
        Ids { next: 1 }
    }

    pub(crate) fn take(&mut self) -> Result<u64, crate::SimError> {
        let id = self.next;
        self.next = self.next.checked_add(1).ok_or(crate::SimError::Overflow)?;
        Ok(id)
    }

    /// The id the next allocation will return; every id in use is below it.
    pub fn upcoming(&self) -> u64 {
        self.next
    }
}
