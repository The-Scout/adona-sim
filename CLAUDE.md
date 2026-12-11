# Working rules for this repository

These rules apply to every session, not just the one that wrote them. They
override the general instinct to take the fastest path to today's ticket
when that path would hardcode something game-specific into generic engine
code.

## Where the code is during the rebuild

The simulation core is being rebuilt. Until that is finished there are two
generations in the workspace:

- **`crates/adona-sim`** is the new core and the only place new simulation
  work goes. Read its `lib.rs` and `world.rs` module docs first.
- **`crates/adona-sim-legacy`** is the first-generation sim, frozen. Do not
  add features to it. It is a behavioural reference, and each module is
  deleted when the new core replaces it. `crates/adona-game` still runs on
  it.
- **`crates/adona-guard`** is for hosts, not for the core: it reads the
  machine's memory and the clock so a program running a simulation can
  stop in time. The core must never depend on it, because the core must
  never read a clock or the machine.

Every rule below applies to the new core. Where a rule points at a file as
its worked example, that file is in `crates/adona-sim-legacy` unless it
says otherwise; the new core's own examples of the same patterns are
`build.rs` (plain spec structs in, real ids out), `chain.rs` (a generator
that builds a whole tiered chain from one spec and returns its ids),
`things.rs` (an index built so nothing rescans the world), `ledger.rs`
(checked arithmetic, validate before writing), `industry.rs` (a process
that plans a whole step, refuses it if anything is missing, and only then
changes the world, with one wake booked and no polling), `market.rs`
(whatever backs a promise is set aside when the promise is made, so
keeping it later cannot fail), `stewards.rs` (automation that acts only
through the mechanics a command would use, so it can do nothing its actor
could not), `households.rs` (a change too small to be a whole anything is
kept as a tally in exact parts until it is, so nothing is lost to rounding
and no fractions are stored), `rounds.rs` (a standing process that books a wake only while
it has something to wait for, and is brought back by another process's
event instead of polling), `holding.rs` (a rule kept true by looking
again at just the places a change touches, with the checker proving from
the state alone that no place was missed), `crews.rs` (a cost paid in
real people and real money, with the consequence of not paying built in
so that no cap needs writing), `supply.rs` (a recurring cost taken
whole or not at all, so a party is never left half supplied and a
shortage is reported once, when it starts), `battles.rs` (everything
measured before anything is changed, and everything that ends at one
moment ended before the consequences are worked out once, so the result
never depends on which side is looked at first), `spoils.rs` (a command
that is the whole mechanism, and a rule that only decides when it is
used without being asked), `knowledge.rs` (what is true now is read
from the world and never copied, and a record is written only at the
moment it stops being true, so knowing costs nothing while watching), `marshals.rs` (automation
that decides from what its actor knows and never from the world as it
is, looks again once it is where it can see, and builds what every
place of one review needs to ask once and shares it),
`tempers.rs` (a choice an actor makes ahead of time, looked up only by
the mechanic that does the thing it is about and carried out through
what the actor could have ordered by hand, so nothing watches for it),
`rulings.rs` (a second door for what a
host played out itself: kept apart from commands because it is nobody's
decision, held to what is really there, carried out by the same code
the world's own working uses, and recorded so a replay gives the same
world), `rules.rs` (a world-wide
setting that is off until the scenario sets it, so no number in the core
belongs to any one setting), `layout.rs` (a generator that is a pure
function of the dice and a spec, and returns a plan for the caller to
build from) and `scenario.rs` (content named by key in data, with every
unknown name reported along with where it was written).

A host that runs the new core follows `crates/adona-headless`: it uses
`crates/adona-guard`, caps how long a run may be, keeps no history in
memory and writes nothing to disk. Generic scenario files live in
`scenarios/`; the game's own scenario is data in the gitignored `setting/`
folder and never goes into the core.

## The setting stays out of this repository

This repository is public. The game's setting (faction, place and unit
names, how the powers behave, the opening, tier names, design notes) is
kept out of every tracked file: code, comments, tests, data, docs and
commit messages. It lives in two gitignored folders: `docs/design/` for
design documents and `setting/` for the data the game is built with (its
world seed, its scenario, and the tests that check them). Committed code
and tests use only the generic examples (`scenarios/three_leagues.json`,
`crates/adona-game/assets/world_seed.example.json`); `build.rs` in
`adona-game` and `adona-headless` picks up `setting/` when it is present.

## Build everything modular, generic, and expandable

Every system added to this repo should be designed to grow into both
ADONA's full game and other people's games — not just to satisfy the
request in front of you. Before writing a new mechanism, ask: **could a
different game reuse this with different data?** If yes, it belongs in
`crates/adona-sim` as a parameterized mechanism (config struct in, real
handles out), never as ADONA-specific names/numbers baked into logic.

