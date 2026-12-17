use glam::Vec3;
use rand::prelude::*;
use std::time::Duration;

/// Tempo in beats per minute, clamped to the scheduler's supported range.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bpm(f32);

impl Bpm {
    pub const MIN: f32 = 1.0;
    pub const MAX: f32 = 400.0;

    /// Construct from a raw value, clamping to `[MIN, MAX]`; non-finite becomes `MIN`.
    pub fn new(value: f32) -> Self {
        Self(if value.is_finite() {
            value.clamp(Self::MIN, Self::MAX)
        } else {
            Self::MIN
        })
    }

    pub fn get(self) -> f32 {
        self.0
    }
}

/// Microtonal detune offset in cents, clamped to ±200 (±2 semitones).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cents(f32);

impl Cents {
    pub const LIMIT: f32 = 200.0;

    /// Construct from a raw value, clamping to `[-LIMIT, LIMIT]`.
    pub fn new(value: f32) -> Self {
        Self(value.clamp(-Self::LIMIT, Self::LIMIT))
    }

    pub fn get(self) -> f32 {
        self.0
    }
}

/// A (possibly fractional) MIDI note number; A4 = 69.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MidiNote(pub f32);

impl MidiNote {
    /// Convert to a frequency, applying a detune offset (A4 = 440 Hz).
    pub fn to_freq(self, detune: Cents) -> Frequency {
        Frequency(midi_to_hz_with_detune(self.0, detune.get()))
    }
}

/// A pitch in Hertz.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frequency(pub f32);

impl Frequency {
    pub fn hz(self) -> f32 {
        self.0
    }
}

/// Basic oscillator shape used by synths in the web front-end.
#[derive(Clone, Copy, Debug)]
pub enum Waveform {
    Sine,
    //Square,
    Saw,
    Triangle,
}

/// Static configuration for a voice used at engine construction time.
#[derive(Clone, Debug)]
pub struct VoiceConfig {
    /// Oscillator type to synthesize this voice in the web frontend.
    pub waveform: Waveform,
    /// Initial engine-space position (XZ plane; Y is typically 0).
    pub base_position: Vec3,
    /// Chance (0.0-1.0) that this voice triggers on each grid step.
    pub trigger_probability: f32,
    /// Octave adjustment relative to the root note (-2 to +2).
    pub octave_offset: i32,
    /// Base note duration in seconds.
    pub base_duration: f32,
}

/// A scheduled musical event produced by the engine for playback.
#[derive(Clone, Debug, Default)]
pub struct NoteEvent {
    /// Which voice this event belongs to (index into `voices`).
    pub voice_index: usize,
    /// Target pitch in Hertz (already converted from MIDI).
    pub frequency_hz: Frequency,
    /// Normalized loudness 0..1 (mapped to the gain envelope).
    pub velocity: f32,
    /// Nominal duration in seconds (envelope length).
    pub duration_sec: f32,
    /// Absolute start time on the playback clock, in seconds, stamped by the
    /// caller of `generate_step`. The engine treats it as an opaque timestamp.
    pub start_time: f64,
}

/// Mutable runtime state per voice.
#[derive(Clone, Debug)]
pub struct VoiceState {
    pub position: Vec3,
}

/// Global engine parameters controlling tempo and scale.
#[derive(Clone, Debug)]
pub struct EngineParams {
    /// Scheduler tempo in beats per minute.
    pub bpm: Bpm,
    /// Allowed pitch degree set, expressed as semitone offsets.
    pub scale: &'static [f32],
    /// MIDI note number of the tonal center (e.g. 60 for C4).
    pub root_midi: i32,
    /// Global detune offset in cents (-200 to +200).
    pub detune_cents: Cents,
}

impl Default for EngineParams {
    fn default() -> Self {
        Self {
            bpm: Bpm::new(92.0),
            scale: DORIAN,
            root_midi: 62, // D4
            detune_cents: Cents::default(),
        }
    }
}

