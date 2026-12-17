use crate::audio;
use crate::constants::*;
use crate::control::{PerfMacros, RenderSnapshot};
use crate::core::{MusicEngine, NoteEvent, Waveform};
use crate::input;
use crate::render;
use glam::Vec3;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use web_sys as web;
use web_time::Instant;

pub struct FrameContext<'a> {
    pub engine: Rc<RefCell<MusicEngine>>,
    pub paused: Rc<RefCell<bool>>,
    pub pulses: Rc<RefCell<Vec<f32>>>,

    pub canvas: web::HtmlCanvasElement,
    pub mouse: Rc<RefCell<input::MouseState>>,
    pub multi_touch: Rc<RefCell<input::MultiTouchState>>,

    pub audio_ctx: web::AudioContext,
    pub listener: web::AudioListener,
    pub voice_gains: Rc<Vec<web::GainNode>>,
    pub delay_sends: Rc<Vec<web::GainNode>>,
    pub reverb_sends: Rc<Vec<web::GainNode>>,
    pub voice_panners: Vec<web::PannerNode>,

    pub master_lp: web::BiquadFilterNode,
    pub reverb_wet: web::GainNode,
    pub delay_wet: web::GainNode,
    pub delay_l: web::DelayNode,
    pub delay_r: web::DelayNode,
    pub delay_fb_lr: web::GainNode,
    pub delay_fb_rl: web::GainNode,
    pub sat_pre: web::GainNode,
    pub sat_wet: web::GainNode,
    pub sat_dry: web::GainNode,
    pub bed: audio::LatticeBed,
    pub cursor: audio::CursorVoice,
    pub macros: Rc<RefCell<PerfMacros>>,

    pub analyser: Option<web::AnalyserNode>,
    pub analyser_buf: Rc<RefCell<Vec<f32>>>,

    pub gpu: Option<render::GpuState<'a>>,
    pub render_forced_scale: Rc<Cell<Option<f32>>>,
    pub render_profiling: Rc<Cell<bool>>,
    pub render_snapshot: Rc<RefCell<RenderSnapshot>>,
    pub queued_ripple_uv: Rc<RefCell<Option<input::RippleEvent>>>,

    pub last_instant: Instant,
    pub prev_uv: [f32; 2],
    pub swirl_energy: f32,
    pub swirl_pos: [f32; 2],
    pub swirl_vel: [f32; 2],
    pub swirl_initialized: bool,
    pub pulse_energy: [f32; 3],
    pub visual_voice_positions: Vec<Vec3>,
    pub visual_swirl_strength: f32,
    pub audio_visual_energy: f32,
    pub last_audio_ripple_time: f64,

    /// Next grid-step time on the audio clock — the lookahead scheduler's cursor.
    pub next_note_time: f64,
    /// Notes scheduled ahead but not yet sounded; drained as their time arrives
    /// so the visuals couple to the audio (see `drain_played_visuals`).
    pub pending_visuals: Vec<PendingVisual>,
}

/// A scheduled note's visual onset, applied when its audio-clock time arrives.
#[derive(Clone, Copy)]
pub struct PendingVisual {
    pub time: f64,
    pub voice: usize,
    pub velocity: f32,
}

