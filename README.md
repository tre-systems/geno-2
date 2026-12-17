# Geno-2 // Lattice

<div align="center">

[![Play Live](https://img.shields.io/badge/Play_Live-geno--2.tre.systems-0f766e?style=for-the-badge)](https://geno-2.tre.systems/)
![Rust](https://img.shields.io/badge/Rust-000000?style=for-the-badge&logo=rust&logoColor=white)
![WebAssembly](https://img.shields.io/badge/WebAssembly-654FF0?style=for-the-badge&logo=webassembly&logoColor=white)
![WebGPU](https://img.shields.io/badge/WebGPU-005A9C?style=for-the-badge&logo=gpu&logoColor=white)
[![CI](https://img.shields.io/github/actions/workflow/status/tre-systems/geno-2/ci.yml?branch=main&label=CI&style=for-the-badge)](https://github.com/tre-systems/geno-2/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-d97706?style=for-the-badge)](LICENSE)

</div>

<div align="center">
  <a href="https://geno-2.tre.systems/">
    <img src="docs/screenshot.png" alt="Geno-2 Lattice generative audiovisual instrument" width="902" />
  </a>
  <p><strong><a href="https://geno-2.tre.systems/">Launch live instrument → geno-2.tre.systems</a></strong><br /><sub>Requires a WebGPU-capable browser. No audio samples or image assets — synthesized and shaded live in the browser.</sub></p>
</div>

**Geno-2** is an original generative audiovisual instrument built with **Rust + WebAssembly + WebGPU + WebAudio**. It plays as **Lattice**: polymetric rhythms, a drifting harmonic foundation bed, and a playable foreground cursor voice coupled to a faceted, kaleidoscopic screen-space light field. It opens in D Dorian.

## Highlights

- **100% procedural, zero bundled assets** — every note, impulse response, noise bed, saturation curve, and visual frame is generated at runtime from Rust/WASM and two embedded WGSL shaders (~366 KiB compiled WASM, enforced under a 400 KiB CI budget).
- **Rich WebAudio synthesis & mastering chain** — polymetric Euclidean scheduler with modal phrase anchors, key-tracked resonant per-note filters, a living harmonic foundation bed (mono sub, 3-voice analog-drift pad, 4×-oversampled Chebyshev `T2` wet-only octave shimmer, brown air), a 24 ms pre-delayed darkening procedural hall reverb, tempo-synced stereo ping-pong dub delay, and 4× `tanh` tape saturation + glue compression + safety peak limiter.
- **Tactile live performance** — hover tilts filter brightness and stereo field; holding down plays a continuous bowed/resonant `CursorVoice` across 2 scale-locked octaves while gently ducking the sequence so your hand leads; supports a continuous 5-finger multitouch surface and native **Novation Launch Control XL 3** Web MIDI (zero-SysEx DAW Control with LED rings and soft pickup).
- **Adaptive WebGPU renderer** — fullscreen lattice/swirl/ripple scene into an adaptive HDR target (`Rgba16Float`), half-res separable bloom with dynamic-offset uniforms, ACES tonemapping, EMA frame-time resolution scaling, and opt-in `wgpu::QuerySet` GPU pass timestamp profiling (`?profile=1`).
- **End-to-end verification** — host-testable Rust core (`75` unit tests), dual host + `wasm32` clippy gates, deterministic headless offline WAV rendering with RMS assertions, XL3 MIDI protocol tests, Puppeteer SwiftShader WebGPU & fallback smoke tests, and Wrangler security/cache header checks.

## Controls

### Mouse & Trackpad

| Gesture | Effect |
| :--- | :--- |
| **Hover** | Tilt master/pad filter brightness (`Y`) and stereo field pan (`X`) |
| **Click / Tap** | Instant scale-locked foreground pluck on press + strummed flare chord and shockwave on release |
| **Hold + Drag** | Play the live bowed/resonant cursor voice (`X` = 2 scale-locked octaves with ribbon articulation at each step, `Y` = resonant filter `220–5800 Hz` & shimmer, speed = vibrato & delay throws) while gently ducking the sequence |
| **Wheel** | Sweep master Tone directly (`Shift + Wheel` adjusts tempo in BPM) |
| **Release** | Drop carve into a new root/mode with a cascading scale-locked resolution chord |

### Keyboard

| Keys | Action |
| :--- | :--- |
| `A`–`G` · `1`–`7` · `8`/`9`/`0` | Root note · diatonic mode · alternate pentatonic tunings (19-TET, 31-TET, 24-TET) |
| `P` · `R` · `T` | C Major pentatonic preset · reseed sequence · random root + mode |
| `Space` · `M` | Pause / resume · mute / unmute master |
| `←` / `→` · `↑` / `↓` | Tempo (BPM) · master volume |
| `,` / `.` · `/` | Detune (`Shift` for fine adjustment) · reset detune |
| `Enter` / `Esc` · `H` | Fullscreen · toggle help & hardware panel |

### Launch Control XL 3 (Web MIDI)

Press **`H`** and click **Connect XL3** in Chrome or Edge (USB, zero SysEx — uses volatile DAW Control with automatic LED ring & button lighting, plus a Mode 16 channel-16 fallback):

- **Faders 1–8 (soft pickup):** Bass · Mid · Bell · Pad · Sub · Delay · Reverb · Master
- **Row 1 encoders (amber, `Shift` = 10× fine):** Tone · Resonance · Density · Tempo · Detune · Drive · Shimmer · Air
- **Row 2 encoders (blue, `Shift` = 10× fine):** Delay Feedback · Root · Mode/Tuning · Field X · Field Y · Bass/Mid/Bell Pan
- **Row 1 buttons:** Mute Bass/Mid/Bell · Flare · Reseed · Random Key · Reset Detune · `Shift` + Reset Macros
- **Row 2 buttons:** Modes 1–7 (Ionian → Locrian) · Master Mute · **Play** (Start / Pause / Resume)

### Touch (iPad / Mobile)

- **1-finger tap:** instant scale-locked pluck + strummed flare chord and shockwave.
- **1-finger hold + drag:** play scale-locked ribbon notes, lift filter brightness/shimmer vertically, breathe tempo around your anchor, move voices, and drop into a new root/mode on release.
- **2+ fingers touch + drag:** continuous performance surface — blooms the harmonic pad & shimmer, draws every active finger into the shader, steers stereo pan and filter brightness with the centroid, nudges tempo with spread, and adds reversible pitch bend with rotation; lifting returns cleanly to the resting groove.

## Architecture

<div align="center">
  <img src="docs/diagrams/system-overview.png" alt="Geno-2 system overview diagram" width="760" />
</div>

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — module layout, core design patterns, two-clock lookahead scheduling, audio graph, and WebGPU pipeline.
- [docs/diagrams/](docs/diagrams/) — Graphviz sources and rendered PNGs for the system overview, frame loop, and WebAudio topology.
- [docs/BACKLOG.md](docs/BACKLOG.md) — ordered next work and deliberate constraints.

## Control Panel & Offline Render

The same Rust engine also drives a separate local control surface and deterministic headless audio export (details in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md#control-panel)):

- **Separate control panel (`/control`)** — open `/` for a clean full-bleed canvas and `/control` in another same-origin tab/window. Press `H` on the instrument and enter the six-digit pairing code to link them over `BroadcastChannel`.
- **Offline WAV render** — `node scripts/render-offline.mjs` renders any seed to a deterministic 32-bit-float stereo WAV under an `OfflineAudioContext`, faster than realtime.

## Develop

Requires **Node.js 22**, **Rust stable**, and **`wasm-pack`** (`cargo install wasm-pack` or a prebuilt release binary; CI installs `wasm-pack` with SHA-256 verification).

```bash
npm install
npm run dev    # build + serve locally (append ?profile=1 for the live GPU/FPS HUD)
npm run check  # full gate: fmt, host + wasm32 clippy, 75 Rust tests, JS/diagram checks,
               # verified build + 400 KiB WASM budget, offline WAV, XL3, headers, Puppeteer WebGPU
```

Use `npm run check:rust` as the fast inner loop, and `npm run setup` to install the repo's git hooks.

## Deploy

`npm run deploy` builds and publishes to Cloudflare Workers. GitHub Actions CI (`.github/workflows/ci.yml`) runs `npm run check` on every push and pull request, and deploys `main` automatically when Cloudflare secrets are configured.

## License

[MIT](LICENSE) © Robert Gilks