This is not a new aspiration — the design notes already say the economy
crate should be "clean enough to socket into other projects." That principle is now a hard rule enforced for *all* new work,
not just the systems that happened to be built with it in mind.

### Where things belong

- **`crates/adona-sim`** — generic, reusable simulation machinery. No
  ADONA-specific content: no hardcoded faction names, material names, tier
  counts, or magic numbers tied to Adona's lore. Every mechanism here should
  be usable by a project that has never heard of ADONA.
- **`crates/adona-game`** — thin ADONA-specific glue and content. Game
  flavor (faction names, doctrine, material names, tier names, map layout)
  lives in data files (the world seed; see `build.rs`), loaded through a
  schema (`src/seed.rs`), not hardcoded in Rust logic. If you're tempted to
  write a Rust `for` loop over "the 5 materials" or "the factions," that
  count and those names should come from data, not a literal in the loop.

### How to build it

- Prefer **config-struct-in, handles-out generator functions** over one-off
  content scripts. A function that builds a repeated pattern (a tiered
  production chain, a formation template, a market) should take a spec
  struct and return the real typed IDs it created, so a caller can wire
  them up without the generator knowing anything about who's calling it or
  why.
- Prefer **generic tick phases and mechanisms** over feature-specific
  special-casing. If a new behavior only fires for one particular faction,
  material, or mission, it's very likely the wrong shape — find the general
  rule it's an instance of instead.
- When a new feature needs the same *shape* of thing an existing feature
  already built (e.g. equipment/weapon components will need the same
  raw-material -> tiered-component pipeline mechs use), reuse and extend the
  existing generic mechanism rather than duplicating it with different
  hardcoded numbers.

### Worked example

`crates/adona-sim-legacy/src/content.rs`'s `generate_tiered_material_chain` (added
alongside this rule) is the pattern to match: it takes a `TieredChainSpec`
(material name, tier names, quantities, durations — all caller-supplied,
none defaulted to anything ADONA-specific) and returns a
`TieredChainHandles` of real `CommodityId`/`ComponentDefId`/`RecipeId`
values. `crates/adona-game/src/seed.rs` calls it once per material listed
in the world seed, supplying that seed's materials and tier names. A
different game
would ship a different JSON and a different tier count through the exact
same function.

