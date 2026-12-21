# Geno-2 — Architecture

> Scope: how the code is organized and how one frame of audio + video is produced. Geno-2 is a single Rust crate (`app-web`) compiled to WebAssembly: a generative music engine, a WebAudio FX graph, and a fullscreen WebGPU shader, wired together by one `requestAnimationFrame` loop. The same engine also drives the default **instrument surface**, a separate **control panel**, and an **offline render** (deterministic WAV export), documented in their own sections below.

![System overview](diagrams/system-overview.png)

## Stack

| Layer        | Choice                                  | Notes                                                            |
| ------------ | --------------------------------------- | --------------------------------------------------------------- |
| Language     | Rust (edition 2021)                     | 26 modules + 2 WGSL shaders, one crate (`app-web`)             |
| GPU          | `wgpu` 29 (WebGPU)                      | Fullscreen waves pass + bloom/composite; no WebGL fallback      |
| Shaders      | WGSL                                    | `waves.wgsl` (scene), `post.wgsl` (bright-pass, blur, composite) |
| Audio        | WebAudio via `web-sys`                  | Procedural synthesis + FX graph; no audio samples shipped       |
| Math / POD   | `glam`, `bytemuck`                      | Vector math; `#[repr(C)]` uniforms cast straight into buffers   |
| RNG          | `rand` (`StdRng`) + `getrandom` (`js`)  | Per-voice seeded generators                                     |
| WASM         | `wasm-bindgen` + `web-sys`              | Canvas, pointer/keyboard events, `requestAnimationFrame`        |
| Build        | `wasm-pack` (`--target web`)            | Emits `pkg/app_web.js` + `app_web_bg.wasm`, copied into `dist/` |
| Host         | Cloudflare Workers (`wrangler`)         | `worker.js` serves `dist/`                                      |

The toolchain is plain `stable` (`rust-toolchain.toml`) — no nightly, no threads.

## Repo Layout

