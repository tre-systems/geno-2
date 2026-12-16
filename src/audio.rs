use crate::core::{Cents, Frequency, MidiNote, MusicEngine, Waveform};
use glam::Vec3;
use std::cell::RefCell;
use std::rc::Rc;
use web_sys as web;

// --- Master + FX tuning ----------------------------------------------------
// Sound-design constants for the master chain and FX buses, named here instead
// of inline so the FX character is legible and tweakable in one place.
const MASTER_GAIN: f32 = 0.46;
const SAT_PRE_GAIN: f32 = 0.54;
const SAT_DRIVE: f32 = 0.92;
const SAT_CURVE_LEN: u32 = 2048;
const SAT_WET_GAIN: f32 = 0.16;
const SAT_DRY_GAIN: f32 = 0.84;
const MASTER_HP_HZ: f32 = 95.0;
const MASTER_HP_Q: f32 = 0.70;
const MASTER_LP_HZ: f32 = 4600.0;
const MASTER_LP_Q: f32 = 0.45;
const COMP_THRESHOLD_DB: f32 = -22.0;
const COMP_KNEE_DB: f32 = 18.0;
const COMP_RATIO: f32 = 2.9;
const COMP_ATTACK_SEC: f32 = 0.003;
const COMP_RELEASE_SEC: f32 = 0.30;
const COMP_MAKEUP_GAIN: f32 = 1.26;
const REVERB_SECONDS: f32 = 3.8;
const REVERB_DECAY_TAU: f32 = 1.60;
const REVERB_EARLY_WINDOW_SEC: f32 = 0.36;
const REVERB_LATE_MIX: f32 = 0.38;
const REVERB_EARLY_MIX: f32 = 0.62;
const REVERB_SEED_LEFT: u32 = 0x1234_ABCD;
const REVERB_SEED_RIGHT: u32 = 0x7890_FEDC;
const REVERB_WET_GAIN: f32 = 0.20;
const DELAY_MAX_SEC: f64 = 3.0;
const DELAY_TIME_SEC: f32 = 0.38;
const DELAY_TONE_HZ: f32 = 2450.0;
const DELAY_TONE_Q: f32 = 0.72;
const DELAY_FEEDBACK_GAIN: f32 = 0.50;
const DELAY_WET_GAIN: f32 = 0.26;
const VOICE_DELAY_SEND_DEFAULT: f32 = 0.22;
const VOICE_REVERB_SEND_DEFAULT: f32 = 0.30;
const ANALYSER_FFT_SIZE: u32 = 256;
const PANNER_REF_DISTANCE: f64 = 0.5;
const PANNER_MAX_DISTANCE: f64 = 50.0;

// --- Per-note synthesis tuning ---------------------------------------------
const NOTE_MIN_LEAD_SEC: f64 = 0.001;
const NOTE_PEAK_GAIN: f32 = 0.90; // envelope attack target, scaled by velocity
const NOTE_START_GAIN: f32 = 0.0001;
const NOTE_RELEASE_GAIN: f32 = 0.0008;
const NOTE_SUSTAIN_FRAC: f64 = 0.68; // sustain point as a fraction of the note
const NOTE_SUSTAIN_GUARD_SEC: f64 = 0.03;
const NOTE_VOICE_END_PAD_SEC: f64 = 0.06;
const CHORUS_START_OFFSET_SEC: f64 = 0.0015;
const GLIDE_TIME_CHORUS_SCALE: f64 = 1.1;

/// Per-waveform pitch-glide, chorus detune, and ADSR-style envelope profile.
#[derive(Clone, Copy)]
struct SynthProfile {
    glide_mul: f32,
    glide_time_sec: f64,
    chorus_detune_cents: f32,
    attack_sec: f64,
    sustain_level: f32,
    release_tail_sec: f64,
}

const SAW_PROFILE: SynthProfile = SynthProfile {
    glide_mul: 1.05,
    glide_time_sec: 0.14,
    chorus_detune_cents: 9.0,
    attack_sec: 0.016,
    sustain_level: 0.56,
    release_tail_sec: 0.62,
};

const TRIANGLE_PROFILE: SynthProfile = SynthProfile {
    glide_mul: 0.97,
    glide_time_sec: 0.18,
    chorus_detune_cents: -7.0,
    attack_sec: 0.026,
    sustain_level: 0.64,
    release_tail_sec: 0.78,
};

