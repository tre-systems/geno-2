// Shared helper for spawning `wrangler dev` on an ephemeral localhost port
// with clean process-group shutdown.

import { spawn } from "node:child_process";
import { existsSync } from "node:fs";
import { createServer } from "node:net";
import { dirname, join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");

async function allocateFreePort() {
  return new Promise((resolve, reject) => {
    const srv = createServer();
    srv.unref();
    srv.on("error", reject);
    srv.listen(0, "127.0.0.1", () => {
      const addr = srv.address();
      const port = typeof addr === "object" && addr ? addr.port : 0;
      srv.close(() => resolve(port));
    });
  });
}

export async function startWranglerDev({ vars = {}, timeoutMs = 90000 } = {}) {
  const port = await allocateFreePort();
  const localBin = join(root, "node_modules", ".bin", "wrangler");
  const cmd = existsSync(localBin) ? localBin : "npx";
  const args = existsSync(localBin) ? ["dev"] : ["wrangler", "dev"];
  args.push("--ip", "127.0.0.1", "--port", String(port));
  for (const [k, v] of Object.entries(vars)) {
    args.push("--var", `${k}:${v}`);
  }

  const child = spawn(cmd, args, {
    cwd: root,
    detached: true,
    stdio: ["ignore", "pipe", "pipe"],
    env: { ...process.env, WRANGLER_SEND_METRICS: "false", CI: "1" },
  });
  let exited = false;
  let exitCode = null;
  child.on("exit", (code) => {
    exited = true;
    exitCode = code;
  });

  const log = (d) => process.stderr.write(`[wrangler] ${d}`);
  child.stdout.on("data", log);
  child.stderr.on("data", log);

  const baseUrl = `http://127.0.0.1:${port}`;
  const t0 = Date.now();
  let ready = false;
  while (Date.now() - t0 < timeoutMs) {
    if (exited) {
      throw new Error(`wrangler dev exited early with code ${exitCode}`);
    }
    try {
      const r = await fetch(`${baseUrl}/`);
      if (r.ok) {
        ready = true;
        break;
      }
    } catch {}
    await sleep(300);
  }
  if (!ready) {
    await stopChildGroup(child);
    throw new Error(`wrangler dev did not become ready at ${baseUrl} within ${timeoutMs}ms`);
  }

  return {
    port,
    baseUrl,
    close: () => stopChildGroup(child),
  };
}

async function stopChildGroup(child) {
  if (!child.pid) return;
  try {
    process.kill(-child.pid, "SIGTERM");
  } catch {
    try {
      child.kill("SIGTERM");
    } catch {}
  }
  await sleep(600);
  try {
    process.kill(-child.pid, "SIGKILL");
  } catch {
    try {
      child.kill("SIGKILL");
    } catch {}
  }
}
