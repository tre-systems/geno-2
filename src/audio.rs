use crate::core::{Frequency, MusicEngine, Waveform};
use glam::Vec3;
use std::cell::RefCell;
use std::rc::Rc;
use web_sys as web;

// --- Master + FX tuning ----------------------------------------------------
// Sound-design constants for the master chain, living foundation bed, and space
// buses, drawing on warm presence-band restraint, darkening reverb tails,
// wet-only Chebyshev shimmer, and tempo-synced stereo ping-pong delay.
const MASTER_GAIN: f32 = 0.48;
const SAT_PRE_GAIN: f32 = 0.62;
const SAT_TANH_DRIVE: f32 = 2.1;
const SAT_CURVE_LEN: u32 = 2048;
const SAT_WET_GAIN: f32 = 0.16;
const SAT_DRY_GAIN: f32 = 0.84;
const MASTER_HP_HZ: f32 = 34.0;
const MASTER_HP_Q: f32 = 0.65;
const MASTER_MID_DIP_HZ: f32 = 680.0;
const MASTER_MID_DIP_Q: f32 = 0.80;
const MASTER_MID_DIP_DB: f32 = -3.2;
const MASTER_LP_HZ: f32 = 3800.0;
const MASTER_LP_Q: f32 = 0.55;
const COMP_THRESHOLD_DB: f32 = -18.0;
const COMP_KNEE_DB: f32 = 18.0;
const COMP_RATIO: f32 = 2.8;
const COMP_ATTACK_SEC: f32 = 0.005;
const COMP_RELEASE_SEC: f32 = 0.26;
const COMP_MAKEUP_GAIN: f32 = 1.24;
const LIMITER_THRESHOLD_DB: f32 = -2.0;
const LIMITER_KNEE_DB: f32 = 0.0;
const LIMITER_RATIO: f32 = 20.0;
const LIMITER_ATTACK_SEC: f32 = 0.002;
const LIMITER_RELEASE_SEC: f32 = 0.10;

// Pre-delayed, time-darkening procedural hall reverb
const REVERB_PREDELAY_SEC: f32 = 0.024;
const REVERB_SECONDS: f32 = 5.5;
const REVERB_DECAY_TAU: f32 = 2.35;
const REVERB_ONSET_SEC: f32 = 0.015;
const REVERB_DAMP_TAU: f32 = 1.15;
const REVERB_POST_LP_HZ: f32 = 3600.0;
const REVERB_POST_LP_Q: f32 = 0.55;
const REVERB_SEED_LEFT: u32 = 0x1234_ABCD;
const REVERB_SEED_RIGHT: u32 = 0x7890_FEDC;
const REVERB_WET_GAIN: f32 = 0.24;
const EARLY_TAPS_MS: [f32; 12] = [
    7.0, 14.0, 23.0, 34.0, 47.0, 61.0, 79.0, 96.0, 114.0, 131.0, 148.0, 165.0,
];

// Tempo-synced stereo ping-pong dub delay
const DELAY_MAX_SEC: f64 = 2.5;
const DELAY_DEFAULT_LEFT_SEC: f32 = 0.535; // dotted eighth @ 84 BPM
const DELAY_DEFAULT_RIGHT_SEC: f32 = 0.357; // eighth @ 84 BPM
const DELAY_HP_HZ: f32 = 160.0;
const DELAY_HP_Q: f32 = 0.70;
const DELAY_TONE_L_HZ: f32 = 1950.0;
const DELAY_TONE_R_HZ: f32 = 1650.0;
const DELAY_TONE_Q: f32 = 0.65;
const DELAY_PAN_LEFT: f32 = -0.70;
const DELAY_PAN_RIGHT: f32 = 0.70;
const DELAY_FEEDBACK_GAIN: f32 = 0.38;
const DELAY_WET_GAIN: f32 = 0.24;

// Living foundation bed (sub, 3-voice drifting pad, wet-only Chebyshev shimmer, brown air)
const SUB_LP_HZ: f32 = 110.0;
const SUB_LP_Q: f32 = 0.55;
const PAD_DRIFT_RATES_HZ: [f32; 3] = [0.023, 0.037, 0.053];
const PAD_DRIFT_CENTS: [f32; 3] = [3.2, 3.8, 4.2];
const PAD_PANS: [f32; 3] = [0.0, -0.45, 0.45];
const PAD_VOICE_GAINS: [f32; 3] = [0.46, 0.30, 0.24];
const PAD_LP_DEFAULT_HZ: f32 = 380.0;
const PAD_LP_DEFAULT_Q: f32 = 0.90;
const PAD_MID_DIP_HZ: f32 = 760.0;
const PAD_MID_DIP_Q: f32 = 0.75;
const PAD_MID_DIP_DB: f32 = -5.5;
const PAD_REVERB_SEND_GAIN: f32 = 0.38;
const SHIMMER_BP_HZ: f32 = 1650.0;
const SHIMMER_BP_Q: f32 = 0.50;
const AIR_BUFFER_SEC: f32 = 4.0;
const AIR_LP_HZ: f32 = 320.0;
const AIR_LP_Q: f32 = 0.50;
const BREATH_LFO_HZ: f32 = 0.10;
const BREATH_PAD_LP_DEPTH_HZ: f32 = 42.0;
const BREATH_MASTER_LP_DEPTH_HZ: f32 = 140.0;

const VOICE_DELAY_SEND_DEFAULT: f32 = 0.22;
const VOICE_REVERB_SEND_DEFAULT: f32 = 0.30;
const ANALYSER_FFT_SIZE: u32 = 256;
const PANNER_REF_DISTANCE: f64 = 0.5;
const PANNER_MAX_DISTANCE: f64 = 50.0;

// --- Per-note expressive synthesis tuning ----------------------------------
const NOTE_MIN_LEAD_SEC: f64 = 0.002;
const NOTE_PEAK_GAIN: f32 = 0.78;
const NOTE_START_GAIN: f32 = 0.0001;
const NOTE_RELEASE_GAIN: f32 = 0.0006;
const NOTE_SUSTAIN_FRAC: f64 = 0.62;
const NOTE_SUSTAIN_GUARD_SEC: f64 = 0.03;
const NOTE_VOICE_END_PAD_SEC: f64 = 0.06;
const CHORUS_START_OFFSET_SEC: f64 = 0.0012;
const FILTER_MAX_HZ: f32 = 5800.0;

/// Per-waveform filter envelope, harmonic voicing, chorus detune, and ADSR profile.
#[derive(Clone, Copy)]
struct SynthProfile {
    glide_mul: f32,
    glide_time_sec: f64,
    chorus_detune_cents: f32,
    chorus_gain: f32,
    overtone_mult: f32,
    overtone_gain: f32,
    overtone_fast_decay: bool,
    filter_base_mult: f32,
    filter_env_mult: f32,
    filter_floor_mult: f32,
    filter_q: f32,
    filter_min_hz: f32,
    filter_max_hz: f32,
    attack_sec: f64,
    sustain_level: f32,
    release_tail_sec: f64,
}