/// Default five-note scale centered around middle C.
pub const C_MAJOR_PENTATONIC: &[f32] = &[0.0, 2.0, 4.0, 7.0, 9.0, 12.0];

/// Diatonic modes (relative semitone degrees)
pub const IONIAN: &[f32] = &[0.0, 2.0, 4.0, 5.0, 7.0, 9.0, 11.0, 12.0]; // major
pub const DORIAN: &[f32] = &[0.0, 2.0, 3.0, 5.0, 7.0, 9.0, 10.0, 12.0];
pub const PHRYGIAN: &[f32] = &[0.0, 1.0, 3.0, 5.0, 7.0, 8.0, 10.0, 12.0];
pub const LYDIAN: &[f32] = &[0.0, 2.0, 4.0, 6.0, 7.0, 9.0, 11.0, 12.0];
pub const MIXOLYDIAN: &[f32] = &[0.0, 2.0, 4.0, 5.0, 7.0, 9.0, 10.0, 12.0];
pub const AEOLIAN: &[f32] = &[0.0, 2.0, 3.0, 5.0, 7.0, 8.0, 10.0, 12.0]; // natural minor
pub const LOCRIAN: &[f32] = &[0.0, 1.0, 3.0, 5.0, 6.0, 8.0, 10.0, 12.0];

/// Alternative tuning systems, as semitone offsets (the last entry is the octave).
/// The 19-TET and 31-TET variants are the n-EDO major pentatonic — the major
/// scale's pentatonic degrees mapped to semitones by `step * 12 / n` — so each
/// lands on a genuinely different microtonal grid. 24-TET is a quarter-tone
/// pentatonic (every value is a multiple of a 24-EDO step).
pub const TET19_PENTATONIC: &[f32] = &[0.0, 1.8947, 3.7895, 6.9474, 8.8421, 12.0]; // 19-EDO steps 0,3,6,11,14
pub const TET24_PENTATONIC: &[f32] = &[0.0, 2.5, 5.0, 7.5, 10.0, 12.0];
pub const TET31_PENTATONIC: &[f32] = &[0.0, 1.9355, 3.871, 6.9677, 8.9032, 12.0]; // 31-EDO steps 0,5,10,18,23

/// Human-readable name for a scale, matched by identity against the scale consts.
pub fn scale_name(scale: &[f32]) -> &'static str {
    match scale {
        s if s == IONIAN => "Ionian (major)",
        s if s == DORIAN => "Dorian",
        s if s == PHRYGIAN => "Phrygian",
        s if s == LYDIAN => "Lydian",
        s if s == MIXOLYDIAN => "Mixolydian",
        s if s == AEOLIAN => "Aeolian (minor)",
        s if s == LOCRIAN => "Locrian",
        s if s == C_MAJOR_PENTATONIC => "C Major Pentatonic",
        s if s == TET19_PENTATONIC => "19-TET pentatonic",
        s if s == TET24_PENTATONIC => "24-TET pentatonic",
        s if s == TET31_PENTATONIC => "31-TET pentatonic",
        _ => "Custom",
    }
}

/// Inverse of [`scale_name`]: map a display name back to a scale constant.
pub fn scale_for_name(name: &str) -> Option<&'static [f32]> {
    Some(match name {
        "Ionian (major)" => IONIAN,
        "Dorian" => DORIAN,
        "Phrygian" => PHRYGIAN,
        "Lydian" => LYDIAN,
        "Mixolydian" => MIXOLYDIAN,
        "Aeolian (minor)" => AEOLIAN,
        "Locrian" => LOCRIAN,
        "C Major Pentatonic" => C_MAJOR_PENTATONIC,
        "19-TET pentatonic" => TET19_PENTATONIC,
        "24-TET pentatonic" => TET24_PENTATONIC,
        "31-TET pentatonic" => TET31_PENTATONIC,
        _ => return None,
    })
}