`crates/adona-sim-legacy/src/balance.rs`'s `BalanceConfig` (added in the same pass
that removed the `combat.rs`/`locations.rs`/`production.rs` hardcoded
percentages it replaces) is the matching worked example for *numeric
tuning* rather than *content generation*: combat power-per-kind, quality
multipliers, defender/attrition/capture percentages, population
growth/unrest thresholds, and the production quality-roll distribution all
live there instead of as bare literals in tick-phase logic. `World::new`
uses `BalanceConfig::default()` (ADONA's own numbers, so existing callers
are unaffected); `World::new_with_balance` takes a caller-supplied one, and
`crates/adona-game/src/seed.rs` threads an optional `balance` block from
the world seed through it (`#[serde(default)]`, so omitting it keeps
ADONA's numbers). A new gameplay-deciding constant should be added to
`BalanceConfig`, not hardcoded into the module that consumes it — the same
test applies as content: could a different game or scenario legitimately
want a different number here without recompiling? If yes, it's a
`BalanceConfig` field, not a `const`.

## Everything should be data-driven

This generalizes the modularity rule above from "content" (faction names,
materials, tiers) to *any* tunable number or behavior parameter. If you
catch yourself writing a bare numeric literal into engine or game logic —
a quantity, a duration, a percentage, a threshold, a chance-per-day — stop
and ask whether it's a genuine invariant of the simulation or an actual
tunable that should vary by scenario.

- **Genuine invariants** (rules the simulation's design depends on, like
  `MECH_COMPONENT_SLOTS == 5`) can stay as named `const`s in `adona-sim`,
  documented as deliberate product rules.
- **Everything else is data.** Economy tuning (mine yields, refine/convert
  quantities, durations), world-seed numbers (population, tax rates,
  starting treasuries), doctrine parameters — these belong in the data file
  that already exists for the purpose (the world seed's `economy` block
  is the template to extend, not to work around) or a new one, never a
  literal buried in a function body.
- Rule of thumb: **if changing the number requires a recompile, ask whether
  it should have only required editing a JSON file instead.**

## Follow Rust best practices

Match the patterns already established in this codebase — don't regress
them when adding new code:

- Prefer `Result<T, SimError>` over panicking for anything that can fail
  from real-world input (unknown ids, insufficient stock, invalid state
  transitions). Reserve `.unwrap()`/`.expect()` for cases that are true
  programmer errors or already validated earlier in the same call — and say
  so in a comment when it isn't obvious why the unwrap is safe.
- Use the newtype id pattern (`ActorId`, `LocationId`, etc., via the
  `define_id!` macro in `ids.rs`) for anything that could otherwise be
  confused with a bare `u64`. Never pass raw integers between domains.
- Keep state in `BTreeMap`/`BTreeSet`, never `HashMap`/`HashSet`, for
  anything that feeds `World::tick()` or `state_digest()` — iteration order
  must stay deterministic (see `world.rs`'s determinism contract). This is
  not a style preference; using a `HashMap` here is a correctness bug.
- Run `cargo clippy --workspace --all-targets` and `cargo fmt --check`
  before considering a change done. Fix warnings rather than silence them;
  an `#[allow(...)]` needs a comment explaining why the lint doesn't apply.
- Write doc comments (`///`) that explain *why*, not *what* — the existing
  modules (`production.rs`, `combat.rs`, `war.rs`) are full of good
  examples. A comment that just restates the function's name in prose isn't
  worth writing.
- Avoid needless `.clone()` in tick-path code. When a clone is genuinely
  required (e.g. to end a borrow before a mutating call), a short comment
  saying why saves the next person from "optimizing" it back into a
  borrow-checker error.
- Match the module-per-domain layout already established (`combat.rs`,
  `markets.rs`, `production.rs`, `locations.rs`, etc.) — a new system gets
  its own module rather than growing inside an unrelated one.

## Hardening: validate values, avoid unnecessary writes

This runs on a real machine against a real SSD, and `crates/adona-sim`'s
event log and lot/component history are append-only by design (provenance is
never deleted — see `world.rs`'s module docs). Both facts mean the same
discipline applies to every new tick phase, storage adapter, or content
generator:

- **All arithmetic on accumulated quantities (money, stock, percentages, day
  counts, tiers) must be validated against overflow/underflow.** Use
  `checked_*`/`saturating_*`, or an explicit bounds check immediately before
  the operation in the same scope (not "checked earlier in a different
  function and trusted to still hold"). Raw `-`/`+`/`*` on `u64`/`i64`
  derived from world state is a bug waiting for the one input path that
  doesn't go through the guard. `crates/adona-sim/src/ledger.rs` and
  `crates/adona-sim/src/things.rs` are the reference examples to match.
- **Everything that can grow has a limit, and a limit only ever stops.**
  The owner must not be able to crash their computer by running this. In
  the new core that means: a new kind of record gets a `Resource` and a
  field in `Limits` (`crates/adona-sim/src/limits.rs`); the builder and
  any command that can add one call `room_for` before changing anything;
  anything a wake can grow is covered by `within_limits`. Limits are
  checked between instants and never inside one, so a stopped world is
  exactly the world an unlimited run would have had at that moment, and
  they stay out of the saved state and the digest. Never make a limit
  change what happens (dropping, clamping or skipping to stay under it):
  refuse or stop instead, with an error that says which limit and what to
  do. The same goes for hosts: unbounded lists, logs, queues and per-frame
  whole-world scans are bugs. `crates/adona-game/src/run.rs` is the
  host-side example.
- **Never write a zero-effect record.** Don't create a zero-quantity lot,
  push an event for something that didn't actually change, or start a
  production job whose output is empty — every write should correspond to a
  real state change, both because fake writes violate the "everything
  important is real" axiom and because this is genuinely disk I/O once
  persistence (`storage.rs`) is in the loop.
- **Don't rescan a world-size collection inside a nested loop.** If a tick
  phase loops over formations/factories/cities/goals and, for each one,
  iterates all of `self.lots`/`self.assets`/`self.components`/
  `self.buy_orders`/`self.sell_listings` again, that's an O(n²)-shaped bug
  that gets worse every simulated day as the world grows. Build the index
  you need once per tick (a `BTreeMap` keyed by whatever you're filtering
  on) before the outer loop, the same way `production.rs`'s
  `tick_factory_auto_production`, `faction_ai.rs`'s `tick_faction_ai`, and
  `markets.rs`'s `tick_market_matching`/`tick_civilian_demand` do. When in
  doubt: name what grows without bound as the game runs (days, factions,
  lots, formations) and make sure no phase's cost multiplies two of those
  together.

## Process notes

- **Audit for disk wear before running anything.** Before running code or
  tests, look at what the run will write (build output, logs, saves,
  snapshots, temporary files) and cut or redirect what is not needed.
  Compiling is fine. The simulation keeps its state in memory and writes
  nothing unless a host asks for a checkpoint; tests never write files.
  Keep it that way, and do not rebuild from scratch when an incremental
  build will do.

- **Verify by actually driving the simulation, not just checking it
  doesn't crash.** A GUI that launches without panicking is not evidence
  the simulation is doing anything meaningful. Step days forward and watch
  the actual numbers (population, treasury, production events) before
  declaring an economy/simulation feature done.
- Large or architecturally significant changes should go through plan mode
  before code is written — see the plan file convention already in use in
  this project's sessions.
