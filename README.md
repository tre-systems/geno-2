# Geno-2 // Lattice

<div align="center">

![Rust](https://img.shields.io/badge/Rust-000000?style=for-the-badge&logo=rust&logoColor=white)
![WebAssembly](https://img.shields.io/badge/WebAssembly-654FF0?style=for-the-badge&logo=webassembly&logoColor=white)
![WebGPU](https://img.shields.io/badge/WebGPU-005A9C?style=for-the-badge&logo=gpu&logoColor=white)
[![CI](https://github.com/tre-systems/geno-2/actions/workflows/ci.yml/badge.svg)](https://github.com/tre-systems/geno-2/actions/workflows/ci.yml)

</div>

<div align="center">
  <img src="/docs/screenshot.png" alt="geno-2 screenshot" width="902" />
</div>

Geno-2 is an original audiovisual instrument built with Rust + WebAssembly + WebGPU + WebAudio.  
It plays as **Lattice**: a geometric pulse instrument — sharp, polymetric rhythms and faceted, kaleidoscopic light over an atmospheric, reverb-and-delay mix. It starts in D Dorian.

## Highlights

- Original visual system: geometric lattice distortion, ripple propagation, and audio-coupled swirl field.
- Original gesture model: click for flare stacks; hold+drag to carve/reseed the field with strong musical and visual impact.
- Atmospheric, reverb-and-delay-forward mix with dynamic leveling, compression, and gesture-driven FX mapping.
- Deterministic build/deploy pipeline with CI checks on Rust + browser integration tests.

## Stack

Rust + WebAssembly + WebGPU (`wgpu`) + WebAudio, built with `wasm-pack` and served from Cloudflare Workers. Full breakdown in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md#stack).

## Controls

- `A..G`: set root note
- `1..7`: set mode
- `8/9/0`: alternate pentatonic tunings
- `P`: reset to C Major pentatonic preset
- `R`: reseed sequence
- `T`: random root + mode
- `Space`: pause/resume
- `,` / `.`: detune (hold `Shift` for fine adjustment)
- `/`: reset detune
- `←/→`: tempo
- `↑/↓`: master volume
- `M`: mute/unmute master
- `Enter` / `Esc`: fullscreen
- `H`: toggle help panel
- `Hover`: tilt master filter brightness (Y) and stereo field pan (X)
- `Click / Tap`: instant scale-locked pluck on press + strummed flare chord and shockwave on release
- `Hold + Drag`: play a live bowed/resonant cursor voice glued to the pointer (X sweeps 2 octaves in scale with crisp ribbon articulation at every scale step, Y sweeps resonant filter + shimmer, fast motion adds vibrato & delay throws, while the autonomous sequence gently ducks so your playing leads)
- `Wheel`: sweep master Tone directly (`Shift + Wheel` adjusts BPM)
- `Release`: drop carve into new root/mode with a cascading scale-locked resolution chord

### Launch Control XL 3 (Web MIDI)

Press `H` and click **Connect XL3** in Chrome or Edge (USB, no SysEx required — uses volatile DAW Control with automatic LED ring & button lighting, plus a Mode 16 channel-16 fallback):

- **Faders 1–8 (soft pickup):** Bass · Mid · Bell · Pad · Sub · Delay · Reverb · Master
- **Row 1 encoders (amber, Shift = 10× fine):** Tone · Resonance · Density · Tempo · Detune · Drive · Shimmer · Air
- **Row 2 encoders (blue):** Delay Feedback · Root · Mode/Tuning · Field X · Field Y · Bass/Mid/Bell Pan
- **Row 1 buttons:** Mute Bass/Mid/Bell · Flare · Reseed · Random Key · Reset Detune · `Shift` + Reset Macros
- **Row 2 buttons:** Modes 1–7 (Ionian → Locrian) · Master Mute · **Play** (Start / Pause / Resume)

### Touch (iPad / mobile)

- `1-finger tap`: instant scale-locked pluck + strummed flare chord and visible shockwave
- `1-finger hold + drag`: glide across scale-locked ribbon notes, lift filter brightness/shimmer vertically, breathe tempo around your anchor, move voices, and drop into a new root/mode on release
- `2+ fingers touch + drag`: continuous performance surface; engages a warm harmonic pad + shimmer bloom, draws every active finger into the shader, steers stereo pan and filter brightness with the centroid (emitting soft chimes as you glide), gently nudges tempo with spread, and adds a reversible subtle pitch bend with rotation
- `2+ fingers release`: returns cleanly to the resting groove and tuning with a soft ripple, without randomizing, pausing, or reseeding

## Control panel & offline render

The same engine also supports a separate panel and offline rendering (details in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md#control-panel)):

- **Separate control panel** — open `/` for the instrument and `/control` in another same-origin tab/window. The panel shows a random code; press `H` on the instrument and enter that code in the bottom-right control panel area to link it. With no linked panel, all controls stay local.
- **Offline render** — `node scripts/render-offline.mjs` renders a seed to a deterministic 32-bit-float WAV under an `OfflineAudioContext`, faster than realtime.

## Documentation

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — how the code is organized and how a frame of audio + video is produced.
- [docs/diagrams/](docs/diagrams/) — system overview, frame loop, and audio graph.
- [docs/BACKLOG.md](docs/BACKLOG.md) — ordered next work and known issues.

## Develop

Requires Node.js 22, Rust stable, and `wasm-pack` (`cargo install wasm-pack` or a prebuilt release binary; CI installs `wasm-pack` with SHA-256 verification).

- `npm install`
- `npm run dev` — build and serve locally (needs a WebGPU-capable browser; append `?profile=1` to show the live GPU/FPS HUD).
- `npm run check` — the full gate: format, host + `wasm32` clippy, Rust tests, JavaScript syntax, diagram render, verified deploy artifact, offline WAV render, bridge/header tests, and Puppeteer smoke tests. `npm run check:rust` is the fast inner loop.

## Deploy

`npm run deploy` builds and ships to Cloudflare Workers. CI also deploys on every push to `main` when `CLOUDFLARE_API_TOKEN` / `CLOUDFLARE_ACCOUNT_ID` are configured.

The production build also publishes `robots.txt`, `sitemap.xml`, and the social preview image used by the root page's search and sharing metadata.