const SAW_PROFILE: SynthProfile = SynthProfile {
    glide_mul: 1.015,
    glide_time_sec: 0.045,
    chorus_detune_cents: 7.0,
    chorus_gain: 0.55,
    overtone_mult: 0.5, // warm sub-octave sine reinforcement
    overtone_gain: 0.22,
    overtone_fast_decay: false,
    filter_base_mult: 3.0,
    filter_env_mult: 5.0,
    filter_floor_mult: 1.65,
    filter_q: 1.75,
    filter_min_hz: 180.0,
    filter_max_hz: 4400.0,
    attack_sec: 0.009,
    sustain_level: 0.50,
    release_tail_sec: 0.56,
};

const TRIANGLE_PROFILE: SynthProfile = SynthProfile {
    glide_mul: 0.992,
    glide_time_sec: 0.055,
    chorus_detune_cents: -6.0,
    chorus_gain: 0.58,
    overtone_mult: 2.0, // subtle harmonic sheen
    overtone_gain: 0.22,
    overtone_fast_decay: true,
    filter_base_mult: 3.4,
    filter_env_mult: 4.5,
    filter_floor_mult: 2.0,
    filter_q: 1.15,
    filter_min_hz: 260.0,
    filter_max_hz: 5400.0,
    attack_sec: 0.012,
    sustain_level: 0.62,
    release_tail_sec: 0.80,
};

const SINE_PROFILE: SynthProfile = SynthProfile {
    glide_mul: 1.00,
    glide_time_sec: 0.04,
    chorus_detune_cents: 4.0,
    chorus_gain: 0.44,
    overtone_mult: 2.0, // Cymion-style bell bloom that decays into pure sine
    overtone_gain: 0.32,
    overtone_fast_decay: true,
    filter_base_mult: 4.0,
    filter_env_mult: 3.2,
    filter_floor_mult: 2.4,
    filter_q: 0.72,
    filter_min_hz: 340.0,
    filter_max_hz: 4600.0,
    attack_sec: 0.015,
    sustain_level: 0.70,
    release_tail_sec: 1.08,
};

fn synth_profile(waveform: Waveform) -> SynthProfile {
    match waveform {
        Waveform::Saw => SAW_PROFILE,
        Waveform::Triangle => TRIANGLE_PROFILE,
        Waveform::Sine => SINE_PROFILE,
    }
}

// --- Gesture voicing tuning ------------------------------------------------
const FLARE_DEGREES: [i32; 4] = [0, 2, 4, 6];
const FLARE_STRUM_SEC: f64 = 0.026;
const CARVE_DEGREES: [i32; 5] = [-7, 0, 2, 4, 6];
const CARVE_STRUM_SEC: f64 = 0.030;
const MULTITOUCH_BLOOM_DEGREES: [i32; 3] = [0, 2, 4];

/// Persistent living foundation layer: mono sub, drifting 3-voice harmonic pad,
/// wet-only Chebyshev octave shimmer, and dark brown-weighted stereo air.
#[derive(Clone)]
pub struct LatticeBed {
    pub sub_osc: web::OscillatorNode,
    pub sub_gain: web::GainNode,
    pub pad_oscs: [web::OscillatorNode; 3],
    pub pad_lp: web::BiquadFilterNode,
    pub pad_gain: web::GainNode,
    pub field_pan: web::StereoPannerNode,
    pub shimmer_gain: web::GainNode,
    pub air_gain: web::GainNode,
}

/// Continuous bowed/ribbon play voice glued directly to the live mouse/touch
/// cursor while held down — silent at rest, blooms immediately into the
/// foreground on press so playing the canvas feels unmistakably physical.
#[derive(Clone)]
pub struct CursorVoice {
    pub main_osc: web::OscillatorNode,
    pub body_osc: web::OscillatorNode,
    pub vib_gain: web::GainNode,
    pub filter: web::BiquadFilterNode,
    pub gain: web::GainNode,
    pub pan: web::StereoPannerNode,
}

