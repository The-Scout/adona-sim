# Known Issues / Follow-ups

Tracked here in lieu of a GitHub remote. Move these to GitHub Issues once a
remote exists.

## Open

### The new core does not have a war in it yet

`crates/adona-sim` is being rebuilt from the ground up (see the README for
what is done). Until war lands there, the viewer and the demo run on
`crates/adona-sim-legacy`.

- Nothing in the new core decides what an actor wants yet. A steward
  carries out standing instructions (sell what is bid for, keep supplies
  on order, make to stock), but the instructions are fixed when they are
  given: nobody builds new works, changes what is made, sets out to take
  ground or answers an attack until faction decision-making lands.
- Stewards only sell to bids already standing and only bid with a share of
  the treasury, so prices are set by what buyers can afford and never by
  what a seller asks. That keeps money going round, and it means a seller
  never holds out for a better price than its floor.
- Nothing fights. A party told to hold a place stops an enemy's claim by
  being there and holding too, whatever the two parties are made of, and
  a single cart can hold a town against an army. Strength, engagements
  and losses are the next piece of war.
- Being out of supply costs a party its hold on ground and nothing else.
  Its crew does not go home, it moves as fast as ever, and nothing wears
  out. Once it is supplied again it does not go back to holding by
  itself: somebody has to order it to. What want of supply does to a
  party in a fight comes with fighting.
- A party draws its supplies only from what it carries and from its
  owner's goods lying where it stands. It does not buy for itself at a
  market, take from an ally or live off the land, and nothing sends
  supplies after a force on the march unless a round was set up to.
- What a design lists as upkeep is on top of what its crew eats. The
  crew's people are still counted among their home's households and are
  fed there, however far away the party stands.
- A crew that is sent home or goes unpaid is back among its home's
  workers at once, however far away the party stands. People are counted
  and not followed, so there is no walk home.
- A crew is as many people as the party's members took when it was
  raised. To change the members, send the crew home first. Nothing yet
  raises a crew from more than one place, or moves a crew to a new home.
- Taking a place changes who controls it and nothing else. The works
  there still belong to whoever owned them, and their owner's stewards
  and rounds carry on there as far as the rules let them (they can no
  longer dig the ground). Nothing is seized.
- A scenario can put a garrison on ground that is nobody's, and that
  ground is then its owner's from the start. Building on free ground does
  not claim it yet, because nothing can be built yet.
- Being at war does not stop two actors trading with each other or using
  the same road, and parties of enemies pass each other untouched.
- Goods move between places only by hand or on a round that somebody set
  up. A round is a fixed timetable: it does not look for a better price
  elsewhere, pick its own stops, or add carts when one is not enough, and
  nobody sets one up unless a command or the scenario says so. In the
  shipped scenario each quarry has a round to its league's seat; the
  stone it brings piles up there, because nothing uses stone yet.
- A buying duty with no ceiling bids whatever its share of the treasury
  comes to for each unit lacking, so a rich actor short of a little bids
  a fortune for it. Give such a duty a ceiling (`at_most`). Nothing works
  out a fair ceiling by itself yet.
- A works whose steward keeps less than two runs' worth of an input on
  order runs short at the end of each run, stops, and is only started
  again at a later review, so it loses days. Keep at least two runs'
  worth on order. Nothing warns about this.
- A job that runs short of something ends and says what was missing. It
  does not wait and try again by itself; that is on purpose (an idle
  factory should cost nothing). A steward with a duty to keep the works
  going gives the order again at its next review.
- A generated map is flat ground: sites and routes, with no terrain,
  rivers or coast, and a route's length is the straight distance times a
  factor from the scenario. A realm's ground is whatever lies nearest its
  seat along the routes.
- An order stands until it is met or withdrawn. There is no expiry, and
  nothing yet stops an actor dealing at a place it has no way to reach or
  no right to trade in; that waits on what actors know and how they stand
  with each other.
- The people of a place go short when what they need is not there, and
  say so, but nothing follows from it yet: they do not grow, shrink, move
  or lose patience. A facility costs nothing to keep standing.
- What is in the ground never grows back, so anything that should renew
  itself (a harvest, a forest) has to be given as a very large deposit for
  now.
- A controller only taxes money in the currency its own treasury is kept
  in. Scenarios so far use one currency.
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