```
src/
├── lib.rs            # Crate root: module wiring; re-exports `start` (other WASM APIs live in control/offline/perf)
├── wasm_app.rs       # Composition root: build AudioContext + engine + FX + voices + GPU, wire events, start the loop
├── instrument.rs     # Shared default instrument (voices, tempo, scale, seed) used by realtime + offline
├── offline.rs        # Headless deterministic render to a 32-bit WAV under an OfflineAudioContext
├── control.rs        # Exported setters (bpm/detune/root/scale/seed/paused/volume/start), PerfMacros, and XL3/render controls
├── perf.rs           # Optional gesture bridge retained for relay tooling
├── frame.rs          # FrameContext + per-frame update (schedule → swirl → FX → spatialize → render); the rAF driver
├── audio.rs          # WebAudio graph: master FX buses (tone, saturation, compressor, reverb, delay), per-voice strips, note trigger
├── input.rs          # Input state (mouse, drag, multitouch) + pointer→pixel/uv helpers + multitouch geometry
├── overlay.rs        # Start overlay + hint overlay (BPM · detune · scale)
├── dom.rs            # DOM helpers: window/document, click listeners, DPR-aware canvas sizing
├── constants.rs      # Tuning constants: swirl spring, FX mapping, per-voice sends, camera Z, bloom
├── render_scale.rs   # Host-testable EMA frame-time → HDR render-scale controller (`[0.5, 1.0]`)
├── render_profile.rs # Host-testable GPU pass timestamp decoder (`PassTimingsMs`, 5 passes / 10 queries)
├── render.rs         # GpuState: WebGPU init, adaptive HDR scaling, opt-in GPU profiling, and per-frame render (waves → bloom → composite)
├── render/
│   ├── targets.rs    # Scaled offscreen HDR scene target + two half-res bloom buffers
│   ├── waves.rs      # Waves fullscreen pass: pipeline, bind group, WavesUniforms (3 voices, swirl, ripple)
│   ├── post.rs       # Post pipelines (bright-pass, blur, composite), dynamic-offset uniform buffer, blit helper, bind groups
│   ├── profiler.rs   # Opt-in `wgpu::QuerySet` pass timer + non-blocking async readback (`?profile=1` / `render_set_profiling`)
│   └── helpers.rs    # Texture-creation helpers
├── core/
│   ├── mod.rs        # Re-exports `music`; embeds WAVES_WGSL / POST_WGSL via include_str!
│   └── music.rs      # MusicEngine: the generative scheduler; scales/modes/tunings; midi_to_hz(+detune)
└── events/
    ├── mod.rs        # Event-wiring re-exports
    ├── keyboard.rs   # keydown: root/mode/preset/tempo/detune/volume/mute/fullscreen
    ├── keymap.rs     # key→root MIDI and digit→mode/tuning tables (host-testable)
    └── pointer.rs    # Pointer + multitouch gestures: flare / carve / carve-drop + continuous multi-finger surface
shaders/
├── waves.wgsl        # Fullscreen scene: swirl displacement, per-voice influence, touch marks, ripple propagation
└── post.wgsl         # Bright-pass, separable blur, ACES tonemap composite, vignette, grain
index.html            # Default instrument surface + help/pairing/XL3 overlays + WebGPU/Audio error UI
xl3.mjs               # Novation Launch Control XL 3 Web MIDI driver (DAW Control + Mode 16) and Geno-2 bindings
control.html          # Separate panel (/control): pairing code, tempo, detune, root, scale, seed, master, pause
offline.html          # Headless harness that drives the offline WAV render
worker.js             # Cloudflare asset worker (versioned-asset cache)
scripts/gen-env.js    # Stamps pkg/env.js with the build's git short SHA
scripts/assemble-dist.mjs  # Builds a clean deploy root from explicit source/generated files
scripts/verify-build.mjs   # Verifies deploy files, WASM size budget, versioning, metadata, and security/cache policy
scripts/check-js.mjs       # Syntax-checks repository-owned JavaScript
scripts/relay.mjs     # Optional Node dev relay for legacy relay tooling
scripts/render-offline.mjs  # Drives the offline WAV render in headless Chrome (with `--check` RMS verification)
scripts/headers-test.mjs    # Verifies `_headers` security and Cache-Control policy against `wrangler dev`
scripts/xl3-test.mjs        # Unit tests for Launch Control XL 3 DAW/Mode 16 driver, soft pickup, and bindings
web-test.js           # Puppeteer smoke test (fallback + SwiftShader WebGPU, forced low scale, GPU profiling, keyboard, FPS)
```

`core`, `input`, `render_scale`, `render_profile`, and `events::keymap` compile on the host (not `#[cfg(target_arch = "wasm32")]`), so the generative engine, multitouch geometry, adaptive render-scale controller, GPU timestamp decoder, and key tables are unit-tested with plain `cargo test`. Everything that touches `web-sys` is gated to the wasm target.

## Patterns

Most files are an instance of one of a handful of recurring idioms; naming them once makes the rest predictable.