pub struct FxBuses {
    pub master_gain: web::GainNode,
    pub master_lp: web::BiquadFilterNode,
    pub sat_pre: web::GainNode,
    pub sat_wet: web::GainNode,
    pub sat_dry: web::GainNode,
    pub reverb_in: web::GainNode,
    pub reverb_wet: web::GainNode,
    pub delay_in: web::GainNode,
    pub delay_l: web::DelayNode,
    pub delay_r: web::DelayNode,
    pub delay_fb_lr: web::GainNode,
    pub delay_fb_rl: web::GainNode,
    pub delay_wet: web::GainNode,
    pub bed: LatticeBed,
    pub cursor: CursorVoice,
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

fn create_biquad(
    audio_ctx: &web::BaseAudioContext,
    ty: web::BiquadFilterType,
    freq: f32,
    q: f32,
    gain_db: Option<f32>,
    label: &str,
) -> anyhow::Result<web::BiquadFilterNode> {
    let f = named(web::BiquadFilterNode::new(audio_ctx), label)?;
    f.set_type(ty);
    f.frequency().set_value(freq);
    f.q().set_value(q);
    if let Some(db) = gain_db {
        f.gain().set_value(db);
    }
    Ok(f)
}

fn build_tanh_shaper(
    audio_ctx: &web::BaseAudioContext,
    drive: f32,
) -> anyhow::Result<web::WaveShaperNode> {
    #[allow(deprecated)]
    let shaper = named(web::WaveShaperNode::new(audio_ctx), "Tape WaveShaperNode")?;
    let norm = drive.tanh().max(1e-4);
    let mut curve: Vec<f32> = Vec::with_capacity(SAT_CURVE_LEN as usize);
    for i in 0..SAT_CURVE_LEN {
        let x = (i as f32 / (SAT_CURVE_LEN - 1) as f32) * 2.0 - 1.0;
        curve.push((drive * x).tanh() / norm);
    }
    #[allow(deprecated)]
    shaper.set_curve(Some(curve.as_mut_slice()));
    shaper.set_oversample(web::OverSampleType::N4x);
    Ok(shaper)
}

fn build_chebyshev_t2_shaper(
    audio_ctx: &web::BaseAudioContext,
) -> anyhow::Result<web::WaveShaperNode> {
    #[allow(deprecated)]
    let shaper = named(
        web::WaveShaperNode::new(audio_ctx),
        "Shimmer WaveShaperNode",
    )?;
    let mut curve: Vec<f32> = Vec::with_capacity(SAT_CURVE_LEN as usize);
    for i in 0..SAT_CURVE_LEN {
        let x = (i as f32 / (SAT_CURVE_LEN - 1) as f32) * 2.0 - 1.0;
        // Chebyshev T2 (2x^2 - 1): doubles sine frequencies for clean octave shimmer.
        curve.push(2.0 * x * x - 1.0);
    }
    #[allow(deprecated)]
    shaper.set_curve(Some(curve.as_mut_slice()));
    shaper.set_oversample(web::OverSampleType::N4x);
    Ok(shaper)
}

/// Procedural time-darkening stereo hall IR: 12 stereo-jittered alternating-sign
/// early reflections plus an exponentially decaying noise tail passed through a
/// time-varying 1-pole lowpass so tails darken organically like real air.
fn populate_hall_ir(audio_ctx: &web::BaseAudioContext, reverb: &web::ConvolverNode) {
    let sr = audio_ctx.sample_rate();
    let len = (sr * REVERB_SECONDS) as u32;
    let Ok(ir) = audio_ctx.create_buffer(2, len, sr) else {
        return;
    };
    let dt = 1.0_f32 / sr;
    for ch in 0..2 {
        let mut buf: Vec<f32> = vec![0.0; len as usize];
        let mut seed: u32 = if ch == 0 {
            REVERB_SEED_LEFT
        } else {
            REVERB_SEED_RIGHT
        };
        let mut lp_state = 0.0_f32;
        let mut t = 0.0_f32;
        for sample in buf.iter_mut() {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let white = (seed as f32 / u32::MAX as f32) * 2.0 - 1.0;
            // Time-varying 1-pole damping: bright at onset, warm dark tail.
            let cutoff = (0.04 + 0.48 * (-t / REVERB_DAMP_TAU).exp()).clamp(0.03, 0.65);
            lp_state += cutoff * (white - lp_state);
            let onset = (t / REVERB_ONSET_SEC).clamp(0.0, 1.0);
            let decay = (-t / REVERB_DECAY_TAU).exp();
            *sample = lp_state * onset * decay * 0.52;
            t += dt;
        }
        // Inject 12 stereo-jittered early reflections with alternating polarity.
        for (idx, &ms) in EARLY_TAPS_MS.iter().enumerate() {
            let ch_offset_ms = if ch == 0 { 0.0 } else { 2.7 + (idx % 3) as f32 };
            let tap_idx = (((ms + ch_offset_ms) * 0.001) * sr) as usize;
            if tap_idx < buf.len() {
                let sign = if (idx + ch as usize).is_multiple_of(2) {
                    1.0
                } else {
                    -1.0
                };
                let amp = 0.34 * (-ms / 130.0).exp();
                buf[tap_idx] += sign * amp;
            }
        }
        _ = ir.copy_to_channel(&buf, ch);
    }
    reverb.set_buffer(Some(&ir));
}

/// Deterministic 4 s stereo brown-weighted noise buffer (DC-blocked, gentle floor).
fn create_brown_air_buffer(audio_ctx: &web::BaseAudioContext) -> Option<web::AudioBuffer> {
    let sr = audio_ctx.sample_rate();
    let len = (sr * AIR_BUFFER_SEC) as u32;
    let buf = audio_ctx.create_buffer(2, len, sr).ok()?;
    for ch in 0..2 {
        let mut data = vec![0.0_f32; len as usize];
        let mut seed: u32 = if ch == 0 { 0xA511_E9B3 } else { 0x63D8_3595 };
        let mut brown = 0.0_f32;
        let mut mean = 0.0_f32;
        for sample in data.iter_mut() {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let white = (seed as f32 / u32::MAX as f32) * 2.0 - 1.0;
            brown = 0.996 * brown + 0.035 * white;
            *sample = brown;
            mean += brown;
        }
        mean /= data.len().max(1) as f32;
        let mut peak = 1e-4_f32;
        for sample in data.iter_mut() {
            *sample -= mean;
            peak = peak.max(sample.abs());
        }
        let scale = 0.55 / peak;
        // Short loop crossfade at edges so the 4 s buffer loops click-free.
        let fade_samples = (sr * 0.04) as usize;
        let n = data.len();
        for (i, sample) in data.iter_mut().enumerate() {
            *sample *= scale;
            if i < fade_samples {
                *sample *= i as f32 / fade_samples as f32;
            } else if i + fade_samples >= n {
                *sample *= (n - 1 - i) as f32 / fade_samples as f32;
            }
        }
        _ = buf.copy_to_channel(&data, ch);
    }
    Some(buf)
}

fn build_lattice_bed(
    audio_ctx: &web::BaseAudioContext,
    master_gain: &web::GainNode,
    reverb_in: &web::GainNode,
    master_lp: &web::BiquadFilterNode,
    initial_sub: Frequency,
    initial_pad: [Frequency; 3],
) -> anyhow::Result<LatticeBed> {
    // 1) Centered mono sub foundation (never panned, never sent to reverb)
    let sub_osc = named(web::OscillatorNode::new(audio_ctx), "Sub osc")?;
    sub_osc.set_type(web::OscillatorType::Sine);
    sub_osc.frequency().set_value(initial_sub.hz());
    let sub_lp = create_biquad(
        audio_ctx,
        web::BiquadFilterType::Lowpass,
        SUB_LP_HZ,
        SUB_LP_Q,
        None,
        "Sub lowpass",
    )?;
    let sub_gain = create_gain(audio_ctx, crate::constants::BED_SUB_GAIN_ACTIVE, "Sub gain")?;
    _ = sub_osc.connect_with_audio_node(&sub_lp);
    _ = sub_lp.connect_with_audio_node(&sub_gain);
    _ = sub_gain.connect_with_audio_node(master_gain);
    _ = sub_osc.start();

    // 2) 3-voice warm harmonic pad choir with audio-rate analog drift LFOs
    let pad_lp = create_biquad(
        audio_ctx,
        web::BiquadFilterType::Lowpass,
        PAD_LP_DEFAULT_HZ,
        PAD_LP_DEFAULT_Q,
        None,
        "Pad lowpass",
    )?;
    let pad_mid_dip = create_biquad(
        audio_ctx,
        web::BiquadFilterType::Peaking,
        PAD_MID_DIP_HZ,
        PAD_MID_DIP_Q,
        Some(PAD_MID_DIP_DB),
        "Pad mid-dip",
    )?;
    let pad_gain = create_gain(audio_ctx, crate::constants::BED_PAD_GAIN_BASE, "Pad gain")?;
    let field_pan = named(web::StereoPannerNode::new(audio_ctx), "Field StereoPanner")?;
    field_pan.pan().set_value(0.0);
    let pad_reverb_send = create_gain(audio_ctx, PAD_REVERB_SEND_GAIN, "Pad reverb send")?;

    let mut pad_oscs_vec = Vec::with_capacity(3);
    for i in 0..3 {
        let osc = named(web::OscillatorNode::new(audio_ctx), "Pad osc")?;
        osc.set_type(if i == 0 {
            web::OscillatorType::Sine
        } else {
            web::OscillatorType::Triangle
        });
        osc.frequency().set_value(initial_pad[i].hz());
        osc.detune().set_value((i as f32 - 1.0) * 3.0);

        // Slow incommensurate analog drift LFO directly into detune.
        if let (Ok(lfo), Ok(lfo_gain)) = (
            web::OscillatorNode::new(audio_ctx),
            web::GainNode::new(audio_ctx),
        ) {
            lfo.set_type(web::OscillatorType::Sine);
            lfo.frequency().set_value(PAD_DRIFT_RATES_HZ[i]);
            lfo_gain.gain().set_value(PAD_DRIFT_CENTS[i]);
            _ = lfo.connect_with_audio_node(&lfo_gain);
            _ = lfo_gain.connect_with_audio_param(&osc.detune());
            _ = lfo.start();
        }

        let v_gain = create_gain(audio_ctx, PAD_VOICE_GAINS[i], "Pad voice gain")?;
        let v_pan = named(web::StereoPannerNode::new(audio_ctx), "Pad voice pan")?;
        v_pan.pan().set_value(PAD_PANS[i]);
        _ = osc.connect_with_audio_node(&v_gain);
        _ = v_gain.connect_with_audio_node(&v_pan);
        _ = v_pan.connect_with_audio_node(&pad_lp);
        _ = osc.start();
        pad_oscs_vec.push(osc);
    }
    let pad_oscs: [web::OscillatorNode; 3] = pad_oscs_vec
        .try_into()
        .map_err(|_| anyhow::anyhow!("expected 3 pad oscillators"))?;

    _ = pad_lp.connect_with_audio_node(&pad_mid_dip);
    _ = pad_mid_dip.connect_with_audio_node(&pad_gain);
    _ = pad_gain.connect_with_audio_node(&field_pan);
    _ = field_pan.connect_with_audio_node(master_gain);
    _ = pad_gain.connect_with_audio_node(&pad_reverb_send);
    _ = pad_reverb_send.connect_with_audio_node(reverb_in);

    // 3) Wet-only Chebyshev T2 (2x^2 - 1) 4x oversampled octave shimmer -> reverb only
    let shimmer_shaper = build_chebyshev_t2_shaper(audio_ctx)?;
    let shimmer_bp = create_biquad(
        audio_ctx,
        web::BiquadFilterType::Bandpass,
        SHIMMER_BP_HZ,
        SHIMMER_BP_Q,
        None,
        "Shimmer bandpass",
    )?;
    let shimmer_gain = create_gain(
        audio_ctx,
        crate::constants::BED_SHIMMER_BASE,
        "Shimmer gain",
    )?;
    _ = pad_mid_dip.connect_with_audio_node(&shimmer_shaper);
    _ = shimmer_shaper.connect_with_audio_node(&shimmer_bp);
    _ = shimmer_bp.connect_with_audio_node(&shimmer_gain);
    _ = shimmer_gain.connect_with_audio_node(reverb_in);

    // 4) Dark brown-weighted stereo air bed
    let air_lp = create_biquad(
        audio_ctx,
        web::BiquadFilterType::Lowpass,
        AIR_LP_HZ,
        AIR_LP_Q,
        None,
        "Air lowpass",
    )?;
    let air_gain = create_gain(audio_ctx, crate::constants::BED_AIR_BASE, "Air gain")?;
    if let Some(air_buf) = create_brown_air_buffer(audio_ctx) {
        if let Ok(air_src) = web::AudioBufferSourceNode::new(audio_ctx) {
            air_src.set_buffer(Some(&air_buf));
            air_src.set_loop(true);
            _ = air_src.connect_with_audio_node(&air_lp);
            _ = air_src.start();
        }
    }
    _ = air_lp.connect_with_audio_node(&air_gain);
    _ = air_gain.connect_with_audio_node(master_gain);

    // 5) Coherent 0.1 Hz global breathing LFO tying pad filter & master LP together
    if let Ok(breath) = web::OscillatorNode::new(audio_ctx) {
        breath.set_type(web::OscillatorType::Sine);
        breath.frequency().set_value(BREATH_LFO_HZ);
        if let Ok(pad_depth) = create_gain(audio_ctx, BREATH_PAD_LP_DEPTH_HZ, "Breath pad") {
            _ = breath.connect_with_audio_node(&pad_depth);
            _ = pad_depth.connect_with_audio_param(&pad_lp.frequency());
        }
        if let Ok(master_depth) = create_gain(audio_ctx, BREATH_MASTER_LP_DEPTH_HZ, "Breath master")
        {
            _ = breath.connect_with_audio_node(&master_depth);
            _ = master_depth.connect_with_audio_param(&master_lp.frequency());
        }
        _ = breath.start();
    }

    Ok(LatticeBed {
        sub_osc,
        sub_gain,
        pad_oscs,
        pad_lp,
        pad_gain,
        field_pan,
        shimmer_gain,
        air_gain,
    })
}

fn build_cursor_voice(
    audio_ctx: &web::BaseAudioContext,
    master_gain: &web::GainNode,
    delay_in: &web::GainNode,
    reverb_in: &web::GainNode,
    initial_hz: f32,
) -> anyhow::Result<CursorVoice> {
    let main_osc = named(web::OscillatorNode::new(audio_ctx), "Cursor main osc")?;
    main_osc.set_type(web::OscillatorType::Triangle);
    main_osc.frequency().set_value(initial_hz);

    let body_osc = named(web::OscillatorNode::new(audio_ctx), "Cursor body osc")?;
    body_osc.set_type(web::OscillatorType::Sawtooth);
    body_osc.frequency().set_value(initial_hz);
    body_osc.detune().set_value(5.0);
    let body_gain = create_gain(audio_ctx, 0.36, "Cursor body gain")?;

    // Expressive vibrato LFO (deepened by cursor motion speed)
    let vib_gain = create_gain(audio_ctx, 3.0, "Cursor vibrato gain")?;
    if let Ok(vib_lfo) = web::OscillatorNode::new(audio_ctx) {
        vib_lfo.set_type(web::OscillatorType::Sine);
        vib_lfo.frequency().set_value(5.2);
        _ = vib_lfo.connect_with_audio_node(&vib_gain);
        _ = vib_gain.connect_with_audio_param(&main_osc.detune());
        _ = vib_gain.connect_with_audio_param(&body_osc.detune());
        _ = vib_lfo.start();
    }

    let filter = create_biquad(
        audio_ctx,
        web::BiquadFilterType::Lowpass,
        1400.0,
        2.6,
        None,
        "Cursor resonant LP",
    )?;
    let gain = create_gain(audio_ctx, 0.0, "Cursor gain")?;
    let pan = named(web::StereoPannerNode::new(audio_ctx), "Cursor pan")?;
    pan.pan().set_value(0.0);

    let delay_send = create_gain(audio_ctx, 0.42, "Cursor delay send")?;
    let reverb_send = create_gain(audio_ctx, 0.48, "Cursor reverb send")?;

    _ = main_osc.connect_with_audio_node(&filter);
    _ = body_osc.connect_with_audio_node(&body_gain);
    _ = body_gain.connect_with_audio_node(&filter);
    _ = filter.connect_with_audio_node(&gain);
    _ = gain.connect_with_audio_node(&pan);
    _ = pan.connect_with_audio_node(master_gain);
    _ = pan.connect_with_audio_node(&delay_send);
    _ = delay_send.connect_with_audio_node(delay_in);
    _ = pan.connect_with_audio_node(&reverb_send);
    _ = reverb_send.connect_with_audio_node(reverb_in);

    _ = main_osc.start();
    _ = body_osc.start();

    Ok(CursorVoice {
        main_osc,
        body_osc,
        vib_gain,
        filter,
        gain,
        pan,
    })
}

pub fn build_fx_buses(
    audio_ctx: &web::BaseAudioContext,
    initial_sub: Frequency,
    initial_pad: [Frequency; 3],
) -> anyhow::Result<FxBuses> {
    let master_gain = create_gain(audio_ctx, MASTER_GAIN, "Master")?;

    // Master tone shaping: 34 Hz subsonic HPF -> subtle 680 Hz mid-clarity dip -> dynamic LP
    let master_hp = create_biquad(
        audio_ctx,
        web::BiquadFilterType::Highpass,
        MASTER_HP_HZ,
        MASTER_HP_Q,
        None,
        "Master highpass",
    )?;
    let master_mid_dip = create_biquad(
        audio_ctx,
        web::BiquadFilterType::Peaking,
        MASTER_MID_DIP_HZ,
        MASTER_MID_DIP_Q,
        Some(MASTER_MID_DIP_DB),
        "Master mid-dip",
    )?;
    let master_lp = create_biquad(
        audio_ctx,
        web::BiquadFilterType::Lowpass,
        MASTER_LP_HZ,
        MASTER_LP_Q,
        None,
        "Master lowpass",
    )?;

    // Parallel 4x oversampled tanh tape saturation
    let sat_pre = create_gain(audio_ctx, SAT_PRE_GAIN, "Sat pre")?;
    let saturator = build_tanh_shaper(audio_ctx, SAT_TANH_DRIVE)?;
    let sat_wet = create_gain(audio_ctx, SAT_WET_GAIN, "Sat wet")?;
    let sat_dry = create_gain(audio_ctx, SAT_DRY_GAIN, "Sat dry")?;

    // Glue bus compressor + makeup + brickwall safety peak limiter
    let master_comp = named(
        web::DynamicsCompressorNode::new(audio_ctx),
        "Glue compressor",
    )?;
    master_comp.threshold().set_value(COMP_THRESHOLD_DB);
    master_comp.knee().set_value(COMP_KNEE_DB);
    master_comp.ratio().set_value(COMP_RATIO);
    master_comp.attack().set_value(COMP_ATTACK_SEC);
    master_comp.release().set_value(COMP_RELEASE_SEC);
    let comp_makeup = create_gain(audio_ctx, COMP_MAKEUP_GAIN, "Comp makeup")?;

    let safety_limiter = named(
        web::DynamicsCompressorNode::new(audio_ctx),
        "Safety limiter",
    )?;
    safety_limiter.threshold().set_value(LIMITER_THRESHOLD_DB);
    safety_limiter.knee().set_value(LIMITER_KNEE_DB);
    safety_limiter.ratio().set_value(LIMITER_RATIO);
    safety_limiter.attack().set_value(LIMITER_ATTACK_SEC);
    safety_limiter.release().set_value(LIMITER_RELEASE_SEC);

    _ = master_gain.connect_with_audio_node(&master_hp);
    _ = master_hp.connect_with_audio_node(&master_mid_dip);
    _ = master_mid_dip.connect_with_audio_node(&master_lp);
    _ = master_lp.connect_with_audio_node(&sat_pre);
    _ = sat_pre.connect_with_audio_node(&saturator);
    _ = saturator.connect_with_audio_node(&sat_wet);
    _ = sat_wet.connect_with_audio_node(&master_comp);
    _ = master_lp.connect_with_audio_node(&sat_dry);
    _ = sat_dry.connect_with_audio_node(&master_comp);
    _ = master_comp.connect_with_audio_node(&comp_makeup);
    _ = comp_makeup.connect_with_audio_node(&safety_limiter);
    _ = safety_limiter.connect_with_audio_node(&audio_ctx.destination());

    // Pre-delayed, time-darkening stereo hall reverb
    let reverb_in = create_gain(audio_ctx, 1.0, "Reverb in")?;
    let reverb_predelay = named(
        audio_ctx.create_delay_with_max_delay_time(0.25),
        "Reverb pre-delay",
    )?;
    reverb_predelay.delay_time().set_value(REVERB_PREDELAY_SEC);
    let reverb = named(web::ConvolverNode::new(audio_ctx), "ConvolverNode")?;
    reverb.set_normalize(true);
    populate_hall_ir(audio_ctx, &reverb);
    let reverb_tone = create_biquad(
        audio_ctx,
        web::BiquadFilterType::Lowpass,
        REVERB_POST_LP_HZ,
        REVERB_POST_LP_Q,
        None,
        "Reverb post-LP",
    )?;
    let reverb_wet = create_gain(audio_ctx, REVERB_WET_GAIN, "Reverb wet")?;
    _ = reverb_in.connect_with_audio_node(&reverb_predelay);
    _ = reverb_predelay.connect_with_audio_node(&reverb);
    _ = reverb.connect_with_audio_node(&reverb_tone);
    _ = reverb_tone.connect_with_audio_node(&reverb_wet);
    _ = reverb_wet.connect_with_audio_node(&master_gain);

    // Tempo-synced stereo ping-pong dub delay (HPF + LPF inside cross-feedback)
    let delay_in = create_gain(audio_ctx, 1.0, "Delay in")?;
    let delay_hp = create_biquad(
        audio_ctx,
        web::BiquadFilterType::Highpass,
        DELAY_HP_HZ,
        DELAY_HP_Q,
        None,
        "Delay HPF",
    )?;
    let delay_l = named(
        audio_ctx.create_delay_with_max_delay_time(DELAY_MAX_SEC),
        "Delay L",
    )?;
    delay_l.delay_time().set_value(DELAY_DEFAULT_LEFT_SEC);
    let delay_r = named(
        audio_ctx.create_delay_with_max_delay_time(DELAY_MAX_SEC),
        "Delay R",
    )?;
    delay_r.delay_time().set_value(DELAY_DEFAULT_RIGHT_SEC);

    let delay_tone_l = create_biquad(
        audio_ctx,
        web::BiquadFilterType::Lowpass,
        DELAY_TONE_L_HZ,
        DELAY_TONE_Q,
        None,
        "Delay tone L",
    )?;
    let delay_tone_r = create_biquad(
        audio_ctx,
        web::BiquadFilterType::Lowpass,
        DELAY_TONE_R_HZ,
        DELAY_TONE_Q,
        None,
        "Delay tone R",
    )?;
    let delay_pan_l = named(web::StereoPannerNode::new(audio_ctx), "Delay pan L")?;
    delay_pan_l.pan().set_value(DELAY_PAN_LEFT);
    let delay_pan_r = named(web::StereoPannerNode::new(audio_ctx), "Delay pan R")?;
    delay_pan_r.pan().set_value(DELAY_PAN_RIGHT);

    let delay_fb_lr = create_gain(audio_ctx, DELAY_FEEDBACK_GAIN, "Delay fb L->R")?;
    let delay_fb_rl = create_gain(audio_ctx, DELAY_FEEDBACK_GAIN, "Delay fb R->L")?;
    let delay_wet = create_gain(audio_ctx, DELAY_WET_GAIN, "Delay wet")?;

    let delay_r_feed = create_gain(audio_ctx, 0.45, "Delay R feed")?;
    _ = delay_in.connect_with_audio_node(&delay_hp);
    _ = delay_hp.connect_with_audio_node(&delay_l);
    _ = delay_hp.connect_with_audio_node(&delay_r_feed);
    _ = delay_r_feed.connect_with_audio_node(&delay_r);
    _ = delay_l.connect_with_audio_node(&delay_tone_l);
    _ = delay_tone_l.connect_with_audio_node(&delay_pan_l);
    _ = delay_pan_l.connect_with_audio_node(&delay_wet);
    _ = delay_tone_l.connect_with_audio_node(&delay_fb_lr);
    _ = delay_fb_lr.connect_with_audio_node(&delay_r);
    _ = delay_r.connect_with_audio_node(&delay_tone_r);
    _ = delay_tone_r.connect_with_audio_node(&delay_pan_r);
    _ = delay_pan_r.connect_with_audio_node(&delay_wet);
    _ = delay_tone_r.connect_with_audio_node(&delay_fb_rl);
    _ = delay_fb_rl.connect_with_audio_node(&delay_l);
    _ = delay_wet.connect_with_audio_node(&master_gain);

    // Living harmonic foundation bed
    let bed = build_lattice_bed(
        audio_ctx,
        &master_gain,
        &reverb_in,
        &master_lp,
        initial_sub,
        initial_pad,
    )?;

    // Continuous bowed/ribbon play voice glued to the live pointer
    let cursor = build_cursor_voice(
        audio_ctx,
        &master_gain,
        &delay_in,
        &reverb_in,
        initial_pad[2].hz(),
    )?;

    Ok(FxBuses {
        master_gain,
        master_lp,
        sat_pre,
        sat_wet,
        sat_dry,
        reverb_in,
        reverb_wet,
        delay_in,
        delay_l,
        delay_r,
        delay_fb_lr,
        delay_fb_rl,
        delay_wet,
        bed,
        cursor,
    })
}

/// Compute tempo-synced stereo ping-pong delay times (dotted eighth left,
/// eighth right) clamped into a musical dub window.
pub fn ping_pong_delay_times(bpm: f32) -> (f32, f32) {
    let beat_sec = 60.0 / bpm.clamp(38.0, 240.0);
    let left = (beat_sec * 0.75).clamp(0.14, 1.35);
    let right = (beat_sec * 0.50).clamp(0.10, 0.95);
    (left, right)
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
    /// Expressive filter brightness `0.0..1.0` (lifted by touch/swirl height).
    pub brightness: f32,
}

/// Parallel slices of per-voice output buses used by multi-voice gesture chords.
#[derive(Clone, Copy)]
pub struct VoiceBuses<'a> {
    pub voice_gains: &'a [web::GainNode],
    pub delay_sends: &'a [web::GainNode],
    pub reverb_sends: &'a [web::GainNode],
}

