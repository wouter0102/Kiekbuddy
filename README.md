# Kiekbuddy

A calm Windows and Linux app (English and Dutch) for anyone who wants to keep their
photos safe without fighting File Explorer: **SD-card ingest with clear steps,
a read-only photo library across the PC and external drives, and a photo
viewer** — built around one promise: nothing is overwritten, nothing is erased
from the card, nothing is guessed, and everything can be undone.

The interface is deliberately low-text and one-decision-at-a-time, so it works
for a broad audience — including people who benefit from calm screens and clear
steps. Settings are protected by an optional PIN for the **beheerder**
(administrator); questions written down in Help are kept locally for that
person to read later.

[Download latest release](https://github.com/wouter0102/Kiekbuddy/releases/latest) ·
[Contributing](CONTRIBUTING.md) · [Accessibility](docs/ACCESSIBILITY.md) ·
[Code signing policy](#code-signing-policy) · [Privacy](PRIVACY.md) ·
[SignPath setup](docs/SIGNPATH.md)

> Status: **early beta (v0.1.x) — working core + desktop shell + UI; releases for Windows and Linux.**
> The Rust core and the Svelte UI are covered by automated tests and were
> exercised end-to-end in a real browser against the mock backend on Linux.
> The release workflow builds a per-user Windows NSIS installer and Linux
> packages (`.rpm`, `.deb`, AppImage) on GitHub Actions. Windows installer
> Authenticode signing is set up via SignPath Foundation (free OSS signing);
> Tauri updater signatures (`.sig` / `latest.json`) are always generated.
> Real-hardware behaviour (Windows volume discovery/safe eject/WebView2, Linux
> drives and `udisks` eject on Fedora) still needs verification on real
> machines — see `docs/INSTALL_WINDOWS.md` and `docs/INSTALL_LINUX.md`.

## Code signing policy

Free code signing provided by SignPath.io, certificate by SignPath Foundation.

Windows release installers are Authenticode-signed by SignPath Foundation once
the project is onboarded. Each release has two SignPath approvals: the app
executable (`Kiekbuddy.exe`) and then the NSIS installer built around it.
Tauri's updater signature (`latest.json` + `.sig`) is generated over the final
signed installer and is separate from Windows Authenticode.

- **Committers and reviewers:** [repository owner (@wouter0102)](https://github.com/wouter0102)
- **Approvers:** [repository owner (@wouter0102)](https://github.com/wouter0102)
- **Privacy policy:** [PRIVACY.md](PRIVACY.md)
- **SignPath setup and release flow:** [docs/SIGNPATH.md](docs/SIGNPATH.md)
- **Code of conduct:** [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md)
- Maintainers use multi-factor authentication for GitHub and SignPath.

The signing configuration lives in
[`.github/workflows/release.yml`](.github/workflows/release.yml) and
[`signing/signpath/`](signing/signpath/).

---

## What it does

The UI is **English by default** and can be switched to Dutch in Settings. The
labels below are the English UI labels with the Dutch label in parentheses on
first use.

| Place | What happens |
|---|---|
| **My photos** (*Mijn foto's*; home) | The home screen is the library itself: title + count, search, date/drive filters and the gallery of all indexed photos **ordered by date with month headers** (“July 2026” / “Juli 2026”). **Find by date** (*Zoeken op datum*) opens a calm inline date picker: choose a year, then a month with photo counts, then optionally a specific day with its photo count (or **Whole month** / Done for the entire month); the date button, viewer context and filters show the chosen date (with an easy return to All dates). **Browse folders** (*Bladeren door mappen*) is a secondary view for people who organize photos in folders on their drive: choose a drive (offline drives stay browsable from the index, with cached previews), open one folder level at a time with photo counts, follow a clickable breadcrumb or “Up one level”, and see the photos stored directly in that folder; “Back to dates” returns to the previous date view and scroll position. Large collections load automatically while scrolling (infinite scroll, 200 photos per page); there is no Load more button. Videos are included (▶ Video badge; the viewer plays them in a native player, and offers “Open in another app” for unsupported codecs such as HEVC/ProRes .mov). Offline drives are shown honestly (“On Schijf C” / “Staat op Schijf C”); photos with GPS get a small 📍. When a card is connected a compact strip appears above the library: “There is a card in: …” → **Save photos** (*Foto's bewaren*) / **Not now** (*Niet nu*); a card inserted while the app is running opens the wizard by itself. |
| **Photo viewer** | Click a photo to view it full-window: previous/next arrows on the sides (no duplicate buttons at the bottom), a counter, **Info**, **Slideshow** (*Dia*), **Big** (*Groot*), zoom/pan, and a close button top-right. The viewer context is the **whole filtered library (up to 2000 photos)**, not just the page loaded in the grid. The Info panel shows file name/path, format (e.g. RAW · CR2, JPEG, HEIC, MP4), size, preview status, date, drive, and **location when the photo has GPS** (coordinates + “View on the map” / “Bekijk op de kaart”; otherwise “No location” / “Geen locatie”). A close button sits top-right. Offline drives keep showing the cached preview with a short badge. **Delete** asks first, moves the photo to the computer's Trash / Recycle Bin and offers **Undo**. There are no edit or move buttons. |
| **Delete unwanted photos** | From **Free up space** or **Choose photos to delete** in My photos: choose single photos, a whole day or everything shown. The question shows how many, and how many have no other copy. Where the drive has no Trash (a memory card on Windows), it says the photos are gone for good before anything happens. Deleting can be stopped, and undone when it went to the Trash. |
| **Get photos off the card** (*Foto's van de kaart halen*; ingest wizard) | Starts Lightroom-style with **“Where are the new photos?”** (*Waar staan de nieuwe foto's?*): the connected cards and drives for *this* import (assigned ingest drive first with a badge, then cards, removable drives, other drives; the destination drive is skipped). Depends on what is plugged in right now — drive letters don’t matter, and “Choose another drive” (*Andere schijf kiezen*) goes back to the picker at any time. After picking: *“There are 242 photos on the card.”* (photos + videos), the **destination drive** is chosen right there (the default from Settings is preselected when set; otherwise the only connected drive or a clear choice) → pick photos in a **virtualised grid** (hundreds/thousands stay smooth) → *“Just checking”* (*Even controleren*) (one sentence + “To” / “Naar” + “Your card stays as it is” / “Je kaart blijft zoals hij is”) → one plain duplicate question per conflict (*Skip · Save anyway* = *Overslaan · Toch bewaren*) → verified copy with **live progress** (*“12 of 240 done”*, polled from the journal) → *“Done!”* with **Safely eject card** (*Kaart veilig eruit halen*) and **Undo** (*Ongedaan maken*). Interrupted (card pulled, drive missing/full, failed copy) → pauses and resumes safely. |
| **Drives** (*Schijven*) | Which drives/cards exist, online or not, free space, the drive plan (which years live on which drive, with sticker text like `A · 2024`). |
| **Done today** (*Vandaag gedaan*, inside Settings) | A plain-language receipt of what Kiekbuddy did (ingested, undone, indexed, ejected, question written/handled), shown as a card in Settings next to the technical Log instead of a main-menu item. |
| **Help** (*Hulp*) | One-sentence answers to seven questions with deterministic search, **“Do you have a question?”** (*Heb je een vraag?*) (writes the question down for the administrator — no immediate answer needed); after saving, an **“E-mail this question to …”** (*Mail deze vraag naar …*) button opens the mail app with the question pre-filled for the administrator (when an e-mail address is set), so a question can actually reach them. The administrator’s name and **e-mail** contact (no phone number; “Email …” / “Mail …” opens the mail app), and a persistent **“I don't know”** (*Ik weet het niet*) chip on every screen. |
| **Settings** (*Instellingen*; PIN) | Administrator settings behind an optional Argon2id-hashed PIN. The PIN card explains what the PIN does: it locks Settings so the client cannot change locations, settings or updates and cannot read or clear questions — a gate on the settings, not encryption (photos stay viewable). The PIN gate is a single password input field (type digits on the keyboard, Enter unlocks) with an “n digits entered” counter under it (PINs can be 4–8 digits) — no on-screen number pad. **General** (*Algemeen*) includes the **Taal / Language** setting: switch the UI between English (default, `en`) and Dutch (`nl`); the choice applies immediately and is saved with the next save of General or Locations (`language: "en" | "nl"`). **Locations** (*Locaties*) is the simple three-step setup: 1) tick the drives that hold your photos and choose per drive **Whole drive** or **Only chosen folders** — the folders are picked in a **file-browser-style tree** (lazy-loaded subfolders, checkboxes; selecting a parent folder includes its subfolders; nested paths like `Foto's/2024` are stored), 2) optionally pick a **default destination drive** for new photos (you can also choose a drive per import in the wizard), 3) **“Which drive do you usually use to transfer photos?”** (*Welke schijf gebruik je meestal om over te zetten?*) selects the **ingest drive** you usually use to hand over new photos (or automatic: a card with DCIM). The ingest drive is stored by its **volume identity (GUID), never by drive letter** — a new portable drive that shifts letters changes nothing. One button — **“Save locations and count photos”** (*Locaties bewaren en foto's tellen*) — saves, sets autostart and indexes the ticked connected drives one by one, with a live list showing **drive name, scope (whole drive / N chosen folders), progress (“Counting photos… 320 found”) and result (“Done: 3.204 photos found”)**. Also: **Questions from users** (*Vragen van gebruikers*; open questions, “Handled” / “Afgehandeld” updates the list immediately and shows inline errors if it fails, nav badge; questions live on this PC only and can be e-mailed from Help), the administrator’s name + **e-mail** for Help, slideshow timing, filmstrip, rescan per drive, PIN change, and **Log** (*Logboek*; last 200 lines + path). The year→drive plan from the inventory JSON still exists in the core (`kiekbuddy-core::planner`) as an advanced/legacy option but is no longer needed for setup. An **Updates** card shows the current version, checks GitHub Releases for a newer signed installer and installs it in place (library and settings untouched). |

### Performance (measured on Linux, 275 mostly-PNG screenshots)

| Operation | Result |
|---|---|
| Cold index scan (275 files) | ~313 ms (~1.1 ms/photo); warm rescan 2 ms |
| Library page of 200 photos | ~1.8 ms; viewer context (275 IDs) ~1.7 ms |
| Cold 320 px thumbnail / cache hit | ~12 ms / ~0.03 ms |
| Cold 1600 px preview / cache hit | ~55 ms / ~0.05 ms |

A 2,000-photo holiday import stays responsive because:
- **Index scans and ingest/undo jobs run on their own SQLite WAL connection
  and never hold the service lock**, so browsing, thumbnails, previews and
  drive polling stay usable while a large card/HDD is indexed or while 2,000
  photos are being copied (with per-item writes to the journal and photo index).
  The index scan commits in short batches (≤100 files / 200 ms) so it never
  holds SQLite's write lock for the whole scan; a card inserted while counting
  is still detected and persisted. Large libraries (e.g. a 5 TB drive with
  13,000+ images) are indexed **gently**: a short 8 ms pause after each
  new/updated photo lets clicks, thumbnails and other disk reads get a turn
  (override with `KIEKBUDDY_SCAN_YIELD_MS=0` or another value), progress events
  are throttled to ~4/s, and the 2-second drive poll no longer rebuilds the
  whole library overview unless the set of drives/cards actually changed. Ingest progress now polls a lightweight
  `job_progress` count query instead of loading every job item every 600 ms.
  The size+mtime fast path skips unchanged files on later scans (DB ~1 KB/photo).
- **Image decoding is lazy and bounded**: the webview only asks for tiles near
  the viewport (`IntersectionObserver`), JPEGs use scaled-IDCT decoding, RAW
  files use their embedded JPEG preview, thumbnails and viewer previews have
  separate capped worker pools (previews never queue behind a grid of thumbs),
  and the viewer preloads the next/previous photo.
- **Cache housekeeping is cheap**: the 3 GB thumbnail/preview cache is tracked
  in memory, pruned to 85 % on a background thread only when the cap is
  actually exceeded, and disposable card thumbnails are evicted first.
- **Idle polling is quiet**: the 2-second drive check only writes/logs when a
  drive or its free space actually changed, instead of writing and logging on
  every poll.
- **Drive/card names:** Windows volume labels are used when present; empty or placeholder labels (`.` / `..`) fall back to the name Windows Explorer shows for the volume (device/card name) and finally to “Drive G” / “Schijf G”. Custom worker names always win.
- **Counting photos stays visible everywhere:** the scan queue and progress
  live in an app-wide state (fed by `scan-progress` events), so going to **My
  photos** shows a calm “Counting photos — …” strip, and reopening **Settings**
  shows the same per-drive list (waiting / counting / done / failed) instead of
  an empty screen. All connected drives — including external USB hard drives
  that Windows calls “removable” and that contain a `DCIM` backup folder — appear
  as normal drives in Locations (index folders, destination, transfer drive),
  Drives and the wizard. Windows' removable-media flag is not used to label,
  rank or exclude drives; only a drive with a `DCIM` folder that is **not**
  configured as a library/destination drive is treated as a camera card.
- **The library grid is windowed (virtualised)**: only the month headers and
  rows near the viewport are mounted (typically 13–20 DOM tiles regardless of
  library size) inside a positioned spacer, so scrolling never accumulates
  thousands of `<img>` tiles; the mounted rows use IntersectionObserver-backed
  lazy thumbnails. Appending a page extends the month/row layout incrementally
  (`O(new items)`, not `O(library)`), and column count/row height recompute on
  resize. Filters, date headers, infinite scroll and viewer scroll restoration
  keep working.

These numbers are linear projections at this size; validating on a real
2,000-photo 12–24 MP camera JPG/RAW library on an external HDD is the next
benchmark step.

**2,000-photo ingest:** copy speed is bounded by SD/HDD throughput (each file
is streamed to a temp file, fsynced, re-read for hash verification, then
journalled with EXIF + partial hash and a photo row); the UI stays responsive
throughout. **100k-photo catalogue:** the SQLite queries stay small (~100 MB
database, indexed date filters, page of 200 still milliseconds), warm rescans
are ~1 s, the 3 GB cache caps disk use, and the windowed library grid keeps the
DOM to a few dozen tiles with incremental page appends. Remaining scaling work
for 100k: replace deep `OFFSET` pagination with a keyset cursor (rows are still
kept in the in-memory loaded array), and run a real 100k/50k benchmark on target
hardware. The viewer context stays capped at 2,000 filtered photos by design.

### The rules the core enforces (not just the UI)

- **Physical folders only — no confusing virtual maps.**
  Photos live at `Schijf\Foto's\<YYYY>\<YYYY-MM>\<original name>`; photos
  without a reliable date go to `Foto's\Onbekende datum` (Unknown date).
  “Mappen” means **folders on disk** everywhere in the UI: the library browses
  by date, and **Browse folders** (*Bladeren door mappen*) follows the real
  folders on the drive. The earlier virtual map/album buttons and the wizard
  map step were removed after usability feedback; existing `albums` /
  `album_photos` rows are kept untouched in the database for reversibility,
  but nothing in the UI creates or shows them.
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
  + hash) → rename without replacing → commit journal + photo row.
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
- **Linux drives (Fedora and other desktops).** Mounted block-device filesystems
  come from `/proc/self/mounts`; pseudo filesystems (proc, sysfs, tmpfs,
  overlay, squashfs, …), snap/loop mounts, `/boot` partitions, container mounts
  and network shares are skipped (with the reason logged). Identity is the
  filesystem **UUID** from `/dev/disk/by-uuid` — never the mount point — with a
  subvolume/mount suffix when one filesystem is mounted several times (e.g.
  btrfs `root` + `/home`). Labels come from `/dev/disk/by-label` (fallback:
  mount folder name). Removable USB drives / SD cards are detected through
  `/sys/class/block/<dev>/…/removable`; cards are volumes with a `DCIM`
  folder. Safe eject runs `udisksctl unmount` and then a best-effort
  `udisksctl power-off` on the parent disk (the same thing the file manager
  does; no root needed; `udisks2` must be installed).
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
- **Fast (re)scans.** Indexing runs in one transaction with `WAL` +
  `synchronous=NORMAL` and cached prepared statements; files whose size and
  mtime are unchanged since the last scan only get their `last_seen_at`/`missing`
  flag touched — no EXIF parsing or hashing for unchanged photos, so rescanning
  an already-indexed drive is near-instant. New/changed files are read once for
  EXIF date/GPS and the partial hash. The folder browser lists only the
  immediate subfolders on demand (no recursive counting while browsing).
- **Bounded caches.** Photo thumbnails/previews live in a disposable disk cache
  capped at 3 GB (LRU prune back to ~85 %, run every 64 new images); the UI
  keeps at most 400 decoded images in memory (LRU).
- **Autostart** writes/deletes `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Kiekbuddy`
  via `reg` (no admin) on Windows, and `~/.config/autostart/nl.kiekbuddy.desktop`
  (XDG autostart) on Linux, whenever the administrator saves settings; other
  systems are a no-op.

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
│  ├─ kiekbuddy-platform/   fake volumes/clock + image thumbnailer; Windows FFI (volumes, safe eject); Linux (mounts, sysfs, udisksctl)
│  └─ kiekbuddy-desktop/    Tauri 2 shell: async commands, single-instance, icons, config
├─ ui/                    Svelte 5 + TypeScript + Vite UI (also runs in a browser with a mock backend)
├─ scripts/inventory/     Kiekbuddy-Inventaris.ps1 (read-only PowerShell inventory, run first on the target PC)
├─ docs/PLAN.md           consolidated product + engineering plan, research and decisions
├─ docs/INSTALL_LINUX.md   Linux install + build notes (Fedora / rpm, AppImage, deb)
└─ .github/workflows/       ci.yml (tests + compile checks) and release.yml (Windows + Linux release)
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
# 1. Core + fake-platform tests (65 + 5 + 9 end-to-end)
cargo test

# 2. UI in a browser with the mock backend (full flows: gallery, viewer, ingest, undo, eject, PIN, questions, log…)
cd ui
npm install
npm run dev          # http://localhost:5173
```

The mock is scaled like the real thing: **208 library photos (incl. 2 videos)** across “Schijf
A/B/C” (C offline with cached previews; years 2019–2026) and an inserted
“SD-kaart” (SD card) with **240 photos** (one duplicate, one without a date), an
active drive plan, a duplicate conflict and the same 200-per-page **Load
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
- **Linux (Fedora, real shell):** install the Tauri build dependencies once
  (see `docs/INSTALL_LINUX.md`), then
  `cd ui && npm run build && cd ../crates/kiekbuddy-desktop && npx @tauri-apps/cli@^2 build --bundles rpm,appimage`
  (or `... dev` for development, or `--bundles deb,rpm,appimage` on Debian/Ubuntu).
  On Linux the shell uses real drives (`/proc/self/mounts` + UUID + udisks);
  set `KIEKBUDDY_FAKE_VOLUMES=<registry.json>` to use fake volumes instead.
  The CI workflow builds this on `ubuntu-22.04` and attaches the packages to the Release.

### Fake a card and drive for local testing (Linux laptop)

`scripts/dev/make_fake_volumes.py` creates a directory-backed fake SD card
(`DCIM/100CANON`, 24 photos with EXIF dates) and a fake Seagate photo drive
(`Foto's/2026/...`) plus a `volumes.json` registry:

```bash
python3 scripts/dev/make_fake_volumes.py /tmp/kiekbuddy-dev
XDG_DATA_HOME=/tmp/kiekbuddy-dev/data \
XDG_CACHE_HOME=/tmp/kiekbuddy-dev/cache \
KIEKBUDDY_FAKE_VOLUMES=/tmp/kiekbuddy-dev/volumes.json \
  ~/.local/bin/Kiekbuddy.AppImage
```

The app sees both fake volumes through the real Rust backend (search, scan,
ingest wizard, verified copy into the fake HDD, undo, eject). Rename the card
folder to simulate unplugging/replugging:
`mv /tmp/kiekbuddy-dev/card /tmp/kiekbuddy-dev/card.off` and back. Because
`XDG_DATA_HOME`/`XDG_CACHE_HOME` point inside `/tmp`, the real Kiekbuddy
library stays untouched. For UI-only flows the browser mock (`cd ui && npm run
dev`, 208 library photos + 240-photo fake card) also works without building the
Rust shell.

### First step on the target PC

The normal setup is **Settings → Locations** (see the table above). The legacy
inventory route still exists in the core: run
`scripts/inventory/Kiekbuddy-Inventaris.ps1` (read-only, PowerShell 5.1, no
admin) with all external drives attached, paste the resulting JSON into a plan
proposal, bind the slots to volumes, approve it, then rescan the drives to build
the index.

---

## Verified flows (automated)

**Rust (`cargo test`)** — 79 tests:

- planner: headroom rule, contiguous whole-year packing, overflow, unknown-date
  placement (most room, ties → later drive), labels; inventory → plan proposal;
- EXIF date extraction from generated JPEG fixtures (invalid/out-of-range
  rejected), GPS extraction (N/S/E/W hemispheres, `(0,0)` discarded, invalid
  rejected) and coordinate formatting;
- path safety: traversal attempts (`..`, absolute paths, drive prefixes) rejected;
- folder browser (`browse_folders`): nested folder listing, symlink/traversal rejection;
- rescanning skips unchanged files (EXIF/hash not re-read);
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

- home with 208 photos → scroll → infinite scroll loads all 208 → **Find by date** year/month picker → near-duplicate map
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

Not yet covered by automated tests: real-hardware behaviour (Windows and Linux
volume detection, safe eject, installers on real machines, WebView rendering),
HEIC/HEIF thumbnails (not decoded yet: they show a format placeholder while
ingest still works and the Info panel explains why; planned: Windows Shell
thumbnailer), and a 10k+ library on real hardware. Camera RAW files (CR2, CR3,
NEF, ARW, DNG, …) are supported through the JPEG preview embedded in the file;
RAW files without a readable embedded preview show a placeholder and the Info
panel shows the format and preview status.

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

- **v1.5** — optional explicit Albums grouping (only with “Add to album” from the library) if users ask for it; “Opruimhulp” (Cleanup helper;
  preview + administrator approval + batch copy → verify → remove with journal/undo,
  modelled on `photorg`); optional offline reverse geocoding (GeoNames) for
  place names; Windows Shell (`IShellItemImageFactory`) thumbnails for
  HEIC; autostart wiring on Windows; per-photo progress events during copy;
  administrator session token for PIN-protected commands.
- **v2** — deterministic question-tree helper and structured search; only then
  an optional LLM help-assistant (read-only index queries, metadata only, no
  file actions without the normal wizard + confirmation).

See `docs/PLAN.md` for the full product rationale, the alternatives scan
(Lap, AlbumCraft, Trove, PhotoStructure, digiKam, Immich/PhotoPrism…) and the
design notes.

## Accessibility

Kiekbuddy targets **WCAG 2.2 AA** (plus EN 301 549 for desktop apps). An
automated axe-core audit of the main flows reports 0 WCAG A/AA violations, and
keyboard dialog focus management, contrast, reduced motion, live regions and
both languages are implemented. Formal certification and screen-reader testing
are still pending; see [`docs/ACCESSIBILITY.md`](docs/ACCESSIBILITY.md) for the
current status, implemented measures and known limitations (including video
captions and zoom/reflow testing).

## License

MIT (see `LICENSE`). No code was copied from GPL projects; the OSS projects in
the alternatives scan were used as references for behaviour and architecture.

## Screenshots (browser dev mode with the mock backend)

| | |
|---|---|
| ![Home](docs/screenshots/home.png) My photos — library-first home with date/folder browsing and card strip | ![Find by date](docs/screenshots/library-date-picker.png) Find by date — year, month and optional specific day with photo counts |
| ![Folders](docs/screenshots/library-folders.png) Browse folders — indexed drives with cached previews when offline | ![Folder photos](docs/screenshots/library-folder-photos.png) Browse folders — breadcrumb, counts and photos in a folder |
| ![Viewer with GPS info](docs/screenshots/viewer-info-gps.png) Viewer + Info (format, size, preview status, location from EXIF) | ![Video](docs/screenshots/viewer-video.png) Viewer — playing a video |
| ![Card](docs/screenshots/wizard-card.png) Wizard — 242 photos on the card | ![Choose](docs/screenshots/wizard-choose.png) Wizard — virtualised pick grid |
| ![Locations](docs/screenshots/settings-locaties.png) Settings — Locations (3 steps; whole drive or chosen folders) | ![Folder browser](docs/screenshots/settings-locations-tree.png) Settings — folder browser tree (Foto's › 2024) |
| ![Locations done](docs/screenshots/settings-locaties-after.png) Locations saved and counted with scope + progress | |
| ![Questions](docs/screenshots/settings-questions.png) Settings — questions from users | ![Log](docs/screenshots/settings-log.png) Settings — log |
| ![Help](docs/screenshots/help-question.png) Help — question + email | ![Updates](docs/screenshots/settings-updates.png) Settings — Updates |
| ![Source picker](docs/screenshots/wizard-source.png) Choose the source (per import) | ![Confirm](docs/screenshots/wizard-confirm.png) Just checking |
| ![Done](docs/screenshots/wizard-done.png) Done | ![Drives](docs/screenshots/drives.png) Drives |
| ![Dutch UI](docs/screenshots/wizard-source-nl.png) Dutch UI preview (`?lang=nl`) — wizard source picker | |


## Downloading & updates

### For users: download, install, stay up to date

- **Download page:** <https://github.com/wouter0102/Kiekbuddy/releases/latest>
  - **Windows:** `Kiekbuddy_<version>_x64-setup.exe` — per-user NSIS installer,
    English + Dutch, no admin required. Signed via SignPath Foundation once
    onboarding is complete; until then SmartScreen may warn:
    **More info → Run anyway**.
  - **Fedora / Linux:** `Kiekbuddy-<version>-1.x86_64.rpm`
    (`sudo dnf install ./Kiekbuddy-<version>-1.x86_64.rpm`), or the
    `Kiekbuddy_<version>_amd64.AppImage` (`chmod +x` and run it; needs FUSE or
    `--appimage-extract-and-run` on Fedora). A `.deb` is published too.
- **Code signing:** releases are signed via SignPath Foundation where configured
  (see [Code signing policy](#code-signing-policy)); SmartScreen reputation may
  still take time to build for new releases.
- **Updates in the app:** Kiekbuddy checks for updates automatically 6 seconds
  after it starts and then every 6 hours while it stays open. When a newer
  release exists, a calm strip at the top of the window offers **Install
  update** (or **Later**); nothing downloads or restarts until you click it.
  **Settings → General → Updates** also shows the current version, the same
  offer and a **Check for updates** button. Updates install in place on
  Windows, Linux **AppImage**, **RPM** and **DEB**: the signed package is
  downloaded, verified against the public key baked into the app, installed
  and Kiekbuddy restarts. The AppImage replaces its user-owned file directly;
  RPM/DEB ask for an administrator password through the system polkit dialog
  (or `sudo` in a terminal). The library, settings, questions and log
  (`%LOCALAPPDATA%\Kiekbuddy` on Windows, `~/.local/share/Kiekbuddy` on Linux)
  are untouched.
- The app reads
  `https://github.com/wouter0102/Kiekbuddy/releases/latest/download/latest.json`
  (written by the release workflow; contains signed entries for
  `windows-x86_64` and `linux-x86_64`).

### How it is wired

- `crates/kiekbuddy-desktop`: `tauri-plugin-updater` + commands `app_version`,
  `check_update`, `install_update`; `tauri.conf.json` holds
  `bundle.createUpdaterArtifacts: true`, the updater `pubkey`, the endpoint
  above and `windows.installMode: "passive"`; capability `updater:default`.
- `.github/workflows/release.yml` (tags `v*`): a Windows job builds the NSIS
  installer and a Linux job builds deb/rpm/AppImage (`ubuntu-22.04`). Both sign
  updater artifacts with `TAURI_SIGNING_PRIVATE_KEY` +
  `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. When SignPath is configured (see
  [docs/SIGNPATH.md](docs/SIGNPATH.md)), the Windows job additionally:
  1. builds `Kiekbuddy.exe` unsigned and submits it to SignPath
     (`kiekbuddy-app-exe`), waits for manual approval, and verifies the
     Authenticode signature;
  2. puts the signed exe back, bundles the NSIS installer around it with
     `--no-binary-patching`, submits the installer to SignPath
     (`kiekbuddy-installer`), waits for manual approval, and verifies it;
  3. runs `tauri signer sign --app-version <version>` over the **signed**
     installer to produce the updater `.sig`.
  If SignPath is not configured yet, tag releases build an unsigned installer
  with a warning (unless `SIGNPATH_REQUIRED=true`). A publish job then runs
  `.github/scripts/prepare_release.py`, which checks the tag against
  `Cargo.toml` + `tauri.conf.json`, writes `latest.json` (Windows +
  `linux-x86_64` AppImage plus `linux-x86_64-appimage`, `linux-x86_64-rpm` and
  `linux-x86_64-deb` entries), `SHA256SUMS.txt` and release notes (including
  the code signing/privacy policy links), and creates the GitHub Release. The
  AppImage is repacked as a thin build using system WebKitGTK 4.1/GTK 3 (see
  `make_thin_appimage.sh`) and all three Linux updater artifacts are signed.
  It refuses to release when the tag does not match the version or when a
  signature is missing.
- `.github/workflows/ci.yml`: Linux tests/fmt, UI type-check/build, plus Tauri
  compile checks on Windows and Linux (`--no-bundle`, no signing key needed).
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
3. The **Windows + Linux release** workflow builds the Windows installer, Linux
   packages and `latest.json`, and creates the GitHub Release. When SignPath is
   configured, approve the two SignPath requests (app exe, then NSIS installer)
   in the SignPath dashboard; the workflow then signs the updater artifact and
   publishes. Installed apps (Windows, Linux AppImage, RPM and DEB) find it on
   the next **Check for updates** click.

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
