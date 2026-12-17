#!/usr/bin/env node
// Unit tests for the Novation Launch Control XL 3 Web MIDI driver and Geno-2 bindings.
import assert from "node:assert/strict";
import {
  XL3,
  xl3Pairs,
  xl3MainInputs,
  createGenoXL3Bindings,
  midiNoteLabel,
} from "../xl3.mjs";

function ok(label) {
  console.log(`ok   ${label}`);
}

function makeFakePort(name, state = "connected") {
  const sent = [];
  return {
    name,
    state,
    sent,
    onmidimessage: null,
    async open() {},
    send(bytes) {
      sent.push([...bytes]);
    },
  };
}

function makeFakeGeno() {
  const state = {
    bpm: 84,
    detune: 0,
    root: 62,
    scale: "Dorian",
    paused: false,
    volume: 0.48,
    tone: 0.55,
    resonance: 0.25,
    density: 0.55,
    pad: 0.45,
    sub: 0.5,
    shimmer: 0.35,
    reverb: 0.45,
    delay: 0.45,
    delay_fb: 0.45,
    drive: 0.35,
    air: 0.35,
    bass: 0.8,
    mid: 0.8,
    bell: 0.8,
    mutes: [false, false, false],
    pans: [0.5, 0.5, 0.5],
    fieldX: 0.5,
    fieldY: 0.5,
  };
  const calls = [];
  return {
    state,
    calls,
    mod: {
      control_get_macros: () => JSON.stringify(state),
      control_set_macro: (k, v) => {
        state[k] = v;
        calls.push(["macro", k, v]);
      },
      control_set_bpm: (v) => {
        state.bpm = v;
        calls.push(["bpm", v]);
      },
      control_set_detune: (v) => {
        state.detune = v;
        calls.push(["detune", v]);
      },
      control_set_root: (v) => {
        state.root = v;
        calls.push(["root", v]);
      },
      control_set_scale: (v) => {
        state.scale = v;
        calls.push(["scale", v]);
      },
      control_set_volume: (v) => {
        state.volume = v;
        calls.push(["volume", v]);
      },
      control_set_voice_mute: (i, m) => {
        state.mutes[i] = m;
        calls.push(["mute", i, m]);
      },
      control_set_voice_pan: (i, p) => {
        state.pans[i] = p;
        calls.push(["pan", i, p]);
      },
      control_set_field: (u, v) => {
        state.fieldX = u;
        state.fieldY = v;
        calls.push(["field", u, v]);
      },
      control_reseed: () => calls.push(["reseed"]),
      control_randomize: () => calls.push(["randomize"]),
      control_reset_detune: () => {
        state.detune = 0;
        calls.push(["reset_detune"]);
      },
      control_reset_macros: () => calls.push(["reset_macros"]),
      control_trigger_flare: () => calls.push(["flare"]),
      control_play_key_cue: () => calls.push(["cue"]),
      control_start: () => {
        state.paused = false;
        calls.push(["start"]);
      },
      control_set_paused: (p) => {
        state.paused = p;
        calls.push(["paused", p]);
      },
    },
  };
}

// 1. Port discovery (DAW pair + Mode 16 main port filtering)
{
  const dawIn = makeFakePort("LCXL3 1 DAW In");
  const dawOut = makeFakePort("LCXL3 1 DAW Out");
  const mainIn = makeFakePort("LCXL3 1 MIDI In");
  const dinIn = makeFakePort("LCXL3 1 DIN In");
  const access = {
    inputs: new Map([
      ["1", dawIn],
      ["2", mainIn],
      ["3", dinIn],
    ]),
    outputs: new Map([["1", dawOut]]),
  };
  const pairs = xl3Pairs(access);
  assert.equal(pairs.length, 1);
  assert.equal(pairs[0].input, dawIn);
  assert.equal(pairs[0].output, dawOut);
  const mains = xl3MainInputs(access);
  assert.equal(mains.length, 1);
  assert.equal(mains[0], mainIn);
  ok("xl3 port discovery separates DAW pair from main/DIN ports");
}

