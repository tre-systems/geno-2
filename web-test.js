const http = require("node:http");
const fs = require("node:fs");
const path = require("node:path");
const puppeteer = require("puppeteer");

const DIST_DIR = path.join(__dirname, "dist");
const MIME = {
  ".html": "text/html",
  ".js": "text/javascript",
  ".mjs": "text/javascript",
  ".wasm": "application/wasm",
  ".json": "application/json",
  ".svg": "image/svg+xml",
  ".png": "image/png",
  ".txt": "text/plain",
  ".xml": "application/xml",
  ".css": "text/css",
};

function startDistServer() {
  if (!fs.existsSync(path.join(DIST_DIR, "index.html"))) {
    throw new Error("dist/ not built — run `npm run build` first.");
  }
  const server = http.createServer((req, res) => {
    const reqPath = decodeURIComponent(new URL(req.url, "http://x").pathname);
    let filePath = reqPath === "/" ? "/index.html" : reqPath;
    if (filePath === "/control" || filePath === "/control/") {
      filePath = "/control/index.html";
    }
    const full = path.join(DIST_DIR, filePath);
    if (!full.startsWith(DIST_DIR)) {
      res.writeHead(403);
      res.end();
      return;
    }
    try {
      const body = fs.readFileSync(full);
      res.writeHead(200, {
        "content-type": MIME[path.extname(full)] || "application/octet-stream",
      });
      res.end(body);
    } catch {
      res.writeHead(404);
      res.end("not found");
    }
  });
  return new Promise((resolve) =>
    server.listen(0, "127.0.0.1", () => {
      const port = server.address().port;
      resolve({
        url: `http://localhost:${port}`,
        close: () => {
          server.closeAllConnections?.();
          server.close();
        },
      });
    })
  );
}

async function gotoWithRetry(
  page,
  url,
  totalTimeoutMs = 15000,
  intervalMs = 300
) {
  const start = Date.now();
  for (;;) {
    try {
      await page.goto(url, { waitUntil: "networkidle2", timeout: 5000 });
      return;
    } catch (_) {
      if (Date.now() - start > totalTimeoutMs) {
        throw new Error(
          `Server did not become ready at ${url} within ${totalTimeoutMs}ms`
        );
      }
      await new Promise((r) => setTimeout(r, intervalMs));
    }
  }
}

async function waitForLog(logs, predicate, timeoutMs) {
  const start = Date.now();
  while (Date.now() - start < timeoutMs) {
    if (logs.some(predicate)) return true;
    await new Promise((r) => setTimeout(r, 150));
  }
  return logs.some(predicate);
}

