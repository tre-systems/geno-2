// Verifies the Cloudflare relay (Room Durable Object) under `wrangler dev`.
//
// Spawns wrangler dev locally on an ephemeral port, then checks that (a) the
// static app still serves and (b) the Durable Object broadcasts params +
// replays state to late joiners.
// Requires a prior `npm run build`. Run: `node scripts/cf-relay-test.mjs`.

import { WebSocket } from "ws";
import { startWranglerDev } from "./wrangler-test-helper.mjs";

let failed = false;
const check = (n, ok) => {
  console.log(`${ok ? "ok  " : "FAIL"} ${n}`);
  if (!ok) failed = true;
};
const open = (ws) =>
  new Promise((res, rej) => {
    ws.once("open", res);
    ws.once("error", () => rej(new Error("ws error")));
  });
const waitMsg = (ws, pred) =>
  new Promise((res, rej) => {
    const to = setTimeout(() => rej(new Error("timeout")), 5000);
    const on = (data) => {
      const m = JSON.parse(data.toString());
      if (pred(m)) {
        clearTimeout(to);
        ws.off("message", on);
        res(m);
      }
    };
    ws.on("message", on);
  });

const server = await startWranglerDev({
  vars: {
    RELAY_ENABLED: "true",
    RELAY_KEY: "test-secret",
  },
});

try {
  check("wrangler dev serving", true);
  const home = await fetch(`${server.baseUrl}/`);
  check("static app still served (GET /)", home.ok && (await home.text()).includes("app-canvas"));

  const base = `ws://127.0.0.1:${server.port}/room/test`;
  const control = new WebSocket(base);
  const display = new WebSocket(base);
  const displayState = waitMsg(display, (m) => m.t === "state");
  await Promise.all([open(control), open(display)]);
  await displayState;

  const authed = waitMsg(control, (m) => m.t === "auth");
  control.send(JSON.stringify({ t: "auth", key: "test-secret" }));
  check("control authenticates with key", (await authed).ok === true);

  const got = waitMsg(display, (m) => m.t === "set" && m.k === "bpm");
  control.send(JSON.stringify({ t: "set", k: "bpm", v: 140 }));
  check("DO broadcasts param to display", (await got).v === 140);

  const late = new WebSocket(base);
  const lateState = waitMsg(late, (m) => m.t === "state");
  await open(late);
  const st = (await lateState).state;
  check("DO replays state to late joiner", st.bpm === 140);

  control.close();
  display.close();
  late.close();
} catch (e) {
  console.error(e);
  failed = true;
} finally {
  await server.close();
}

console.log(failed ? "\nFAILED" : "\nall Cloudflare relay checks passed");
process.exit(failed ? 1 : 0);