const SINE_PROFILE: SynthProfile = SynthProfile {
    glide_mul: 1.00,
    glide_time_sec: 0.20,
    chorus_detune_cents: 4.0,
    attack_sec: 0.038,
    sustain_level: 0.74,
    release_tail_sec: 0.96,
};

fn synth_profile(waveform: Waveform) -> SynthProfile {
    match waveform {
        Waveform::Saw => SAW_PROFILE,
        Waveform::Triangle => TRIANGLE_PROFILE,
        Waveform::Sine => SINE_PROFILE,
    }
}

// --- Gesture chord tuning --------------------------------------------------
const FLARE_BASE_MIDI_OFFSET: f32 = 42.0;
const FLARE_UVX_MIDI_SPAN: f32 = 34.0;
const FLARE_UVY_MIDI_SPAN: f32 = 8.0;
const FLARE_STEPS: [f32; 5] = [0.0, 7.0, 12.0, 19.0, 24.0];
const FLARE_DURATION_BASE_SEC: f64 = 0.20;
const FLARE_DURATION_UVY_SPAN_SEC: f64 = 0.24;
const FLARE_DURATION_STEP_SEC: f64 = 0.12;
const FLARE_VEL_BASE: f32 = 0.30;
const FLARE_VEL_UVY_SPAN: f32 = 0.24;
const FLARE_VEL_STEP: f32 = 0.04;

const CARVE_BASE_MIDI_OFFSET: f32 = 43.0;
const CARVE_ANGLE_MIDI_SPAN: f32 = 30.0;
const CARVE_UVY_MIDI_SPAN: f32 = 5.0;
const CARVE_ACCENTS: [f32; 5] = [0.0, 4.0, 9.0, 14.0, 19.0];
const CARVE_VEL_BASE: f32 = 0.34;
const CARVE_VEL_MOTION_SPAN: f32 = 0.22;
const CARVE_VEL_STEP: f32 = 0.03;
const CARVE_DUR_BASE_SEC: f64 = 0.24;
const CARVE_DUR_STEP_SEC: f64 = 0.11;
const CARVE_DUR_UVY_SPAN_SEC: f64 = 0.16;

pub struct FxBuses {
    pub master_gain: web::GainNode,
    pub sat_pre: web::GainNode,
    pub sat_wet: web::GainNode,
    pub sat_dry: web::GainNode,
    pub reverb_in: web::GainNode,
    pub reverb_wet: web::GainNode,
    pub delay_in: web::GainNode,
    pub delay_feedback: web::GainNode,
    pub delay_wet: web::GainNode,
}

pub struct VoiceRouting {
    pub voice_gains: Vec<web::GainNode>,
    pub voice_panners: Vec<web::PannerNode>,
    pub delay_sends: Vec<web::GainNode>,
    pub reverb_sends: Vec<web::GainNode>,
}

// Tag a Web Audio constructor result with a human-readable label for error reporting.
fn named<T>(result: Result<T, wasm_bindgen::JsValue>, label: &str) -> anyhow::Result<T> {
    result.map_err(|e| anyhow::anyhow!("{label}: {e:?}"))
}

fn osc_type(waveform: Waveform) -> web::OscillatorType {
    match waveform {
        Waveform::Sine => web::OscillatorType::Sine,
        Waveform::Saw => web::OscillatorType::Sawtooth,
        Waveform::Triangle => web::OscillatorType::Triangle,
    }
}

fn create_gain(
    audio_ctx: &web::BaseAudioContext,
    value: f32,
    label: &str,
) -> anyhow::Result<web::GainNode> {
    let g =
        web::GainNode::new(audio_ctx).map_err(|e| anyhow::anyhow!("{label} GainNode: {e:?}"))?;
    g.gain().set_value(value);
    Ok(g)
}