/// Random generative scheduler producing `NoteEvent`s on an eighth-note grid.
///
/// The engine maintains per-voice state and RNGs. On each tick, it advances an
/// internal accumulator based on the configured tempo (`params.bpm`) and emits
/// events aligned to an eighth-note grid. Voices have distinct trigger
/// probabilities, octave ranges, and base durations to create a simple texture.
///
/// Typical usage:
/// - Construct with `MusicEngine::new(configs, params, seed)`
/// - Call `tick(dt, &mut out_events)` regularly to schedule audio
/// - Use `reseed_voice` and `set_voice_position` to interact with engine state
pub struct MusicEngine {
    pub voices: Vec<VoiceState>,
    pub configs: Vec<VoiceConfig>,
    pub params: EngineParams,
    /// Global trigger-density multiplier (`0.15..1.5`, default `1.0`) driven by
    /// hardware/performance macros.
    pub density_scale: f32,
    rngs: Vec<StdRng>,
    beat_accum: f64,
    grid_time: f64,
    step_counter: u64,
}

impl MusicEngine {
    /// Construct a new engine with voices derived from the provided configs.
    pub fn new(configs: Vec<VoiceConfig>, params: EngineParams, seed: u64) -> Self {
        let voices = configs
            .iter()
            .map(|c| VoiceState {
                position: c.base_position,
            })
            .collect::<Vec<_>>();

        // Derive per-voice RNGs from base seed so we can reseed voices independently
        let rngs = (0..voices.len())
            .map(|i| {
                let mix = seed ^ (i as u64).wrapping_mul(SEED_MIX_PRIME);
                StdRng::seed_from_u64(mix)
            })
            .collect::<Vec<_>>();

        Self {
            voices,
            configs,
            params,
            density_scale: 1.0,
            rngs,
            beat_accum: 0.0,
            grid_time: 0.0,
            step_counter: 0,
        }
    }

    /// Set the scheduler tempo. The `Bpm` newtype has already validated the value.
    pub fn set_bpm(&mut self, bpm: Bpm) {
        self.params.bpm = bpm;
    }

    /// Set the global detune offset. The `Cents` newtype has already clamped it to ±200.
    pub fn set_detune_cents(&mut self, detune: Cents) {
        self.params.detune_cents = detune;
    }

    /// Adjust the global detune offset by a delta; the result is re-clamped to ±200 cents.
    pub fn adjust_detune_cents(&mut self, delta: Cents) {
        self.params.detune_cents = Cents::new(self.params.detune_cents.get() + delta.get());
    }

    /// Reset the global detune offset to 0 cents (no detune).
    pub fn reset_detune(&mut self) {
        self.params.detune_cents = Cents::default();
    }

    /// Update the engine-space position of a voice.
    pub fn set_voice_position(&mut self, voice_index: usize, pos: Vec3) {
        if let Some(v) = self.voices.get_mut(voice_index) {
            v.position = pos;
        }
    }

    /// Reseed the per-voice RNG. If `seed` is None, a new random seed is chosen.
    pub fn reseed_voice(&mut self, voice_index: usize, seed: Option<u64>) {
        if let Some(r) = self.rngs.get_mut(voice_index) {
            let new_seed = seed.unwrap_or_else(|| r.gen());
            *r = StdRng::seed_from_u64(new_seed);
        }
    }

    /// Reseed every voice deterministically from one base seed, using the same
    /// per-voice derivation as [`MusicEngine::new`] — so `reseed_all(s)` yields
    /// the identical sequence to constructing the engine with seed `s`.
    pub fn reseed_all(&mut self, seed: u64) {
        for (i, r) in self.rngs.iter_mut().enumerate() {
            let mix = seed ^ (i as u64).wrapping_mul(SEED_MIX_PRIME);
            *r = StdRng::seed_from_u64(mix);
        }
    }

    /// Seconds per eighth-note grid step at the current tempo. `Bpm` guarantees a
    /// finite, positive value, so this is always finite and `> 0`.
    pub fn step_duration(&self) -> f64 {
        (60.0 / self.params.bpm.get() as f64) / 2.0
    }

