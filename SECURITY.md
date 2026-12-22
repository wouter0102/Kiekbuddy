# Security policy

## Supported versions

Kiekbuddy is early beta software. Security fixes are made on the latest release
(`v0.1.x`) and `main`; older releases are not patched. Please test whether an
issue is present in the latest release before reporting.

## Reporting a vulnerability

**Please do not open a public GitHub issue for security problems.**

Use GitHub's private vulnerability reporting:
<https://github.com/wouter0102/Kiekbuddy/security/advisories/new>

Please include:

- affected version (Settings → General → Updates shows the version) and OS
  (Windows/Linux distribution/version);
- how Kiekbuddy was installed (NSIS installer, AppImage, `.rpm`/`.deb`, built
  from source);
- clear steps to reproduce and the potential impact;
- relevant redacted log lines or screenshots.

Do **not** attach real personal photos, full drive listings, API keys, signing
keys or other personal data. Redact user names and paths before sharing logs.

We will acknowledge the report as soon as we can, investigate, and coordinate a
fix and disclosure with you. Please give us reasonable time to release a fix
before publishing details.

## Scope

In scope includes:

- the desktop app (Tauri shell, Rust core/platform crates and Svelte UI);
- path traversal, unsafe file handling, overwriting/deleting source photos, or
  weakened copy/undo guarantees;
- local data protection (PIN gate, local database/log/cache);
- update security (Tauri updater signature verification, `latest.json`,
  GitHub release assets) and Windows code signing configuration;
- CSP/WebView security issues in the app.

Out of scope: issues that only affect outdated releases, social engineering,
denial of service from physically removing a drive during an operation already
documented as pausing safely, and vulnerabilities in third-party dependencies
that are already fixed upstream unless they are exploitable in Kiekbuddy.

## Bounties

This is a volunteer open-source project; there is no paid bug bounty program.
We will credit reporters who wish to be named once a fix is published.