pub fn build_fx_buses(audio_ctx: &web::BaseAudioContext) -> anyhow::Result<FxBuses> {
    // Master gain
    let master_gain = create_gain(audio_ctx, MASTER_GAIN, "Master")?;

    // Subtle master saturation (arctan) with wet/dry mix
    let sat_pre = create_gain(audio_ctx, SAT_PRE_GAIN, "sat pre")?;
    #[allow(deprecated)]
    let saturator = named(web::WaveShaperNode::new(audio_ctx), "WaveShaperNode")?;
    // Build arctan curve
    let curve_len: u32 = SAT_CURVE_LEN;
    let drive: f32 = SAT_DRIVE;
    let mut curve: Vec<f32> = Vec::with_capacity(curve_len as usize);
    for i in 0..curve_len {
        let x = (i as f32 / (curve_len - 1) as f32) * 2.0 - 1.0;
        curve.push((2.0 / std::f32::consts::PI) * (drive * x).atan());
    }
    #[allow(deprecated)]
    saturator.set_curve(Some(curve.as_mut_slice()));
    let sat_wet = create_gain(audio_ctx, SAT_WET_GAIN, "sat wet")?;
    let sat_dry = create_gain(audio_ctx, SAT_DRY_GAIN, "sat dry")?;

    // Global tone shaping before saturation blend.
    let master_hp = named(
        web::BiquadFilterNode::new(audio_ctx),
        "Master highpass filter",
    )?;
    master_hp.set_type(web::BiquadFilterType::Highpass);
    master_hp.frequency().set_value(MASTER_HP_HZ);
    master_hp.q().set_value(MASTER_HP_Q);

    let master_lp = named(
        web::BiquadFilterNode::new(audio_ctx),
        "Master lowpass filter",
    )?;
    master_lp.set_type(web::BiquadFilterType::Lowpass);
    master_lp.frequency().set_value(MASTER_LP_HZ);
    master_lp.q().set_value(MASTER_LP_Q);

    // Gentle master compression + makeup keeps baseline louder while taming peaks.
    let master_comp = named(
        web::DynamicsCompressorNode::new(audio_ctx),
        "DynamicsCompressorNode",
    )?;
    master_comp.threshold().set_value(COMP_THRESHOLD_DB);
    master_comp.knee().set_value(COMP_KNEE_DB);
    master_comp.ratio().set_value(COMP_RATIO);
    master_comp.attack().set_value(COMP_ATTACK_SEC);
    master_comp.release().set_value(COMP_RELEASE_SEC);
    let comp_makeup = create_gain(audio_ctx, COMP_MAKEUP_GAIN, "comp makeup")?;

    // Route master -> tone shaping -> [dry,wet] -> comp -> makeup -> destination.
    _ = master_gain.connect_with_audio_node(&master_hp);
    _ = master_hp.connect_with_audio_node(&master_lp);
    _ = master_lp.connect_with_audio_node(&sat_pre);
    _ = sat_pre.connect_with_audio_node(&saturator);
    _ = saturator.connect_with_audio_node(&sat_wet);
    _ = sat_wet.connect_with_audio_node(&master_comp);
    _ = master_lp.connect_with_audio_node(&sat_dry);
    _ = sat_dry.connect_with_audio_node(&master_comp);
    _ = master_comp.connect_with_audio_node(&comp_makeup);
    _ = comp_makeup.connect_with_audio_node(&audio_ctx.destination());

    // Reverb bus (short glass chamber IR)
    let reverb_in = create_gain(audio_ctx, 1.0, "Reverb in")?;
    let reverb = named(web::ConvolverNode::new(audio_ctx), "ConvolverNode")?;
    reverb.set_normalize(true);
    // Create a short bright impulse response procedurally
    {
        let sr = audio_ctx.sample_rate();
        let seconds = REVERB_SECONDS;
        let len = (sr * seconds) as u32;
        if let Ok(ir) = audio_ctx.create_buffer(2, len, sr) {
            let dt = 1.0_f32 / sr;
            for ch in 0..2 {
                let mut buf: Vec<f32> = vec![0.0; len as usize];
                let mut t = 0.0_f32;
                // Per-channel xorshift32 state for deterministic noise.
                let mut seed: u32 = if ch == 0 {
                    REVERB_SEED_LEFT
                } else {
                    REVERB_SEED_RIGHT
                };
                for sample in buf.iter_mut() {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    let n = (seed as f32 / u32::MAX as f32) * 2.0 - 1.0;
                    // Faster decay with soft early emphasis
                    let decay = (-t / REVERB_DECAY_TAU).exp();
                    let early = (1.0 - (t / REVERB_EARLY_WINDOW_SEC)).clamp(0.0, 1.0);
                    *sample = n * decay * (REVERB_LATE_MIX + REVERB_EARLY_MIX * early);
                    t += dt;
                }
                _ = ir.copy_to_channel(&buf, ch);
            }
            reverb.set_buffer(Some(&ir));
        }
    }
    let reverb_wet = create_gain(audio_ctx, REVERB_WET_GAIN, "Reverb wet")?;
    _ = reverb_in.connect_with_audio_node(&reverb);
    _ = reverb.connect_with_audio_node(&reverb_wet);
    _ = reverb_wet.connect_with_audio_node(&master_gain);

    // Delay bus with feedback loop and band-limited tone
    let delay_in = create_gain(audio_ctx, 1.0, "Delay in")?;
    let delay = named(
        audio_ctx.create_delay_with_max_delay_time(DELAY_MAX_SEC),
        "DelayNode",
    )?;
    delay.delay_time().set_value(DELAY_TIME_SEC);
    let delay_tone = named(web::BiquadFilterNode::new(audio_ctx), "Delay tone filter")?;
    delay_tone.set_type(web::BiquadFilterType::Lowpass);
    delay_tone.frequency().set_value(DELAY_TONE_HZ);
    delay_tone.q().set_value(DELAY_TONE_Q);
    let delay_feedback = create_gain(audio_ctx, DELAY_FEEDBACK_GAIN, "Delay feedback")?;
    let delay_wet = create_gain(audio_ctx, DELAY_WET_GAIN, "Delay wet")?;
    _ = delay_in.connect_with_audio_node(&delay);
    _ = delay.connect_with_audio_node(&delay_tone);
    _ = delay_tone.connect_with_audio_node(&delay_feedback);
    _ = delay_feedback.connect_with_audio_node(&delay);
    _ = delay_tone.connect_with_audio_node(&delay_wet);
    _ = delay_wet.connect_with_audio_node(&master_gain);

    Ok(FxBuses {
        master_gain,
        sat_pre,
        sat_wet,
        sat_dry,
        reverb_in,
        reverb_wet,
        delay_in,
        delay_feedback,
        delay_wet,
    })
}