    /// Advance the scheduler by `dt` on the engine's own monotonic clock, pushing
    /// any newly scheduled `NoteEvent`s into `out_events`. This is the
    /// host-friendly driver (used by tests). The web frontend instead drives
    /// [`generate_step`](Self::generate_step) directly with absolute audio-clock
    /// times, so playback timing is sample-accurate rather than frame-quantized.
    pub fn tick(&mut self, dt: Duration, out_events: &mut Vec<NoteEvent>) {
        let step = self.step_duration();
        self.beat_accum += dt.as_secs_f64();
        // Bound catch-up so a long stall (e.g. a backgrounded tab whose rAF was
        // throttled) doesn't dump a flood of notes when the loop resumes.
        self.beat_accum = self.beat_accum.min(step * MAX_CATCHUP_STEPS);
        while self.beat_accum >= step {
            self.beat_accum -= step;
            self.generate_step(self.grid_time, out_events);
            self.grid_time += step;
        }
    }

    /// Convert a signed scale-degree index into an exact MIDI note in the
    /// active `root_midi + scale`, wrapping cleanly across octaves even when
    /// `scale` includes a trailing octave (`12.0`) entry.
    pub fn scale_step_midi(&self, step_index: i32, octave_offset: i32) -> f32 {
        let scale = self.params.scale;
        if scale.is_empty() {
            return self.params.root_midi as f32 + (octave_offset * 12) as f32;
        }
        // Exclude duplicate trailing octave (e.g. 12.0) so degree strides step
        // smoothly across octaves without repeating the tonic.
        let unique_len =
            if scale.len() > 1 && (scale[scale.len() - 1] - SEMITONES_PER_OCTAVE).abs() < 0.01 {
                scale.len() - 1
            } else {
                scale.len()
            };
        let oct_shift = step_index.div_euclid(unique_len as i32);
        let deg_idx = step_index.rem_euclid(unique_len as i32) as usize;
        self.params.root_midi as f32 + scale[deg_idx] + ((octave_offset + oct_shift) * 12) as f32
    }

    /// Quantize a normalized `[0, 1]` surface position onto the active scale
    /// across `span_octaves` octaves starting at `base_octave`, applying global
    /// detune.
    pub fn quantize_note(&self, norm_pos: f32, base_octave: i32, span_octaves: f32) -> Frequency {
        let scale = self.params.scale;
        let unique_len =
            if scale.len() > 1 && (scale[scale.len() - 1] - SEMITONES_PER_OCTAVE).abs() < 0.01 {
                scale.len() - 1
            } else {
                scale.len().max(1)
            };
        let total_steps = ((unique_len as f32) * span_octaves.max(0.5))
            .round()
            .max(1.0);
        let step = (norm_pos.clamp(0.0, 1.0) * total_steps).round() as i32;
        let midi = self.scale_step_midi(step, base_octave);
        MidiNote(midi).to_freq(self.params.detune_cents)
    }

    /// Build an in-scale chord voicing around a normalized surface position,
    /// returning one frequency per `degree_offsets` entry with global detune.
    pub fn scale_voicing(
        &self,
        norm_pos: f32,
        base_octave: i32,
        span_octaves: f32,
        degree_offsets: &[i32],
    ) -> Vec<Frequency> {
        let scale = self.params.scale;
        let unique_len =
            if scale.len() > 1 && (scale[scale.len() - 1] - SEMITONES_PER_OCTAVE).abs() < 0.01 {
                scale.len() - 1
            } else {
                scale.len().max(1)
            };
        let total_steps = ((unique_len as f32) * span_octaves.max(0.5))
            .round()
            .max(1.0);
        let base_step = (norm_pos.clamp(0.0, 1.0) * total_steps).round() as i32;
        degree_offsets
            .iter()
            .map(|&off| {
                let midi = self.scale_step_midi(base_step + off, base_octave);
                MidiNote(midi).to_freq(self.params.detune_cents)
            })
            .collect()
    }