impl<'a> FrameContext<'a> {
    pub fn frame(&mut self) {
        let now = Instant::now();
        let dt = now - self.last_instant;
        self.last_instant = now;
        let dt_sec = dt.as_secs_f32();

        let audio_time = self.audio_ctx.current_time();
        let is_paused = *self.paused.borrow();
        let macros = *self.macros.borrow();

        // Swirl input and energy (computed before scheduling so live hover /
        // press height and hardware Tone immediately open note filter envelopes).
        let (
            uv,
            mouse_down,
            hover_active,
            cursor_speed,
            gesture_energy,
            gesture_flash,
            gesture_spin,
        ) = {
            let mut ms = self.mouse.borrow_mut();
            ms.gesture_energy *= (-dt_sec * 1.55).exp();
            ms.gesture_flash = (ms.gesture_flash - dt_sec * 0.95).max(0.0);
            ms.gesture_spin *= (-dt_sec * 2.20).exp();
            ms.speed *= (-dt_sec * 6.5).exp();
            (
                input::mouse_uv(&self.canvas, &ms),
                ms.down,
                ms.hover_active,
                ms.speed,
                ms.gesture_energy,
                ms.gesture_flash,
                ms.gesture_spin.abs(),
            )
        };
        let touch_fingers = self.multi_touch.borrow().pointers.len();
        let touch_presence = if mouse_down || touch_fingers > 0 {
            1.0_f32
        } else {
            0.0_f32
        };
        // Hover gently tilts tone by cursor height; holding down takes strong direct control.
        let hover_tilt = if hover_active {
            ((1.0 - uv[1]) - 0.5) * if mouse_down { 0.85 } else { 0.45 }
        } else {
            0.0
        };
        let note_brightness =
            (macros.tone + hover_tilt + 0.24 * self.swirl_energy + 0.18 * gesture_flash)
                .clamp(0.0, 1.0);

        // Schedule notes ahead on the audio clock (sample-accurate timing,
        // decoupled from rAF jitter), then surface the notes that have just
        // sounded so the visuals pulse in sync with what's audible.
        if !is_paused {
            self.schedule_ahead(audio_time, note_brightness);
        }
        let played = self.drain_played_visuals(audio_time);

        let pulses_copy: Vec<f32> = {
            let mut pulses_ref = self.pulses.borrow_mut();
            let n = pulses_ref.len().min(3);
            for ev in &played {
                if ev.voice < n {
                    self.pulse_energy[ev.voice] =
                        (self.pulse_energy[ev.voice] + ev.velocity).min(1.8);
                }
            }
            smooth_pulses(&mut pulses_ref, &mut self.pulse_energy, dt_sec);
            pulses_ref.clone()
        };

        let note_transient = if played.is_empty() {
            0.0
        } else {
            let sum: f32 = played.iter().map(|ev| ev.velocity).sum();
            (sum / played.len() as f32).clamp(0.0, 1.0)
        };
        let pulse_n = pulses_copy.len().clamp(1, 3);
        let pulse_mean = pulses_copy.iter().take(pulse_n).copied().sum::<f32>() / pulse_n as f32;

        self.update_swirl(uv, dt_sec, mouse_down, gesture_energy, gesture_spin);

        // Global FX, tempo-synced ping-pong delay, living bed, and direct cursor voice
        self.apply_global_fx_swirl(
            macros,
            gesture_flash,
            gesture_energy,
            touch_presence,
            touch_fingers,
            mouse_down,
            hover_active,
            cursor_speed,
            is_paused,
            uv,
            audio_time,
        );

        // Per-voice audio positioning, sends, XL3 fader levels/mutes, and
        // subtle duck-to-spotlight while the player holds the cursor voice.
        let spotlight_duck = if mouse_down && !is_paused { 0.62 } else { 1.0 };
        let voice_positions_snapshot: Vec<Vec3> = {
            let eng = self.engine.borrow();
            eng.voices.iter().map(|v| v.position).collect()
        };

        if self.visual_voice_positions.len() != voice_positions_snapshot.len() {
            self.visual_voice_positions = voice_positions_snapshot.clone();
        }
        for (i, &pos) in voice_positions_snapshot
            .iter()
            .enumerate()
            .take(self.voice_panners.len())
        {
            ramp(&self.voice_panners[i].position_x(), pos.x, audio_time);
            ramp(&self.voice_panners[i].position_y(), pos.y, audio_time);
            ramp(&self.voice_panners[i].position_z(), pos.z, audio_time);
            let dist = (pos.x * pos.x + pos.z * pos.z).sqrt();
            let mut d_amt = (D_SEND_BASE + D_SEND_SPAN * pos.x.abs().min(1.0)).clamp(0.0, 1.0);
            let mut r_amt = (R_SEND_BASE
                + R_SEND_SPAN * (dist / DIST_NORM_DIVISOR).clamp(0.0, 1.0))
            .clamp(0.0, R_SEND_CLAMP_MAX);
            let boost = 1.0 + SEND_BOOST_COEFF * self.swirl_energy;
            let voice_fader = if i < 3 {
                if macros.voice_mutes[i] {
                    0.0
                } else {
                    (macros.voice_levels[i] / 0.80).clamp(0.0, 1.35)
                }
            } else {
                1.0
            };
            d_amt = (d_amt * boost * voice_fader).clamp(0.0, D_SEND_CLAMP_MAX);
            r_amt = (r_amt * boost * voice_fader).clamp(0.0, R_SEND_CLAMP_MAX);
            ramp(&self.delay_sends[i].gain(), d_amt, audio_time);
            ramp(&self.reverb_sends[i].gain(), r_amt, audio_time);
            let lvl = (LEVEL_BASE
                + LEVEL_SPAN * (1.0 - (dist / DIST_NORM_DIVISOR).clamp(0.0, 1.0)))
                * voice_fader
                * spotlight_duck;
            ramp(&self.voice_gains[i].gain(), lvl, audio_time);
        }

        let mut analyser_avg = 0.0_f32;
        let mut ambient_hint =
            (0.22 * self.swirl_energy + 0.48 * gesture_flash + 0.30 * gesture_energy)
                .clamp(0.0, 1.0);

        // Optional analyser-driven ambient energy
        if let Some(a) = &self.analyser {
            let bins = a.frequency_bin_count() as usize;
            {
                let mut buf = self.analyser_buf.borrow_mut();
                if buf.len() != bins {
                    buf.resize(bins, 0.0);
                }
                a.get_float_frequency_data(&mut buf);
            }
            let mut sum = 0.0f32;
            let take = (bins.min(16)) as u32;
            for i in 0..take {
                let v = self.analyser_buf.borrow()[i as usize];
                let lin = ((v + 100.0) / 100.0).clamp(0.0, 1.0);
                sum += lin;
            }
            let avg = sum / take as f32;
            let n = pulses_copy.len().min(3);
            {
                // Feed the analyser energy back into the shared pulse buffer.
                let mut pulses_ref = self.pulses.borrow_mut();
                for i in 0..n {
                    pulses_ref[i] = (pulses_ref[i] + avg * 0.05).min(1.5);
                }
            }
            analyser_avg = avg;
            ambient_hint = (avg * 0.74 + 0.26 * ambient_hint).clamp(0.0, 1.0);
        }

        let audio_visual_target =
            (0.44 * pulse_mean + 0.34 * note_transient + 0.22 * analyser_avg).clamp(0.0, 1.2);
        self.audio_visual_energy =
            smooth_towards(self.audio_visual_energy, audio_visual_target, dt_sec, 0.15);

        ambient_hint =
            (0.44 * ambient_hint + 0.34 * self.audio_visual_energy + 0.22 * note_transient)
                .clamp(0.0, 1.0);

        if note_transient > 0.48
            && self.audio_visual_energy > 0.35
            && (audio_time - self.last_audio_ripple_time) > 0.13
        {
            let queue_empty = self.queued_ripple_uv.borrow().is_none();
            if queue_empty {
                self.last_audio_ripple_time = audio_time;
                *self.queued_ripple_uv.borrow_mut() = Some(input::RippleEvent {
                    uv: self.swirl_pos,
                    amp: (0.48 + 0.78 * note_transient + 0.36 * self.audio_visual_energy)
                        .clamp(0.4, 1.5),
                });
            }
        }

        let voice_step_limit =
            ((0.70 + 0.95 * self.audio_visual_energy + 0.40 * self.swirl_energy) * dt_sec)
                .max(0.010);
        for (visual, &target) in self
            .visual_voice_positions
            .iter_mut()
            .zip(voice_positions_snapshot.iter())
        {
            *visual = slew_towards_vec3(*visual, target, voice_step_limit);
        }

        // Camera + listener
        let cam_eye = Vec3::new(0.0, 0.0, CAMERA_Z);
        let cam_target = Vec3::ZERO;
        update_listener_to_camera(&self.listener, cam_eye, cam_target);

        if let Some(g) = &mut self.gpu {
            g.set_camera(cam_eye, cam_target);
            g.set_ambient_clear(ambient_hint);
            if let Some(ripple) = self.queued_ripple_uv.borrow_mut().take() {
                g.set_ripple(ripple.uv, ripple.amp);
            }
            let speed_norm = ((self.swirl_vel[0] * self.swirl_vel[0]
                + self.swirl_vel[1] * self.swirl_vel[1])
                .sqrt()
                / 1.0)
                .clamp(0.0, 1.0);
            let target_strength = (0.16
                + 0.62 * self.swirl_energy
                + 0.26 * speed_norm
                + 0.60 * gesture_energy
                + 0.34 * gesture_flash
                + 0.42 * self.audio_visual_energy
                + 0.18 * note_transient)
                .clamp(0.0, 2.4);
            let smoothed_strength =
                smooth_towards(self.visual_swirl_strength, target_strength, dt_sec, 0.17);
            self.visual_swirl_strength = slew_towards_scalar(
                self.visual_swirl_strength,
                smoothed_strength,
                (1.05 + 1.25 * self.audio_visual_energy) * dt_sec,
            )
            .clamp(0.0, 2.4);
            g.set_swirl(self.swirl_pos, self.visual_swirl_strength, true);
            let w = self.canvas.width();
            let h = self.canvas.height();
            let (touch_points, touch_count) = self
                .multi_touch
                .borrow()
                .touch_points_uv(w.max(1) as f32, h.max(1) as f32);
            let touch_energy = if touch_count == 0 {
                0.0
            } else {
                (0.30 + 0.18 * touch_count as f32 + 0.42 * gesture_energy).clamp(0.0, 1.8)
            };
            g.set_touches(touch_points, touch_count, touch_energy);
            g.set_forced_scale(self.render_forced_scale.get());
            g.set_profiling_enabled(self.render_profiling.get());
            g.resize_if_needed(w, h);
            let pulse_energy_snapshot: Vec<f32> = {
                let pulses_ref = self.pulses.borrow();
                pulses_ref.clone()
            };

            match g.render(dt_sec, &self.visual_voice_positions, &pulse_energy_snapshot) {
                render::RenderOutcome::Presented => {
                    let (hdr_width, hdr_height) = g.hdr_dimensions();
                    let (canvas_width, canvas_height) = g.canvas_dimensions();
                    let mut snap = self.render_snapshot.borrow_mut();
                    snap.active = true;
                    snap.scale = g.render_scale();
                    snap.forced_scale = g.forced_scale();
                    snap.ema_dt_ms = g.ema_dt_sec() * 1000.0;
                    snap.hdr_width = hdr_width;
                    snap.hdr_height = hdr_height;
                    snap.canvas_width = canvas_width;
                    snap.canvas_height = canvas_height;
                    snap.frames = snap.frames.wrapping_add(1);
                    snap.timestamp_supported = g.timestamp_supported();
                    snap.profiling = g.profiling_enabled();
                    snap.gpu_pass_ms = g.gpu_pass_timings_ms();
                }
                render::RenderOutcome::Skipped => {}
                // Swapchain lost/outdated (GPU reset, tab restore): reconfigure and
                // pick up the next frame rather than freezing on a stale surface.
                render::RenderOutcome::NeedsReconfigure => g.reconfigure(),
            }
        }
    }

