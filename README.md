# ADONA: Warsim

A headless, engine-agnostic Rust workspace for simulating a strategic
economy and factional war — the foundation layer for ADONA, a mercenary
mech-combat game currently in preproduction. The war/economy simulation is
being built and shared first because it's the piece that doesn't need a
game engine, an art pipeline, or gameplay code to be useful on its own.

## What's here

The simulation core is being rebuilt on this branch. Both generations are
in the workspace while that happens:

- **[`crates/adona-sim`](crates/adona-sim)** — the new core. No Bevy
  dependency, no engine assumptions, and no setting built in: every good,
  design, actor and number comes from data. It keeps a small set of
  promises and checks them constantly:
  - every physical thing has exactly one owner and is in exactly one place,
    with parts in slots and cargo in containers nesting properly;
  - money only moves between accounts, so nothing is ever minted by
    accident;
  - nothing is made from nothing: goods come out of the ground or out of
    other goods, through a facility running a recipe that takes time, and
    the people who do the work are paid for it;
  - a market shows only what can be had from it: an offer sets real goods
    aside and a bid sets real money aside, and buying changes the owner
    while the goods stay where they are until something carries them;
  - the same starting world and the same commands give the same history on
    any machine, which makes saves small and rewinding exact;
  - a game can take a battle in hand, play it out itself and say how it
    went, and the world holds that to what is really there;
  - time moves by an agenda of what is due rather than by sweeping the
    whole world every day, so cost follows activity, not the age of the
    world;
  - nothing is written to disk unless the host asks for a checkpoint;
  - it stops before it hurts: limits on how large a world may grow, how
    much one call may do and how big a save may be, so a runaway run ends
    with a clear message and the world intact.
- **[`crates/adona-sim-legacy`](crates/adona-sim-legacy)** — the
  first-generation simulation, frozen. It still has the working economy,
  markets, contracts and faction war, and stays as a reference until the
  new core replaces each part. Its modules are deleted as that happens.
- **[`crates/adona-guard`](crates/adona-guard)** — a small guard for
  whatever program runs a simulation: it watches how much memory the
  program is using and how much the computer has left, and budgets real
  time, so a host can stop before the machine suffers.
- **[`crates/adona-headless`](crates/adona-headless)** — runs a scenario
  file with no window and prints a report of what happened. It uses the
  guard, caps how long a run may be, keeps no history in memory and writes
  nothing to disk.
- **[`scenarios/`](scenarios)** — scenario files. `three_leagues.json` is a
  small made-up one that shows the format: three leagues on a generated
  map, at war with one another, each with garrisoned towns that feed and
  clothe themselves and an unguarded quarry that is supplied from, and
  carts its stone to, the league's seat. `adona.json` is a first draft of
  the game's own: seven powers on a generated map, six of them at war
  with one another from the start and one in the middle that keeps the
  peace until it is crossed. Its names are the setting's; its numbers
  are placeholders to be tuned.
- **[`crates/adona-game`](crates/adona-game)** — a small Bevy app that
  renders a strategic observer view over the (for now, legacy) simulation:
  a map of sites, convoys, and formations, plus panels for treasuries,
  territory, contracts, and the event log. This is a debug/observer tool,
  not the eventual cockpit/tactical combat game.

Storage sits behind a small `SimStore` interface with an in-memory
implementation included. A database backend is an adapter to write against
that interface, not something the core depends on.

## Where the rebuild stands

Done in the new core: time and scheduling, the money ledger, things with
owners and holders, places joined by routes, parties that travel them and
can be found on the road at any moment, commands, events, snapshots,
rewinding, safety limits, and the consistency checker.

Industry is in too. A mine, a refinery and a factory are one kind of thing:
an object whose design lets it work by some method. Given a job, it runs a
recipe over and over: it uses up real inputs (from its owner's stock or
from a deposit in the ground), keeps workers from the local population
busy, pays their wages to the households of the place, and leaves what it
made when the time is up. Recipes are checked so that none can turn out
more matter than it takes in, tooling fitted to a facility lends it
capacity, and a generator builds a whole tiered chain of a material from
one description.

