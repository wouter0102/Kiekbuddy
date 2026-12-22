# Contributing to Kiekbuddy

Thanks for considering helping! Kiekbuddy is a calm, local-first photo manager
for Windows and Linux. It is early beta software, so real-world testing,
accessibility feedback and small focused pull requests are especially valuable.

## Ways to help

You do not need to write Rust or Svelte to contribute:

- **Test on real hardware:** Windows 10/11 (install, update, SD cards, external
  drives, `.mov`/RAW files) and Linux (Fedora/Ubuntu packages, AppImage, USB
  drives and `udisks` eject).
- **UX feedback:** try the library, date picker, folder browser and ingest
  wizard with a non-technical person (or with their kind of photo collection)
  and tell us where they get stuck.
- **Accessibility testing:** NVDA, Narrator, Orca, keyboard-only, high contrast
  and zoom/400%; see [docs/ACCESSIBILITY.md](docs/ACCESSIBILITY.md).
- **Documentation/screenshots/translations:** fix wording or add a language
  (the UI currently has English and Dutch; every key lives in
  `ui/src/lib/i18n.svelte.ts`).
- **Code:** macOS support, HEIC/HEIF decoding, Flatpak/AUR packaging, more video
  codec handling, performance on very large libraries, automated tests.

Good first contributions are labelled `good first issue` and `help wanted` on
GitHub. If you want to take on something larger, open an issue (or a draft PR)
first so we can agree on the approach.

## Project principles

- **Calm and accessible first.** Low text, one decision at a time, explicit
  labels, keyboard-friendly, visible focus and readable contrast.
- **Read-only and careful with photos.** Never overwrite, rename, move or delete
  source photos without an explicit confirmed operation and undo support.
- **Local-first and private.** No telemetry, accounts, cloud sync or AI uploads.
- **Honest UI copy.** English is the default; Dutch is selectable. UI terms:
  *Kiekbuddy* (app), *map/mappen* for virtual albums, *folder* for physical
  folders. Add new strings to both `nl` and `en` dictionaries.
- **Never guess dates.** See the rules in the [README](README.md#the-rules-the-core-enforces-not-just-the-ui).

## Development setup

Prerequisites: Rust stable, Node.js 22+ and npm. For the desktop shell you also
need Tauri's prerequisites (WebView2 on Windows; on Linux `libwebkit2gtk-4.1-dev`
and friends — see the README and `docs/INSTALL_LINUX.md`). Headless core/platform
tests do not need WebKitGTK.

```bash
# Rust workspace: core + platform tests (Linux/Windows fakes)
cargo test
cargo fmt --all -- --check

# UI type-check and production build
cd ui
npm ci
npm run check
npm run build

# UI development in the browser with the mock backend (no Tauri needed)
npm run dev        # open the printed localhost URL

# Desktop shell (on Windows, or Linux with WebKitGTK installed)
cd crates/kiekbuddy-desktop
npx --yes @tauri-apps/cli@^2 build --no-bundle   # compile check
npx --yes @tauri-apps/cli@^2 build               # build installers
```

The browser mock (`ui/src/lib/mock.ts`) mirrors the real backend and is used for
Playwright/e2e checks; it is not a separate product.

## Pull request expectations

- Keep PRs small and focused; describe **what**, **why** and **how you tested**.
- Add Rust tests for core/platform changes (date parsing, paths, copies, filters,
  folder browser, thumbnails, etc.).
- For UI changes, run `npm run check` and `npm run build`, and include a
  screenshot or short description of the English and Dutch screens.
- Check keyboard access and focus order for new controls; don't remove focus
  outlines. Follow the existing i18n keys and ARIA patterns.
- Do not add telemetry, network calls or cloud dependencies.
- Do not commit personal data, photos, logs, keys, tokens or signing
  credentials. Never include real user photos in test fixtures.
- By contributing you agree your code is licensed under the repository's MIT
  license.

## Releases and code signing

Windows releases are signed through SignPath Foundation; see
[docs/SIGNPATH.md](docs/SIGNPATH.md) and the
[Code signing policy](README.md#code-signing-policy). Maintainers use MFA for
GitHub and SignPath and approve each signing request. Don't change signing
configuration or release workflows without coordinating with the maintainer.

## Security

Please report vulnerabilities privately — see [SECURITY.md](SECURITY.md). Do not
open a public issue for security problems or attach personal photos/logs.

## Questions

- General questions and "how do I…" → GitHub Issues (or Discussions if enabled).
- Bug reports → the bug report issue template (include OS, version, install
  method and a redacted log excerpt).
- UX feedback → the UX feedback issue template.
- Be kind and constructive; see [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).