    /// Generate and schedule every grid step within the lookahead window, firing
    /// each note's oscillator at its precise audio-clock time and queueing its
    /// visual onset. A resync when the cursor falls behind `audio_now` (first
    /// frame, a stall, or resume after pause) plus a per-frame cap bound any
    /// catch-up burst.
    fn schedule_ahead(&mut self, audio_now: f64, brightness: f32) {
        if self.next_note_time < audio_now {
            self.next_note_time = audio_now + 0.02;
        }
        let horizon = audio_now + SCHEDULE_AHEAD_SEC;
        let waveforms: Vec<Waveform> = {
            let eng = self.engine.borrow();
            eng.configs.iter().map(|cfg| cfg.waveform).collect()
        };
        let mut scheduled: Vec<NoteEvent> = Vec::new();
        let mut steps = 0u32;
        while self.next_note_time < horizon && steps < MAX_SCHEDULE_STEPS_PER_FRAME {
            let t = self.next_note_time;
            scheduled.clear();
            let step_dur = {
                let mut eng = self.engine.borrow_mut();
                eng.generate_step(t, &mut scheduled);
                eng.step_duration()
            };
            self.next_note_time = t + step_dur;
            for ev in &scheduled {
                audio::trigger_one_shot(
                    &self.audio_ctx,
                    audio_now,
                    audio::OneShotNote {
                        waveform: waveforms[ev.voice_index],
                        frequency: ev.frequency_hz,
                        velocity: ev.velocity,
                        duration_sec: ev.duration_sec as f64,
                        start_time: ev.start_time,
                        brightness,
                    },
                    audio::VoiceBus {
                        voice_gain: &self.voice_gains[ev.voice_index],
                        delay_send: &self.delay_sends[ev.voice_index],
                        reverb_send: &self.reverb_sends[ev.voice_index],
                    },
                );
                self.pending_visuals.push(PendingVisual {
                    time: ev.start_time,
                    voice: ev.voice_index,
                    velocity: ev.velocity,
                });
            }
            steps += 1;
        }
    }