/// Synthesize one expressive, key-tracked lowpass-filtered note routed through
/// a voice's dry gain and spatial FX sends.
pub fn trigger_one_shot(
    audio_ctx: &web::BaseAudioContext,
    now: f64,
    note: OneShotNote,
    bus: VoiceBus<'_>,
) {
    let at_cap = ACTIVE_VOICE_ENDS.with(|ends| {
        let mut ends = ends.borrow_mut();
        ends.retain(|&end| end > now);
        ends.len() >= crate::constants::MAX_POLYPHONY
    });
    if at_cap {
        return;
    }

    let frequency_hz = note.frequency.hz().clamp(28.0, 4200.0);
    let brightness = note.brightness.clamp(0.0, 1.0);
    let velocity = note.velocity.clamp(0.02, 1.0);
    let profile = synth_profile(note.waveform);

    let Ok(src_main) = web::OscillatorNode::new(audio_ctx) else {
        return;
    };
    let Ok(filter) = web::BiquadFilterNode::new(audio_ctx) else {
        return;
    };
    let Ok(env) = web::GainNode::new(audio_ctx) else {
        return;
    };

    let t0 = note.start_time.max(now + NOTE_MIN_LEAD_SEC);
    let dur = note.duration_sec.max(0.06);
    let sustain_t = (t0 + dur * NOTE_SUSTAIN_FRAC)
        .min(t0 + dur - NOTE_SUSTAIN_GUARD_SEC)
        .max(t0 + profile.attack_sec + 0.005);
    let end_t = t0 + dur + profile.release_tail_sec;
    let stop_t = end_t + NOTE_VOICE_END_PAD_SEC;
    ACTIVE_VOICE_ENDS.with(|ends| ends.borrow_mut().push(stop_t));

    // Main oscillator with tight musical onset pitch settle
    src_main.set_type(osc_type(note.waveform));
    _ = src_main
        .frequency()
        .set_value_at_time(frequency_hz * profile.glide_mul, t0);
    _ = src_main
        .frequency()
        .exponential_ramp_to_value_at_time(frequency_hz, t0 + profile.glide_time_sec);
    _ = src_main.connect_with_audio_node(&filter);

    // Detuned chorus oscillator for stereo/beating body
    let src_chorus = web::OscillatorNode::new(audio_ctx).ok();
    if let Some(chorus) = &src_chorus {
        chorus.set_type(osc_type(note.waveform));
        chorus.detune().set_value(profile.chorus_detune_cents);
        _ = chorus.frequency().set_value_at_time(frequency_hz, t0);
        if let Ok(c_gain) = web::GainNode::new(audio_ctx) {
            c_gain.gain().set_value(profile.chorus_gain);
            _ = chorus.connect_with_audio_node(&c_gain);
            _ = c_gain.connect_with_audio_node(&filter);
        } else {
            _ = chorus.connect_with_audio_node(&filter);
        }
    }

    // Harmonic layer: sub-octave body on bass, or fast-decaying glass overtone
    // on mid/high voices so attacks bloom then settle into pure fundamental.
    let src_overtone = web::OscillatorNode::new(audio_ctx).ok();
    if let Some(ot) = &src_overtone {
        ot.set_type(web::OscillatorType::Sine);
        let ot_hz = (frequency_hz * profile.overtone_mult).clamp(32.0, 5200.0);
        _ = ot.frequency().set_value_at_time(ot_hz, t0);
        if let Ok(ot_gain) = web::GainNode::new(audio_ctx) {
            let peak = profile.overtone_gain * (0.55 + 0.45 * brightness);
            if profile.overtone_fast_decay {
                _ = ot_gain.gain().set_value_at_time(NOTE_START_GAIN, t0);
                _ = ot_gain
                    .gain()
                    .linear_ramp_to_value_at_time(peak, t0 + profile.attack_sec);
                _ = ot_gain
                    .gain()
                    .exponential_ramp_to_value_at_time(NOTE_START_GAIN, t0 + 0.18 + dur * 0.35);
            } else {
                ot_gain.gain().set_value(peak);
            }
            _ = ot.connect_with_audio_node(&ot_gain);
            _ = ot_gain.connect_with_audio_node(&filter);
        }
    }

    // Per-note key-tracked resonant lowpass filter envelope
    filter.set_type(web::BiquadFilterType::Lowpass);
    filter.q().set_value(profile.filter_q);
    let bright_scale = 0.42 + 0.78 * brightness;
    let peak_hz = (frequency_hz
        * (profile.filter_base_mult + profile.filter_env_mult * velocity * bright_scale))
        .clamp(
            profile.filter_min_hz,
            profile.filter_max_hz.min(FILTER_MAX_HZ),
        );
    let floor_hz =
        (frequency_hz * profile.filter_floor_mult).clamp(profile.filter_min_hz * 0.75, peak_hz);
    let filter_decay_t = t0 + profile.attack_sec + 0.14 + dur * 0.42;
    _ = filter.frequency().set_value_at_time(peak_hz, t0);
    _ = filter
        .frequency()
        .exponential_ramp_to_value_at_time(floor_hz, filter_decay_t);

    // Click-free amplitude envelope
    env.gain().set_value(0.0);
    _ = env.gain().set_value_at_time(NOTE_START_GAIN, t0);
    _ = env
        .gain()
        .linear_ramp_to_value_at_time(velocity * NOTE_PEAK_GAIN, t0 + profile.attack_sec);
    _ = env
        .gain()
        .linear_ramp_to_value_at_time(velocity * profile.sustain_level, sustain_t);
    _ = env
        .gain()
        .exponential_ramp_to_value_at_time(NOTE_RELEASE_GAIN, end_t);

    _ = filter.connect_with_audio_node(&env);
    _ = env.connect_with_audio_node(bus.voice_gain);
    _ = env.connect_with_audio_node(bus.delay_send);
    _ = env.connect_with_audio_node(bus.reverb_send);

    _ = src_main.start_with_when(t0);
    _ = src_main.stop_with_when(stop_t);
    if let Some(chorus) = &src_chorus {
        _ = chorus.start_with_when(t0 + CHORUS_START_OFFSET_SEC);
        _ = chorus.stop_with_when(stop_t);
    }
    if let Some(ot) = &src_overtone {
        _ = ot.start_with_when(t0);
        _ = ot.stop_with_when(stop_t);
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

// --- Expressive scale-locked gesture voices --------------------------------
// Every interactive gesture (pointerdown touch pluck, drag/multitouch ribbon,
// tap flare strum, carve-drop cascade, and keyboard key/mode confirmation)
// quantizes strictly to the active root, scale/tuning, and detune.

/// Instant zero-latency foreground pluck fired on `pointerdown` so touching the
/// surface feels immediately present, stereo-placed, and musical.
pub fn emit_touch_pluck(
    audio_ctx: &web::AudioContext,
    engine: &MusicEngine,
    buses: VoiceBuses<'_>,
    uvx: f32,
    uvy: f32,
) {
    let voice_len = buses.voice_gains.len().max(1);
    let vi = if uvx < 0.34 {
        0
    } else if uvx < 0.68 {
        1 % voice_len
    } else {
        2 % voice_len
    };
    let brightness = (1.0 - uvy).clamp(0.0, 1.0);
    let freq = engine.quantize_note(uvx, -1, 2.0);
    let now = audio_ctx.current_time();
    let wf = if uvx < 0.25 {
        Waveform::Saw
    } else if uvx > 0.68 {
        Waveform::Sine
    } else {
        Waveform::Triangle
    };
    trigger_one_shot(
        audio_ctx,
        now,
        OneShotNote {
            waveform: wf,
            frequency: freq,
            velocity: (0.54 + 0.30 * brightness).clamp(0.42, 0.88),
            duration_sec: 0.30 + 0.34 * brightness as f64,
            start_time: now,
            brightness: (0.28 + 0.72 * brightness).clamp(0.0, 1.0),
        },
        VoiceBus {
            voice_gain: &buses.voice_gains[vi],
            delay_send: &buses.delay_sends[vi],
            reverb_send: &buses.reverb_sends[vi],
        },
    );
}

/// Crisp scale-locked ribbon articulation fired whenever the held cursor
/// crosses into a new scale degree during carve or multi-finger glide.
pub fn emit_ribbon_note(
    audio_ctx: &web::AudioContext,
    engine: &MusicEngine,
    buses: VoiceBuses<'_>,
    uvx: f32,
    uvy: f32,
    energy: f32,
) {
    let voice_len = buses.voice_gains.len().max(1);
    let brightness = (1.0 - uvy).clamp(0.0, 1.0);
    let freq = engine.quantize_note(uvx, -1, 2.0);
    let vi = if brightness > 0.55 {
        2 % voice_len
    } else {
        1 % voice_len
    };
    let now = audio_ctx.current_time();
    trigger_one_shot(
        audio_ctx,
        now,
        OneShotNote {
            waveform: if brightness > 0.58 {
                Waveform::Sine
            } else {
                Waveform::Triangle
            },
            frequency: freq,
            velocity: (0.38 + 0.26 * energy.clamp(0.0, 1.0) + 0.14 * brightness).clamp(0.32, 0.76),
            duration_sec: 0.26 + 0.34 * brightness as f64,
            start_time: now,
            brightness: (0.25 + 0.75 * brightness).clamp(0.0, 1.0),
        },
        VoiceBus {
            voice_gain: &buses.voice_gains[vi],
            delay_send: &buses.delay_sends[vi],
            reverb_send: &buses.reverb_sends[vi],
        },
    );
}

/// Gentle scale-locked harmonic bloom when 2+ fingers engage the multitouch
/// performance surface.
pub fn emit_multitouch_bloom(
    audio_ctx: &web::AudioContext,
    engine: &MusicEngine,
    buses: VoiceBuses<'_>,
    uvx: f32,
    uvy: f32,
    finger_count: usize,
) {
    let voice_len = buses.voice_gains.len().max(1);
    let brightness = (1.0 - uvy).clamp(0.0, 1.0);
    let chord = engine.scale_voicing(uvx, -1, 1.5, &MULTITOUCH_BLOOM_DEGREES);
    let now = audio_ctx.current_time();
    let count_boost = ((finger_count.saturating_sub(1)) as f32 * 0.05).min(0.18);
    for (i, &freq) in chord.iter().enumerate() {
        let vi = (i + 1) % voice_len;
        trigger_one_shot(
            audio_ctx,
            now,
            OneShotNote {
                waveform: if i == 0 {
                    Waveform::Triangle
                } else {
                    Waveform::Sine
                },
                frequency: freq,
                velocity: (0.22 + count_boost + 0.12 * brightness).clamp(0.18, 0.52),
                duration_sec: 0.58 + 0.22 * i as f64,
                start_time: now + i as f64 * 0.038,
                brightness: (brightness * 0.8 + 0.15).clamp(0.0, 1.0),
            },
            VoiceBus {
                voice_gain: &buses.voice_gains[vi],
                delay_send: &buses.delay_sends[vi],
                reverb_send: &buses.reverb_sends[vi],
            },
        );
    }
}

/// Tap → flare: a lush, scale-locked 4-note strummed voicing whose register
/// tracks horizontal position and whose brightness/length track vertical height.
pub fn emit_flare_chord(
    audio_ctx: &web::AudioContext,
    engine: &MusicEngine,
    buses: VoiceBuses<'_>,
    uvx: f32,
    uvy: f32,
) {
    let brightness = (1.0 - uvy).clamp(0.0, 1.0);
    let chord = engine.scale_voicing(uvx, -1, 1.5, &FLARE_DEGREES);
    let now = audio_ctx.current_time();
    let voice_len = buses.voice_gains.len().max(1);
    for (i, &freq) in chord.iter().enumerate() {
        let vi = i % voice_len;
        let wf = if i == 0 {
            Waveform::Triangle
        } else {
            engine.configs[vi % engine.configs.len()].waveform
        };
        let vel = (0.28 + 0.22 * brightness + i as f32 * 0.03).clamp(0.18, 0.68);
        let dur = 0.34 + 0.26 * brightness as f64 + 0.12 * (i % 3) as f64;
        trigger_one_shot(
            audio_ctx,
            now,
            OneShotNote {
                waveform: wf,
                frequency: freq,
                velocity: vel,
                duration_sec: dur,
                start_time: now + i as f64 * FLARE_STRUM_SEC,
                brightness,
            },
            VoiceBus {
                voice_gain: &buses.voice_gains[vi],
                delay_send: &buses.delay_sends[vi],
                reverb_send: &buses.reverb_sends[vi],
            },
        );
    }
}

/// Drag-release → carve: a resonant, scale-locked cascading resolution chord
/// anchored by a warm bass note and shaped by drag angle and peak motion.
pub fn emit_carve_chord(
    audio_ctx: &web::AudioContext,
    engine: &MusicEngine,
    buses: VoiceBuses<'_>,
    uvy: f32,
    motion_n: f32,
    angle01: f32,
) {
    let brightness = (1.0 - uvy).clamp(0.0, 1.0);
    let chord = engine.scale_voicing(angle01, 0, 1.0, &CARVE_DEGREES);
    let now = audio_ctx.current_time();
    let voice_len = buses.voice_gains.len().max(1);
    for (i, &freq) in chord.iter().enumerate() {
        let vi = i % voice_len;
        let wf = if i == 0 {
            Waveform::Saw
        } else if i < 3 {
            Waveform::Triangle
        } else {
            Waveform::Sine
        };
        let vel = (0.28 + 0.20 * motion_n.clamp(0.0, 1.0) + 0.10 * brightness).clamp(0.20, 0.66);
        let dur = 0.42 + 0.14 * (i % 3) as f64 + 0.24 * brightness as f64;
        trigger_one_shot(
            audio_ctx,
            now,
            OneShotNote {
                waveform: wf,
                frequency: freq,
                velocity: vel,
                duration_sec: dur,
                start_time: now + i as f64 * CARVE_STRUM_SEC,
                brightness: (brightness * 0.75 + 0.25 * motion_n).clamp(0.0, 1.0),
            },
            VoiceBus {
                voice_gain: &buses.voice_gains[vi],
                delay_send: &buses.delay_sends[vi],
                reverb_send: &buses.reverb_sends[vi],
            },
        );
    }
}

/// Restrained, scale-locked acoustic confirmation bloom (inspired by Confluon's
/// `cueControl`) when changing root, mode, or tuning from the keyboard.
pub fn emit_key_cue(audio_ctx: &web::AudioContext, engine: &MusicEngine, buses: VoiceBuses<'_>) {
    let voice_len = buses.voice_gains.len().max(1);
    let chord = engine.scale_voicing(0.0, 0, 1.0, &[0, 4]);
    let now = audio_ctx.current_time();
    for (i, &freq) in chord.iter().enumerate() {
        let vi = (i + 1) % voice_len;
        trigger_one_shot(
            audio_ctx,
            now,
            OneShotNote {
                waveform: Waveform::Sine,
                frequency: freq,
                velocity: 0.18 - 0.03 * i as f32,
                duration_sec: 0.30 + 0.12 * i as f64,
                start_time: now + i as f64 * 0.035,
                brightness: 0.45,
            },
            VoiceBus {
                voice_gain: &buses.voice_gains[vi],
                delay_send: &buses.delay_sends[vi],
                reverb_send: &buses.reverb_sends[vi],
            },
        );
    }
}