    /// Compute the centered mono sub frequency (`36..92 Hz`) and a 3-voice open
    /// harmonic pad voicing locked to the current root, scale, and detune.
    pub fn pad_chord_frequencies(&self) -> (Frequency, [Frequency; 3]) {
        let detune = self.params.detune_cents;
        let mut sub_hz = MidiNote(self.params.root_midi as f32 - 24.0)
            .to_freq(detune)
            .hz();
        while sub_hz < 36.0 {
            sub_hz *= 2.0;
        }
        while sub_hz > 92.0 {
            sub_hz *= 0.5;
        }
        let scale = self.params.scale;
        let unique_len =
            if scale.len() > 1 && (scale[scale.len() - 1] - SEMITONES_PER_OCTAVE).abs() < 0.01 {
                scale.len() - 1
            } else {
                scale.len().max(1)
            };
        // Pick an open fifth-like upper degree (~60% through the scale) plus
        // an octave-or-ninth color tone so the pad stays consonant across all
        // diatonic modes and microtonal pentatonics.
        let fifth_step = if unique_len >= 7 {
            4 // diatonic 5th (7 semitones in Ionian/Dorian/etc.)
        } else if unique_len >= 5 {
            3 // pentatonic 5th (degree index 3 -> 7 semitones)
        } else {
            0
        };
        let color_step = if unique_len >= 7 {
            unique_len as i32 + 1 // warm 9th above the octave
        } else {
            unique_len as i32 // pure octave for pentatonics / drone
        };
        let pad0 = MidiNote(self.scale_step_midi(0, -1)).to_freq(detune);
        let pad1 = MidiNote(self.scale_step_midi(fifth_step, -1)).to_freq(detune);
        let pad2 = MidiNote(self.scale_step_midi(color_step, -1)).to_freq(detune);
        (Frequency(sub_hz), [pad0, pad1, pad2])
    }

