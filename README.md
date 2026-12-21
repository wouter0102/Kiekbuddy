# Kiekbuddy

A calm Windows app (Dutch and English) for anyone who wants to keep their
photos safe without fighting File Explorer: **SD-card ingest with clear steps,
a read-only photo library across the PC and external drives, and a photo
viewer** — built around one promise: nothing is overwritten, nothing is erased
from the card, nothing is guessed, and everything can be undone.

The interface is deliberately low-text and one-decision-at-a-time, so it works
for a broad audience — including people who benefit from calm screens and clear
steps. Settings are protected by an optional PIN for the **beheerder**
(administrator); questions written down in Help are kept locally for that
person to read later.

> Status: **v0.1 — working core + desktop shell + UI + cross-compiled Windows exe.**
> The Rust core and the Svelte UI are covered by automated tests and were
> exercised end-to-end in a real browser against the mock backend on Linux.
> The Windows release executable is cross-compiled from Linux with
> `cargo-xwin` (portable zip; NSIS installer is built by the Windows CI
> workflow). Real-hardware behaviour (volume discovery, safe eject, WebView2
> rendering) still needs verification on a real Windows 11 PC —
> see `docs/INSTALL_WINDOWS.md`.

---

## What it does

The UI is **English by default** and can be switched to Dutch in Settings. The
labels below are the English UI labels with the Dutch label in parentheses on
first use.

