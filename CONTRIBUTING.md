# Contributing

Thanks for taking a look. This project is early — see the note at the
bottom of the [README](README.md) for honest context on where it's at and
how it's being built.

## Ground rules

- **Everything important is real.** This is the core design axiom of
  `adona-sim`: no fake inventories, no spawned units, no abstract "market
  level" standing in for actual goods. If you add a system, every item,
  unit, or credit it touches needs an owner and a place, and money only
  moves between accounts. `World::check()` proves this from the state
  alone — new features extend it, never work around it.
- **Determinism matters.** The same starting world plus the same commands
  must produce the same `World::digest()`. No floats in the state, no
  unordered iteration (hence `BTreeMap` everywhere instead of `HashMap`),
  and no randomness except through `Dice`, which derives every roll from
  the world's seed.
- **Changes come in as commands.** Anything an actor does goes through
  `World::apply`. A command either happens completely or is refused with
  the world untouched.
- **Everything that can grow has a limit.** A new kind of record gets a
  place in `Limits`, and whatever can add one checks there is room first.
  Reaching a limit stops the run with a clear message; it never changes
  what happened before the stop.
- **The simulation core stays engine-agnostic and setting-agnostic.**
  `adona-sim` must not gain a Bevy (or any engine) dependency, and must not
  hardcode names or numbers from any one game. Engine and game-layer code
  belongs in a separate crate (like `adona-game`) that consumes it.
- **New work goes in `crates/adona-sim`.** `crates/adona-sim-legacy` is
  frozen and only shrinks.

## Before opening a PR

1. `cargo test --workspace` — all tests should pass. If you add behavior,
   add a test that would fail without it. This codebase leans on
   integration tests that build a real small world and assert on real
   outcomes, not mocks (`crates/adona-sim/tests/core.rs`). Tests keep
   everything in memory; please do not add ones that write files.
2. `cargo clippy --workspace --all-targets` and `cargo fmt --check` should
   both come back clean.

## Known gaps / good first areas

See [`KNOWN_ISSUES.md`](KNOWN_ISSUES.md) and the "Where the rebuild stands"
section of the [README](README.md).

## License

By contributing, you agree your contribution is licensed under the same
terms as the project (see [`LICENSE-NOTICE.md`](LICENSE-NOTICE.md)).
