// Headless offline renderer for geno-2.
//
// Drives the real WASM instrument under an OfflineAudioContext in headless
// Chrome and writes a deterministic stereo 32-bit-float WAV. Run `npm run build`
// first so `dist/pkg` exists.
//
//   node scripts/render-offline.mjs <seed> <duration_sec> <out.wav>
//   node scripts/render-offline.mjs --check

import { createServer } from "node:http";
import { readFile, writeFile, rm, stat } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, extname, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import puppeteer from "puppeteer";

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, "..");
const dist = join(root, "dist");

const checkMode = process.argv.includes("--check");
const positional = process.argv.slice(2).filter((arg) => arg !== "--check");
const seed = parseInt(positional[0] ?? "12345", 10);
const duration = parseFloat(positional[1] ?? (checkMode ? "4" : "8"));
const outPath = positional[2] ?? (checkMode ? join(tmpdir(), `geno2_offline_${process.pid}.wav`) : join(root, `render_${seed}.wav`));
const sampleRate = 48000;

const MIME = {
  ".html": "text/html",
  ".js": "text/javascript",
  ".mjs": "text/javascript",
  ".wasm": "application/wasm",
  ".json": "application/json",
  ".svg": "image/svg+xml",
  ".css": "text/css",
};

function validateWavBuffer(buf, expectedDurationSec, expectedSampleRate) {
  if (buf.length < 44) {
    throw new Error(`WAV too short (${buf.length} bytes)`);
  }
  const riff = buf.subarray(0, 4).toString("ascii");
  const wave = buf.subarray(8, 12).toString("ascii");
  const audioFormat = buf.readUInt16LE(20);
  const channels = buf.readUInt16LE(22);
  const sr = buf.readUInt32LE(24);
  const bitsPerSample = buf.readUInt16LE(34);
  const expectedFrames = Math.ceil(expectedDurationSec * expectedSampleRate);
  const expectedBytes = 44 + expectedFrames * channels * (bitsPerSample / 8);

  if (riff !== "RIFF" || wave !== "WAVE") {
    throw new Error(`invalid WAV header: ${riff}/${wave}`);
  }
  if (audioFormat !== 3 || channels !== 2 || sr !== expectedSampleRate || bitsPerSample !== 32) {
    throw new Error(
      `unexpected WAV format: fmt=${audioFormat} ch=${channels} sr=${sr} bits=${bitsPerSample}`,
    );
  }
  if (buf.length !== expectedBytes) {
    throw new Error(`unexpected WAV size: ${buf.length} bytes (expected ${expectedBytes})`);
  }

  let peak = 0;
  let sumSq = 0;
  let sampleCount = 0;
  for (let off = 44; off + 4 <= buf.length; off += 4) {
    const s = buf.readFloatLE(off);
    if (!Number.isFinite(s)) {
      throw new Error(`non-finite sample at byte offset ${off}`);
    }
    const a = Math.abs(s);
    if (a > peak) peak = a;
    sumSq += s * s;
    sampleCount++;
  }
  const rms = Math.sqrt(sumSq / Math.max(1, sampleCount));
  return { peak, rms, sampleCount };
}

async function main() {
  try {
    await stat(join(dist, "pkg", "app_web.js"));
  } catch {
    console.error("dist/ not built — run `npm run build` first.");
    process.exit(1);
  }

  const offlineHtml = await readFile(join(root, "offline.html"));
  const server = createServer(async (req, res) => {
    try {
      const p = decodeURIComponent(new URL(req.url, "http://x").pathname);
      if (p === "/" || p === "/offline.html") {
        res.writeHead(200, { "content-type": "text/html" });
        res.end(offlineHtml);
        return;
      }
      if (p === "/favicon.ico") {
        res.writeHead(204);
        res.end();
        return;
      }
      const body = await readFile(join(dist, p));
      res.writeHead(200, {
        "content-type": MIME[extname(p)] ?? "application/octet-stream",
      });
      res.end(body);
    } catch {
      res.writeHead(404);
      res.end("not found");
    }
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  const port = server.address().port;
  const url = `http://localhost:${port}/offline.html`;

  const browser = await puppeteer.launch({
    headless: "new",
    args: [
      "--no-sandbox",
      "--disable-setuid-sandbox",
      "--disable-dev-shm-usage",
      "--disable-gpu",
      "--enable-unsafe-webgpu",
    ],
  });
  try {
    const page = await browser.newPage();
    const pageErrors = [];
    page.on("console", (m) => console.log("[page]", m.text()));
    page.on("pageerror", (e) => {
      pageErrors.push(e.message);
      console.error("[pageerror]", e.message);
    });
    await page.goto(url, { waitUntil: "load" });
    await page.waitForFunction("window.__offlineReady === true", {
      timeout: 30000,
    });

    console.log(`rendering seed=${seed} duration=${duration}s @ ${sampleRate}Hz ...`);
    const t0 = Date.now();
    const b64 = await page.evaluate(
      async (seedVal, durationVal, sr) => {
        const u8 = await window.__renderAudioWav(seedVal, durationVal, sr);
        let bin = "";
        const chunk = 0x8000;
        for (let i = 0; i < u8.length; i += chunk) {
          bin += String.fromCharCode.apply(null, u8.subarray(i, i + chunk));
        }
        return btoa(bin);
      },
      seed,
      duration,
      sampleRate,
    );

    const wavBuf = Buffer.from(b64, "base64");
    const { peak, rms } = validateWavBuffer(wavBuf, duration, sampleRate);
    if (!checkMode) {
      await writeFile(outPath, wavBuf);
    }
    console.log(
      `${checkMode ? "verified" : `wrote ${outPath}`} (${wavBuf.length} bytes) in ${Date.now() - t0}ms — peak=${peak.toFixed(4)} rms=${rms.toFixed(4)}`,
    );

    if (pageErrors.length) {
      throw new Error(`offline render page errors: ${pageErrors.join("; ")}`);
    }
    if (peak < 0.05 || rms < 0.01) {
      throw new Error(`offline render below non-silence threshold (peak=${peak.toFixed(4)}, rms=${rms.toFixed(4)})`);
    }
    if (rms > 0.95) {
      throw new Error(`offline render RMS unexpectedly hot (${rms.toFixed(4)})`);
    }
  } finally {
    await browser.close();
    server.closeAllConnections?.();
    server.close();
    if (checkMode) {
      await rm(outPath, { force: true }).catch(() => {});
    }
  }
}

main().catch((e) => {
  console.error(e);
  process.exit(1);
});