thread_local! {
    /// End times (audio clock) of in-flight one-shot voices, for the polyphony cap.
    static ACTIVE_VOICE_ENDS: RefCell<Vec<f64>> = const { RefCell::new(Vec::new()) };
}

/// Clear the in-flight one-shot voice pool. Call before an offline render so a
/// previous run's (realtime-clock) end times don't trip the polyphony cap.
pub fn reset_voice_pool() {
    ACTIVE_VOICE_ENDS.with(|ends| ends.borrow_mut().clear());
}

/// Target bus nodes for a single voice's one-shot note.
#[derive(Clone, Copy)]
pub struct VoiceBus<'a> {
    pub voice_gain: &'a web::GainNode,
    pub delay_send: &'a web::GainNode,
    pub reverb_send: &'a web::GainNode,
}

/// Parameters for scheduling one synthesized note on a voice bus.
#[derive(Clone, Copy)]
pub struct OneShotNote {
    pub waveform: Waveform,
    pub frequency: Frequency,
    pub velocity: f32,
    pub duration_sec: f64,
    pub start_time: f64,
}

/// Parallel slices of per-voice output buses used by multi-voice gesture chords.
#[derive(Clone, Copy)]
pub struct VoiceBuses<'a> {
    pub voice_gains: &'a [web::GainNode],
    pub delay_sends: &'a [web::GainNode],
    pub reverb_sends: &'a [web::GainNode],
}

