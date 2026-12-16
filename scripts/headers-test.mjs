// Verifies Cloudflare `_headers` and Worker routing under `wrangler dev`.
//
// Asserts security headers on HTML and static assets, `no-cache` on HTML and
// `pkg/env.js`, immutable `Cache-Control` on JS/WASM assets, and that the
// legacy `/room/*` relay stays closed by default.
// Requires a prior `npm run build`. Run: `node scripts/headers-test.mjs`.

import { readFileSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { startWranglerDev } from "./wrangler-test-helper.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const envJs = readFileSync(join(root, "dist", "pkg", "env.js"), "utf8");
const versionMatch = envJs.match(/export const version = "([^"]+)";/);
const versionTag = versionMatch ? versionMatch[1] : "dev";

let failed = false;
const check = (name, ok, detail = "") => {
  console.log(`${ok ? "ok  " : "FAIL"} ${name}${ok || !detail ? "" : ` (${detail})`}`);
  if (!ok) failed = true;
};

function assertSecurityHeaders(path, headers) {
  const csp = headers.get("content-security-policy") || "";
  const requiredCspTokens = [
    "default-src 'self'",
    "'wasm-unsafe-eval'",
    "object-src 'none'",
    "base-uri 'none'",
    "frame-ancestors 'none'",
  ];
  const cspOk = requiredCspTokens.every((t) => csp.includes(t));
  check(`${path} CSP header`, cspOk, csp);
  check(
    `${path} X-Content-Type-Options`,
    headers.get("x-content-type-options") === "nosniff",
    headers.get("x-content-type-options"),
  );
  check(
    `${path} X-Frame-Options`,
    headers.get("x-frame-options") === "DENY",
    headers.get("x-frame-options"),
  );
  check(
    `${path} Referrer-Policy`,
    headers.get("referrer-policy") === "no-referrer",
    headers.get("referrer-policy"),
  );
  const perms = headers.get("permissions-policy") || "";
  check(
    `${path} Permissions-Policy`,
    perms.includes("camera=()") && perms.includes("microphone=()"),
    perms,
  );
  const hsts = headers.get("strict-transport-security") || "";
  check(
    `${path} Strict-Transport-Security`,
    hsts.includes("max-age=31536000"),
    hsts,
  );
  check(
    `${path} Cross-Origin-Opener-Policy`,
    headers.get("cross-origin-opener-policy") === "same-origin",
    headers.get("cross-origin-opener-policy"),
  );
  check(
    `${path} Cross-Origin-Resource-Policy`,
    headers.get("cross-origin-resource-policy") === "same-origin",
    headers.get("cross-origin-resource-policy"),
  );
}

const server = await startWranglerDev();

try {
  const noCacheRoutes = [
    { path: "/", expectedStatuses: [200] },
    { path: "/index.html", expectedStatuses: [200, 307] },
    { path: "/control", expectedStatuses: [200] },
    { path: "/control/", expectedStatuses: [200] },
    { path: "/control.html", expectedStatuses: [200, 307] },
    { path: "/control/index.html", expectedStatuses: [200, 307] },
    { path: "/pkg/env.js", expectedStatuses: [200] },
  ];
  for (const { path, expectedStatuses } of noCacheRoutes) {
    const res = await fetch(`${server.baseUrl}${path}`, { redirect: "manual" });
    check(
      `${path} status (${expectedStatuses.join("|")})`,
      expectedStatuses.includes(res.status),
      String(res.status),
    );
    check(
      `${path} Cache-Control no-cache`,
      (res.headers.get("cache-control") || "").includes("no-cache"),
      res.headers.get("cache-control"),
    );
    assertSecurityHeaders(path, res.headers);
  }

  const immutableRoutes = [
    "/pkg/app_web.js",
    "/pkg/app_web_bg.wasm",
    `/pkg/app_web.js?v=${encodeURIComponent(versionTag)}`,
    `/pkg/app_web_bg.wasm?v=${encodeURIComponent(versionTag)}`,
  ];
  for (const path of immutableRoutes) {
    const res = await fetch(`${server.baseUrl}${path}`);
    check(`${path} status 200`, res.status === 200, String(res.status));
    check(
      `${path} Cache-Control immutable`,
      res.headers.get("cache-control") === "public, max-age=31536000, immutable",
      res.headers.get("cache-control"),
    );
    assertSecurityHeaders(path, res.headers);
  }

  for (const path of ["/robots.txt", "/sitemap.xml", "/social-preview.png"]) {
    const res = await fetch(`${server.baseUrl}${path}`);
    check(`${path} status 200`, res.status === 200, String(res.status));
    assertSecurityHeaders(path, res.headers);
  }

  const relayClosed = await fetch(`${server.baseUrl}/room/test`);
  check("relay /room/* disabled by default (404)", relayClosed.status === 404, String(relayClosed.status));
} catch (e) {
  console.error(e);
  failed = true;
} finally {
  await server.close();
}

console.log(failed ? "\nFAILED" : "\nall asset header checks passed");
process.exit(failed ? 1 : 0);