Markets are in as well. Offers and bids stand at places, each backed by
goods or money set aside for it, and trade the moment they agree, cheapest
or dearest first and oldest among equals. Nothing sets a price but the
people asking and bidding. The people of a place have needs given as data:
each shopping day they use up what they have, go short of what they lack,
and bid a share of their savings for more, so wages come back as spending.
How they live decides how many of them there are, where a scenario says
so: a day that leaves them short of nothing adds a little to their number,
and a day of want takes from it by as much as they went short. A people
grows until something it needs runs out, and no further. In the shipped
scenario that is about two in a hundred a year, and a quarry's people stop
growing at what its cart can bring them.
Whoever controls a place takes a share of the sales and wages paid there.
A ten-year run of one town keeps every coin accounted for, turns the whole
money supply over about eighteen times a year, and leaves nobody with a
treasury that keeps growing.

Standing instructions are in. An actor can leave a steward at a place with
a short list of duties: sell what is bid for, keep supplies on order with a
share of the treasury behind the bid, and run works until enough is in
stock. A steward can do nothing its actor could not order by hand at that
moment, so it is a convenience and never a way round a rule. The same
ten-year town runs on standing instructions alone, after three commands.

Hauling is in. A party can be put on a round: a list of stops it visits in
turn for ever, setting down its owner's goods at each, resting, and taking
up what that stop sends on. It travels real routes at its own speed and
carries what its carts can hold. A stop can keep some goods back, and can
send only enough to top the next stop up to a level, so a place is kept
supplied without being buried. A round keeps its timetable whether or not
there is a load, which means it can never wedge waiting for one.

So is a starting world as data. A scenario file names everything by key:
goods, designs, recipes, ways of living, actors, and kinds of site (who
lives there, what is in the ground, what works stand there, what their
owners have told their stewards, and what rounds set out from there). A
kind can refer to the seat of whichever realm a site falls in, so one
description of a quarry has every quarry supplied from, and carting to,
its own capital. Places can be put down by hand, or the
scenario can ask for a map to be laid out from its seed: sites scattered a
set distance apart, joined by routes that never cross, and shared out among
realms that each get a seat and the ground near it, with what lies beyond
everyone's reach left unclaimed.

The first piece of war is in: who is at war, and how ground changes
hands. Each actor says for itself whether it is hostile to another, and
two are at war while either is, so one can start a war and it takes both
to end it. A party can be told to hold the place it stands at. Ground that
is nobody's goes to the first to hold it, or the first to set works to
work on it. Ground that is someone's goes to
an enemy who holds it unopposed for a time the scenario sets; the owner
holding it too, or a second enemy turning up, stops the clock, and a claim
that is interrupted starts again from nothing. Taking a place changes who
controls it: who its taxes go to and who may dig its ground. In the
shipped scenario a league that marches a watch onto an enemy's unguarded
quarry has it five days later, and the quarry's old owner can no longer
cut stone there.

So is the first of what an army costs. A design can say how many people
it takes to work it, and a party of such things goes nowhere and holds
nothing until it is manned. The crew is raised from the workers of one
place, who are then not there for the fields and workshops to hire, and is
paid by the party's owner at that place's wage, to that place's
households, where the pay is taxed and spent like any other. An owner that
cannot meet a pay day loses the crew, and with it whatever ground the
party was holding. Nothing caps the size of an army; what an actor earns
and how many people it has do that.

And so is what an army uses. A design can list goods that one of it uses
up in every supply period while it serves in a party: rations, fuel,
shot, spares. On each supply day the party takes all of that from its
owner's goods, first from what it carries and then from what lies where it
stands, or it takes nothing and is out of supply. A party out of supply
can hold no ground until a supply day finds it everything again. It can
still move, which is how it gets back to its stores. So a garrison has to
be reached by whatever carries its supplies, and a force that marches onto
an enemy's ground has to bring its own. In the shipped scenario each watch
eats seven kilos of bread a week, the outlying posts are kept fed by a
cart from their league's seat, and the watch that marches on the quarry
packs its bread before it goes.

And there is fighting. Nobody is ordered into a battle: holding a place
is being ready to fight for it, so a battle is on wherever parties of two
actors at war are holding the same place, and it lasts until only one
side is left holding. A design says how much harm one of it does in a
round and how much it takes to destroy it. Each round both sides strike
at once; a side on ground it controls strikes harder by a share the
scenario sets. Harm falls first on whatever can take least, and what it
does not destroy stays with the thing that took it, into the next round
and every battle after. What falls is gone: what it carried lies where it
fell, and a share of its crew, also the scenario's to set, do not come
home, so a lost battle is paid for in a town's people. In the shipped
scenario a lone watch that marches on a garrisoned town is beaten off in
five days and the garrison is left badly mauled.

