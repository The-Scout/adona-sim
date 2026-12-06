# Known Issues / Follow-ups

Tracked here in lieu of a GitHub remote. Move these to GitHub Issues once a
remote exists.

## Open

### The new core does not have a war in it yet

`crates/adona-sim` is being rebuilt from the ground up (see the README for
what is done). Until markets and war land there, the viewer and the demo
run on `crates/adona-sim-legacy`.

- Wages only flow one way so far. Households are paid for their work but
  have nothing to spend it on until markets arrive, so over a long run
  money collects with them.
- A job that runs short of something ends and says what was missing. It
  does not wait and try again by itself; that is on purpose (an idle
  factory should cost nothing), but it means something has to give the
  order again, and until faction decision-making lands that something is
  the host.
- People are a count of workers per place. They do not grow, shrink, move
  or need feeding yet, and a facility costs nothing to keep standing.
- Snapshots are JSON. Fine for now, bulky for a very large world; the
  format sits behind `World::snapshot` and can change without touching
  anything else.

### Legacy long-run behaviour

A soak test (`crates/adona-sim-legacy/tests/soak.rs`) now runs a
three-faction war economy for a thousand days and checks invariants,
reproducibility and that record counts stay bounded. It found and fixed a
slowdown that grew with the age of the world. What it also showed, and
what the rebuild exists to fix:

- Dead records and the whole event log stay in the running state, so cost
  and snapshot size still grow with history.
- Territory only changes hands through a battle, so forces standing on
  empty ground never take it.
- Money is created by taxation and nothing costs anything, so treasuries
  and armies grow without limit.

The viewer now puts limits around this (see "Safety limits" in the README):
it stops a run at a last day, a record count or a memory cap, and no longer
re-checks every invariant on every frame. The growth itself is still there
underneath. On the shipped seed a simulated day takes about fifty
milliseconds by year ten in an unoptimized build and keeps getting slower,
and memory grows by several megabytes a simulated year.

## Other known gaps in the legacy crate (not bugs, staged intentionally)

## Other known gaps (not bugs, staged intentionally)

- Formation deployment AI (`World::tick_faction_deployment` in
  `faction_ai.rs`) is a first-cut greedy rule: a formation stationed on its
  own controlled ground marches one hop, along the first route (by id) that
  leads to a site it doesn't control. There is no multi-hop pathfinding
  toward a specific objective, no retreat/refit logic for damaged
  formations, and no coordination between multiple formations converging on
  the same target.
- Convoy interception and stockpile raiding are not implemented as combat
  shapes; `AttackTarget` contracts against those target kinds still complete
  on caller assertion rather than verified outcome (`contracts.rs`).
- Market price discovery is a simple EMA over trade history; no explicit
  anti-manipulation or liquidity modeling.
- Intel rumor spread exists (`relay_intel`) but nothing yet automates rumor
  propagation on a schedule — it's caller-driven today.
- The Bevy GUI (`adona-game`) is an observer view only; no click-to-command
  interaction layer yet.
- The full cockpit/tactical mech-combat game described in
  `GAME_DESIGN_DOCUMENT.md` has no code yet — `combat.rs`'s RISK-style
  resolution is an explicit collapsed stand-in for it.
