//! Realtime control surface for `/control`, mouse wheel sculpting, and the
//! Novation Launch Control XL 3 Web MIDI controller.
//!
//! Everything is a safe no-op until `install` runs from `wasm_app`.

use crate::audio;
use crate::core::{
    scale_for_name, scale_name, Bpm, Cents, MusicEngine, AEOLIAN, DORIAN, IONIAN, LOCRIAN, LYDIAN,
    MIXOLYDIAN, PHRYGIAN,
};
use crate::input::{MouseState, RippleEvent};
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

/// Normalized (`0.0..=1.0`) live performance macros driven by the Launch
/// Control XL 3, mouse wheel, or `/control`.
#[derive(Clone, Copy)]
pub struct PerfMacros {
    pub tone: f32,
    pub resonance: f32,
    pub density: f32,
    pub pad: f32,
    pub sub: f32,
    pub shimmer: f32,
    pub reverb: f32,
    pub delay: f32,
    pub delay_fb: f32,
    pub drive: f32,
    pub air: f32,
    pub voice_levels: [f32; 3],
    pub voice_mutes: [bool; 3],
}

impl Default for PerfMacros {
    fn default() -> Self {
        Self {
            tone: 0.55,
            resonance: 0.25,
            density: 0.55,
            pad: 0.45,
            sub: 0.50,
            shimmer: 0.35,
            reverb: 0.45,
            delay: 0.45,
            delay_fb: 0.45,
            drive: 0.35,
            air: 0.35,
            voice_levels: [0.80, 0.80, 0.80],
            voice_mutes: [false, false, false],
        }
    }
}

pub struct ControlHandles {
    pub engine: Rc<RefCell<MusicEngine>>,
    pub paused: Rc<RefCell<bool>>,
    pub master_gain: web::GainNode,
    pub audio_ctx: web::AudioContext,
    pub canvas: web::HtmlCanvasElement,
    pub mouse: Rc<RefCell<MouseState>>,
    pub queued_ripple_uv: Rc<RefCell<Option<RippleEvent>>>,
    pub voice_gains: Rc<Vec<web::GainNode>>,
    pub delay_sends: Rc<Vec<web::GainNode>>,
    pub reverb_sends: Rc<Vec<web::GainNode>>,
    pub macros: Rc<RefCell<PerfMacros>>,
    pub render_forced_scale: Rc<Cell<Option<f32>>>,
    pub render_profiling: Rc<Cell<bool>>,
    pub render_snapshot: Rc<RefCell<RenderSnapshot>>,
}

thread_local! {
    static CONTROL: RefCell<Option<ControlHandles>> = const { RefCell::new(None) };
}

/// Stash the live handles so the exported setters can drive them. Called once
/// from `wasm_app` after the engine and audio graph are built.
pub fn install(handles: ControlHandles) {
    CONTROL.with(|c| {
        *c.borrow_mut() = Some(handles);
    });
}