Last, the spoils. Whoever controls a place can take, by command,
everything an enemy has lying loose or set out for sale there: works,
stores, and what a fallen party left behind. A run under way is lost,
and nothing can be taken from an enemy who still has a party holding the
place. Only enemies can be robbed; what belongs to anyone else there,
the people of the place included, stays theirs. The steward the enemy
left there goes with what it ran: it is the taker's from then on, with
the same duties, unless the taker had one there already. A scenario can
say that taking a place takes all of this at once. In the shipped
scenario the league that takes the quarry gets the quarry face, the
stone already cut, the stores and the steward, and the quarry goes on
cutting stone for its new owner with the same people.

A game built on this can play a battle itself. The world works every
battle out in outline; a host that wants one fought in detail, with a
player in it, takes that battle in hand. From then on the world fights no
rounds of it and waits to be told what harm was done, which the host can
say as often as it likes until it hands the battle back or nobody is left
to fight. The world does not ask whether the result is likely, so a
player can win against any odds. It does hold the result to what is really
there: only something standing in that battle, with an enemy there to
have done it, can be harmed. What the host says then happens the way a
round of the world's own would: what has taken all it could falls, its
cargo is left lying, some of its crew do not come home, and ground changes
hands if nobody is left to hold it. This is not a command, because it is
nobody's decision, and nothing an actor or its steward can ask for reaches
it. It is recorded alongside the commands, so a saved game that includes a
battle somebody played rewinds and replays exactly.

What each actor knows is in. An actor knows a place as it is for as
long as it has someone there, which means while it controls the place or
has a party standing at it. The moment it has nobody there, what it knows
stops: it remembers who controlled the place and what forces stood there,
holding it or just standing by, as of that moment, and learns nothing new
until it is back or somebody tells it. One actor can tell another what it
knows of a place, and what is told is no fresher for the telling: it
carries the day it was seen and who passed it on. A scenario can start an
actor off knowing the whole map as it stands on the first day. In the
shipped scenario each league starts that way, the league that loses its
quarry knows who took it and with what, and the third league, with nobody
near, goes on believing the quarry is where it was. This is what whatever
decides for an actor is allowed to see.

Forces can be left to look after themselves. An actor can leave a
marshal standing orders for one kind of unit: how many are to guard each
place it controls, how many it may have under arms in all, and whether
whatever is beyond the guard takes the field. At every review the marshal
forms up what stands loose at the actor's places, mans it from the people
there and has it hold. With leave to strike it sends whole parties that
can be spared, first to any place of the actor's own that has an enemy at
it or too small a guard, and otherwise against the nearest enemy place
where it reckons it would win by the margin its orders ask for, carrying
the supplies they say to pack. A marshal can do nothing its actor could
not have ordered by hand, and it goes by what the actor knows, not by how
things are. A column judges the defenders by what was last seen of them,
and looks again when it arrives: if it finds more than it was sent to
beat it turns round and comes home, and what it saw is what the actor
knows from then on. It turns round too if the place has passed
meanwhile to someone its actor is at peace with and there is no enemy
left there to fight, or the new holder would mind. A marshal does not
send a column by a way that crosses the ground of someone at peace with
its actor who would take a party of that strength amiss. A garrison that
runs out of supply where nothing of
its actor's is lying goes back to the nearest of the actor's places that
can feed it, and the place it left, being short of its guard, is where
the next party that can be spared is sent, with its own supplies packed.
In the shipped scenario each league has an armoury at its seat that turns
dressed stone into watch companies, and a marshal. Left alone, the first
watch each league raises goes to guard its own quarry; the next ones
march on each other's quarries, find them guarded, and come back; and
inside a hundred days three places have changed hands with nobody giving
an order. By the end of the first year one league is down to a single
place, and the other two face each other for the nine years after that
without either thinking it can win anywhere.

