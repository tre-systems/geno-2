# Security Policy

## Architecture & Privacy Posture

Geno-2 runs entirely client-side in the browser:

- No user accounts, cookies, or personal data collection.
- Static assets are served with hardened browser security headers (`_headers`, verified by `npm run headers:test`), including a strict `Content-Security-Policy`, `Permissions-Policy`, and immutable caching for versioned bundles.
- The legacy WebSocket/Durable Object relay (`/room/*`) is disabled by default (`RELAY_ENABLED = "false"`) and fails closed unless explicitly enabled with a `RELAY_KEY` secret.

## Reporting a Vulnerability

If you discover a security issue in Geno-2 or its deployment configuration, please report it privately using [GitHub Security Advisories](https://github.com/tre-systems/geno-2/security/advisories/new) rather than opening a public issue. Include reproduction steps and impact so it can be verified and patched quickly.
