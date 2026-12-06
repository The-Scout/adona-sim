# Known Issues / Follow-ups

Tracked here in lieu of a GitHub remote. Move these to GitHub Issues once a
remote exists.

## Open

### The new core is not finished, and the viewer is not on it yet

`crates/adona-sim` is being rebuilt from the ground up (see the README for
what is done). It has an economy and a war in it, and standing orders
that keep both going unattended. Until the viewer is moved over, the
viewer runs on `crates/adona-sim-legacy`.

- Nothing in the new core decides what an actor wants. A steward carries
  out standing instructions (sell what is bid for, keep supplies on
  order, make to stock) and a marshal carries out standing orders (guard
  what is held, send what can be spared), but both are fixed when they
  are given: nobody builds new works, changes what is made, makes peace
  or war, or gives a marshal different orders as a war goes well or
  badly.
- A marshal musters and marches one design. Mixed forces, and parties
  with anything else in them, are left to commands.
- A marshal sends whole parties. It never splits one, so a column that
  has taken a place stays there whole however many it is, and it never
  joins two into one.
- A column decides once, when it arrives, whether to hold. It does not
  break off a fight that turns against it, and a garrison does not
  leave a place it can no longer hold.
- A column that turns back goes to the place it set out from, even if
  that place has been lost in the meantime, and then stands there
  doing nothing. One whose crew goes home unpaid on the road stops
  where it is for good.
- A marshal keeps its garrisons supplied only by changing them over. A
  column packs what its orders say and after that eats what its owner
  has lying where it stands. Where that is nothing it goes out of
  supply, holds no ground, and at the next review marches back to the
  nearest of its actor's places that has a supply period's worth
  lying; only then is another party sent to the place it left, which
  stands unguarded in between. Nothing carts supplies out to a
  garrison unless somebody sets up a round. A marshal with no leave to
  strike sends nobody back, and its unsupplied garrisons stay put.
- A marshal never sends anyone just to look. What its actor remembers
  of an enemy's place is what one of its parties last saw there, however
  long ago, so a place that has been stripped since is never tried
  again. In the shipped scenario this, and every league having the
  same one kind of unit, is why the war stops moving after a year.
- A temper makes its actor hostile and that is all. It does not
  measure what was done: one party told to hold one place rouses it as
  surely as an invasion, and how hard it answers is whatever its
  marshal's orders already were.
- Trespass is judged a party at a time, as each arrives at or passes
  through a place. Ten small parties come in unminded where one large
  one would not, and a party formed inside from what was carried in is
  not noticed at all.
- A grudge that has an end is kept alive only by the other still
  holding a place the actor controls. Ground already lost does not
  count, so an actor with a short memory forgives being robbed of it.
- A marshal weighs another's temper in two ways only. It will not
  send a column by a way that crosses ground it knows to be a
  peaceful neighbour's who minds that strength, and a column that
  finds the place it was sent to has become such a neighbour's comes
  home. It goes by what its actor knows, so a column can still walk
  into ground that changed hands since. Nothing decides to risk a
  temper on purpose, and tempers are taken to be known to everyone.
- `scenarios/adona.json` is a first draft and its numbers are
  placeholders: what each unit costs, weighs and is worth in a fight,
  which grade of material units are built from, how many people live
  where, how rich each power starts, and each marshal's orders, which
  stand in for a doctrine. Every power fields one kind of unit beyond
  its starting garrison. The middle power makes its units in one step
  from what is in the ground. After the third year nothing moves, for
  want of scouting (above).
- Nothing can be taken from an actor one is not at war with, so there
  is no robbing it short of provoking it. Coming to look, with less
  than it minds, is all that can be done quietly.
- A marshal packs a column's supplies from whatever its actor has
  lying at the place, without leaving any for the guard that stays.
- Two actors with the same orders and the same news make the same
  move on the same day. Columns from different places are not timed to
  arrive together, and nobody guesses what a third party is about to
  do.
- The odds a marshal reckons are strength times what can be taken, on
  both sides, as last seen. It does not allow for the edge the
  defender's own ground gives beyond what showed in that strength, for
  harm already taken mending (it never does), or for reinforcements.
- Stewards only sell to bids already standing and only bid with a share of
  the treasury, so prices are set by what buyers can afford and never by
  what a seller asks. That keeps money going round, and it means a seller
  never holds out for a better price than its floor.
- A battle is only ever over ground. Parties fight when both are
  holding the same place; a party on the road, passing through or
  resting on its round cannot be attacked, so nothing is intercepted,
  pursued or raided, and a force can always walk away from a fight.