An actor can also keep the peace by being dangerous to break it with. It
says ahead of time what done to it makes it hostile to whoever did it:
being made war on, having a party told to hold its ground, or having a
party over a set strength come to a place it controls. And it says how
long that lasts. Until then it is at war with nobody, so its marshal has
nobody to march on and it takes no part in its neighbours' wars. Once
crossed, it is at war with whoever crossed it and its marshal sends all
it can spare at them. A grudge that has an end ends by itself, though not
while the other still stands on its ground.

`scenarios/adona.json` puts all of this to work at once. Each of six
powers has a capital that feeds itself, mines that refine what they dig
and cart it home, works at the capital that turn it into units, and a
marshal. The seventh makes its own from what is under its feet, pays
nobody, and has a temper. Left to run for ten years with nobody giving an
order, the six fight some thirty battles and as many places change
hands in the first three years; after that the fronts stand still, for
the same reason as in the smaller scenario. Treasuries stay within what
the economies bring in, the weakest power is down to two places, and the
seventh is never provoked. Have one of the six make war on it and it
comes out with everything it can spare and takes that one's ground,
leaving the other five alone.

Still to move over from the legacy crate: contracts. A marshal is the
hands and not the head: it carries out standing orders, and nothing yet
changes those orders, makes peace, decides what to build, or sets up a
supply round.

## Safety limits

A run cannot grow until the computer gives out. It stops first, says which
limit it reached, and leaves the world as it stood.

- **In the new core**, a world carries `Limits`: how many records of each
  kind it may hold, how much work one call may do, and how large a
  snapshot may be. The defaults keep a completely full world to roughly
  two gigabytes of memory. Limits never change what happens in a run, only
  whether it goes on, so they are not part of a save.
- **In the headless runner**, a run is refused if it asks for more days
  than its limit, and ends early if it takes too much real time, if the
  program's memory or the computer's free memory passes the guard's
  limits, or if the world reaches one of its own. The limits are data: see
  `adona-headless --help`.
- **In the viewer**, stepping stops at a last day, at a record count, when
  the viewer's own memory passes a cap, or when the computer as a whole is
  running short of free memory. Long requests are stepped a short burst at
  a time, so the window stays responsive and has a Stop button.

The viewer's limits are the `limits` block at the top of
[`world_seed.json`](crates/adona-game/assets/world_seed.json). Change a
number there and run again; nothing needs recompiling.

## Getting started

```
cargo test --workspace                          # run the full test suite
cargo run --example haul -p adona-sim           # new core: a quarry, its paid hands, a haulier and a town market
cargo run -p adona-headless -- scenarios/three_leagues.json --days 720
                                                # new core: a scenario file run for two years, with reports
cargo run -p adona-headless -- scenarios/adona.json --days 3600 --every 360
                                                # new core: the seven-power scenario for ten years
cargo run --example demo -p adona-sim-legacy    # headless day-by-day narration (legacy)
cargo run -p adona-game                         # the Bevy strategic observer GUI (legacy)
```

Known gaps and open questions are tracked in [`KNOWN_ISSUES.md`](KNOWN_ISSUES.md)
rather than left silent.

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at
your option. See [`LICENSE-NOTICE.md`](LICENSE-NOTICE.md) for intent around
how this may evolve (short version: existing releases keep their
permissions either way, and the engine-agnostic simulation crates are meant
to stay open).

## Contributing

See [`CONTRIBUTING.md`](CONTRIBUTING.md).

## Design docs

The broader game design material (world, factions, narrative, full
gameplay-loop design) lives in `docs/design/` locally and is intentionally
`.gitignore`d — this repo is the public, engine-agnostic simulation crate;
the game built on top of it is a separate, private effort for now.

---

Yes I know I'm using AI to work on this, I'm going to be doing my best to make sure this project isn't slop, but I have LITTERALLY just started learning coding, and rust yesturday. this project has been in preproduction for a few months, its the start of a combined arms mercenary simulator, but the Warsimulation part is what I'm working on first, because its what AI can currently tackle, this is meant to be an engine agnostic rust crate I'm giving to the community, so anyone can make a game that has a backing of:

1. a turn based economy, with provenance tracking per item.
2. A factional war simulation where factions compete to form frontlines, and try to capture eachother's territory.
3. a postgres or Sqlite backend that helps simulate a living economy, with supply and demand, and other factors leading to a realistic production

This part was hand typed.
