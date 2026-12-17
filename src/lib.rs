//! Geno-2 audiovisual engine (`app-web`).
//!
//! Pure-Rust core modules (`core`, `input`, `instrument`, `render_scale`,
//! `render_profile`, `events::keymap`) compile on the host for unit testing,
//! while WebAudio, WebGPU, DOM, and WASM entrypoints are gated to `wasm32`.

pub mod core;
pub mod events;
pub mod input;
pub mod instrument;
pub mod render_profile;
pub mod render_scale;

#[cfg(target_arch = "wasm32")]
mod audio;
#[cfg(target_arch = "wasm32")]
mod constants;
#[cfg(target_arch = "wasm32")]
mod control;
#[cfg(target_arch = "wasm32")]
mod dom;
#[cfg(target_arch = "wasm32")]
mod frame;
#[cfg(target_arch = "wasm32")]
mod offline;
#[cfg(target_arch = "wasm32")]
mod overlay;
#[cfg(target_arch = "wasm32")]
mod perf;
#[cfg(target_arch = "wasm32")]
mod render;
#[cfg(target_arch = "wasm32")]
mod wasm_app;

#[cfg(target_arch = "wasm32")]
pub use offline::render_audio_wav;
#[cfg(target_arch = "wasm32")]
pub use wasm_app::start;