async function runPass(mode, targetUrl) {
  console.log(`\n=== web-test pass: ${mode} ===`);
  const commonArgs = [
    "--no-sandbox",
    "--disable-setuid-sandbox",
    "--disable-dev-shm-usage",
  ];
  const modeArgs =
    mode === "swiftshader"
      ? [
          "--enable-unsafe-webgpu",
          "--use-angle=swiftshader",
          "--enable-unsafe-swiftshader",
        ]
      : ["--disable-gpu", "--disable-vulkan", "--disable-features=Vulkan,WebGPU"];

  const browser = await puppeteer.launch({
    headless: "new",
    args: [...commonArgs, ...modeArgs],
  });

  try {
    const page = await browser.newPage();
    await page.setViewport({ width: 1280, height: 800 });
    const logs = [];
    const runtimeErrors = [];

    page.on("console", (m) => {
      const t = m.text();
      logs.push(t);
      console.log(`[${mode} console]`, t);
      if (t.includes("Content Security Policy")) runtimeErrors.push(`CSP: ${t}`);
      if (
        mode === "swiftshader" &&
        (t.toLowerCase().includes("validation error") ||
          t.includes("surface validation error"))
      ) {
        runtimeErrors.push(`WebGPU validation: ${t}`);
      }
    });
    page.on("pageerror", (error) => {
      runtimeErrors.push(error.message);
      console.error(`[${mode} pageerror]`, error.message);
    });

    await gotoWithRetry(page, targetUrl);

    const discoverability = await page.evaluate(async () => {
      const meta = (selector) =>
        document.querySelector(selector)?.getAttribute("content") || "";
      const canonical =
        document.querySelector('link[rel="canonical"]')?.href || "";
      const [robotsResponse, sitemapResponse, previewResponse] =
        await Promise.all([
          fetch("/robots.txt"),
          fetch("/sitemap.xml"),
          fetch("/social-preview.png"),
        ]);
      return {
        description: meta('meta[name="description"]'),
        canonical,
        ogTitle: meta('meta[property="og:title"]'),
        ogDescription: meta('meta[property="og:description"]'),
        ogImage: meta('meta[property="og:image"]'),
        twitterCard: meta('meta[name="twitter:card"]'),
        robotsStatus: robotsResponse.status,
        robotsType: robotsResponse.headers.get("content-type") || "",
        robotsBody: await robotsResponse.text(),
        sitemapStatus: sitemapResponse.status,
        sitemapType: sitemapResponse.headers.get("content-type") || "",
        sitemapBody: await sitemapResponse.text(),
        previewStatus: previewResponse.status,
        previewType: previewResponse.headers.get("content-type") || "",
      };
    });

    if (!discoverability.description)
      throw new Error("missing meta description");
    if (discoverability.canonical !== "https://geno-2.tre.systems/")
      throw new Error(`unexpected canonical URL: ${discoverability.canonical}`);
    if (!discoverability.ogTitle || !discoverability.ogDescription)
      throw new Error("missing Open Graph metadata");
    if (
      discoverability.ogImage !== "https://geno-2.tre.systems/social-preview.png"
    )
      throw new Error(
        `unexpected Open Graph image: ${discoverability.ogImage}`
      );
    if (discoverability.twitterCard !== "summary_large_image")
      throw new Error("missing Twitter card metadata");
    if (
      discoverability.robotsStatus !== 200 ||
      !discoverability.robotsType.includes("text/plain") ||
      !discoverability.robotsBody.includes(
        "Sitemap: https://geno-2.tre.systems/sitemap.xml"
      )
    )
      throw new Error("robots.txt is missing or invalid");
    if (
      discoverability.sitemapStatus !== 200 ||
      !discoverability.sitemapType.includes("xml") ||
      !discoverability.sitemapBody.includes(
        "<loc>https://geno-2.tre.systems/</loc>"
      )
    )
      throw new Error("sitemap.xml is missing or invalid");
    if (
      discoverability.previewStatus !== 200 ||
      !discoverability.previewType.includes("image/png")
    )
      throw new Error("social preview image is missing or invalid");

    await page.waitForSelector("#app-canvas", { timeout: 10000 });
    await page.waitForSelector("#start-overlay", { timeout: 10000 });

    if (mode === "swiftshader") {
      const gotGpu = await waitForLog(
        logs,
        (line) => line.includes("WebGPU initialized successfully"),
        15000
      );
      if (!gotGpu) {
        throw new Error(
          "expected SwiftShader WebGPU initialization to succeed within 15s"
        );
      }
    } else {
      await waitForLog(
        logs,
        (line) =>
          line.includes("WebGPU init error:") ||
          line.includes("WebGPU initialized successfully"),
        10000
      );
    }

    const isOverlayVisible = () =>
      page.evaluate(() => {
        const el = document.getElementById("start-overlay");
        if (!el) return "missing";
        const open = el instanceof HTMLDialogElement ? el.open : !el.classList.contains("hidden");
        const displayed = getComputedStyle(el).display !== "none";
        return open && displayed ? "visible" : "hidden";
      });

    if (await page.$("#display-start")) {
      throw new Error("redundant #display-start ('tap to start') element should not exist");
    }

    if ((await isOverlayVisible()) !== "visible") {
      throw new Error("instrument did not start with the initial help overlay visible");
    }

    const measureOverlayFit = async (width, height, expectSingleColumn, expectNoBodyScroll) => {
      await page.setViewport({ width, height });
      await new Promise((r) => setTimeout(r, 80));
      const m = await page.evaluate(() => {
        const dialog = document.getElementById("start-overlay");
        const header = dialog.querySelector(".overlay-header");
        const body = dialog.querySelector(".overlay-body");
        const footer = dialog.querySelector(".overlay-footer");
        const closeBtn = document.getElementById("overlay-close");
        const okBtn = document.getElementById("overlay-ok");
        const kofi = dialog.querySelector(".kofi-link");
        const codeInput = document.getElementById("control-code");
        const connectBtn = document.getElementById("control-connect");
        const openBtn = document.getElementById("control-open");
        const cols = Array.from(dialog.querySelectorAll(".overlay-col")).map((c) =>
          c.getBoundingClientRect()
        );
        const r = (el) => {
          const b = el.getBoundingClientRect();
          return { top: b.top, right: b.right, bottom: b.bottom, left: b.left, width: b.width, height: b.height };
        };
        return {
          dialog: r(dialog),
          header: r(header),
          footer: r(footer),
          closeBtn: r(closeBtn),
          okBtn: r(okBtn),
          kofi: r(kofi),
          codeInput: r(codeInput),
          connectBtn: r(connectBtn),
          openBtn: r(openBtn),
          cols: cols.map((b) => ({ top: b.top, bottom: b.bottom, left: b.left, right: b.right })),
          bodyScrollHeight: body.scrollHeight,
          bodyClientHeight: body.clientHeight,
          dialogScrollWidth: dialog.scrollWidth,
          dialogClientWidth: dialog.clientWidth,
          docScrollWidth: document.documentElement.scrollWidth,
        };
      });
      const label = `${width}x${height}`;
      if (m.dialog.top < 0 || m.dialog.bottom > height + 0.5) {
        throw new Error(`overlay vertically clipped at ${label}: ${JSON.stringify(m.dialog)}`);
      }
      if (m.dialog.left < 0 || m.dialog.right > width + 0.5) {
        throw new Error(`overlay horizontally clipped at ${label}: ${JSON.stringify(m.dialog)}`);
      }
      if (m.header.top < 0 || m.closeBtn.top < 0 || m.closeBtn.right > width + 0.5) {
        throw new Error(`overlay header/close clipped at ${label}: ${JSON.stringify({ header: m.header, closeBtn: m.closeBtn })}`);
      }
      if (m.footer.bottom > height + 0.5 || m.okBtn.bottom > height + 0.5 || m.kofi.bottom > height + 0.5) {
        throw new Error(`overlay footer actions clipped at ${label}: ${JSON.stringify({ footer: m.footer, okBtn: m.okBtn, kofi: m.kofi })}`);
      }
      if (m.docScrollWidth > width + 1 || m.dialogScrollWidth > m.dialogClientWidth + 1) {
        throw new Error(
          `overlay horizontal overflow at ${label}: doc=${m.docScrollWidth}/${width} dialog=${m.dialogScrollWidth}/${m.dialogClientWidth}`
        );
      }
      if (expectNoBodyScroll) {
        if (m.bodyScrollHeight > m.bodyClientHeight + 1) {
          throw new Error(
            `overlay body unexpectedly requires scrolling at ${label}: scrollHeight=${m.bodyScrollHeight} clientHeight=${m.bodyClientHeight}`
          );
        }
        if (
          m.codeInput.bottom > height + 0.5 ||
          m.connectBtn.bottom > height + 0.5 ||
          m.openBtn.bottom > height + 0.5
        ) {
          throw new Error(
            `control panel actions pushed below fold at ${label}: ${JSON.stringify({ codeInput: m.codeInput, connectBtn: m.connectBtn, openBtn: m.openBtn })}`
          );
        }
      }
      if (expectSingleColumn && m.cols.length >= 2) {
        if (m.cols[1].top < m.cols[0].bottom - 1) {
          throw new Error(`expected single-column stack at ${label}: ${JSON.stringify(m.cols)}`);
        }
      } else if (!expectSingleColumn && m.cols.length >= 2) {
        if (m.cols[1].left < m.cols[0].right - 1) {
          throw new Error(`expected 2-column grid at ${label}: ${JSON.stringify(m.cols)}`);
        }
      }
      console.log(
        `[overlay] ${label} fit verified (dialog ${Math.round(m.dialog.width)}x${Math.round(m.dialog.height)}, body ${m.bodyScrollHeight}/${m.bodyClientHeight})`
      );
    };

    await measureOverlayFit(1280, 800, false, true);
    await measureOverlayFit(1280, 720, false, true);
    await measureOverlayFit(390, 844, true, false);
    await page.setViewport({ width: 1280, height: 800 });
    await new Promise((r) => setTimeout(r, 80));

    const box = await page.$eval("#app-canvas", (el) => {
      const r = el.getBoundingClientRect();
      return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
    });

    const engineStarted = logs.some((l) => l.includes("[engine] voices="));
    if (engineStarted) {
      await page.waitForFunction(
        "window.__geno && window.__geno.control_ready && window.__geno.control_ready() === true",
        { timeout: 10000 }
      );
      const beforeDismiss = await page.evaluate(() =>
        JSON.parse(window.__geno.control_get_state())
      );
      if (beforeDismiss.paused !== true) {
        throw new Error(`expected engine paused before dismissing initial overlay, got ${JSON.stringify(beforeDismiss)}`);
      }
    }

    // Dismiss initial overlay -> starts playback immediately (no tap-to-start prompt)
    await page.click("#overlay-ok");
    await new Promise((r) => setTimeout(r, 250));

    if ((await isOverlayVisible()) !== "hidden") {
      throw new Error("initial overlay did not close after clicking primary start button");
    }
    if (await page.$("#display-start")) {
      throw new Error("unexpected #display-start prompt appeared after dismissing overlay");
    }
    if (engineStarted) {
      const afterDismiss = await page.evaluate(() =>
        JSON.parse(window.__geno.control_get_state())
      );
      if (afterDismiss.paused !== false) {
        throw new Error(`expected engine playing immediately after dismissing initial overlay, got ${JSON.stringify(afterDismiss)}`);
      }
    }

    const assertStillPlaying = async (stepLabel) => {
      if (!engineStarted) return;
      const st = await page.evaluate(() => JSON.parse(window.__geno.control_get_state()));
      if (st.paused !== false) {
        throw new Error(`expected playback to continue after ${stepLabel}, got paused=${st.paused}`);
      }
    };

    // Reopen with H -> dismiss with close button
    await page.keyboard.press("KeyH");
    await new Promise((r) => setTimeout(r, 150));
    if ((await isOverlayVisible()) !== "visible") {
      throw new Error("start overlay did not show after H");
    }
    await page.click("#overlay-close");
    await new Promise((r) => setTimeout(r, 150));
    if ((await isOverlayVisible()) !== "hidden") {
      throw new Error("start overlay did not hide after close button");
    }
    await assertStillPlaying("close button");

    // Reopen with H -> dismiss with Escape
    await page.keyboard.press("KeyH");
    await new Promise((r) => setTimeout(r, 150));
    if ((await isOverlayVisible()) !== "visible") {
      throw new Error("start overlay did not show after second H");
    }
    await page.keyboard.press("Escape");
    await new Promise((r) => setTimeout(r, 150));
    if ((await isOverlayVisible()) !== "hidden") {
      throw new Error("start overlay did not hide after Escape");
    }
    await assertStillPlaying("Escape");

    // Reopen with H -> dismiss by clicking backdrop (light-dismiss)
    await page.keyboard.press("KeyH");
    await new Promise((r) => setTimeout(r, 150));
    if ((await isOverlayVisible()) !== "visible") {
      throw new Error("start overlay did not show before backdrop test");
    }
    await page.mouse.click(8, 8);
    await new Promise((r) => setTimeout(r, 150));
    if ((await isOverlayVisible()) !== "hidden") {
      throw new Error("start overlay did not hide after clicking backdrop");
    }
    await assertStillPlaying("backdrop click");

    // Reopen with H -> dismiss with Space (must NOT pause playback)
    await page.keyboard.press("KeyH");
    await new Promise((r) => setTimeout(r, 150));
    if ((await isOverlayVisible()) !== "visible") {
      throw new Error("start overlay did not show before Space dismiss test");
    }
    await page.keyboard.press("Space");
    await new Promise((r) => setTimeout(r, 150));
    if ((await isOverlayVisible()) !== "hidden") {
      throw new Error("start overlay did not hide after pressing Space");
    }
    await assertStillPlaying("Space dismiss");

    // Reopen with H -> dismiss with Enter (must NOT toggle fullscreen)
    await page.keyboard.press("KeyH");
    await new Promise((r) => setTimeout(r, 150));
    if ((await isOverlayVisible()) !== "visible") {
      throw new Error("start overlay did not show before Enter dismiss test");
    }
    await page.keyboard.press("Enter");
    await new Promise((r) => setTimeout(r, 150));
    if ((await isOverlayVisible()) !== "hidden") {
      throw new Error("start overlay did not hide after pressing Enter");
    }
    await assertStillPlaying("Enter dismiss");

    // Reopen with H -> dismiss with primary button
    await page.keyboard.press("KeyH");
    await new Promise((r) => setTimeout(r, 150));
    if ((await isOverlayVisible()) !== "visible") {
      throw new Error("start overlay did not show before primary button dismiss test");
    }
    await page.click("#overlay-ok");
    await new Promise((r) => setTimeout(r, 150));
    if ((await isOverlayVisible()) !== "hidden") {
      throw new Error("start overlay did not hide after primary button click");
    }
    await assertStillPlaying("primary button");

    if (engineStarted) {
      // Reseed all
      await page.keyboard.press("KeyR");
      await new Promise((r) => setTimeout(r, 120));
      if (!logs.some((l) => l.includes("[keys] reseeded all voices")))
        throw new Error("missing reseed log");

      // Pause and resume
      await page.keyboard.press("Space");
      await new Promise((r) => setTimeout(r, 120));
      await page.keyboard.press("Space");
      await new Promise((r) => setTimeout(r, 120));

      const sawPause =
        logs.some((l) => l.includes("[keys] paused=true")) &&
        logs.some((l) => l.includes("[keys] paused=false"));
      if (!sawPause) throw new Error("missing pause/resume logs");

      // Tempo up/down (logs only)
      await page.keyboard.down("Shift");
      await page.keyboard.press("Equal");
      await page.keyboard.up("Shift");
      await new Promise((r) => setTimeout(r, 120));
      await page.keyboard.press("Minus");
      await new Promise((r) => setTimeout(r, 120));

      // Master mute toggle (logs only)
      await page.keyboard.press("KeyM");
      await new Promise((r) => setTimeout(r, 120));

      if (!logs.some((l) => /\[keys\] master muted=true/.test(l)))
        throw new Error("missing master mute= true log");

      await page.keyboard.press("KeyM");
      await new Promise((r) => setTimeout(r, 120));

      if (!logs.some((l) => /\[keys\] master muted=false/.test(l)))
        throw new Error("missing master mute= false log");

      // Click center to trigger a gesture flare
      await page.mouse.move(box.x, box.y);
      await page.mouse.click(box.x, box.y);
      await new Promise((r) => setTimeout(r, 120));
      if (!logs.some((l) => /\[gesture\] flare uv=\([0-9.]+,[0-9.]+\)/.test(l)))
        throw new Error("missing gesture flare log");

      // Drag carve should start and commit a carve drop on release
      await page.mouse.move(box.x - 90, box.y + 70);
      await page.mouse.down();
      await new Promise((r) => setTimeout(r, 50));
      await page.mouse.move(box.x + 130, box.y - 120, { steps: 16 });
      await new Promise((r) => setTimeout(r, 50));
      await page.mouse.up();
      await new Promise((r) => setTimeout(r, 120));

      if (!logs.some((l) => l.includes("[gesture] carve begin")))
        throw new Error("missing gesture carve begin log");
      if (
        !logs.some((l) =>
          /\[gesture\] carve drop root=\d+ mode=.* travel=[0-9.]+px spin=-?[0-9.]+/.test(
            l
          )
        )
      )
        throw new Error("missing gesture carve drop log");

      // Test root note changes A-G
      const rootKeys = ["KeyA", "KeyB", "KeyC", "KeyD", "KeyE", "KeyF", "KeyG"];
      for (const key of rootKeys) {
        await page.keyboard.press(key);
        await new Promise((r) => setTimeout(r, 50));
      }

      // Test mode changes 1-7
      const modeKeys = [
        "Digit1",
        "Digit2",
        "Digit3",
        "Digit4",
        "Digit5",
        "Digit6",
        "Digit7",
      ];
      for (const key of modeKeys) {
        await page.keyboard.press(key);
        await new Promise((r) => setTimeout(r, 50));
      }

      // Test random key+mode (T key)
      await page.keyboard.press("KeyT");
      await new Promise((r) => setTimeout(r, 120));
    } else {
      console.log(
        "[note] audio engine unavailable; checking explicit degraded state"
      );
    }

    const renderState = await page.evaluate(() => ({
      audioErrorVisible:
        getComputedStyle(document.getElementById("audio-error")).display !==
        "none",
      webGpuErrorVisible:
        getComputedStyle(document.getElementById("no-webgpu")).display !==
        "none",
    }));
    const gpuInitialized = logs.some((line) =>
      line.includes("WebGPU initialized successfully")
    );

    if (!engineStarted && !renderState.audioErrorVisible)
      throw new Error(
        "audio engine neither initialized nor showed its error state"
      );

    if (mode === "swiftshader") {
      if (!gpuInitialized || renderState.webGpuErrorVisible) {
        throw new Error(
          `SwiftShader pass failed to initialize WebGPU (gpuInitialized=${gpuInitialized}, errorVisible=${renderState.webGpuErrorVisible})`
        );
      }

      // Verify GpuState renders frames and adaptive HDR scaling works via forced-scale transitions.
      await page.waitForFunction(
        () =>
          window.__geno &&
          window.__geno.render_get_state &&
          JSON.parse(window.__geno.render_get_state()).frames >= 3,
        { timeout: 10000 }
      );
      const baselineRender = await page.evaluate(() =>
        JSON.parse(window.__geno.render_get_state())
      );
      const expectedBaselineHdrW = Math.max(
        1,
        Math.round(baselineRender.canvasWidth * baselineRender.scale)
      );
      const expectedBaselineHdrH = Math.max(
        1,
        Math.round(baselineRender.canvasHeight * baselineRender.scale)
      );
      if (
        !baselineRender.active ||
        baselineRender.scale < 0.5 ||
        baselineRender.scale > 1.0 ||
        baselineRender.hdrWidth !== expectedBaselineHdrW ||
        baselineRender.hdrHeight !== expectedBaselineHdrH
      ) {
        throw new Error(
          `unexpected baseline render state: ${JSON.stringify(baselineRender)}`
        );
      }
      console.log("[gpu] baseline adaptive render state:", baselineRender);

      await page.evaluate(() => window.__geno.render_set_scale(1.0));
      await page.waitForFunction(
        () => {
          const st = JSON.parse(window.__geno.render_get_state());
          return (
            st.forcedScale === 1.0 &&
            st.hdrWidth === st.canvasWidth &&
            st.hdrHeight === st.canvasHeight
          );
        },
        { timeout: 10000 }
      );

      await page.evaluate(() => window.__geno.render_set_scale(0.5));
      await page.waitForFunction(
        () => {
          const st = JSON.parse(window.__geno.render_get_state());
          return (
            st.forcedScale === 0.5 &&
            st.hdrWidth === Math.max(1, Math.round(st.canvasWidth * 0.5)) &&
            st.hdrHeight === Math.max(1, Math.round(st.canvasHeight * 0.5))
          );
        },
        { timeout: 10000 }
      );
      const forcedLowState = await page.evaluate(() =>
        JSON.parse(window.__geno.render_get_state())
      );
      await page.waitForFunction(
        (targetFrames) =>
          JSON.parse(window.__geno.render_get_state()).frames >= targetFrames,
        { timeout: 10000 },
        forcedLowState.frames + 3
      );
      console.log("[gpu] verified forced-low-scale path:", forcedLowState);

      await page.evaluate(() => window.__geno.render_set_scale(null));
      await page.waitForFunction(
        () => {
          const st = JSON.parse(window.__geno.render_get_state());
          return (
            st.forcedScale === null &&
            st.hdrWidth === Math.max(1, Math.round(st.canvasWidth * st.scale))
          );
        },
        { timeout: 10000 }
      );

      // Default route must remain uncluttered: no profile HUD unless ?profile=1.
      const defaultHudPresent = await page.evaluate(
        () => document.getElementById("profile-hud") !== null
      );
      if (defaultHudPresent) {
        throw new Error("#profile-hud should not be mounted without ?profile=1");
      }

      // Exercise optional GPU pass timestamp profiling cleanly.
      const beforeProfile = await page.evaluate(() =>
        JSON.parse(window.__geno.render_get_state())
      );
      await page.evaluate(() => window.__geno.render_set_profiling(true));
      await page.waitForFunction(
        (targetFrames) => {
          const st = JSON.parse(window.__geno.render_get_state());
          if (st.frames < targetFrames) return false;
          return !st.timestampSupported || !st.profiling || st.gpuPassMs !== null;
        },
        { timeout: 10000 },
        beforeProfile.frames + 4
      );
      const profileState = await page.evaluate(() =>
        JSON.parse(window.__geno.render_get_state())
      );
      if (profileState.timestampSupported && profileState.profiling) {
        const p = profileState.gpuPassMs;
        const fields = p
          ? [p.scene, p.bright, p.blurH, p.blurV, p.composite, p.total]
          : [];
        if (
          !p ||
          !fields.every((v) => typeof v === "number" && Number.isFinite(v) && v >= 0)
        ) {
          throw new Error(
            `invalid GPU timestamp profile state: ${JSON.stringify(profileState)}`
          );
        }
        console.log("[gpu] verified timestamp profiling (ms):", p);
      } else if (profileState.timestampSupported) {
        console.log(
          "[gpu] adapter rejected timestamp readback; verified non-fatal graceful disable"
        );
      } else {
        console.log("[gpu] adapter has no timestamp-query feature; profiling no-op verified");
      }
      await page.evaluate(() => window.__geno.render_set_profiling(false));
      await page.waitForFunction(
        () => JSON.parse(window.__geno.render_get_state()).profiling === false,
        { timeout: 5000 }
      );
    } else {
      if (gpuInitialized || !renderState.webGpuErrorVisible) {
        throw new Error(
          `fallback pass expected unsupported WebGPU state (gpuInitialized=${gpuInitialized}, errorVisible=${renderState.webGpuErrorVisible})`
        );
      }
    }

    // Animation timing is meaningful only when the actual renderer started.
    if (gpuInitialized) {
      console.log("[perf] measuring frame rate performance...");

      const perfMetrics = await page.evaluate(() => {
        return new Promise((resolve) => {
          let frameCount = 0;
          let startTime = performance.now();
          let minFrameTime = Infinity;
          let maxFrameTime = 0;
          const frameTimes = [];

          function measureFrame() {
            const currentTime = performance.now();
            const frameTime = currentTime - startTime;

            if (frameCount > 0) {
              frameTimes.push(frameTime);
              minFrameTime = Math.min(minFrameTime, frameTime);
              maxFrameTime = Math.max(maxFrameTime, frameTime);
            }

            frameCount++;
            startTime = currentTime;

            if (frameCount < 45) {
              requestAnimationFrame(measureFrame);
            } else {
              const avgFrameTime =
                frameTimes.reduce((a, b) => a + b, 0) / frameTimes.length;
              const avgFPS = 1000 / avgFrameTime;
              const minFPS = 1000 / maxFrameTime;
              const maxFPS = 1000 / minFrameTime;

              resolve({
                avgFPS: Math.round(avgFPS * 10) / 10,
                minFPS: Math.round(minFPS * 10) / 10,
                maxFPS: Math.round(maxFPS * 10) / 10,
                frameCount: frameTimes.length,
              });
            }
          }

          requestAnimationFrame(measureFrame);
        });
      });

      console.log(`[perf] Average FPS: ${perfMetrics.avgFPS}`);
      console.log(`[perf] Min FPS: ${perfMetrics.minFPS}`);
      console.log(`[perf] Max FPS: ${perfMetrics.maxFPS}`);
      console.log(`[perf] Measured ${perfMetrics.frameCount} frames`);

      if (perfMetrics.avgFPS < 30) {
        console.warn(
          `[perf] WARNING: Average FPS (${perfMetrics.avgFPS}) is below 30fps`
        );
      }
      if (perfMetrics.minFPS < 15) {
        console.warn(
          `[perf] WARNING: Minimum FPS (${perfMetrics.minFPS}) dropped below 15fps`
        );
      }

      // Verify opt-in ?profile=1 HUD renders live metrics without blocking gestures.
      const profileUrl = new URL(targetUrl);
      profileUrl.searchParams.set("profile", "1");
      await gotoWithRetry(page, profileUrl.href);
      await page.waitForFunction(
        () => {
          const hud = document.getElementById("profile-hud");
          return (
            hud &&
            hud.textContent.includes("FPS ") &&
            !hud.textContent.includes("FPS   0.0") &&
            hud.textContent.includes("scale ") &&
            hud.textContent.includes("GPU ") &&
            !hud.textContent.includes("awaiting")
          );
        },
        { timeout: 15000 }
      );
      const hudInfo = await page.evaluate(() => {
        const hud = document.getElementById("profile-hud");
        return {
          text: hud ? hud.textContent : "",
          pointerEvents: hud ? getComputedStyle(hud).pointerEvents : "",
        };
      });
      if (hudInfo.pointerEvents !== "none") {
        throw new Error(
          `#profile-hud must have pointer-events: none, got ${hudInfo.pointerEvents}`
        );
      }
      console.log("[gpu] verified ?profile=1 HUD:\n" + hudInfo.text);
    }

    // Verify ?display=1 suppresses the initial modal overlay for kiosk/display use.
    const displayUrl = new URL(targetUrl);
    displayUrl.searchParams.set("display", "1");
    await gotoWithRetry(page, displayUrl.href);
    await page.waitForSelector("#start-overlay", { timeout: 10000 });
    if ((await isOverlayVisible()) !== "hidden") {
      throw new Error("?display=1 should suppress the initial modal overlay");
    }

    // Basic assertions
    const hasWebGPU = await page.evaluate(() => !!navigator.gpu);
    console.log("WEBGPU", hasWebGPU);

    const controlPage = await browser.newPage();
    controlPage.on("pageerror", (error) => {
      runtimeErrors.push(`control: ${error.message}`);
      console.error("[control pageerror]", error.message);
    });
    controlPage.on("console", (message) => {
      const text = message.text();
      if (text.includes("Content Security Policy"))
        runtimeErrors.push(`control CSP: ${text}`);
    });
    await gotoWithRetry(controlPage, new URL("/control/", targetUrl).href);
    await controlPage.waitForSelector("#panel-code", { timeout: 10000 });
    const controlState = await controlPage.evaluate(() => ({
      code: document.getElementById("panel-code")?.textContent || "",
      controlsDisabled: document.getElementById("controls")?.disabled,
      title: document.title,
    }));
    if (!/^\d{6}$/.test(controlState.code))
      throw new Error(
        `control panel generated an invalid pairing code: ${controlState.code}`
      );
    if (controlState.controlsDisabled !== true)
      throw new Error("unpaired control panel should keep its controls disabled");
    if (controlState.title !== "Geno-2 — Control")
      throw new Error(`unexpected control panel title: ${controlState.title}`);
    await controlPage.close();

    if (runtimeErrors.length)
      throw new Error(
        `browser runtime errors (${mode}):\n- ${runtimeErrors.join("\n- ")}`
      );
  } finally {
    await browser.close();
  }
}

(async () => {
  const server = process.env.TEST_URL ? null : await startDistServer();
  const targetUrl = process.env.TEST_URL || server.url;
  const requestedMode = process.env.WEBGPU_MODE;
  const modes = requestedMode
    ? [requestedMode]
    : ["fallback", "swiftshader"];

  try {
    for (const mode of modes) {
      await runPass(mode, targetUrl);
    }
  } finally {
    if (server) server.close();
  }

  process.exit(0);
})().catch((err) => {
  console.error("TEST_ERROR", err);
  process.exit(1);
});