- A battle has no luck in it and no ground but the home edge. The same
  forces always get the same result, nothing is fortified or dug in,
  and a design's grade does not change how it fights.
- Harm is never mended. A thing keeps what it took until it is
  destroyed; repair needs a mechanism of its own.
- What falls in battle leaves no wreck. Its cargo and fitted parts are
  left lying, undamaged; the thing itself is gone. Nothing is captured.
- A side with several enemies shares its harm evenly among them,
  however big or small each is.
- What an actor knows of a place is who controls it and what forces
  stand there. It does not know what goods lie there, what is for sale,
  what the works are making or how the people are faring, and it knows
  nothing of parties on the road, its own aside.
- An actor sees a place only by controlling it or having a party at it.
  Nothing sees from a distance, nothing scouts except by going, and a
  party passing through a place sees it for that instant. Owning works
  at a place, or having a steward there, shows the actor nothing.
- Telling is free, instant and always true. Nothing is sold, nothing is
  garbled on the way, nobody lies, and an actor tells only by command:
  allies do not share what they see unless told to.
- Nothing forgets. What was seen years ago is kept, with its date, until
  something newer replaces it.
- A host can take only a battle in hand, and can say only what harm was
  done in it. It cannot yet say that something was captured, that goods
  or shot were used up beyond the usual supply, or how many of a crew
  lived: a share of every fallen thing's crew dies, as the scenario
  sets, however the fight was played. Retreating is not part of a
  ruling either; it is the owner's command to stand down or march off.
- A battle in hand stays in hand until it is handed back or ends. If
  it ends and enemies meet on the same ground again, that is a new
  battle and the world fights it unless the host takes it too. Nothing
  tells a host that a battle it might want has begun except the event.
- The world does not judge whether what a host says happened was
  likely, only whether it was possible. That is deliberate: a player
  must be able to win against the odds. It also means a careless host
  can decide any battle it has taken.
- People who die with their thing are gone from their home's workers
  and that is all. Nothing mourns, flees or thinks worse of whoever
  sent them, and their home makes the loss good only as fast as any
  people grows.
- Being out of supply costs a party its hold on ground and nothing else.
  Its crew does not go home, it moves as fast as ever, and nothing wears
  out. Since holding is fighting, a party that runs out in a battle
  drops out of it unharmed rather than fighting on weakened. Once it is
  supplied again it does not go back to holding by itself: somebody has
  to order it to.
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
- Seizing is all or nothing for each enemy at a place: everything they
  have lying or on offer there, with no picking and choosing. It takes
  no time and no hands, so a controller with nobody at the place can
  still seize, and what an enemy's party carries is out of reach however
  small the party. Bids the enemy has standing there, and the money set
  aside for them, are not touched.
- Whoever seizes a place's works takes over the steward that ran them,
  with its duties exactly as the loser left them, unless the taker had
  a steward of its own there. Nothing looks those duties over. Until
  the taker gives its own it buys, sells and makes what its enemy
  chose, with its own money, and a duty to sell the stores that were
  taken sells them. A loser's steward that stays (because the taker
  had one) forgets the works it lost.
- Nothing else goes with a place. The loser's rounds still call there,
  and what they unload is the loser's until it is seized in its turn.
  Nobody carts the taker's stores to it, so a taken quarry cuts stone
  and pays its people, who then have money and no bread to buy.
- Where taking a place does not take its spoils (the scenario's choice),
  the works there still belong to whoever owned them, and their owner's
  stewards carry on as far as the rules let them: they can no longer dig
  the ground.
- A scenario can put a garrison on ground that is nobody's, and that
  ground is then its owner's from the start. Works set to work on free
  ground take it too, but works cannot be put up on the spot: they are
  made where there is something to make them and carted in, and nobody
  yet decides to do that.
- Being at war does not stop two actors trading with each other or using
  the same road, and parties of enemies pass each other untouched.
- Goods move between places only by hand or on a round that somebody set
  up. A round is a fixed timetable: it does not look for a better price
  elsewhere, pick its own stops, or add carts when one is not enough, and
  nobody sets one up unless a command or the scenario says so. In the
  shipped scenario each quarry has a round to its league's seat, where
  the armoury uses the stone it brings.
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
- A people's number follows how they eat and nothing else. They do not
  move to where life is better, lose patience, or have any age or trade:
  a place grows or shrinks where it stands, and one that falls to
  nobody stays empty. Those away serving in a crew are neither lost to
  want at home nor fed in the field beyond what their thing's upkeep
  lists. What a dwindling people had saved stays with those who are
  left.
- A facility costs nothing to keep standing.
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