// Fire a simple one-shot oscillator routed through a voice's gain and sends
pub fn trigger_one_shot(
    audio_ctx: &web::BaseAudioContext,
    now: f64,
    note: OneShotNote,
    bus: VoiceBus<'_>,
) {
    // Polyphony cap: prune voices that have finished, then drop this note if
    // we're maxed out — a frantic gesture burst can't spawn unbounded oscillators.
    let at_cap = ACTIVE_VOICE_ENDS.with(|ends| {
        let mut ends = ends.borrow_mut();
        ends.retain(|&end| end > now);
        ends.len() >= crate::constants::MAX_POLYPHONY
    });
    if at_cap {
        return;
    }
    let frequency_hz = note.frequency.hz();
    let src_main = match web::OscillatorNode::new(audio_ctx) {
        Ok(s) => s,
        Err(_) => return,
    };
    let src_chorus = web::OscillatorNode::new(audio_ctx).ok();

    src_main.set_type(osc_type(note.waveform));
    if let Some(chorus) = &src_chorus {
        chorus.set_type(osc_type(note.waveform));
    }

    if let Ok(g) = web::GainNode::new(audio_ctx) {
        g.gain().set_value(0.0);
        // Honour the scheduled start time; never schedule in the past.
        let t0 = note.start_time.max(now + NOTE_MIN_LEAD_SEC);
        let profile = synth_profile(note.waveform);
        _ = src_main
            .frequency()
            .set_value_at_time(frequency_hz * profile.glide_mul, t0);
        _ = src_main
            .frequency()
            .linear_ramp_to_value_at_time(frequency_hz, t0 + profile.glide_time_sec);

        if let Some(chorus) = &src_chorus {
            chorus.detune().set_value(profile.chorus_detune_cents);
            _ = chorus
                .frequency()
                .set_value_at_time(frequency_hz * (2.0 - profile.glide_mul), t0);
            _ = chorus.frequency().linear_ramp_to_value_at_time(
                frequency_hz,
                t0 + profile.glide_time_sec * GLIDE_TIME_CHORUS_SCALE,
            );
        }

        let sustain_t = (t0 + note.duration_sec * NOTE_SUSTAIN_FRAC)
            .min(t0 + note.duration_sec - NOTE_SUSTAIN_GUARD_SEC);
        let end_t = t0 + note.duration_sec + profile.release_tail_sec;
        ACTIVE_VOICE_ENDS.with(|ends| ends.borrow_mut().push(end_t + NOTE_VOICE_END_PAD_SEC));

        _ = g.gain().set_value_at_time(NOTE_START_GAIN, t0);
        _ = g
            .gain()
            .linear_ramp_to_value_at_time(note.velocity * NOTE_PEAK_GAIN, t0 + profile.attack_sec);
        _ = g
            .gain()
            .linear_ramp_to_value_at_time(note.velocity * profile.sustain_level, sustain_t);
        _ = g
            .gain()
            .exponential_ramp_to_value_at_time(NOTE_RELEASE_GAIN, end_t);

        _ = src_main.connect_with_audio_node(&g);
        if let Some(chorus) = &src_chorus {
            _ = chorus.connect_with_audio_node(&g);
        }
        _ = g.connect_with_audio_node(bus.voice_gain);
        _ = g.connect_with_audio_node(bus.delay_send);
        _ = g.connect_with_audio_node(bus.reverb_send);

        _ = src_main.start_with_when(t0);
        if let Some(chorus) = &src_chorus {
            _ = chorus.start_with_when(t0 + CHORUS_START_OFFSET_SEC);
        }
        _ = src_main.stop_with_when(end_t + NOTE_VOICE_END_PAD_SEC);
        if let Some(chorus) = &src_chorus {
            _ = chorus.stop_with_when(end_t + NOTE_VOICE_END_PAD_SEC);
        }
    }
}

// Create analyser and an appropriately sized buffer
pub fn create_analyser(
    audio_ctx: &web::AudioContext,
) -> (Option<web::AnalyserNode>, Rc<RefCell<Vec<f32>>>) {
    let analyser: Option<web::AnalyserNode> = web::AnalyserNode::new(audio_ctx).ok();
    let buf: Rc<RefCell<Vec<f32>>> = Rc::new(RefCell::new(Vec::new()));
    if let Some(a) = &analyser {
        a.set_fft_size(ANALYSER_FFT_SIZE);
        let bins = a.frequency_bin_count() as usize;
        buf.borrow_mut().resize(bins, 0.0);
    }
    (analyser, buf)
}

// Wire per-voice panners, gains and effect sends
pub fn wire_voices(
    audio_ctx: &web::BaseAudioContext,
    initial_positions: &[Vec3],
    master_gain: &web::GainNode,
    delay_in: &web::GainNode,
    reverb_in: &web::GainNode,
) -> anyhow::Result<VoiceRouting> {
    let mut voice_gains: Vec<web::GainNode> = Vec::new();
    let mut voice_panners: Vec<web::PannerNode> = Vec::new();
    let mut delay_sends: Vec<web::GainNode> = Vec::new();
    let mut reverb_sends: Vec<web::GainNode> = Vec::new();

    for pos in initial_positions.iter() {
        let panner = named(web::PannerNode::new(audio_ctx), "PannerNode")?;
        panner.set_panning_model(web::PanningModelType::Hrtf);
        panner.set_distance_model(web::DistanceModelType::Inverse);
        panner.set_ref_distance(PANNER_REF_DISTANCE);
        panner.set_max_distance(PANNER_MAX_DISTANCE);
        panner.position_x().set_value(pos.x);
        panner.position_y().set_value(pos.y);
        panner.position_z().set_value(pos.z);

        let gain = create_gain(audio_ctx, 0.0, "Voice gain")?;
        _ = gain.connect_with_audio_node(&panner);
        _ = panner.connect_with_audio_node(master_gain);

        let d_send = create_gain(audio_ctx, VOICE_DELAY_SEND_DEFAULT, "Delay send")?;
        _ = d_send.connect_with_audio_node(delay_in);
        delay_sends.push(d_send);

        let r_send = create_gain(audio_ctx, VOICE_REVERB_SEND_DEFAULT, "Reverb send")?;
        _ = r_send.connect_with_audio_node(reverb_in);
        reverb_sends.push(r_send);

        voice_gains.push(gain);
        voice_panners.push(panner);
    }

    Ok(VoiceRouting {
        voice_gains,
        voice_panners,
        delay_sends,
        reverb_sends,
    })
}