    /// Generate one grid step for all voices, stamping each emitted `NoteEvent`
    /// with `start_time` (an absolute time on the caller's playback clock). This
    /// is the primitive the lookahead scheduler drives directly.
    pub fn generate_step(&mut self, start_time: f64, out_events: &mut Vec<NoteEvent>) {
        let step = self.step_counter;
        self.step_counter = self.step_counter.wrapping_add(1);
        let phrase_idx = ((step / PHRASE_STEP_LEN) as usize) % PHRASE_DEGREE_SHIFTS.len();
        let phrase_degree = PHRASE_DEGREE_SHIFTS[phrase_idx];

        for (i, voice) in self.voices.iter().enumerate() {
            let rng = &mut self.rngs[i];
            let scale = self.params.scale;
            let scale_len = scale.len();
            if scale_len == 0 {
                continue;
            }
            let octave12 = (self.configs[i].octave_offset * 12) as f32;
            let root_midi = self.params.root_midi as f32;
            let profile = voice_profile(i);

            // A single-degree scale is the degenerate "drone" case: every step plays
            // that one pitch, so the polymeter/accent/contour layers are bypassed.
            let (gate, accent, midi);
            if scale_len == 1 {
                gate = 1.0;
                accent = 0.0;
                let prob = self.configs[i].trigger_probability.clamp(0.0, 1.0);
                if rng.gen::<f32>() >= prob {
                    continue;
                }
                midi = root_midi + scale[0] + octave12;
            } else {
                let polymeter = polymeter_for_voice(i);
                let hard_gate =
                    euclidean_gate(step, polymeter.steps, polymeter.hits, polymeter.rotate);
                let swing = 0.5
                    + 0.5
                        * (step as f32 * (SWING_FREQ_BASE + i as f32 * SWING_FREQ_VOICE_STEP))
                            .sin();
                let travel = 0.5
                    + 0.5
                        * (step as f32 * (TRAVEL_FREQ_BASE + i as f32 * TRAVEL_FREQ_VOICE_STEP)
                            + voice.position.x * TRAVEL_POS_X_W
                            + voice.position.z * TRAVEL_POS_Z_W)
                            .cos();
                gate = (GATE_HARD_W * hard_gate + GATE_SWING_W * swing + GATE_TRAVEL_W * travel)
                    .clamp(0.0, 1.0);
                accent = accent_gate(step, i);
                let prob = ((self.configs[i].trigger_probability
                    * (PROB_BASE + PROB_GATE_W * gate)
                    + PROB_ACCENT_W * accent
                    + PROB_PHRASE_W * (phrase_idx as f32 / PHRASE_DEGREE_SHIFTS.len() as f32))
                    * self.density_scale.clamp(0.10, 1.60))
                .clamp(PROB_MIN, PROB_MAX);
                if rng.gen::<f32>() >= prob {
                    continue;
                }

                let motif = motif_for_voice(i, step);
                let stride = (i as i32 * 2) + 1;
                // Keep all voices strictly inside the active mode/tuning by
                // applying phrase movement in scale degrees rather than raw
                // chromatic offsets. Bass (voice 0) biases strongly toward the
                // phrase root/fifth so the polymetric pulse anchors the harmony.
                let phase = if i == 0 && accent > 0.65 {
                    phrase_degree
                } else {
                    (step as i32 * stride) + motif + phrase_degree
                };
                let unique_len = if scale_len > 1
                    && (scale[scale_len - 1] - SEMITONES_PER_OCTAVE).abs() < 0.01
                {
                    scale_len - 1
                } else {
                    scale_len
                };
                let scale_pos = phase.rem_euclid(unique_len as i32);
                let mut degree = scale[scale_pos as usize];
                if accent > ACCENT_OCTAVE_THRESHOLD && rng.gen::<f32>() < ACCENT_OCTAVE_CHANCE {
                    degree += SEMITONES_PER_OCTAVE;
                }

                let register = if gate > profile.register_high_gate {
                    profile.register_high_offset
                } else {
                    profile.register_low_offset
                };
                let micro_drift = (rng.gen::<f32>() - 0.5) * MICRO_DRIFT_DEPTH;
                midi = root_midi + degree + register + octave12 + micro_drift;
            }
            let freq = MidiNote(midi).to_freq(self.params.detune_cents);

            let vel = (profile.vel_base
                + profile.vel_span
                    * (VEL_GATE_W * gate
                        + VEL_ACCENT_W * accent
                        + VEL_RANDOM_W * rng.gen::<f32>()))
            .clamp(0.0, 1.0);
            let sustain = (1.0 - profile.staccato * gate).clamp(SUSTAIN_MIN, SUSTAIN_MAX);
            let jitter = JITTER_BASE + JITTER_SPAN * rng.gen::<f32>();
            let dur = (self.configs[i].base_duration * profile.dur_scale * sustain * jitter)
                .max(DUR_MIN_SEC);
            out_events.push(NoteEvent {
                voice_index: i,
                frequency_hz: freq,
                velocity: vel,
                duration_sec: dur,
                start_time,
            });
        }
    }
}

// --- Generative tuning -----------------------------------------------------
// Weights, thresholds, and per-voice profiles that shape per-step note
// generation, named here instead of inline so the musical behavior is legible
// and tweakable in one place.
const SEED_MIX_PRIME: u64 = 0x9E37_79B9_7F4A_7C15;
const PHRASE_STEP_LEN: u64 = 12;

const SWING_FREQ_BASE: f32 = 0.09;
const SWING_FREQ_VOICE_STEP: f32 = 0.03;
const TRAVEL_FREQ_BASE: f32 = 0.07;
const TRAVEL_FREQ_VOICE_STEP: f32 = 0.04;
const TRAVEL_POS_X_W: f32 = 1.3;
const TRAVEL_POS_Z_W: f32 = 0.9;