    /// Remove and return the scheduled notes whose audio-clock time has arrived,
    /// so the frame couples visuals to notes as they actually sound.
    fn drain_played_visuals(&mut self, audio_now: f64) -> Vec<PendingVisual> {
        let played: Vec<PendingVisual> = self
            .pending_visuals
            .iter()
            .copied()
            .filter(|p| p.time <= audio_now)
            .collect();
        self.pending_visuals.retain(|p| p.time > audio_now);
        played
    }

    fn update_swirl(
        &mut self,
        uv: [f32; 2],
        dt_sec: f32,
        mouse_down: bool,
        gesture_energy: f32,
        gesture_spin: f32,
    ) {
        step_inertial_swirl(
            &mut self.swirl_initialized,
            &mut self.swirl_pos,
            &mut self.swirl_vel,
            uv,
            dt_sec,
        );
        let du = uv[0] - self.prev_uv[0];
        let dv = uv[1] - self.prev_uv[1];
        let pointer_speed = ((du * du + dv * dv).sqrt() / (dt_sec + 1e-5)).min(POINTER_SPEED_MAX);
        let swirl_speed =
            (self.swirl_vel[0] * self.swirl_vel[0] + self.swirl_vel[1] * self.swirl_vel[1]).sqrt();
        let target = ((pointer_speed * SWIRL_TARGET_WEIGHT_POINTER)
            + (swirl_speed * SWIRL_TARGET_WEIGHT_VELOCITY)
            + 0.58 * gesture_energy
            + 0.24 * gesture_spin
            + if mouse_down {
                SWIRL_TARGET_CLICK_BONUS
            } else {
                0.0
            })
        .clamp(0.0, 1.0);
        self.swirl_energy = (1.0 - SWIRL_ENERGY_BLEND_ALPHA) * self.swirl_energy
            + SWIRL_ENERGY_BLEND_ALPHA * target;
        self.prev_uv = uv;
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_global_fx_swirl(
        &self,
        macros: PerfMacros,
        gesture_flash: f32,
        gesture_energy: f32,
        touch_presence: f32,
        touch_fingers: usize,
        mouse_down: bool,
        hover_active: bool,
        cursor_speed: f32,
        is_paused: bool,
        uv: [f32; 2],
        now: f64,
    ) {
        let (bpm, sub_freq, pad_freqs, cursor_freq) = {
            let eng = self.engine.borrow();
            let (sub, pad) = eng.pad_chord_frequencies();
            let c_freq = eng.quantize_note(uv[0], -1, 2.0);
            (eng.params.bpm.get(), sub, pad, c_freq)
        };

        // Tempo-synced stereo ping-pong delay times (gentle smoothing prevents clicks)
        let (delay_l_sec, delay_r_sec) = audio::ping_pong_delay_times(bpm);
        ramp_tau(&self.delay_l.delay_time(), delay_l_sec, now, 0.18);
        ramp_tau(&self.delay_r.delay_time(), delay_r_sec, now, 0.18);

        let lift = (1.0 - uv[1]).clamp(0.0, 1.0);
        let finger_bloom = ((touch_fingers.saturating_sub(1)) as f32 / 3.0).clamp(0.0, 1.0);
        let hover_expr = if hover_active {
            lift * if mouse_down { 0.55 } else { 0.28 }
        } else {
            0.0
        };
        let express = (0.36 * self.swirl_energy
            + 0.28 * gesture_energy.clamp(0.0, 1.0)
            + hover_expr
            + 0.28 * finger_bloom)
            .clamp(0.0, 1.0);

        // Space sends & tape warmth — anchored by hardware macros + lifted by gestures
        let reverb_base = macros.reverb * 0.72;
        ramp(
            &self.reverb_wet.gain(),
            (reverb_base + 0.24 * express + 0.08 * gesture_flash).clamp(0.0, 0.88),
            now,
        );
        let echo = ((uv[0] - uv[1]).abs() * 0.85 + (uv[0] * uv[1]).sqrt() * 0.15).clamp(0.0, 1.0);
        let delay_wet_val = (macros.delay * 0.62
            + 0.18 * self.swirl_energy
            + 0.14 * cursor_speed * touch_presence
            + 0.08 * gesture_flash)
            .clamp(0.0, 0.82);
        let delay_fb_val = (0.06
            + macros.delay_fb * 0.68
            + 0.10 * self.swirl_energy
            + 0.06 * echo * touch_presence)
            .clamp(0.04, 0.78);
        ramp(&self.delay_wet.gain(), delay_wet_val, now);
        ramp(&self.delay_fb_lr.gain(), delay_fb_val, now);
        ramp(&self.delay_fb_rl.gain(), delay_fb_val * 0.94, now);

        let fizz = (macros.drive * 0.75
            + 0.28 * self.swirl_energy
            + 0.16 * lift * touch_presence
            + 0.12 * gesture_flash)
            .clamp(0.0, 1.0);
        let drive = (FX_SAT_DRIVE_MIN + (FX_SAT_DRIVE_MAX - FX_SAT_DRIVE_MIN) * fizz)
            .clamp(FX_SAT_DRIVE_MIN, FX_SAT_DRIVE_MAX);
        ramp(&self.sat_pre.gain(), drive, now);
        let wet = (0.05 + macros.drive * 0.42 + 0.18 * express).clamp(0.0, 0.70);
        ramp(&self.sat_wet.gain(), wet, now);
        ramp(&self.sat_dry.gain(), 1.0 - wet, now);

        // Dynamic master filter — direct macro sweep + unmistakable vertical mouse tilt
        let tone_tilt = if hover_active {
            (lift - 0.5) * if mouse_down { 0.42 } else { 0.24 }
        } else {
            0.0
        };
        let tone_eff = (macros.tone + tone_tilt + 0.14 * self.swirl_energy).clamp(0.0, 1.0);
        let master_lp_hz = 650.0 * (11.0_f32).powf(tone_eff); // 650 Hz .. 7150 Hz log sweep
        ramp_tau(
            &self.master_lp.frequency(),
            master_lp_hz.clamp(650.0, 7200.0),
            now,
            0.09,
        );

        // Living foundation bed: smoothly track key/mode/detune and bloom under touch
        ramp_tau(&self.bed.sub_osc.frequency(), sub_freq.hz(), now, 0.28);
        for (osc, &freq) in self.bed.pad_oscs.iter().zip(pad_freqs.iter()) {
            ramp_tau(&osc.frequency(), freq.hz(), now, 0.30);
        }

        let active_mul = if is_paused { 0.0 } else { 1.0 };
        ramp_tau(
            &self.bed.sub_gain.gain(),
            (macros.sub * 0.15) * active_mul,
            now,
            0.20,
        );
        let pad_gain = (macros.pad * 0.14 + BED_PAD_GAIN_TOUCH_SPAN * express) * active_mul;
        ramp_tau(
            &self.bed.pad_gain.gain(),
            pad_gain.clamp(0.0, 0.24),
            now,
            0.18,
        );
        let pad_lp_hz = (180.0 + 1850.0 * tone_eff + 480.0 * express).clamp(160.0, 2600.0);
        ramp_tau(&self.bed.pad_lp.frequency(), pad_lp_hz, now, 0.12);
        let pad_q = (0.75 + macros.resonance * 4.8).clamp(0.7, 6.0);
        ramp_tau(&self.bed.pad_lp.q(), pad_q, now, 0.12);
        let shimmer = (macros.shimmer * 0.24 + BED_SHIMMER_SPAN * express) * active_mul;
        ramp_tau(
            &self.bed.shimmer_gain.gain(),
            shimmer.clamp(0.0, 0.42),
            now,
            0.20,
        );
        let air = (macros.air * 0.055 + BED_AIR_SPAN * self.swirl_energy) * active_mul;
        ramp_tau(&self.bed.air_gain.gain(), air.clamp(0.0, 0.09), now, 0.24);
        let pan_src = if hover_active {
            uv[0]
        } else {
            self.swirl_pos[0]
        };
        let pan = ((pan_src - 0.5) * 1.4).clamp(-0.78, 0.78);
        ramp_tau(&self.bed.field_pan.pan(), pan, now, 0.14);

        // Direct Expressive Cursor Voice: immediately alive and dominant while held!
        let cursor_hz = cursor_freq.hz().clamp(55.0, 2600.0);
        ramp_tau(&self.cursor.main_osc.frequency(), cursor_hz, now, 0.028);
        ramp_tau(&self.cursor.body_osc.frequency(), cursor_hz, now, 0.028);
        let cursor_cut = (240.0
            * (22.0_f32).powf((lift * 0.78 + macros.tone * 0.22).clamp(0.0, 1.0)))
        .clamp(220.0, 5800.0);
        ramp_tau(&self.cursor.filter.frequency(), cursor_cut, now, 0.035);
        let cursor_q = (1.8 + macros.resonance * 4.2 + lift * 1.2).clamp(1.2, 6.8);
        ramp_tau(&self.cursor.filter.q(), cursor_q, now, 0.05);
        let cursor_pan = ((uv[0] - 0.5) * 1.65).clamp(-0.85, 0.85);
        ramp_tau(&self.cursor.pan.pan(), cursor_pan, now, 0.03);
        let cursor_vib = (3.0 + cursor_speed * 15.0 + gesture_energy * 4.0).clamp(2.0, 22.0);
        ramp_tau(&self.cursor.vib_gain.gain(), cursor_vib, now, 0.05);
        let cursor_level = if mouse_down && !is_paused {
            (0.24 + 0.12 * lift + 0.06 * cursor_speed).clamp(0.20, 0.40)
        } else {
            0.0
        };
        let cursor_tau = if mouse_down { 0.022 } else { 0.16 };
        ramp_tau(&self.cursor.gain.gain(), cursor_level, now, cursor_tau);
    }
}

#[inline]
fn smooth_pulses(pulses: &mut [f32], pulse_energy: &mut [f32; 3], dt_sec: f32) {
    let n = pulses.len().min(3);
    let energy_decay = (-dt_sec * PULSE_ENERGY_DECAY_PER_SEC).exp();
    for energy in pulse_energy.iter_mut().take(n) {
        *energy *= energy_decay;
    }
    let tau_up = PULSE_RISE_TAU_SEC;
    let tau_down = PULSE_FALL_TAU_SEC;
    let alpha_up = 1.0 - (-dt_sec / tau_up).exp();
    let alpha_down = 1.0 - (-dt_sec / tau_down).exp();
    for (pulse, &energy) in pulses.iter_mut().zip(pulse_energy.iter()).take(n) {
        let target = energy.clamp(0.0, 1.5);
        let alpha = if target > *pulse {
            alpha_up
        } else {
            alpha_down
        };
        *pulse += (target - *pulse) * alpha;
    }
}

#[inline]
fn smooth_towards(current: f32, target: f32, dt_sec: f32, tau_sec: f32) -> f32 {
    let alpha = 1.0 - (-dt_sec / tau_sec.max(1e-4)).exp();
    current + (target - current) * alpha.clamp(0.0, 1.0)
}

#[inline]
fn slew_towards_scalar(current: f32, target: f32, max_delta: f32) -> f32 {
    current + (target - current).clamp(-max_delta.abs(), max_delta.abs())
}

#[inline]
fn slew_towards_vec3(current: Vec3, target: Vec3, max_step: f32) -> Vec3 {
    let delta = target - current;
    let len = delta.length();
    if len <= max_step.max(1e-6) {
        target
    } else {
        current + delta * (max_step / len)
    }
}

pub async fn init_gpu(
    canvas: &web::HtmlCanvasElement,
    forced_scale: Option<f32>,
    initial_profiling: bool,
) -> Option<render::GpuState<'static>> {
    // leak a canvas clone to satisfy 'static lifetime for surface
    let leaked_canvas = Box::leak(Box::new(canvas.clone()));
    match render::GpuState::new(leaked_canvas, CAMERA_Z, forced_scale, initial_profiling).await {
        Ok(g) => {
            log::info!("WebGPU initialized successfully");
            Some(g)
        }
        Err(e) => {
            log::error!("WebGPU init error: {:?}", e);

            // Try to show user-friendly message in DOM
            if let Some(window) = web_sys::window() {
                if let Some(document) = window.document() {
                    if let Some(error_div) = document.get_element_by_id("no-webgpu") {
                        _ = error_div.set_attribute("style", "display: block");
                    }
                }
            }
            None
        }
    }
}

