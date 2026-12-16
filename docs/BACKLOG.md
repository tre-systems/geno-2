# Backlog

Ordered, honest next work, highest-impact first. No status history — see git for what changed. File hints in parentheses.

## P2 — dependencies & upgrades

- **Major `rand` / `wgpu` upgrades.** `glam` and the `wasm-bindgen` / `web-sys` / `js-sys` family track current releases compatible with `wgpu` 29; upgrading `wgpu` past 29 or bumping `rand` / `getrandom` (which alters seeded note sequences unless replaced with a deterministic PRNG — see P3) requires retuning/validation by ear and shader/API review. (`Cargo.toml`, `src/core/music.rs`)

## P3 — polish & housekeeping

- **GPU timestamp profiling.** A debug-flagged `QuerySet` per pass so frame-time budgets and adaptive scaling can be measured per GPU pass, not inferred from total `dt`. (`src/render.rs`)
- **Persistent voice pool (low priority).** A polyphony cap (`MAX_POLYPHONY`) already bounds the worst case. A persistent-voice pool with voice-stealing would also remove per-note oscillator allocation, but at ~3 notes/sec the churn is negligible and a persistent oscillator changes the attack/timbre. (`src/audio.rs`)
- **Drop `rand` / `getrandom` for an inline seeded PRNG.** The engine only uses `StdRng::seed_from_u64` (pure determinism), so a ~10-line PCG removes ~6 transitive crates and the JS-entropy shim — but it changes the generated sequences, so retune by ear. (`src/core/music.rs`)
- **Configurable scheduling grid** (16th notes, triplets, dotted) instead of the fixed eighth-note grid; **per-voice filtering / configurable ADSR**. (`src/core/music.rs`, `src/audio.rs`)
- **Housekeeping.** A `twiggy` size budget for the compiled WASM binary.

## Constraints (intentional)

See [AGENTS.md](../AGENTS.md) for the project's intentional constraints — deliberate design rules, not gaps to fill here.