const GATE_HARD_W: f32 = 0.62; // Euclidean hard-gate weight in the gate blend
const GATE_SWING_W: f32 = 0.24;
const GATE_TRAVEL_W: f32 = 0.14;
const PROB_BASE: f32 = 0.16; // trigger-probability floor before gate scaling
const PROB_GATE_W: f32 = 0.76;
const PROB_ACCENT_W: f32 = 0.10;
const PROB_PHRASE_W: f32 = 0.08;
const PROB_MIN: f32 = 0.02;
const PROB_MAX: f32 = 0.98;
const ACCENT_OCTAVE_THRESHOLD: f32 = 0.84; // accent above this can jump an octave
const ACCENT_OCTAVE_CHANCE: f32 = 0.24;
// Subtle analog pitch humanization (±1.5¢) instead of sour half-semitone drift.
const MICRO_DRIFT_DEPTH: f32 = 0.03;
const VEL_GATE_W: f32 = 0.58;
const VEL_ACCENT_W: f32 = 0.22;
const VEL_RANDOM_W: f32 = 0.20;
const SUSTAIN_MIN: f32 = 0.18;
const SUSTAIN_MAX: f32 = 1.35;
const JITTER_BASE: f32 = 0.72;
const JITTER_SPAN: f32 = 0.48;
const DUR_MIN_SEC: f32 = 0.04;

const ACCENT_CYCLE_BASE: u64 = 16;
const ACCENT_CYCLE_VOICE_STEP: u64 = 3;
const ACCENT_PHASE_VOICE_STEP: u64 = 3;
const ACCENT_HARD_STEP_DIVISOR: u64 = 4;
const ACCENT_HARD_PEAK: f32 = 1.0;
const ACCENT_HARD_MID: f32 = 0.58;
const ACCENT_HARD_LOW: f32 = 0.24;
const ACCENT_SWING_FREQ_BASE: f32 = 0.11;
const ACCENT_SWING_FREQ_VOICE_STEP: f32 = 0.04;
const ACCENT_HARD_W: f32 = 0.65;
const ACCENT_SWING_W: f32 = 0.35;

const A4_HZ: f32 = 440.0;
const A4_MIDI: f32 = 69.0;
const SEMITONES_PER_OCTAVE: f32 = 12.0;
const CENTS_PER_SEMITONE: f32 = 100.0;

/// Per-voice register, velocity, duration, and articulation profile.
#[derive(Clone, Copy)]
struct VoiceProfile {
    register_high_gate: f32,
    register_high_offset: f32,
    register_low_offset: f32,
    vel_base: f32,
    vel_span: f32,
    dur_scale: f32,
    staccato: f32,
}

const VOICE_PROFILES: [VoiceProfile; 3] = [
    // Bass — grounded D2–D3 pocket (with octave_offset -2) so hits sit cleanly above the mono sub
    VoiceProfile {
        register_high_gate: 0.78,
        register_high_offset: 0.0,
        register_low_offset: -12.0,
        vel_base: 0.48,
        vel_span: 0.34,
        dur_scale: 1.45,
        staccato: 0.28,
    },
    // Mid — warm singing core around root octave
    VoiceProfile {
        register_high_gate: 0.0,
        register_high_offset: 0.0,
        register_low_offset: 0.0,
        vel_base: 0.30,
        vel_span: 0.40,
        dur_scale: 0.88,
        staccato: 0.48,
    },
    // High / bell chime — stays in D5–D7 below ear-fatiguing super-high frequencies
    VoiceProfile {
        register_high_gate: 0.72,
        register_high_offset: 12.0,
        register_low_offset: 0.0,
        vel_base: 0.24,
        vel_span: 0.52,
        dur_scale: 0.62,
        staccato: 0.58,
    },
];

fn voice_profile(voice_index: usize) -> VoiceProfile {
    VOICE_PROFILES[voice_index.min(VOICE_PROFILES.len() - 1)]
}

#[derive(Clone, Copy)]
struct PolymeterPattern {
    steps: u32,
    hits: u32,
    rotate: u32,
}

const POLYMETER_PATTERNS: [PolymeterPattern; 3] = [
    PolymeterPattern {
        steps: 13,
        hits: 5,
        rotate: 0,
    },
    PolymeterPattern {
        steps: 11,
        hits: 7,
        rotate: 2,
    },
    PolymeterPattern {
        steps: 17,
        hits: 4,
        rotate: 5,
    },
];