// 2. DAW handshake, relative encoders, Shift 10x fine mode, fader soft-pickup, buttons & LEDs
{
  const dawIn = makeFakePort("Launch Control XL 3 DAW In");
  const dawOut = makeFakePort("Launch Control XL 3 DAW Out");
  const fake = makeFakeGeno();
  const hints = [];
  const fbEvents = [];
  const bindings = createGenoXL3Bindings(fake.mod, { onHint: (h) => hints.push(h) });

  let scheduled = null;
  const driver = new XL3({
    read: bindings.read,
    change: (slot, val) => {
      bindings.change(slot, val);
      bindings.syncLeds(driver);
    },
    action: (cc, shift) => {
      bindings.action(cc, shift);
      bindings.syncLeds(driver);
    },
    feedback: (ev) => fbEvents.push(ev),
    schedule: (fn) => {
      scheduled = fn;
      return 1;
    },
    cancel: () => {
      scheduled = null;
    },
  });

  const connected = await driver.connect({ input: dawIn, output: dawOut });
  assert.equal(connected, true);
  // Handshake enables DAW mode, row LEDs, and app-owned pickup
  assert.deepEqual(dawOut.sent.slice(0, 6), [
    [0x9f, 12, 127],
    [0xb6, 30, 2],
    [0xb6, 69, 127],
    [0xb6, 72, 127],
    [0xb6, 73, 127],
    [0xb6, 70, 0],
  ]);
  if (scheduled) scheduled();
  ok("DAW handshake enables volatile control and app-owned pickup");

  // Relative encoder 1 (Tone, CC 77): +5 steps normal, +5 steps with Shift (10x finer)
  const tone0 = fake.state.tone;
  dawIn.onmidimessage({ data: [0xbf, 77, 64 + 5] });
  const tone1 = fake.state.tone;
  assert.ok(Math.abs(tone1 - (tone0 + 5 / 127)) < 1e-6);
  dawIn.onmidimessage({ data: [0xb6, 63, 127] }); // Shift down
  dawIn.onmidimessage({ data: [0xbf, 77, 64 + 5] });
  const tone2 = fake.state.tone;
  assert.ok(Math.abs(tone2 - (tone1 + 5 / 1270)) < 1e-6);
  dawIn.onmidimessage({ data: [0xb6, 63, 0] }); // Shift up
  ok("relative encoders support coarse and Shift 10x fine resolution");

  // Fader 1 (Bass, CC 5): starts at 0.80 (~102). Sending 40 must NOT jump (needs pickup).
  dawIn.onmidimessage({ data: [0xbf, 5, 40] });
  assert.equal(fake.state.bass, 0.8);
  assert.equal(fbEvents.at(-1).picked, false);
  assert.equal(fbEvents.at(-1).direction, "up");
  // Cross target (105) -> acquires pickup and updates smoothly
  dawIn.onmidimessage({ data: [0xbf, 5, 105] });
  assert.ok(Math.abs(fake.state.bass - 105 / 127) < 1e-6);
  assert.equal(fbEvents.at(-1).picked, true);
  // External edit re-arms pickup automatically
  fake.state.bass = 0.2;
  dawIn.onmidimessage({ data: [0xbf, 5, 90] });
  assert.equal(fake.state.bass, 0.2);
  assert.equal(fbEvents.at(-1).picked, false);
  assert.equal(fbEvents.at(-1).direction, "down");
  ok("fader soft-pickup prevents jumps and re-arms on external changes");

  // Buttons: voice mute (CC 37), flare (CC 40), mode select (CC 48 = Lydian), Shift+44 reset, Play (CC 116)
  dawIn.onmidimessage({ data: [0xb0, 37, 127] });
  dawIn.onmidimessage({ data: [0xb0, 37, 0] });
  assert.equal(fake.state.mutes[0], true);
  dawIn.onmidimessage({ data: [0xb0, 40, 127] });
  dawIn.onmidimessage({ data: [0xb0, 40, 0] });
  assert.ok(fake.calls.some((c) => c[0] === "flare"));
  dawIn.onmidimessage({ data: [0xb0, 48, 127] });
  dawIn.onmidimessage({ data: [0xb0, 48, 0] });
  assert.equal(fake.state.scale, "Lydian");
  dawIn.onmidimessage({ data: [0xb6, 63, 127] });
  dawIn.onmidimessage({ data: [0xb0, 44, 127] });
  dawIn.onmidimessage({ data: [0xb0, 44, 0] });
  dawIn.onmidimessage({ data: [0xb6, 63, 0] });
  assert.ok(fake.calls.some((c) => c[0] === "reset_macros"));
  dawIn.onmidimessage({ data: [0xb0, 116, 127] });
  dawIn.onmidimessage({ data: [0xb0, 116, 0] });
  assert.equal(fake.state.paused, true);
  ok("buttons drive mutes, flare, mode select, Shift-protected reset, and Play transport");

  // Disconnect releases DAW ownership cleanly
  dawOut.sent.length = 0;
  driver.disconnect();
  assert.deepEqual(dawOut.sent.at(-1), [0x9f, 12, 0]);
  assert.equal(driver.active, false);
  ok("disconnect cleanly exits DAW ownership");
}

// 3. Mode 16 fallback works on channel 16 without DAW output port
{
  const mainIn = makeFakePort("LCXL3 1 MIDI In");
  const fake = makeFakeGeno();
  const bindings = createGenoXL3Bindings(fake.mod);
  const driver = new XL3({
    read: bindings.read,
    change: bindings.change,
    action: bindings.action,
  });
  assert.equal(await driver.connectMode16(mainIn), true);
  // Tone encoder (CC 13) starts at 0.55 (~70); send 70 to pick up, then 100
  mainIn.onmidimessage({ data: [0xbf, 13, 70] });
  mainIn.onmidimessage({ data: [0xbf, 13, 100] });
  assert.ok(Math.abs(fake.state.tone - 100 / 127) < 1e-6);
  // Play button on CC 116
  mainIn.onmidimessage({ data: [0xbf, 116, 127] });
  assert.equal(fake.state.paused, true);
  driver.disconnect();
  ok("Mode 16 channel-16 fallback supports soft pickup and buttons");
}

assert.equal(midiNoteLabel(62), "D4");
assert.equal(midiNoteLabel(48), "C3");
ok("midiNoteLabel formats roots cleanly");

console.log("\nall Launch Control XL 3 tests passed");
