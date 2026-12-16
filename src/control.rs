//! Realtime control surface for the separate browser control panel.
//!
//! The `/control` page sends same-origin browser messages to the surface page,
//! which calls these exported setters to mutate the live engine / audio graph
//! that `wasm_app` installed. Everything is a safe no-op until `install` runs.

use crate::core::{scale_for_name, scale_name, Bpm, Cents, MusicEngine};
use crate::render_profile::PassTimingsMs;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use web_sys as web;

#[derive(Clone, Copy, Default)]
pub struct RenderSnapshot {
    pub active: bool,
    pub scale: f32,
    pub forced_scale: Option<f32>,
    pub ema_dt_ms: f32,
    pub hdr_width: u32,
    pub hdr_height: u32,
    pub canvas_width: u32,
    pub canvas_height: u32,
    pub frames: u64,
    pub timestamp_supported: bool,
    pub profiling: bool,
    pub gpu_pass_ms: Option<PassTimingsMs>,
}

struct Control {
    engine: Rc<RefCell<MusicEngine>>,
    paused: Rc<RefCell<bool>>,
    master_gain: web::GainNode,
    audio_ctx: web::AudioContext,
    render_forced_scale: Rc<Cell<Option<f32>>>,
    render_profiling: Rc<Cell<bool>>,
    render_snapshot: Rc<RefCell<RenderSnapshot>>,
}

thread_local! {
    static CONTROL: RefCell<Option<Control>> = const { RefCell::new(None) };
}

/// Stash the live handles so the exported setters can drive them. Called once
/// from `wasm_app` after the engine and audio graph are built.
pub fn install(
    engine: Rc<RefCell<MusicEngine>>,
    paused: Rc<RefCell<bool>>,
    master_gain: web::GainNode,
    audio_ctx: web::AudioContext,
    render_forced_scale: Rc<Cell<Option<f32>>>,
    render_profiling: Rc<Cell<bool>>,
    render_snapshot: Rc<RefCell<RenderSnapshot>>,
) {
    CONTROL.with(|c| {
        *c.borrow_mut() = Some(Control {
            engine,
            paused,
            master_gain,
            audio_ctx,
            render_forced_scale,
            render_profiling,
            render_snapshot,
        });
    });
}

fn with_control<F: FnOnce(&Control)>(f: F) {
    CONTROL.with(|c| {
        if let Some(ctl) = c.borrow().as_ref() {
            f(ctl);
        }
    });
}

/// Whether the control surface is installed and ready to receive parameters.
#[wasm_bindgen]
pub fn control_ready() -> bool {
    CONTROL.with(|c| c.borrow().is_some())
}

/// Resume audio and start playback — the one user gesture iOS requires.
#[wasm_bindgen]
pub fn control_start() {
    with_control(|c| {
        _ = c.audio_ctx.resume();
        *c.paused.borrow_mut() = false;
    });
}

#[wasm_bindgen]
pub fn control_set_bpm(value: f32) {
    with_control(|c| c.engine.borrow_mut().set_bpm(Bpm::new(value)));
}

#[wasm_bindgen]
pub fn control_set_detune(cents: f32) {
    with_control(|c| c.engine.borrow_mut().set_detune_cents(Cents::new(cents)));
}

#[wasm_bindgen]
pub fn control_set_root(midi: i32) {
    with_control(|c| c.engine.borrow_mut().params.root_midi = midi.clamp(0, 127));
}

#[wasm_bindgen]
pub fn control_set_scale(name: &str) {
    if let Some(scale) = scale_for_name(name) {
        with_control(|c| c.engine.borrow_mut().params.scale = scale);
    }
}

#[wasm_bindgen]
pub fn control_set_seed(seed: u32) {
    with_control(|c| c.engine.borrow_mut().reseed_all(seed as u64));
}

#[wasm_bindgen]
pub fn control_set_paused(paused: bool) {
    with_control(|c| *c.paused.borrow_mut() = paused);
}

#[wasm_bindgen]
pub fn control_set_volume(value: f32) {
    with_control(|c| {
        c.master_gain.gain().set_value(value.clamp(0.0, 1.0));
    });
}

/// Current engine parameters as JSON — for the control panel to reflect, and for tests.
#[wasm_bindgen]
pub fn control_get_state() -> String {
    let mut out = String::from("{}");
    with_control(|c| {
        let e = c.engine.borrow();
        out = format!(
            "{{\"bpm\":{},\"detune\":{},\"root\":{},\"scale\":\"{}\",\"paused\":{},\"volume\":{}}}",
            e.params.bpm.get(),
            e.params.detune_cents.get(),
            e.params.root_midi,
            scale_name(e.params.scale),
            *c.paused.borrow(),
            c.master_gain.gain().value(),
        );
    });
    out
}

/// Force a specific offscreen HDR render scale in `[0.5, 1.0]`, or pass `null` /
/// `undefined` / non-positive to restore automatic EMA adaptation.
#[wasm_bindgen]
pub fn render_set_scale(scale: Option<f32>) {
    with_control(|c| {
        let clean = scale.and_then(|s| {
            if s.is_finite() && s > 0.0 {
                Some(s.clamp(
                    crate::render_scale::MIN_SCALE,
                    crate::render_scale::MAX_SCALE,
                ))
            } else {
                None
            }
        });
        c.render_forced_scale.set(clean);
    });
}

/// Enable or disable optional WebGPU pass timestamp profiling (requires
/// adapter `TIMESTAMP_QUERY` support; no-op when unsupported).
#[wasm_bindgen]
pub fn render_set_profiling(enabled: bool) {
    with_control(|c| {
        c.render_profiling.set(enabled);
    });
}

/// Current adaptive renderer metrics as JSON (scale, EMA frame time, HDR/canvas size,
/// and optional per-pass GPU timestamp durations in ms).
#[wasm_bindgen]
pub fn render_get_state() -> String {
    let mut out = String::from("{\"active\":false}");
    with_control(|c| {
        let s = *c.render_snapshot.borrow();
        let forced = match s.forced_scale {
            Some(v) => format!("{v:.3}"),
            None => String::from("null"),
        };
        let gpu_pass_ms = match s.gpu_pass_ms {
            Some(p) => format!(
                "{{\"scene\":{:.3},\"bright\":{:.3},\"blurH\":{:.3},\"blurV\":{:.3},\"composite\":{:.3},\"total\":{:.3}}}",
                p.scene, p.bright, p.blur_h, p.blur_v, p.composite, p.total
            ),
            None => String::from("null"),
        };
        out = format!(
            "{{\"active\":{},\"scale\":{:.3},\"forcedScale\":{},\"emaMs\":{:.2},\"hdrWidth\":{},\"hdrHeight\":{},\"canvasWidth\":{},\"canvasHeight\":{},\"frames\":{},\"timestampSupported\":{},\"profiling\":{},\"gpuPassMs\":{}}}",
            s.active,
            s.scale,
            forced,
            s.ema_dt_ms,
            s.hdr_width,
            s.hdr_height,
            s.canvas_width,
            s.canvas_height,
            s.frames,
            s.timestamp_supported,
            s.profiling,
            gpu_pass_ms
        );
    });
    out
}