const MOTIF_BASS: [i32; 12] = [0, 2, -1, 4, 0, 3, -2, 5, 1, -1, 3, 0];
const MOTIF_MID: [i32; 9] = [0, 1, 3, 2, -1, 4, 1, 2, 0];
const MOTIF_HIGH: [i32; 10] = [0, 4, 2, 5, 1, 6, 3, 5, 2, 4];

/// Maximum grid steps the scheduler catches up in a single `tick`, bounding the
/// note flood after a long stall (a backgrounded, rAF-throttled tab).
const MAX_CATCHUP_STEPS: f64 = 4.0;

// Diatonic/modal phrase anchors in scale degrees (root → IV → V → iii → VI → IV → V → root)
// so harmonic movement stays strictly inside the active mode/tuning.
const PHRASE_DEGREE_SHIFTS: [i32; 16] = [0, 0, 0, 3, 3, 4, 4, 0, 0, 5, 5, 3, 3, 4, 2, 0];

fn euclidean_gate(step: u64, steps: u32, hits: u32, rotate: u32) -> f32 {
    if steps == 0 || hits == 0 {
        return 0.0;
    }
    let p = ((step as u32) + rotate) % steps;
    let a = (p * hits) / steps;
    let b = (((p + 1) % steps) * hits) / steps;
    if a != b {
        1.0
    } else {
        0.0
    }
}

fn polymeter_for_voice(voice_index: usize) -> PolymeterPattern {
    POLYMETER_PATTERNS[voice_index % POLYMETER_PATTERNS.len()]
}

fn motif_for_voice(voice_index: usize, step: u64) -> i32 {
    match voice_index % 3 {
        0 => MOTIF_BASS[step as usize % MOTIF_BASS.len()],
        1 => MOTIF_MID[step as usize % MOTIF_MID.len()],
        _ => MOTIF_HIGH[step as usize % MOTIF_HIGH.len()],
    }
}

fn accent_gate(step: u64, voice_index: usize) -> f32 {
    let cycle = ACCENT_CYCLE_BASE + voice_index as u64 * ACCENT_CYCLE_VOICE_STEP;
    let phase = (step + ACCENT_PHASE_VOICE_STEP * voice_index as u64) % cycle;
    let hard = if phase == 0 || phase == cycle / 2 {
        ACCENT_HARD_PEAK
    } else if phase.is_multiple_of(ACCENT_HARD_STEP_DIVISOR) {
        ACCENT_HARD_MID
    } else {
        ACCENT_HARD_LOW
    };
    let swing = 0.5
        + 0.5
            * (step as f32
                * (ACCENT_SWING_FREQ_BASE + voice_index as f32 * ACCENT_SWING_FREQ_VOICE_STEP))
                .cos();
    (ACCENT_HARD_W * hard + ACCENT_SWING_W * swing).clamp(0.0, 1.0)
}

/// Convert a MIDI note number to Hertz (A4=440 Hz).
///
/// Monotonic and exhibits octave symmetry: +12 semitones doubles the frequency.
/// Supports fractional MIDI values for microtonal precision.
pub fn midi_to_hz(midi: f32) -> f32 {
    A4_HZ * (2.0_f32).powf((midi - A4_MIDI) / SEMITONES_PER_OCTAVE)
}

/// Convert a MIDI note number to Hertz with detune offset in cents.
///
/// The detune_cents parameter allows for microtonal adjustments:
/// - Positive values raise the pitch (e.g., +50¢ = quarter tone sharp)
/// - Negative values lower the pitch (e.g., -50¢ = quarter tone flat)
/// - Range: -200 to +200 cents (±2 semitones)
pub fn midi_to_hz_with_detune(midi: f32, detune_cents: f32) -> f32 {
    let clamped_detune = detune_cents.clamp(-Cents::LIMIT, Cents::LIMIT);
    let detune_semitones = clamped_detune / CENTS_PER_SEMITONE;
    let adjusted_midi = midi + detune_semitones;
    midi_to_hz(adjusted_midi)
}