// --- Gesture chords --------------------------------------------------------
// The flare (tap) and carve (drag-release) chords, factored out so the local
// pointer handlers and the networked-display appliers (`perf::perf_flare` /
// `perf_carve`) fire byte-identical voicings from the same uv. Both spread the
// chord across the voices' waveforms and route through the per-voice sends.

/// Tap → flare: a fifth/octave-stacked chord whose pitch tracks the cursor.
pub fn emit_flare_chord(
    audio_ctx: &web::AudioContext,
    engine: &MusicEngine,
    buses: VoiceBuses<'_>,
    uvx: f32,
    uvy: f32,
) {
    let base_midi =
        FLARE_BASE_MIDI_OFFSET + uvx * FLARE_UVX_MIDI_SPAN + (0.5 - uvy) * FLARE_UVY_MIDI_SPAN;
    let duration_base = FLARE_DURATION_BASE_SEC + FLARE_DURATION_UVY_SPAN_SEC * (1.0 - uvy as f64);
    let now = audio_ctx.current_time();
    let voice_len = buses.voice_gains.len().max(1);
    for (i, step) in FLARE_STEPS.iter().enumerate() {
        let vi = i % voice_len;
        let wf = engine.configs[vi % engine.configs.len()].waveform;
        let freq = MidiNote(base_midi + step).to_freq(Cents::default());
        let vel = (FLARE_VEL_BASE + FLARE_VEL_UVY_SPAN * (1.0 - uvy) + i as f32 * FLARE_VEL_STEP)
            .clamp(0.0, 1.0);
        let dur = duration_base + FLARE_DURATION_STEP_SEC * (i % 3) as f64;
        trigger_one_shot(
            audio_ctx,
            now,
            OneShotNote {
                waveform: wf,
                frequency: freq,
                velocity: vel,
                duration_sec: dur,
                start_time: now,
            },
            VoiceBus {
                voice_gain: &buses.voice_gains[vi],
                delay_send: &buses.delay_sends[vi],
                reverb_send: &buses.reverb_sends[vi],
            },
        );
    }
}

/// Drag-release → carve: an arpeggiated accent chord shaped by drag angle and
/// peak motion.
pub fn emit_carve_chord(
    audio_ctx: &web::AudioContext,
    engine: &MusicEngine,
    buses: VoiceBuses<'_>,
    uvy: f32,
    motion_n: f32,
    angle01: f32,
) {
    let base_midi = CARVE_BASE_MIDI_OFFSET
        + angle01 * CARVE_ANGLE_MIDI_SPAN
        + (0.5 - uvy) * CARVE_UVY_MIDI_SPAN;
    let now = audio_ctx.current_time();
    let voice_len = buses.voice_gains.len().max(1);
    for (i, interval) in CARVE_ACCENTS.iter().enumerate() {
        let vi = i % voice_len;
        let wf = engine.configs[vi % engine.configs.len()].waveform;
        let freq = MidiNote(base_midi + interval).to_freq(Cents::default());
        let vel = (CARVE_VEL_BASE + CARVE_VEL_MOTION_SPAN * motion_n + i as f32 * CARVE_VEL_STEP)
            .clamp(0.0, 1.0);
        let dur = CARVE_DUR_BASE_SEC
            + CARVE_DUR_STEP_SEC * (i % 3) as f64
            + CARVE_DUR_UVY_SPAN_SEC * (1.0 - uvy as f64);
        trigger_one_shot(
            audio_ctx,
            now,
            OneShotNote {
                waveform: wf,
                frequency: freq,
                velocity: vel,
                duration_sec: dur,
                start_time: now,
            },
            VoiceBus {
                voice_gain: &buses.voice_gains[vi],
                delay_send: &buses.delay_sends[vi],
                reverb_send: &buses.reverb_sends[vi],
            },
        );
    }
}