**Host-testable core, browser-gated shell.** The musically, geometrically, and control-theoretically interesting code (`core::music`, `input`'s `MultiTouchState` geometry, `render_scale::RenderScaleController`, `render_profile::decode_pass_timings`, `events::keymap`) is pure Rust with no `web-sys`, so it runs under `cargo test` with no browser. `MusicEngine` never imports a web type — it emits `NoteEvent`s that the wasm layer renders to WebAudio.

**Single composition root + self-scheduling loop.** `wasm_app::init` (one `#[wasm_bindgen(start)]` export, via `lib.rs`) builds every subsystem — AudioContext, `MusicEngine`, the FX graph, voice routing, `GpuState`, and the event handlers — then hands a `FrameContext` to `frame::start_loop`, which arms a `requestAnimationFrame` callback that re-arms itself each frame. Shared mutable state is `Rc<RefCell<…>>` (the single-threaded-WASM idiom; no `static mut`).

**Deferred input: accumulate, then drain.** DOM pointer/keyboard handlers write into shared `MouseState` / `DragState` / `MultiTouchState`. The frame loop reads that state once per frame, decaying gesture energy/flash/spin exponentially and sending active touch points to the shader as visible performance marks. Edge events (taps, carve ripples, touch-surface ripples) are pushed onto a one-slot `queued_ripple_uv` and drained by the renderer, decoupling bursty event delivery from the synchronous frame.

**Procedural everything (no assets).** The time-darkening stereo hall impulse response is generated at runtime (12 stereo-jittered alternating-sign early reflections plus exponentially damped xorshift noise), the brown-weighted stereo air bed loops a deterministic procedural buffer, the saturation and octave-shimmer curves are 4×-oversampled `tanh` and Chebyshev `T2` (`2x² - 1`) lookup tables, and every note is synthesized live with key-tracked resonant filtering. Nothing but code and shaders ships.

**POD uniforms mirrored Rust ↔ WGSL, guarded at compile time.** `WavesUniforms`, `VoicePacked`, and `PostUniforms` are `#[repr(C)]` + `bytemuck::Pod`, byte-compatible with their WGSL `struct` counterparts, so they `bytes_of` straight into uniform buffers with no serialization. The Rust and WGSL definitions are one contract and change together — a `const _: () = assert!(size_of::<…>() == N)` next to each struct fails the build if a field is added or reordered without updating the matching shader.

**Typed domain values.** Tempo, detune, MIDI pitch, and frequency are newtypes (`Bpm`, `Cents`, `MidiNote`, `Frequency` in `core/music.rs`), not bare `f32`s. `Bpm` and `Cents` validate at construction (`Bpm::new` clamps to `[1, 400]` and sanitizes non-finite; `Cents::new` clamps to ±200), so an out-of-range tempo or detune is unrepresentable and the engine setters carry no runtime guard. `MidiNote::to_freq` is the single typed path from a pitch to the `Frequency` that flows through `NoteEvent` into the audio layer, so a MIDI number can't be passed where Hz is expected.

**Fullscreen-triangle passes.** The waves pass and every post step are a single oversized triangle (`draw(0..3, 0..1)`, no vertex buffer) — the standard cheaper-than-a-quad fullscreen idiom.

**Compile-time-embedded shaders.** WGSL is pulled in with `include_str!` (`core::WAVES_WGSL` / `POST_WGSL`), so the shaders are compiled into the WASM — no runtime fetch, no separate asset to deploy.

**Deliberate `'static` at the browser boundary.** Objects the browser holds past setup are given a `'static` lifetime three ways, by intent: event-listener closures are `.forget()`-ed (dropping one would silently unregister the listener); the `requestAnimationFrame` callback is held in an `Rc<RefCell<Option<Closure>>>` that the loop re-references each frame, so it stays alive without leaking a fresh closure per frame; and the canvas handed to the WebGPU surface is `Box::leak`-ed once (`frame::init_gpu`) to satisfy the surface's `'static` bound. Each is a conscious one-time leak at the JS↔WASM seam, not an accident.

**Display-synced canvas sizing.** A `resize` listener keeps the canvas backing buffer at its displayed size × `devicePixelRatio` (capped at 2×, `dom::sync_canvas_backing_size`); `GpuState::resize_if_needed` reconfigures the surface and rebuilds the offscreen targets to match.

**Labeled GPU resources.** Every buffer, pipeline, bind group, pass, and texture carries a `label: Some(...)` (the `render/` modules and `render.rs`), so each is identifiable in browser GPU debuggers and validation messages.

**FX graph built once, parameters written per frame.** `audio::build_fx_buses` and `wire_voices` construct the entire WebAudio node graph a single time at startup; the frame loop never adds or removes nodes, it only writes `AudioParam` values (wet levels, sends, panner positions, saturation drive). Per-note oscillators are the one exception — created and stopped per `NoteEvent` in `trigger_one_shot`.

**Lookahead audio scheduling (two clocks).** The frame loop runs on `requestAnimationFrame` time but schedules notes against the independent `AudioContext` clock: each grid step is generated up to ~120 ms early (`MusicEngine::generate_step`) and its oscillator started at an exact future time (`audio::trigger_one_shot`), so frame jitter never smears note onsets. A small pending-visual queue replays each note's pulse when it actually sounds, so picture and sound stay locked despite the lead.

**Errors bubble as `anyhow::Result`; `JsValue` only at the boundary.** The engine and setup code (`audio`, `render`, `wasm_app::init`) return `anyhow::Result`, attaching context as failures propagate; `JsValue` is confined to the `#[wasm_bindgen]` `start` surface and the DOM error overlay. A failed node-graph build surfaces its real cause in the console rather than a bare unit error.

**Named tuning constants.** Smoothing time-constants, the swirl spring, FX-mapping weights, and per-voice send curves live as named constants in `constants.rs`; the audio FX design, gesture chords, and `SynthProfile` envelope/glide profiles are named at the top of `audio.rs`; and the generative weights, `VoiceProfile`, and `PolymeterPattern` tables are named in `core/music.rs`. Tuning lives in legible blocks and named structs rather than scattered literals.

**Off-screen control surface.** `/control` is a separate same-origin page, not an overlay inside the performance canvas. It shows a random pairing code and sends `{t:"set",k,v,code}` messages over `BroadcastChannel` with a `localStorage` fallback; `index.html` ignores panel messages until the matching code is entered in the help panel, then applies them through `src/control.rs` and reflects state back to the panel. Settings can change while the default instrument route stays visually clean for capture.

## How a Frame Is Produced

![Frame loop: schedule ahead → couple → render](diagrams/frame-loop.png)

A single `requestAnimationFrame` callback (`FrameContext::frame`) runs three phases on the shared state:

1. **Schedule ahead** — unless paused, the loop generates every grid step whose time falls within a ~120 ms lookahead window and starts each note's oscillator at its exact `AudioContext`-clock time (`MusicEngine::generate_step` → `audio::trigger_one_shot`), so onsets are sample-accurate rather than quantized to frame boundaries (the "two clocks" pattern). Each scheduled note also drops a pending visual onset stamped with the same time.
2. **Couple state to audio + visuals** —
   - drain the notes whose time has now arrived and bump their voices' pulse energy, so the picture pulses *with* what's audible rather than ~120 ms early;
   - smooth the per-voice pulse energies; decay gesture energy/flash/spin;
   - update the inertial **swirl** from the pointer or multitouch centroid — a damped spring in UV space;
   - modulate the **global FX** (reverb wet, delay wet/feedback, saturation drive/mix) from swirl energy, gesture flash, and pointer position;
   - push each voice's engine position into its `PannerNode`, and set its delay/reverb sends and level from distance;
   - align the `AudioListener` to the fixed camera.
3. **Render** — feed the ambient clear color, active touch points, any queued ripple, and the smoothed swirl strength into `GpuState`, then `render()` (waves → bloom → composite).

Loud note onsets also queue a visual ripple, so the picture pulses with the music. State lives in the engine and the GPU between frames; the loop is a tail chain of rAF calls, not a timer.

## Audio Engine

![Audio graph](diagrams/audio-graph.png)

`audio.rs` builds the WebAudio graph once (`build_fx_buses`, `wire_voices`) and fires notes and scale-locked gesture voices through it (`trigger_one_shot`, `emit_touch_pluck`, `emit_ribbon_note`, `emit_flare_chord`, `emit_carve_chord`, `emit_multitouch_bloom`, `emit_key_cue`).

**Per note & live cursor voice.** A `NoteEvent` becomes a detuned oscillator pair plus a harmonic layer (sub-octave sine body on bass; fast-decaying `2×` bell overtone on mid/high voices), routed through a **key-tracked resonant lowpass filter envelope** modulated by velocity and live touch brightness, into a click-free ADSR `GainNode` feeding the voice gain, stereo delay send, and hall reverb send. Alongside the scheduled voices sits a persistent **`CursorVoice`** (dual detuned triangle/saw with speed-driven vibrato, resonant LP, and stereo panner) that stays silent at rest and blooms immediately into the foreground while holding down the mouse/touch — gently ducking the autonomous sequence so live playing leads.

**Living foundation bed (`LatticeBed`).** Underneath the polymetric pulses sits a continuous harmonic foundation that smoothly tracks the active root, scale, and detune and ducks when paused: a centered mono sub (`36–92 Hz` through a `110 Hz` LP), a 3-voice warm pad choir modulated by incommensurate audio-rate analog drift LFOs (`0.023 / 0.037 / 0.053 Hz`) through a touch-opened LP and `-5.5 dB @ 760 Hz` mid-dip, a wet-only 4×-oversampled Chebyshev `T2` (`2x² - 1`) octave shimmer feeding only the reverb bus, and a dark brown-weighted stereo air bed (`320 Hz` LP). A coherent `0.1 Hz` breathing LFO gently modulates the pad and master lowpass cutoffs.

**Per voice.** `voice gain → PannerNode (HRTF, inverse-distance) → master`. Each voice also has a delay send and a reverb send. Per frame, the voice's engine-space position drives the panner and scales its sends and level by distance, so gestures sweep voices through space.

**Space & master chain.** The reverb bus uses a `24 ms` pre-delay into a `5.5 s` procedural concert hall IR with 12 stereo-jittered early reflections and time-varying lowpass damping, followed by a `3600 Hz` post-LP. The delay bus is a **tempo-synced stereo ping-pong dub delay** (dotted-eighth left ↔ eighth right) with a `160 Hz` highpass and lowpass tone filters inside the cross-feedback loop. Everything sums into `master_gain`, then: `34 Hz` subsonic highpass, `-3.2 dB @ 680 Hz` mid-clarity dip, dynamic lowpass, parallel 4×-oversampled `tanh` tape saturation, glue `DynamicsCompressorNode` with makeup gain, and a brickwall safety peak limiter into `destination`.

> An `AnalyserNode` taps the master bus, so the frame loop's ambient energy responds to the overall output level alongside the per-note pulses.

## Generative Music Engine

`core/music.rs` is the headless heart. `MusicEngine` holds three voices (default: saw bass, triangle mid, sine bell), each with its own seeded `StdRng`, and advances an eighth-note grid in `tick`. Per step, for each voice:

- a **Euclidean gate** (per-voice polymeter, e.g. 5-in-13, 7-in-11, 4-in-17) blended with a swing term and a position-driven travel term sets the trigger probability;
- an **accent gate** and the voice's base probability gate whether a note fires;
- a **motif table** plus 12-step **modal phrase-degree anchors** pick the scale degree strictly inside the active mode/tuning (with bass anchoring strongly on accented phrase roots), shaped by register, octave offset, and subtle `±1.5¢` analog humanization;
- per-voice velocity/duration curves shape the envelope.

`MusicEngine` also exposes host-testable scale quantization (`quantize_note`, `scale_voicing`, `pad_chord_frequencies`) so interactive plucks, ribbons, strummed chords, keyboard cues, and the sustained pad/sub bed stay locked to the active root, scale/microtonal tuning, and detune. Pitch is `midi_to_hz` (A4 = 440) with global **detune in cents** (±200). Scales are the seven diatonic modes plus a C-major pentatonic preset and three alt-tuning pentatonics — 19- and 31-TET (n-EDO-derived) and a quarter-tone 24-TET (`8`/`9`/`0`). Reseeding a voice (`R`, gesture release, etc.) swaps its RNG for a fresh sequence. The engine is deterministic given a seed, which is what makes it unit-testable.

## Visual Engine

`render.rs` (`GpuState`) renders entirely in screen space — there is no 3D scene. The "camera" is fixed at `(0, 0, 6)` and exists only to anchor the `AudioListener`.

Resources: one adaptive offscreen **HDR** scene target (`Rgba16Float`) plus two half-resolution **bloom** buffers, and a single dynamic-offset uniform buffer (`PostResources`) holding the three post-pass variants (`base`, `blur_h`, `blur_v`) uploaded once per frame. `RenderScaleController` (`render_scale.rs`) feeds frame `dt` into an EMA to step the HDR target scale within `[0.5, 1.0]` under sustained load (with `?scale=` or `render_set_scale` for explicit overrides) while the composite pass bilinearly upscales to the full swapchain resolution. Each frame:

1. **scene pass** — clear the scaled HDR target to a dark slate that lifts toward a teal/amber haze with ambient energy, then draw the **waves** fullscreen pass (`waves.wgsl`): layered ribbons displaced by the pointer-driven swirl, per-voice influence and pulses, active touch cores/links under the performer's fingers, and propagating click/tap ripples;
2. **bloom** — bright-pass (HDR → bloom A), separable blur (A → B horizontal, B → A vertical) bound via dynamic uniform offsets;
3. **composite** — `post.wgsl` samples and upscales HDR + bloom, applies an ACES tonemap, vignette, and film grain, and writes the swapchain.

No depth buffer; `Fifo` present (vsync). On resize or adaptive scale change, the offscreen targets are rebuilt and the dependent post bind groups regenerated. When the WebGPU adapter supports `Features::TIMESTAMP_QUERY`, opt-in pass profiling (`?profile=1` or `render_set_profiling(true)`) lazily allocates a `GpuProfiler` (`render/profiler.rs`) that stamps begin/end queries on all five render passes (`scene`, `bright`, `blurH`, `blurV`, `composite`), reads them back asynchronously without stalling `rAF`, and reports per-pass milliseconds through `render_get_state()` (plus a non-blocking corner HUD in `index.html` when `?profile=1` or `?profile=true` is in the URL).

## Interaction

Pointer and keyboard handlers live in `events/`; the full control list is in the [README § Controls](../README.md#controls). The pointer model (`events/pointer.rs`):

- **Hover (`pointermove`) → live filter/pan hand** — vertical position tilts master/pad filter brightness and horizontal position steers the stereo field.
- **Press (`pointerdown`) → touch pluck + cursor voice** — immediate zero-latency scale-quantized foreground pluck plus the continuous bowed/resonant `CursorVoice` blooming at the cursor while gently ducking the autonomous sequence.
- **Tap release → flare** — a scale-locked 4-note strummed voicing (`26 ms` stagger) plus a ripple at the cursor.
- **Hold + drag → ribbon play + carve** — glides the live `CursorVoice` across 2 scale-locked octaves with a crisp ribbon articulation whenever the pointer crosses a new scale degree, sweeps resonant filter cutoff and shimmer vertically (`220–5800 Hz`), deepens vibrato/delay throws with speed, breathes tempo musically around the anchor BPM, and applies a reversible subtle pitch bend (`±26¢`).
- **Wheel** — directly sweeps master Tone (`Shift + Wheel` adjusts BPM).
- **Release after a carve → drop** — smoothly releases `CursorVoice`, locks in a new root (from drag angle) and mode (from travel/spin), cleanly returns the temporary bend to the anchor detune, reseeds all voices, and cascades a scale-locked resolution chord with a bass anchor.
- **Launch Control XL 3 (`xl3.mjs`)** — optional Web MIDI control in the `H` help panel (volatile DAW Control with automatic LED rings, Shift 10× fine encoders, and app-owned fader soft-pickup, plus a Mode 16 channel-16 fallback) mapping all 8 faders, 16 encoders, mode/mute/action buttons, and Play transport to `src/control.rs` (`PerfMacros` and engine setters).
- **Multitouch** (up to 5 pointers, tracked in `MultiTouchState`): continuous performance surface. Engaging 2+ fingers blooms the harmonic pad and shimmer with a scale-locked chord; every active finger is drawn into the shader; centroid X/Y steers stereo pan and filter brightness while emitting soft ribbon chimes; spread nudges tempo gently; rotation adds a reversible chorus/pitch bend (`±35¢`); and lifting all fingers returns cleanly to the resting bed.
- **Keyboard confirmation** — changing root (`A..G`), mode (`1..7`), tuning (`8/9/0`), or preset (`P`/`T`) smoothly shifts the sub/pad foundation and sounds a restrained scale-locked cue.

## Offline Render

`src/offline.rs` renders the instrument deterministically to a 32-bit-float stereo WAV — no canvas, audio device, or user gesture. It drives the same `MusicEngine` event stream through the same WebAudio FX graph as the realtime app, but under an `OfflineAudioContext` rendered far faster than realtime (`scripts/render-offline.mjs` runs it in headless Chrome via `offline.html`). The graph is generic over `BaseAudioContext` so one definition serves both contexts, and `trigger_one_shot` takes an explicit `now` (realtime passes the audio clock; offline passes each note's onset). `src/instrument.rs` factors the default instrument — voices, tempo, scale, seed — so realtime and offline share one definition. The offline render applies the FX graph's *baseline* parameters only — none of the realtime loop's swirl/gesture modulation, since there is no interaction — which is part of what keeps it deterministic. A given seed always renders the same piece (runs differ only by sub-perceptual convolution FP noise), ready for mastering.

## Control Panel

The instrument can be driven from a separate local panel without rendering controls over the performance output:

- **Instrument.** `/` opens with a native modal controls/intro dialog (`<dialog id="start-overlay">`); dismissing it unlocks `AudioContext` and starts playback immediately (suppressible with `?display=1`). The help dialog remains available anytime with `H`, including the right-hand control panel pairing input. If no panel is linked, keyboard, pointer, and touch controls remain local.
- **Panel.** `control.html` (`/control`) generates a six-digit code and sends tempo, detune, root, scale, seed, master volume, and pause messages over a same-origin `BroadcastChannel`, with `localStorage` as a fallback for browser contexts that need it.
- **Setters.** `src/control.rs` exposes `bpm`, `detune`, `root`, `scale`, `seed`, `paused`, `volume`, and `start` over handles stashed by `wasm_app`, backed by `MusicEngine::reseed_all` and `core::scale_for_name`.
- **Pairing + state reflection.** The instrument only accepts panel messages whose `code` matches the entered pairing code. It posts `control_get_state()` back to `/control` with that same code, so the linked panel follows keyboard/touch changes without needing any visible canvas UI.

## Build & Deploy

- `npm run build` → `wasm-pack build --target web --release`, then `scripts/gen-env.js` stamps `pkg/env.js` with the git short SHA, `scripts/assemble-dist.mjs` copies an explicit allowlist into a clean `dist/`, and `scripts/verify-build.mjs` checks required files, a 400 KiB compiled WASM size budget, versioned WASM loading, discoverability metadata, generated configuration, and browser/cache policy before the artifact can ship.
- Cloudflare Assets serves the app directly; `run_worker_first` is limited to `/room/*`, and that legacy relay path returns 404 unless `RELAY_ENABLED=true`. Static `_headers` sets browser hardening headers, keeps HTML and `env.js` revalidated, and marks the JS glue/wasm immutable. `index.html` still versions both the JS and wasm URLs with `?v=<git-sha>`, so a deploy is picked up immediately while the heavy assets cache efficiently.
- `npm run dev` builds and serves locally; `npm run deploy` builds and ships it. CI (`.github/workflows/ci.yml`) runs `npm run check` on every push/PR: Rust formatting, host and `wasm32-unknown-unknown` clippy, unit/integration tests, repository-owned JavaScript parsing, diagram validation, a verified production artifact (including the WASM size budget), Puppeteer smoke tests in both unsupported-WebGPU fallback mode and software WebGPU (`--enable-unsafe-swiftshader`, exercising `GpuState`, forced low scale, and GPU timestamp profiling), the deterministic offline WAV render with RMS/non-silence assertions (`offline:test`), Launch Control XL 3 driver tests (`xl3:test`), relay security checks (`relay:test`, `cf-relay:test`), local control-panel pairing (`display:test`), and Wrangler-driven `_headers` verification (`headers:test`). Passing `main` builds deploy to Cloudflare when the Cloudflare secrets are present.

## What This Architecture Deliberately Does Not Include

- **No WebGL fallback.** The renderer targets WebGPU; `index.html` checks for it and shows a message rather than degrading.
- **No AudioWorklet.** The rAF loop schedules notes ahead on the `AudioContext` clock (the two-clock lookahead — see *How a Frame Is Produced*), so onset timing is sample-accurate without a dedicated audio thread. An AudioWorklet would only be needed for custom per-sample DSP, which the graph does not do.
- **No 3D scene / object picking.** Audio is spatialized through per-voice panners, but the voices are not interactive on-screen objects — the visuals are a screen-space shader.
- **No server in the audio/video path.** The instrument renders and sounds entirely client-side. The default control panel is same-origin browser messaging, not a server relay.
- **No threads.** The WASM is single-threaded — no `SharedArrayBuffer`, so no cross-origin-isolation headers are needed.