| Place | What happens |
|---|---|
| **My photos** (*Mijn foto's*; home) | The home screen is the library itself: title + count, search, year/map/drive filters and the gallery of all indexed photos **ordered by date with month headers** (“July 2026” / “Juli 2026”). Videos are included (▶ Video badge; the viewer plays them in a native player). Big collections are shown 200 at a time with **Load more** (*Meer laden*). Offline drives are shown honestly (“On Schijf C” / “Staat op Schijf C”); photos with GPS get a small 📍. When a card is connected a compact strip appears above the library: “There is a card in: …” → **Save photos** (*Foto's bewaren*) / **Not now** (*Niet nu*); a card inserted while the app is running opens the wizard by itself. |
| **Photo viewer** | Click a photo to view it full-window: previous/next, **Info**, **Slideshow** (*Dia*), **Big** (*Groot*), zoom/pan. The viewer context is the **whole filtered library (up to 2000 photos)**, not just the page loaded in the grid. The Info panel shows only date, map, drive, and **location when the photo has GPS** (coordinates + “View on the map” / “Bekijk op de kaart”; otherwise “No location” / “Geen locatie”). Offline drives keep showing the cached preview with a short badge. The viewer has **no** delete, edit or move buttons. |
| **Get photos off the card** (*Foto's van de kaart halen*; ingest wizard) | Starts Lightroom-style with **“Where are the new photos?”** (*Waar staan de nieuwe foto's?*): the connected cards and drives for *this* import (assigned ingest drive first with a badge, then cards, removable drives, other drives; the destination drive is skipped). Depends on what is plugged in right now — drive letters don’t matter, and “Choose another drive” (*Andere schijf kiezen*) goes back to the picker at any time. After picking: *“There are 242 photos on the card.”* (photos + videos) → pick photos in a **virtualised grid** (hundreds/thousands stay smooth) → *“Do you want to put these photos in a map?”* with three clear choices: **Yes, new map** (suggested name from the dates, e.g. *July 2026*) · **Yes, existing map** (tiles of existing maps only) · **No, without a map** → *“Just checking”* (*Even controleren*) (one sentence + “To” / “Naar” + “Your card stays as it is” / “Je kaart blijft zoals hij is”) → one plain duplicate question per conflict (*Skip · Save anyway* = *Overslaan · Toch bewaren*) → verified copy with **live progress** (*“12 of 240 done”*, polled from the journal) → *“Done!”* with **Safely eject card** (*Kaart veilig eruit halen*) and **Undo** (*Ongedaan maken*). Interrupted (card pulled, drive missing/full, failed copy) → pauses and resumes safely. |
| **Drives** (*Schijven*) | Which drives/cards exist, online or not, free space, the drive plan (which years live on which drive, with sticker text like `A · 2024`). |
| **Done today** (*Vandaag gedaan*) | A plain-language receipt of what Kiekbuddy did (ingested, undone, indexed, ejected, question written/handled). |
| **Help** (*Hulp*) | One-sentence answers to seven questions with deterministic search, **“Do you have a question?”** (*Heb je een vraag?*) (writes the question down for the administrator — no immediate answer needed), the administrator’s name and **e-mail** contact (no phone number; “Email …” / “Mail …” opens the mail app), and a persistent **“I don't know”** (*Ik weet het niet*) chip on every screen. |
| **Settings** (*Instellingen*; PIN) | Administrator settings behind an optional Argon2id-hashed PIN. **General** (*Algemeen*) includes the **Taal / Language** setting: switch the UI between English (default, `en`) and Dutch (`nl`); the choice is stored in the settings as `language: "en" | "nl"` and applies immediately. **Locations** (*Locaties*) is the simple three-step setup: 1) tick the drives that hold your photos (optionally per drive tick the top-level folders with photo counts), 2) pick the **destination drive** for new photos, 3) **“Which drive do you usually use to transfer photos?”** (*Welke schijf gebruik je meestal om over te zetten?*) selects the **ingest drive** you usually use to hand over new photos (or automatic: a card with DCIM). The ingest drive is stored by its **volume identity (GUID), never by drive letter** — a new portable drive that shifts letters changes nothing. One button — **“Save locations and count photos”** (*Locaties bewaren en foto's tellen*) — saves, sets autostart and indexes the ticked connected drives with per-drive progress. Also: **Questions from users** (*Vragen van gebruikers*; open questions, “Handled” / “Afgehandeld”, nav badge), the administrator’s name + **e-mail** for Help, slideshow timing, filmstrip, rescan per drive, PIN change, and **Log** (*Logboek*; last 200 lines + path). The year→drive plan from the inventory JSON still exists in the core (`kiekbuddy-core::planner`) as an advanced/legacy option but is no longer needed for setup. An **Updates** card shows the current version, checks GitHub Releases for a newer signed installer and installs it in place (library and settings untouched). |

### The rules the core enforces (not just the UI)

- **Physical layout follows time; maps (albums) are virtual.**
  Photos live at `Schijf\Foto's\<YYYY>\<YYYY-MM>\<original name>`; photos
  without a reliable date go to `Foto's\Onbekende datum` (Unknown date). “Mappen”
  (maps) are database metadata only — renaming or moving between maps moves zero
  files. (UI term: *map/mappen*; the internal API keeps the name `album`.)
- **Year → drive plan.** The administrator approves a plan (contiguous whole-year bands
  per drive slot A–D, 10 % headroom with a 20 GiB minimum). Ingest resolves the
  capture year through the plan; a year outside the plan, a missing drive or a
  destination without enough free space blocks cleanly with plain-language text
  (English by default, Dutch when selected). The app never silently spills to
  another drive.
- **Never guess dates.** EXIF `DateTimeOriginal` → `DateTimeDigitized` →
  `DateTime`, valid calendar dates 1970–2100 only. File mtimes and folder names
  are never used as a capture date.
- **Verified, resumable copy.** Stream to `.kiekbuddy-part-<job>-<seq>` while
  hashing (BLAKE3) → fsync → re-read and verify → journal `verified` (final name
  + hash) → rename without replacing → commit journal + photo row + map link.
  Collisions become ` (2)`, ` (3)`… A pulled card, missing drive, full disk or
  failed verification pauses; completed items stay; re-running resumes, cleans
  stale temp files, adopts an already-renamed verified file instead of copying
  it twice, and retries failed items. A job is only “Klaar” (Done) when nothing
  remains and nothing failed.
- **Exact duplicates only.** size → partial BLAKE3 (first + last 64 KiB + size)
  → full BLAKE3 (only for files that share size + partial hash, so unique files
  cost nothing extra). One plain question per conflict (“Overslaan” / Skip
  default / “Toch bewaren” / Save anyway); identical files within one card
  import are stored once.
- **Undo is hash-checked and honest.** Undo removes only files created by that
  job whose content hash still matches the journal; modified or missing files
  are kept and reported; empty month/year folders are pruned; the source card is
  never touched. If a destination drive is offline, undo refuses up front and
  changes nothing (nothing is half-undone).
- **Indexing is read-only.** Indexing never moves/renames/deletes. Photos that
  disappeared from a *connected* volume during a complete rescan are flagged
  `missing`; an incomplete scan (permission errors) never marks anything
  missing; disconnected volumes are never touched.
- **GPS is local.** EXIF GPS is parsed (DMS rationals + N/S/E/W, range-checked,
  `(0, 0)` discarded — same rules as Immich/ExifTool), stored in the local
  SQLite index, shown only in the viewer’s Info panel and map link, never
  uploaded. No reverse geocoding is bundled yet.
- **All kinds of drives are discovered.** The Windows provider walks every mounted
  volume with `FindFirstVolumeW`/`FindNextVolumeW` (internal + USB HDD/SSD, SD
  cards, memory cards, VHDs, Storage Spaces, volumes mounted in a folder without
  a letter) and then every remaining drive letter via `GetLogicalDrives`
  (mapped network drives, SUBST/virtual drives, which get a serial- or path-based
  fallback identity). Empty card-reader slots, recovery partitions without a
  mount point and CD-ROM drives are skipped — each decision is logged in the
  Log with the reason. Volumes are identified by **volume GUID**, never by
  drive letter (letters are display-only); the frontend re-enumerates volumes
  every 2 s so a drive or card plugged in after start is noticed without a
  restart (plus **Look again** on Drives). Card photo paths
  supplied by the UI are validated against path traversal before any read.
- **Questions for later.** A user writes a question in Help; it is stored
  locally (SQLite `questions`, no network, no e-mail needed) and appears in the
  PIN-protected settings for the administrator to discuss next time. Marked
  “Afgehandeld” (Handled) when done.
- **Contact by e-mail only.** No phone number is shown. Help shows the
  administrator’s name, e-mail address and a “Mail …” / “Email …” button
  (`mailto:` via the system’s default mail app); an empty address simply shows
  a calm placeholder.
- **Upgrading from the earlier name (Fotomap).** On first start the legacy
  data directory `%LOCALAPPDATA%\Fotomap` is moved to `%LOCALAPPDATA%\Kiekbuddy`
  and its database/log files are renamed, so the library, settings, questions
  and log are kept; nothing is overwritten when the new directory already exists.
- **Local log for troubleshooting.** `%LOCALAPPDATA%\Kiekbuddy\logs\kiekbuddy.log`
  (rotated at 2 MB) records startup, volume refreshes, scans, ingest jobs
  (state/counts/errors), undo, eject, plan approvals, questions, PIN failures
  and panics. The administrator can read the last lines and the file path in
  Settings → Log. Nothing leaves the PC.
- **PIN** is an administrator gate (4–8 digits, Argon2id, 5 wrong attempts → 60 s lock).
  *(Known limitation: commands are not yet tied to an unlocked session token;
  the webview UI only calls administrator commands after the PIN gate.)*
- **Bounded caches.** Photo thumbnails/previews live in a disposable disk cache
  capped at 3 GB (LRU prune back to ~85 %, run every 64 new images); the UI
  keeps at most 400 decoded images in memory (LRU).
- **Autostart** writes/deletes `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Kiekbuddy`
  via `reg` (no admin) whenever the administrator saves settings; on non-Windows it is
  a no-op.

---

## Languages / i18n

- The UI supports **English (`en`) and Dutch (`nl`)**. **English is the
  default**; Dutch is chosen in **Settings → General** under
  **“Taal / Language”**, stored in the settings as `language: "en" | "nl"` and
  applied immediately (no restart). The Windows installer offers both
  languages with English first.
- Dates, month names, pluralisation and localised error messages follow the
  selected language.
- Translation strings live in `ui/src/lib/i18n.svelte.ts`. Keys are
  type-checked: add a new key to both the `nl` and `en` dictionaries so a
  missing translation is caught at build/type-check time.
- The distribution scripts generate English download/install helpers
  (`install.ps1`, the download page, `LEESMIJ.txt`), matching the English
  default.
- In the browser mock, `?lang=nl` previews the Dutch UI (and `?lang=en` the
  English one).

---

## Repository layout

```text
Kiekbuddy/
├─ crates/
│  ├─ kiekbuddy-core/       pure Rust domain logic (UI-agnostic, OS-agnostic)
│  │  ├─ model, db, hashing, exif, dates, pathing, planner, inventory
│  │  ├─ indexer, duplicates, copy (journal/resume/undo), wizard, viewer, auth
│  │  ├─ logging (local troubleshooting log)
│  │  └─ service (AppService facade), platform (traits), testutil (fixtures)
│  ├─ kiekbuddy-platform/   fake volumes/clock + image thumbnailer; Windows FFI (volumes, safe eject)
│  └─ kiekbuddy-desktop/    Tauri 2 shell: async commands, single-instance, icons, config
├─ ui/                    Svelte 5 + TypeScript + Vite UI (also runs in a browser with a mock backend)
├─ scripts/inventory/     Kiekbuddy-Inventaris.ps1 (read-only PowerShell inventory, run first on the target PC)
├─ docs/PLAN.md           consolidated product + engineering plan, research and decisions
└─ .github/workflows/ci.yml  Linux core tests, UI build, Windows NSIS build
```

### Architecture in one line

`kiekbuddy-core::AppService` owns everything that matters (SQLite store, connected
volume roots, planner, duplicate detection, copy engine, thumbnails/preview
cache, questions, logs). The Tauri shell (`kiekbuddy-desktop`) and the browser dev
mode are thin adapters over the same command contract (`ui/src/lib/types.ts` →
`Backend`). All Tauri commands run on the blocking thread pool so copying or
thumbnailing never freezes the window.

---

## Try it now (Linux, no Tauri needed)

Prerequisites: Rust (stable), Node 22+.

```bash
# 1. Core + fake-platform tests (62 + 2 unit + 8 end-to-end)
cargo test

# 2. UI in a browser with the mock backend (full flows: gallery, viewer, ingest, undo, eject, PIN, questions, log…)
cd ui
npm install
npm run dev          # http://localhost:5173
```

The mock is scaled like the real thing: **208 library photos (incl. 2 videos)** across “Schijf
A/B/C” (C offline with cached previews; years 2019–2026) and an inserted
“SD-kaart” (SD card) with **240 photos** (one duplicate, one without a date), an
active drive plan, maps, a duplicate conflict and the same 200-per-page **Load
more** behaviour — so the virtualised pick grid, source picker, pagination and
all screens are clickable immediately. `?pin=2468` in the URL pre-sets an
administrator PIN to review the PIN gate; setting a PIN in Settings works too
(the mock is in-memory). `?lang=nl` previews the Dutch UI.

### Run the real desktop shell

- **Windows 11 (target):** install Rust + Node 22, then from `crates/kiekbuddy-desktop`:
  `npx @tauri-apps/cli@^2 build` (or `cargo tauri build`). Output: NSIS installer.
  The CI workflow builds this on `windows-latest` and uploads the installer.
  A raw `cargo build --release` is not enough for a standalone build: it needs
  `--features custom-protocol` and an already-built `ui/dist`
  (`npm run build --prefix ui` first), because Tauri only embeds the frontend
  when that feature is on. The Tauri CLI does both automatically.
- **Linux dev shell:** needs WebKitGTK 4.1 once:
  `sudo dnf install webkit2gtk4.1-devel gtk3-devel libsoup3-devel javascriptcoregtk4.1-devel openssl-devel`,
  then
  `cd ui && npm run build && cd ../crates/kiekbuddy-desktop && npx @tauri-apps/cli@^2 dev`.
  On Linux the shell uses `KIEKBUDDY_FAKE_VOLUMES=<registry.json>` or an empty volume list.

### First step on the target PC

The normal setup is **Settings → Locations** (see the table above). The legacy
inventory route still exists in the core: run
`scripts/inventory/Kiekbuddy-Inventaris.ps1` (read-only, PowerShell 5.1, no
admin) with all external drives attached, paste the resulting JSON into a plan
proposal, bind the slots to volumes, approve it, then rescan the drives to build
the index.

---

## Verified flows (automated)

**Rust (`cargo test`)** — 72 tests:

- planner: headroom rule, contiguous whole-year packing, overflow, unknown-date
  placement (most room, ties → later drive), labels; inventory → plan proposal;
- EXIF date extraction from generated JPEG fixtures (invalid/out-of-range
  rejected), GPS extraction (N/S/E/W hemispheres, `(0,0)` discarded, invalid
  rejected) and coordinate formatting;
- path safety: traversal attempts (`..`, absolute paths, drive prefixes) rejected;
- hashing partial/full, batch duplicate marking (only colliding files are fully
  hashed), exact-duplicate detection (colliding partial hash with different
  content must not match);
- indexer: dates, GPS, unknown bucket, skip system/recycle/video/non-photo,
  rescan marks deleted photos missing, re-adding clears the flag;
- copy engine: verified copy + map link + photo rows, collision suffix without
  overwrite, pause on pulled card + resume, pause on missing target drive,
  skipped duplicate item, stale temp recovery, **adopting a renamed verified
  file after a crash without copying twice**, **retrying failed items on resume**,
  hash-checked undo (modified and missing files kept/reported, folders pruned,
  card untouched), **undo refusing while the destination drive is offline**,
  undo with card gone;
- wizard state machine, viewer state machine, PIN hashing/validation, local
  logger tail, SQLite store round-trips/filters, **questions add/list/resolve**;
- **end-to-end AppService** with fake volumes: refresh → plan approve → index →
  scan card → card thumbnails (downscaled 320 px, cached) → duplicates +
  same-batch duplicate → conflict keep/skip → start → run → verify files on the
  right drives → thumbnails/previews → unplug drive → offline preview + original
  error → plug back → undo → card intact → eject → PIN lockout; questions
  capture + resolve; missing-drive planning; inventory → planner.

**UI**: `svelte-check` 0 errors, `vite build` succeeds, and two Playwright
Chromium runs against the mock backend clicked through every flow with **no
console errors**:

- home with 208 photos → **Load more** → 200+ shown → near-duplicate map
  suggestion → create map → Help search → ask a question (saved message) →
  Settings: e-mail field, set PIN, Locations + rescan → PIN gate (wrong PIN
  message, unlock) → administrator sees the question → **Handled** → Log
  viewer shows the question handling → eject drive → history;
- gallery → map filter → viewer → GPS Info panel → zoom → **No location** for a
  photo without GPS → offline drive filter → offline preview badge → wizard with
  **240 photos**: source picker (ingest drive first) → virtualised pick grid
  (deselect one) → *“Do you want to put these photos in a map?”* → existing
  map → confirm → conflict (Skip) → copying → done (238 saved, 1 skipped) →
  eject → updated home → Drives → Help → Done today → Settings.

Not yet covered by automated tests: the Windows Tauri build, real volume
detection and real eject (hardware-dependent), HEIC/RAW thumbnails (the `image`
crate cannot decode them; they show a placeholder while ingest and viewing the
original still work — planned: Windows Shell thumbnailer), and a 10k+ library
on real hardware.

---

## Hardening notes

- **Code and UX review** led to these fixes: path-traversal-safe card paths, crash-safe adoption of renamed files,
  failed copies pausing instead of reporting “Klaar” (Done), undo refusing while
  a destination drive is offline, free-space preflight, incomplete scans never
  marking photos missing, card-scan caching + full-hash only on collisions,
  unknown-date count SQL fix, `mailto:` support in `open_external`, e-mail-only
  contact (phone field removed), and the UX copy tweaks (three clear map
  choices, “Niets” / “Nothing” instead of “Zelf kiezen” / “Choose yourself”,
  suggestion from the selected subset, Enter never silently reusing a
  near-duplicate map, “zonder map” / “without a map” wording).
- **Text-density rule:** every screen keeps only *“Wat gebeurt er?” (What
  happens?), “Wat moet ik kiezen?” (What do I need to choose?), “Kan ik dit
  veilig terugdraaien?” (Can I safely undo this?)* — the UI copy was cut
  accordingly.

## Roadmap

- **v1.5** — move photos between maps in-app; “Opruimhulp” (Cleanup helper;
  preview + administrator approval + batch copy → verify → remove with journal/undo,
  modelled on `photorg`); optional offline reverse geocoding (GeoNames) for
  place names; Windows Shell (`IShellItemImageFactory`) thumbnails for
  HEIC/RAW; autostart wiring on Windows; per-photo progress events during copy;
  administrator session token for PIN-protected commands.
- **v2** — deterministic question-tree helper and structured search; only then
  an optional LLM help-assistant (read-only index queries, metadata only, no
  file actions without the normal wizard + confirmation).

See `docs/PLAN.md` for the full product rationale, the alternatives scan
(Lap, AlbumCraft, Trove, PhotoStructure, digiKam, Immich/PhotoPrism…) and the
design notes.

## License

MIT (see `LICENSE`). No code was copied from GPL projects; the OSS projects in
the alternatives scan were used as references for behaviour and architecture.

## Screenshots (browser dev mode with the mock backend)

| | |
|---|---|
| ![Home](docs/screenshots/home.png) My photos — library-first home with card strip (208 photos incl. 2 videos, Load more) | ![Viewer with GPS info](docs/screenshots/viewer-info-gps.png) Viewer + Info (location from EXIF) |
| ![Card](docs/screenshots/wizard-card.png) Wizard — 242 photos on the card | ![Choose](docs/screenshots/wizard-choose.png) Wizard — virtualised pick grid |
| ![Map step](docs/screenshots/wizard-map.png) Do you want to put these photos in a map? | ![Existing map](docs/screenshots/wizard-map-existing.png) Choose an existing map |
| ![Locations](docs/screenshots/settings-locaties.png) Settings — Locations (3 steps) | ![Locations done](docs/screenshots/settings-locaties-after.png) Locations saved and counted |
| ![Video](docs/screenshots/viewer-video.png) Viewer — playing a video | ![Questions](docs/screenshots/settings-questions.png) Settings — questions from users |
| ![Log](docs/screenshots/settings-log.png) Settings — log | ![Help](docs/screenshots/help-question.png) Help — question + email |
| ![Source picker](docs/screenshots/wizard-source.png) Choose the source (per import) | ![Confirm](docs/screenshots/wizard-confirm.png) Just checking |
| ![Done](docs/screenshots/wizard-done.png) Done | ![Drives](docs/screenshots/drives.png) Drives |
| ![Updates](docs/screenshots/settings-updates.png) Settings — Updates (version, Check for updates, Install update) | ![Dutch UI](docs/screenshots/wizard-source-nl.png) Dutch UI preview (`?lang=nl`) — wizard source picker |


## Downloading & updates

### For users: download, install, stay up to date

- **Download page:** <https://github.com/wouter0102/Kiekbuddy/releases/latest> —
  download `Kiekbuddy_<version>_x64-setup.exe` and run it (per-user NSIS
  installer, English + Dutch, no admin required). Because the installer is
  unsigned, SmartScreen may warn: **More info → Run anyway**.
- **Updates in the app:** **Settings → General → Updates** shows the current
  version and a **Check for updates** button. If a newer release exists it
  offers **Install update**: the signed installer is downloaded, verified
  against the public key baked into the app, installed in place (per-user) and
  Kiekbuddy restarts. The library, maps, settings, questions and log in
  `%LOCALAPPDATA%\Kiekbuddy` are untouched.
- The app reads
  `https://github.com/wouter0102/Kiekbuddy/releases/latest/download/latest.json`
  (written by the release workflow; points at the installer + `.sig` on the
  latest GitHub Release).

### How it is wired

- `crates/kiekbuddy-desktop`: `tauri-plugin-updater` + commands `app_version`,
  `check_update`, `install_update`; `tauri.conf.json` holds
  `bundle.createUpdaterArtifacts: true`, the updater `pubkey`, the endpoint
  above and `windows.installMode: "passive"`; capability `updater:default`.
- `.github/workflows/release.yml` (tags `v*`): runs tests, builds the UI and the
  NSIS installer **signed** with `TAURI_SIGNING_PRIVATE_KEY` +
  `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`, writes `latest.json`, and publishes a
  GitHub Release with three assets: the installer, `…-setup.exe.sig` and
  `latest.json`. It refuses to release when the tag does not match the version
  in `tauri.conf.json` or when the signature is missing.
- `.github/workflows/ci.yml`: Linux tests/fmt, UI type-check/build, and a
  Windows Tauri compile check (`--no-bundle`, no signing key needed).
- **Signing keys** (do not lose these — losing the private key means no more
  updates for installed apps): stored outside the repo at
  `~/.tauri/kiekbuddy.key` (+ `kiekbuddy.key.password`) and as GitHub Actions
  secrets `TAURI_SIGNING_PRIVATE_KEY` / `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`.
  Back both up somewhere safe.

### Publishing a new version

1. Bump the version in `Cargo.toml` (`[workspace.package] version`) and
   `crates/kiekbuddy-desktop/tauri.conf.json` (and optionally
   `ui/package.json`); commit and push to `main`.
2. Tag and push the tag:
   ```bash
   git tag v0.1.1 && git push origin v0.1.1
   ```
3. The **Windows release** workflow builds the signed installer + `latest.json`
   and creates the GitHub Release. Installed apps find it on the next
   **Check for updates** click.

## Videos

- Videos (mp4/m4v/mov/3gp etc.) now belong in the library and on the map:
  indexing, card scan, wizard (take/copy), maps and the photo viewer support
  them.
- **Date**: for MP4/MOV/3GP the `moov/mvhd` creation time is read from the file
  (no guessing from file dates); other video formats or videos without a
  readable time go to **Onbekende datum** (Unknown date).
- **Thumbnails**: the `image` crate cannot decode video → tiles show a calm
  ▶-placeholder with a “Video” badge (no crash). On Windows the Shell thumbnailer
  (`IShellItemImageFactory`) can later provide real frames.
- **Playback**: the viewer uses a native `<video controls>` element; the original
  bytes arrive as a blob URL via the existing `photo_image(..., "original")`
  command. Offline drive → “Sluit schijf X aan om deze video te bekijken.”
  (“Connect drive X to view this video.”) In the slideshow video does not play
  (only the image/placeholder); zoom buttons are hidden for video.
- Note: large videos are sent over IPC via base64; for very large files a
  streaming custom protocol (or `convertFileSrc`) is the next optimisation.

## Date headers in the library

Photos and videos are ordered by date (newest first, unknown date last) and get
month headers such as **“Juli 2026”** (“July 2026”) with the item count, just
like browsing through date folders.