fn with_control<F: FnOnce(&ControlHandles)>(f: F) {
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

/// Set one normalized (`0.0..=1.0`) performance macro (tone, resonance, density,
/// pad, sub, shimmer, reverb, delay, delay_fb, drive, air, bass, mid, bell).
#[wasm_bindgen]
pub fn control_set_macro(name: &str, value: f32) {
    if !value.is_finite() {
        return;
    }
    let v = value.clamp(0.0, 1.0);
    with_control(|c| {
        let mut m = c.macros.borrow_mut();
        match name {
            "tone" => m.tone = v,
            "resonance" => m.resonance = v,
            "density" => {
                m.density = v;
                c.engine.borrow_mut().density_scale = 0.15 + 1.35 * v;
            }
            "pad" => m.pad = v,
            "sub" => m.sub = v,
            "shimmer" => m.shimmer = v,
            "reverb" => m.reverb = v,
            "delay" => m.delay = v,
            "delay_fb" => m.delay_fb = v,
            "drive" => m.drive = v,
            "air" => m.air = v,
            "bass" | "voice0" => m.voice_levels[0] = v,
            "mid" | "voice1" => m.voice_levels[1] = v,
            "bell" | "voice2" => m.voice_levels[2] = v,
            _ => {}
        }
    });
}

/// Mute or unmute one of the three polymetric voices (`0 = bass`, `1 = mid`, `2 = bell`).
#[wasm_bindgen]
pub fn control_set_voice_mute(index: usize, muted: bool) {
    if index >= 3 {
        return;
    }
    with_control(|c| {
        c.macros.borrow_mut().voice_mutes[index] = muted;
    });
}

/// Steer one voice's horizontal stereo field position (`pan` in `0.0..=1.0` -> `-1.2..=1.2`).
#[wasm_bindgen]
pub fn control_set_voice_pan(index: usize, pan: f32) {
    if index >= 3 || !pan.is_finite() {
        return;
    }
    let x = ((pan.clamp(0.0, 1.0) - 0.5) * 2.4).clamp(-1.2, 1.2);
    with_control(|c| {
        let mut eng = c.engine.borrow_mut();
        if let Some(v) = eng.voices.get_mut(index) {
            v.position.x = x;
        }
    });
}

/// Steer the visual and audio swirl field directly from hardware encoders (`u, v` in `0..1`).
#[wasm_bindgen]
pub fn control_set_field(u: f32, v: f32) {
    if !u.is_finite() || !v.is_finite() {
        return;
    }
    with_control(|c| {
        let w = c.canvas.width().max(1) as f32;
        let h = c.canvas.height().max(1) as f32;
        let mut ms = c.mouse.borrow_mut();
        ms.x = u.clamp(0.0, 1.0) * w;
        ms.y = v.clamp(0.0, 1.0) * h;
        ms.gesture_energy = ms.gesture_energy.max(0.32);
    });
}

/// Reseed all voices with fresh random sequences (hardware button equivalent of `R`).
#[wasm_bindgen]
pub fn control_reseed() {
    with_control(|c| {
        let n = c.engine.borrow().voices.len();
        let mut eng = c.engine.borrow_mut();
        for i in 0..n {
            eng.reseed_voice(i, None);
        }
    });
}

/// Randomize root note and diatonic mode (hardware button equivalent of `T`) + key cue.
#[wasm_bindgen]
pub fn control_randomize() {
    const ROOTS: [i32; 7] = [60, 62, 64, 65, 67, 69, 71];
    const MODES: [&[f32]; 7] = [
        IONIAN, DORIAN, PHRYGIAN, LYDIAN, MIXOLYDIAN, AEOLIAN, LOCRIAN,
    ];
    with_control(|c| {
        let ri = (js_sys::Math::random() * ROOTS.len() as f64).floor() as usize;
        let mi = (js_sys::Math::random() * MODES.len() as f64).floor() as usize;
        {
            let mut eng = c.engine.borrow_mut();
            eng.params.root_midi = ROOTS[ri.min(ROOTS.len() - 1)];
            eng.params.scale = MODES[mi.min(MODES.len() - 1)];
        }
        let eng = c.engine.borrow();
        audio::emit_key_cue(
            &c.audio_ctx,
            &eng,
            audio::VoiceBuses {
                voice_gains: &c.voice_gains,
                delay_sends: &c.delay_sends,
                reverb_sends: &c.reverb_sends,
            },
        );
    });
}

/// Reset global detune to 0 cents.
#[wasm_bindgen]
pub fn control_reset_detune() {
    with_control(|c| c.engine.borrow_mut().reset_detune());
}

/// Restore all performance macros and voice mutes to their balanced defaults.
#[wasm_bindgen]
pub fn control_reset_macros() {
    with_control(|c| {
        let defaults = PerfMacros::default();
        *c.macros.borrow_mut() = defaults;
        c.engine.borrow_mut().density_scale = 0.15 + 1.35 * defaults.density;
    });
}

/// Fire a scale-locked flare chord + visual ripple at the current field cursor.
#[wasm_bindgen]
pub fn control_trigger_flare() {
    with_control(|c| {
        _ = c.audio_ctx.resume();
        let w = c.canvas.width().max(1) as f32;
        let h = c.canvas.height().max(1) as f32;
        let (uvx, uvy) = {
            let mut ms = c.mouse.borrow_mut();
            ms.gesture_energy = ms.gesture_energy.max(0.55);
            ms.gesture_flash = ms.gesture_flash.max(0.62);
            ((ms.x / w).clamp(0.0, 1.0), (ms.y / h).clamp(0.0, 1.0))
        };
        let eng = c.engine.borrow();
        audio::emit_flare_chord(
            &c.audio_ctx,
            &eng,
            audio::VoiceBuses {
                voice_gains: &c.voice_gains,
                delay_sends: &c.delay_sends,
                reverb_sends: &c.reverb_sends,
            },
            uvx,
            uvy,
        );
        *c.queued_ripple_uv.borrow_mut() = Some(RippleEvent {
            uv: [uvx, uvy],
            amp: 1.5,
        });
    });
}

/// Sound the quiet scale-locked confirmation cue after a hardware key/mode change.
#[wasm_bindgen]
pub fn control_play_key_cue() {
    with_control(|c| {
        let eng = c.engine.borrow();
        audio::emit_key_cue(
            &c.audio_ctx,
            &eng,
            audio::VoiceBuses {
                voice_gains: &c.voice_gains,
                delay_sends: &c.delay_sends,
                reverb_sends: &c.reverb_sends,
            },
        );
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

/// Full live performance macro, voice mute/pan, and field snapshot as JSON for
/// hardware controller feedback (Launch Control XL 3 LED rings & button lights).
#[wasm_bindgen]
pub fn control_get_macros() -> String {
    let mut out = String::from("{}");
    with_control(|c| {
        let e = c.engine.borrow();
        let m = *c.macros.borrow();
        let w = c.canvas.width().max(1) as f32;
        let h = c.canvas.height().max(1) as f32;
        let ms = c.mouse.borrow();
        let field_x = (ms.x / w).clamp(0.0, 1.0);
        let field_y = (ms.y / h).clamp(0.0, 1.0);
        let pan = |i: usize| {
            e.voices
                .get(i)
                .map(|v| (v.position.x / 2.4 + 0.5).clamp(0.0, 1.0))
                .unwrap_or(0.5)
        };
        out = format!(
            concat!(
                "{{\"bpm\":{:.2},\"detune\":{:.2},\"root\":{},\"scale\":\"{}\",\"paused\":{},\"volume\":{:.4},",
                "\"tone\":{:.4},\"resonance\":{:.4},\"density\":{:.4},\"pad\":{:.4},\"sub\":{:.4},",
                "\"shimmer\":{:.4},\"reverb\":{:.4},\"delay\":{:.4},\"delay_fb\":{:.4},\"drive\":{:.4},\"air\":{:.4},",
                "\"bass\":{:.4},\"mid\":{:.4},\"bell\":{:.4},",
                "\"mutes\":[{},{},{}],\"pans\":[{:.4},{:.4},{:.4}],\"fieldX\":{:.4},\"fieldY\":{:.4}}}"
            ),
            e.params.bpm.get(),
            e.params.detune_cents.get(),
            e.params.root_midi,
            scale_name(e.params.scale),
            *c.paused.borrow(),
            c.master_gain.gain().value(),
            m.tone,
            m.resonance,
            m.density,
            m.pad,
            m.sub,
            m.shimmer,
            m.reverb,
            m.delay,
            m.delay_fb,
            m.drive,
            m.air,
            m.voice_levels[0],
            m.voice_levels[1],
            m.voice_levels[2],
            m.voice_mutes[0],
            m.voice_mutes[1],
            m.voice_mutes[2],
            pan(0),
            pan(1),
            pan(2),
            field_x,
            field_y,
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