type RafCallbackSlot = Rc<RefCell<Option<Closure<dyn FnMut()>>>>;

pub fn start_loop(frame_ctx: Rc<RefCell<FrameContext<'static>>>) {
    let tick: RafCallbackSlot = Rc::new(RefCell::new(None));
    let tick_clone = tick.clone();
    let frame_ctx_tick = frame_ctx.clone();
    *tick.borrow_mut() = Some(Closure::wrap(Box::new(move || {
        frame_ctx_tick.borrow_mut().frame();
        if let Some(w) = web::window() {
            _ = w.request_animation_frame(
                tick_clone
                    .borrow()
                    .as_ref()
                    .unwrap()
                    .as_ref()
                    .unchecked_ref(),
            );
        }
    }) as Box<dyn FnMut()>));
    if let Some(w) = web::window() {
        _ = w.request_animation_frame(tick.borrow().as_ref().unwrap().as_ref().unchecked_ref());
    }
}

// --- helpers private to frame ---
fn step_inertial_swirl(
    initialized: &mut bool,
    swirl_pos: &mut [f32; 2],
    swirl_vel: &mut [f32; 2],
    target_uv: [f32; 2],
    dt_sec: f32,
) {
    if !*initialized {
        *swirl_pos = target_uv;
        swirl_vel[0] = 0.0;
        swirl_vel[1] = 0.0;
        *initialized = true;
        return;
    }
    let omega = SWIRL_OMEGA;
    let k = omega * omega;
    let c = 2.0 * omega * SWIRL_DAMPING_RATIO;
    let dx = target_uv[0] - swirl_pos[0];
    let dy = target_uv[1] - swirl_pos[1];
    let ax = k * dx - c * swirl_vel[0];
    let ay = k * dy - c * swirl_vel[1];
    swirl_vel[0] += ax * dt_sec;
    swirl_vel[1] += ay * dt_sec;
    let mut nx = swirl_pos[0] + swirl_vel[0] * dt_sec;
    let mut ny = swirl_pos[1] + swirl_vel[1] * dt_sec;
    let sdx = nx - swirl_pos[0];
    let sdy = ny - swirl_pos[1];
    let step = (sdx * sdx + sdy * sdy).sqrt();
    let max_step = SWIRL_MAX_STEP_PER_SEC * dt_sec;
    if step > max_step {
        let inv = 1.0 / (step + 1e-6);
        nx = swirl_pos[0] + sdx * inv * max_step;
        ny = swirl_pos[1] + sdy * inv * max_step;
    }
    swirl_pos[0] = nx.clamp(0.0, 1.0);
    swirl_pos[1] = ny.clamp(0.0, 1.0);
}

/// Smoothly chase an `AudioParam` toward `value` with `set_target_at_time`
/// instead of stepping it each frame (which zippers). `now` is the audio clock.
#[inline]
fn ramp(param: &web::AudioParam, value: f32, now: f64) {
    _ = param.set_target_at_time(value, now, AUDIO_SMOOTH_SEC);
}

#[inline]
fn ramp_tau(param: &web::AudioParam, value: f32, now: f64, tau_sec: f64) {
    _ = param.set_target_at_time(value, now, tau_sec);
}

fn update_listener_to_camera(listener: &web::AudioListener, cam_eye: Vec3, cam_target: Vec3) {
    let fwd = (cam_target - cam_eye).normalize();
    listener.set_position(cam_eye.x as f64, cam_eye.y as f64, cam_eye.z as f64);
    listener.set_orientation(fwd.x as f64, fwd.y as f64, fwd.z as f64, 0.0, 1.0, 0.0);
}
