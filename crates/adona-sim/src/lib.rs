//! # adona-sim
//!
//! A deterministic world simulation core with no engine attached. A game
//! renders it, lets players act in it, and can take a piece of it away to
//! play out in detail; the world itself keeps running whether or not anyone
//! is looking.
//!
//! ## What it promises
//!
//! - **Everything is real.** Every physical thing has exactly one owner and
//!   is in exactly one place. Nothing is spawned, and nothing vanishes
//!   without a record of where it went. See [`things`].
//! - **Money is conserved.** Balances only change by transfers between
//!   accounts; new money enters only by an explicit act of issue. See
//!   [`ledger`].
//! - **Nothing is made from nothing.** Goods come out of the ground or out
//!   of other goods, by a facility running a recipe that takes time, and
//!   no recipe may turn out more matter than it took in. The people who do
//!   the work live somewhere and are paid for it. See [`industry`],
//!   [`deposits`] and [`chain`].
//! - **A market shows only what can be had from it.** An offer sets real
//!   goods aside and a bid sets real money aside, so nothing is sold twice
//!   and nothing is bought on credit. Prices are whatever those with goods
//!   and those with money ask and bid. Buying changes the owner and
//!   nothing else: the goods stay where they are until something carries
//!   them. See [`market`].
//! - **Money goes round.** The people of a place spend what they earn on
//!   what they need, and go short when it is not there. Whoever controls
//!   a place takes a share of the sales and wages paid in it. Nobody's
//!   treasury is topped up from nowhere. See [`households`].
//! - **Standing instructions have no powers of their own.** An actor can
//!   leave a steward to keep works going, sell what they make and keep
//!   them supplied. Everything it does is something the actor could have
//!   ordered by hand at that moment, under the same rules. See
//!   [`stewards`].
//! - **Goods are where they were carried to.** A party can be put on a
//!   round of stops, setting down and taking up its owner's goods on a
//!   timetable. It moves at its own speed along real routes and carries
//!   what it can hold. See [`rounds`].
//! - **Ground is held, not painted.** Actors are at peace until one of
//!   them chooses otherwise. A place changes hands when an enemy of
//!   whoever controls it keeps a party holding it, unopposed, for a set
//!   time; ground that is nobody's goes to the first to hold it. See
//!   [`relations`] and [`holding`].
//! - **An army is people.** A party whose members take people to work
//!   them is manned from the workers of a place, who are then not there
//!   to be hired, and are paid by its owner at their home's wage. An
//!   owner that cannot pay loses them. What a party uses up in service
//!   has to reach it, and one that goes without holds no ground. See
//!   [`crews`] and [`supply`].
//! - **Enemies holding the same ground fight for it.** Each side does
//!   the other the harm its strength comes to, round by round, until
//!   only one is left holding. What falls is gone, some of its crew with
//!   it, and harm that falls short stays with the thing that took it.
//!   See [`battles`]. Whoever controls a place can take what its
//!   enemies have there. See [`spoils`].
//! - **Nobody knows what they have not seen.** An actor knows a place
//!   as it is while it controls it or has a party there, and as it was
//!   when it last did. What it knows it can tell another. See
//!   [`knowledge`].
//! - **Forces can be left standing orders.** An actor can leave a marshal
//!   to keep a guard on what it controls and to send what can be spared
//!   against its enemies. Like a steward it can do only what the actor
//!   could have ordered by hand, and it goes by what the actor knows,
//!   which may be out of date: a column looks again when it arrives and
//!   turns back from more than it was sent to beat. See [`marshals`].
//! - **Peace can be kept by being dangerous to break.** An actor can
//!   say ahead of time what done to it makes it hostile to whoever did
//!   it, and for how long. With a marshal that has leave to strike, it
//!   is left alone by choice until then and answers with all it can
//!   spare after. See [`tempers`].
//! - **Work is paid for from money that is there.** An actor can offer
//!   another pay for taking or keeping a place, delivering goods or
//!   destroying one particular object. The pay is set aside when the
//!   offer is made, the terms are fixed when it is signed, and the
//!   world judges the outcome from what really happened. See
//!   [`contracts`].
//! - **A game can play a battle itself.** A host can take a battle in
//!   hand, fight it however it likes, and tell the world what harm was
//!   done. The world holds that to what is really there and carries it
//!   out the way it would its own. See [`rulings`].
//! - **History is repeatable.** The same starting world and the same
//!   commands and rulings at the same times give the same result on any
//!   machine. See [`world`].
//! - **Cost follows activity.** Time moves by an [`agenda`] of what is due,
//!   not by sweeping the whole world on a fixed step, and history is handed
//!   to the host as [`events`] rather than piling up in the running state.
//! - **It stops before it hurts.** [`limits`] cap how large a world may
//!   grow, how much one call may do and how big a save may be, so a
//!   runaway run ends with a clear message and an intact world.
//! - **The promises are checked.** [`World::check`] proves them from the
//!   state alone, and the tests run it constantly.
//!
//! ## What it leaves to data
//!
//! No setting is built in: there are no named factions, goods, designs or
//! tuning numbers in this crate. A scenario supplies all of that through a
//! [`WorldBuilder`].
//!
//! ## What it leaves to the host
//!
//! Nothing here reads or writes files. Persistence goes through the small
//! [`storage::SimStore`] interface; [`storage::MemoryStore`] keeps
//! everything in memory.

pub mod actors;
pub mod agenda;
pub mod battles;
pub mod build;
pub mod catalog;
pub mod chain;
pub mod check;
pub mod command;
pub mod contracts;
pub mod crews;
pub mod deposits;
pub mod dice;
pub mod error;
pub mod events;
pub mod holding;
pub mod households;
pub mod ids;
pub mod industry;
pub mod knowledge;
pub mod layout;
pub mod ledger;
pub mod limits;
pub mod market;
pub mod marshals;
mod pairs;
pub mod parties;
pub mod places;
pub mod relations;
pub mod rounds;
pub mod routes;
pub mod rules;
pub mod rulings;
pub mod scenario;
pub mod snapshot;
pub mod spoils;
pub mod stewards;
pub mod storage;
pub mod supply;
pub mod tempers;
pub mod things;
pub mod time;
pub mod world;

pub use build::WorldBuilder;
pub use command::{Action, Command, Receipt};
pub use error::SimError;
pub use rulings::Ruling;
pub use scenario::Scenario;
pub use world::World;
