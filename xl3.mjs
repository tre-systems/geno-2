// Novation Launch Control XL 3 Web MIDI interface for Geno-2.
//
// Uses volatile DAW Control CC/note messages only (no SysEx permission needed;
// custom modes, firmware, global settings, and DIN routing are never written),
// with a graceful Mode 16 (channel 16) fallback when DAW ports are unavailable.

export const XL3_ROWS = [69, 72, 73];

export const SCALES = [
  "Ionian (major)",
  "Dorian",
  "Phrygian",
  "Lydian",
  "Mixolydian",
  "Aeolian (minor)",
  "Locrian",
  "C Major Pentatonic",
  "19-TET pentatonic",
  "24-TET pentatonic",
  "31-TET pentatonic",
];

const ROOT_MIN = 48; // C3
const ROOT_MAX = 72; // C5
const BPM_MIN = 44;
const BPM_MAX = 180;
const NOTE_NAMES = ["C", "C#", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"];

export function midiNoteLabel(midi) {
  const m = Math.round(midi);
  const name = NOTE_NAMES[((m % 12) + 12) % 12];
  const octave = Math.floor(m / 12) - 1;
  return `${name}${octave}`;
}

export function xl3Pairs(access) {
  const prefix = (name) =>
    name?.match(/^(.*(?:LCXL3|Launch Control XL 3).*?)\s+DAW\s+(?:In|Out)$/i)?.[1];
  return [...access.inputs.values()]
    .filter((p) => p.state === "connected" && prefix(p.name))
    .flatMap((input) => {
      const outputs = [...access.outputs.values()].filter(
        (p) => p.state === "connected" && prefix(p.name) === prefix(input.name),
      );
      return outputs.length === 1 ? [{ input, output: outputs[0] }] : [];
    });
}

export function xl3MainInputs(access) {
  const isMain = (name) =>
    /(?:LCXL3|Launch Control XL 3)/i.test(name || "") &&
    !/\bDAW\b/i.test(name || "") &&
    !/\bDIN\b/i.test(name || "");
  return [...access.inputs.values()].filter((p) => p.state === "connected" && isMain(p.name));
}

export class XL3 {
  constructor({
    read,
    change,
    action,
    feedback = () => {},
    schedule = (callback) => setTimeout(callback, 16),
    cancel = (id) => clearTimeout(id),
  }) {
    Object.assign(this, { read, change, action, feedback, schedule, cancel });
    this.pending = null;
    this.forceFeedback = false;
    this.lights = new Map();
    this.generation = 0;
    this.pickup = new Map();
    this.down = new Set();
    this.sent = new Map();
    this.shift = false;
    this.active = false;
    this.mode16 = false;
  }

  send(bytes) {
    if (this.output?.state === "connected") this.output.send(bytes);
  }

  async connect(pair) {
    this.disconnect();
    const generation = this.generation;
    await pair.input.open();
    if (generation !== this.generation) return false;
    await pair.output.open();
    if (generation !== this.generation) return false;
    this.input = pair.input;
    this.output = pair.output;
    this.active = true;
    this.mode16 = false;
    this.input.onmidimessage = (event) => this.receive(event.data);
    this.send([0x9f, 12, 127]); // Enable DAW ownership; no SysEx needed.
    this.send([0xb6, 30, 2]); // Select DAW Control surface.
    for (const row of XL3_ROWS) this.send([0xb6, row, 127]);
    this.send([0xb6, 70, 0]); // App owns fader pickup.
    this.sync(true);
    return true;
  }

  async connectMode16(input) {
    this.disconnect();
    const generation = this.generation;
    await input.open();
    if (generation !== this.generation) return false;
    this.input = input;
    this.output = null;
    this.active = true;
    this.mode16 = true;
    this.input.onmidimessage = (event) => this.receiveMode16(event.data);
    return true;
  }

  disconnect() {
    this.generation++;
    if (this.pending !== null) this.cancel(this.pending);
    this.pending = null;
    this.forceFeedback = false;
    this.lights.clear();
    if (this.input) this.input.onmidimessage = null;
    if (this.output) {
      for (const row of XL3_ROWS) this.send([0xb6, row, 0]);
      this.send([0x9f, 12, 0]);
    }
    this.input = null;
    this.output = null;
    this.active = false;
    this.mode16 = false;
    this.shift = false;
    this.pickup.clear();
    this.down.clear();
    this.sent.clear();
    this.feedback({ buttonsReset: true });
  }

  applyPickup(slot, value) {
    const spec = this.read(slot);
    if (!spec || spec.disabled) return;
    const next = value / 127;
    const state = this.pickup.get(slot) || {
      previous: next,
      target: spec.position,
      picked: false,
    };
    if (Math.abs(state.target - spec.position) > 1e-7) state.picked = false;
    state.picked ||=
      Math.abs(next - spec.position) <= 1.5 / 127 ||
      (state.previous - spec.position) * (next - spec.position) <= 0;
    state.previous = next;
    if (state.picked) this.change(slot, next);
    state.target = this.read(slot).position;
    this.pickup.set(slot, state);
    this.feedback({
      slot,
      label: spec.label,
      picked: state.picked,
      direction: next < spec.position ? "up" : "down",
    });
    this.sync();
  }

  receiveMode16(bytes) {
    if (!this.input || !this.active) return;
    const [status, cc, value] = bytes;
    if (bytes.length !== 3 || status !== 0xbf) return;
    if (cc >= 5 && cc <= 12) {
      this.applyPickup(24 + cc - 5, value);
    } else if (cc >= 13 && cc <= 36) {
      this.applyPickup(cc - 13, value);
    } else if ((cc >= 37 && cc <= 52) || cc === 116) {
      if (value && !this.down.has(cc)) {
        this.down.add(cc);
        this.action(cc, false);
        this.feedback({ button: cc, down: true });
      } else if (!value && this.down.delete(cc)) {
        this.feedback({ button: cc, down: false });
      }
    }
  }

  receive(bytes) {
    if (!this.input || !this.output) return;
    const [status, cc, value] = bytes;
    if (
      bytes.length !== 3 ||
      ![status, cc, value].every(Number.isInteger) ||
      cc < 0 ||
      cc > 127 ||
      value < 0 ||
      value > 127
    ) {
      return;
    }
    if (status === 0xb6 && cc === 30) {
      this.active = value === 1 || value === 2;
      this.pickup.clear();
      this.down.clear();
      this.shift = false;
      this.feedback({ buttonsReset: true });
      if (!this.active && this.pending !== null) {
        this.cancel(this.pending);
        this.pending = null;
      }
      if (this.active) {
        for (const row of XL3_ROWS) this.send([0xb6, row, 127]);
        this.sync(true);
      }
      this.feedback({ mode: value, active: this.active });
      return;
    }
    if (status === 0xb6 && cc === 63) {
      const down = value !== 0;
      if (this.active && this.shift !== down) {
        this.shift = down;
        this.feedback({ button: cc, down });
      }
      return;
    }
    if (!this.active) return;
    if (status === 0xbf && cc >= 77 && cc <= 100) {
      const slot = cc - 77;
      const spec = this.read(slot);
      const delta = value - 64;
      if (!spec || spec.disabled || !delta) return;
      const divisor = spec.stepDivisor || (this.shift ? 1270 : 127);
      const next = Math.max(0, Math.min(1, spec.position + delta / divisor));
      this.change(slot, next);
      this.feedback({ slot, label: spec.label, picked: true });
      this.sync();
      return;
    }
    if (status === 0xbf && cc >= 5 && cc <= 12) {
      this.applyPickup(24 + cc - 5, value);
      return;
    }
    if (status === 0xb0) {
      if (value && !this.down.has(cc)) {
        this.down.add(cc);
        this.action(cc, this.shift);
        if (this.active && this.down.has(cc)) {
          this.feedback({ button: cc, down: true });
        }
      }
      if (!value && this.down.delete(cc)) {
        this.feedback({ button: cc, down: false });
      }
    }
  }

  sync(force = false) {
    if (!this.active || !this.output) return;
    this.forceFeedback ||= force;
    if (this.pending !== null) return;
    this.pending = this.schedule(() => {
      this.pending = null;
      this.flushFeedback();
    });
  }

  flushFeedback() {
    if (!this.active || !this.output) return;
    const force = this.forceFeedback;
    this.forceFeedback = false;
    for (let slot = 0; slot < 32; slot++) {
      const spec = this.read(slot);
      if (!spec) continue;
      const cc = slot < 24 ? 13 + slot : 5 + slot - 24;
      const position = Math.round(spec.position * 127);
      const colour = spec.disabled
        ? 0
        : slot < 8
          ? 9
          : slot < 16
            ? 45
            : slot < 24
              ? 21
              : 3;
      const key = `${cc}:position`;
      if (force || this.sent.get(key) !== position) {
        this.send([0xbf, cc, position]);
        this.sent.set(key, position);
      }
      if (force || this.sent.get(cc) !== colour) {
        this.send([0xb0, cc, colour]);
        this.sent.set(cc, colour);
      }
    }
    for (const [cc, colour] of this.lights) {
      if (force || this.sent.get(`led:${cc}`) !== colour) {
        this.send([0xb0, cc, colour]);
        this.sent.set(`led:${cc}`, colour);
      }
    }
  }

  led(cc, colour) {
    if (this.lights.get(cc) === colour) return;
    this.lights.set(cc, colour);
    this.sync();
  }
}

/**
 * Create Geno-2 slot/button bindings for the Novation Launch Control XL 3.
 *
 * Faders (slots 24..31): Bass, Mid, Bell, Pad, Sub, Delay, Reverb, Master.
 * Row 1 encoders (0..7): Tone, Resonance, Density, Tempo, Detune, Drive, Shimmer, Air.
 * Row 2 encoders (8..15): Delay FB, Root, Mode, Field X, Field Y, Bass Pan, Mid Pan, Bell Pan.
 * Row 1 buttons (37..44): Mute Bass/Mid/Bell, Flare, Reseed, Random Key, Detune 0, Reset Macros.
 * Row 2 buttons (45..52): 7 Diatonic Modes (Ionian..Locrian), Master Mute.
 * Play (116): Start / Pause / Resume.
 */
export function createGenoXL3Bindings(mod, { onHint = () => {} } = {}) {
  let cachedMuteGain = 0.48;

  const getMacros = () => {
    try {
      return JSON.parse(mod.control_get_macros());
    } catch {
      return {};
    }
  };

  const clamp01 = (v) => Math.max(0, Math.min(1, Number.isFinite(v) ? v : 0));

  const slots = [
    // Row 1 (amber): core sound & groove sculpting
    { label: "Tone", get: (s) => s.tone ?? 0.55, set: (v) => mod.control_set_macro("tone", v), fmt: (v) => `Tone ${Math.round(v * 100)}%` },
    { label: "Resonance", get: (s) => s.resonance ?? 0.25, set: (v) => mod.control_set_macro("resonance", v), fmt: (v) => `Res ${Math.round(v * 100)}%` },
    { label: "Density", get: (s) => s.density ?? 0.55, set: (v) => mod.control_set_macro("density", v), fmt: (v) => `Density ${Math.round(v * 100)}%` },
    {
      label: "Tempo",
      get: (s) => clamp01(((s.bpm ?? 84) - BPM_MIN) / (BPM_MAX - BPM_MIN)),
      set: (v) => mod.control_set_bpm(BPM_MIN + v * (BPM_MAX - BPM_MIN)),
      fmt: (v) => `${Math.round(BPM_MIN + v * (BPM_MAX - BPM_MIN))} BPM`,
    },
    {
      label: "Detune",
      get: (s) => clamp01(((s.detune ?? 0) + 200) / 400),
      set: (v) => mod.control_set_detune(v * 400 - 200),
      fmt: (v) => {
        const c = Math.round(v * 400 - 200);
        return `Detune ${c >= 0 ? "+" : ""}${c}¢`;
      },
    },
    { label: "Drive", get: (s) => s.drive ?? 0.35, set: (v) => mod.control_set_macro("drive", v), fmt: (v) => `Drive ${Math.round(v * 100)}%` },
    { label: "Shimmer", get: (s) => s.shimmer ?? 0.35, set: (v) => mod.control_set_macro("shimmer", v), fmt: (v) => `Shimmer ${Math.round(v * 100)}%` },
    { label: "Air", get: (s) => s.air ?? 0.35, set: (v) => mod.control_set_macro("air", v), fmt: (v) => `Air ${Math.round(v * 100)}%` },

    // Row 2 (blue): space feedback, harmony, field & spatial voice panning
    { label: "Delay FB", get: (s) => s.delay_fb ?? 0.45, set: (v) => mod.control_set_macro("delay_fb", v), fmt: (v) => `Feedback ${Math.round(v * 100)}%` },
    {
      label: "Root",
      stepDivisor: 24,
      get: (s) => clamp01(((s.root ?? 62) - ROOT_MIN) / (ROOT_MAX - ROOT_MIN)),
      set: (v, prev) => {
        const midi = Math.round(ROOT_MIN + v * (ROOT_MAX - ROOT_MIN));
        if (midi !== prev.root) {
          mod.control_set_root(midi);
          mod.control_play_key_cue?.();
        }
      },
      fmt: (v) => `Root ${midiNoteLabel(ROOT_MIN + v * (ROOT_MAX - ROOT_MIN))}`,
    },
    {
      label: "Mode",
      stepDivisor: 10,
      get: (s) => {
        const idx = SCALES.indexOf(s.scale);
        return idx < 0 ? 0 : idx / (SCALES.length - 1);
      },
      set: (v, prev) => {
        const name = SCALES[Math.round(v * (SCALES.length - 1))];
        if (name && name !== prev.scale) {
          mod.control_set_scale(name);
          mod.control_play_key_cue?.();
        }
      },
      fmt: (v) => SCALES[Math.round(v * (SCALES.length - 1))] || "Dorian",
    },
    {
      label: "Field X",
      get: (s) => s.fieldX ?? 0.5,
      set: (v, prev) => mod.control_set_field(v, prev.fieldY ?? 0.5),
      fmt: (v) => `Field X ${Math.round(v * 100)}%`,
    },
    {
      label: "Field Y",
      get: (s) => 1 - (s.fieldY ?? 0.5),
      set: (v, prev) => mod.control_set_field(prev.fieldX ?? 0.5, 1 - v),
      fmt: (v) => `Field Y ${Math.round(v * 100)}%`,
    },
    { label: "Bass Pan", get: (s) => s.pans?.[0] ?? 0.5, set: (v) => mod.control_set_voice_pan(0, v), fmt: (v) => `Bass Pan ${Math.round((v - 0.5) * 200)}` },
    { label: "Mid Pan", get: (s) => s.pans?.[1] ?? 0.5, set: (v) => mod.control_set_voice_pan(1, v), fmt: (v) => `Mid Pan ${Math.round((v - 0.5) * 200)}` },
    { label: "Bell Pan", get: (s) => s.pans?.[2] ?? 0.5, set: (v) => mod.control_set_voice_pan(2, v), fmt: (v) => `Bell Pan ${Math.round((v - 0.5) * 200)}` },

    // Row 3 (unassigned encoders stay cleanly off)
    null, null, null, null, null, null, null, null,

    // Faders (slots 24..31): live mix console
    { label: "Bass", get: (s) => s.bass ?? 0.8, set: (v) => mod.control_set_macro("bass", v), fmt: (v) => `Bass ${Math.round(v * 100)}%` },
    { label: "Mid", get: (s) => s.mid ?? 0.8, set: (v) => mod.control_set_macro("mid", v), fmt: (v) => `Mid ${Math.round(v * 100)}%` },
    { label: "Bell", get: (s) => s.bell ?? 0.8, set: (v) => mod.control_set_macro("bell", v), fmt: (v) => `Bell ${Math.round(v * 100)}%` },
    { label: "Pad", get: (s) => s.pad ?? 0.45, set: (v) => mod.control_set_macro("pad", v), fmt: (v) => `Pad ${Math.round(v * 100)}%` },
    { label: "Sub", get: (s) => s.sub ?? 0.5, set: (v) => mod.control_set_macro("sub", v), fmt: (v) => `Sub ${Math.round(v * 100)}%` },
    { label: "Delay", get: (s) => s.delay ?? 0.45, set: (v) => mod.control_set_macro("delay", v), fmt: (v) => `Delay ${Math.round(v * 100)}%` },
    { label: "Reverb", get: (s) => s.reverb ?? 0.45, set: (v) => mod.control_set_macro("reverb", v), fmt: (v) => `Reverb ${Math.round(v * 100)}%` },
    {
      label: "Master",
      get: (s) => Math.sqrt(clamp01(s.volume ?? 0.48)),
      set: (v) => mod.control_set_volume(v * v),
      fmt: (v) => `Master ${Math.round(v * v * 100)}%`,
    },
  ];

  const read = (slot) => {
    const def = slots[slot];
    if (!def) return { position: 0, disabled: "Unassigned" };
    const s = getMacros();
    return {
      position: clamp01(def.get(s)),
      label: def.label,
      stepDivisor: def.stepDivisor,
    };
  };

  const change = (slot, value) => {
    const def = slots[slot];
    if (!def) return;
    const prev = getMacros();
    const clamped = clamp01(value);
    def.set(clamped, prev);
    onHint(def.fmt(clamped));
  };

  const action = (cc, shift = false) => {
    const s = getMacros();
    if (cc >= 37 && cc <= 39) {
      const idx = cc - 37;
      const muted = !(s.mutes?.[idx] ?? false);
      mod.control_set_voice_mute(idx, muted);
      const names = ["Bass", "Mid", "Bell"];
      onHint(`${names[idx]} ${muted ? "muted" : "active"}`);
      return;
    }
    if (cc === 40) {
      mod.control_trigger_flare();
      onHint("Flare");
      return;
    }
    if (cc === 41) {
      mod.control_reseed();
      onHint("Reseeded");
      return;
    }
    if (cc === 42) {
      mod.control_randomize();
      onHint("Random key & mode");
      return;
    }
    if (cc === 43) {
      mod.control_reset_detune();
      onHint("Detune 0¢");
      return;
    }
    if (cc === 44) {
      if (shift) {
        mod.control_reset_macros();
        onHint("Macros reset");
      } else {
        onHint("Hold Shift + Btn 8 to reset macros");
      }
      return;
    }
    if (cc >= 45 && cc <= 51) {
      const mode = SCALES[cc - 45];
      mod.control_set_scale(mode);
      mod.control_play_key_cue?.();
      onHint(mode);
      return;
    }
    if (cc === 52) {
      const vol = s.volume ?? 0.48;
      if (vol <= 0.001) {
        mod.control_set_volume(cachedMuteGain);
        onHint("Master unmuted");
      } else {
        cachedMuteGain = vol;
        mod.control_set_volume(0);
        onHint("Master muted");
      }
      return;
    }
    if (cc === 116) {
      if (s.paused) {
        mod.control_start();
        onHint("Playing");
      } else {
        mod.control_set_paused(true);
        onHint("Paused");
      }
    }
  };

  const syncLeds = (driver) => {
    const s = getMacros();
    const mutes = s.mutes || [false, false, false];
    for (let i = 0; i < 3; i++) {
      driver.led(37 + i, mutes[i] ? 5 : 21); // Red when muted, green when active
    }
    driver.led(40, 9); // Amber: Flare
    driver.led(41, 45); // Blue: Reseed
    driver.led(42, 45); // Blue: Randomize
    driver.led(43, 3); // Soft white: Reset detune
    driver.led(44, 1); // Dim: Shift+Reset macros
    const modeIdx = SCALES.indexOf(s.scale);
    for (let i = 0; i < 7; i++) {
      driver.led(45 + i, i === modeIdx ? 9 : 1);
    }
    driver.led(52, (s.volume ?? 0.48) <= 0.001 ? 5 : 21);
    driver.led(116, s.paused ? 9 : 21);
  };

  return { read, change, action, syncLeds };
}
