# Kiekbuddy — consolidated development plan

Status: agreed direction (December 2026). Dutch and English UI are supported
(English by default; informal "je" / "you"). English UI labels are used in
this document, with Dutch labels in parentheses.

## 1. Product in one paragraph

A calm Windows 11 desktop app for anyone with a large photo library (mostly
photos) spread over a PC and several external drives. It grew out of a project
for a user with autism and a mild intellectual disability, and is built as a
general-purpose app: the helper role is called **beheerder** (administrator) and
the interface is Dutch or English. The app (A) ingests SD cards through a
plain-language wizard with verified copies, duplicate questions and safe eject;
(B) indexes the existing library read-only and shows it as one gallery with
map/drive filters and honest offline-drive states; (C) offers calm help.
Physical layout follows **time** (immutable date paths + administrator-approved
year→drive plan); **subject is virtual** (maps in the app move zero files).
Success = fewer questions are needed.

Non-negotiables: never overwrite, never erase a card, never guess a date, never
reorganize without a preview + administrator approval, offline core,
PIN-protected administrator settings, no kiosk, one primary action per screen,
persistent "Ik weet het niet"
("I don't know").

## 2. Stack decision

| Layer | Choice |
|---|---|
| Core / data | **Rust** (edition 2021), pure library crates, no UI/OS dependencies |
| DB | SQLite via `rusqlite` (bundled), WAL, foreign keys, numbered migrations |
| Hashing | **BLAKE3** (quick hash: first 64 KiB + last 64 KiB + LE size; full hash lazily) |
| EXIF | `nom-exif` (JPEG, HEIC/HEIF, TIFF, common RAW); "date taken" only, unknown → bucket |
| Images | `image` for JPEG/PNG; HEIC/RAW thumbnails via Windows Shell (`IShellItemImageFactory`) with placeholder fallback |
| UI shell | **Tauri v2 + Svelte 5 + TypeScript + Vite** (HTML/CSS for calm, accessible big-tile screens + virtualised gallery) |
| Windows APIs | `windows` crate (volume GUID/serial, device events, eject, foreground, long-path manifest) |
| Packaging | `windows-latest` CI → NSIS installer + portable zip |
| Linux dev | core tests headless; Svelte UI in browser with fake platform + mock IPC; Tauri shell on Linux needs `webkit2gtk4.1-devel` (one dnf install) |

**Why Tauri (instead of GPUI):** GPUI would reuse an existing GPUI pipeline,
but Tauri + Svelte is the fastest route to a polished, keyboard- and
screen-reader-friendly wizard + virtualised gallery. Decision: take Tauri, because
the UI work is where GPUI costs most and the webview (WebView2) is built into
Windows 11. The Rust core is UI-agnostic: if the administrator prefers zero webview later,
the shell can be swapped for GPUI without touching `kiekbuddy-core` or the data.

## 3. Workspace layout

```text
Kiekbuddy/
  crates/
    kiekbuddy-core/        domain model, wizard state machine, planner, path rules,
                          duplicate classifier, copy/journal engine, indexer, help/search
                          (pure Rust; AppService facade)
    kiekbuddy-platform/    traits: VolumeSource, Ejector, Thumbnailer, Activator, Clock
                          windows/ impl (cfg windows) + fake/ impl (Linux, tests)
    kiekbuddy-desktop/     Tauri binary: commands/events, tray, autostart, single-instance,
                          thumb:// protocol, wiring AppService <-> Platform
  ui/                     Svelte 5 + TS screens, components, CSS design tokens, typed IPC
  scripts/inventory/      Kiekbuddy-Inventaris.ps1 + README (read-only inventory)
  fixtures/               EXIF JPEG/TIFF/HEIC/RAW samples, duplicate pairs, fake SD card tree
  docs/                   PLAN.md, DECISIONS.md
  .github/workflows/      core tests (Linux) + windows-latest build (NSIS + portable zip)
```

Key `kiekbuddy-core` items:
- `AppService` — single facade used by the shell (and by tests / a dev CLI).
- `Wizard::apply(event) -> Vec<WizardEffect>` — testable state machine; effects:
  `ScanCard`, `Preflight`, `StartCopy`, `Eject`, `Undo`, `OpenHelp`.
- `Planner::propose(inventory, drives) -> DrivePlan`; `dest_path(...)`;
  `collision_name(...)`; `parse_taken_at(...)`; `CopyEngine::start/resume/cancel`;
  `DuplicateDetector::classify`; `Indexer::scan`; `UndoService::undo`.

## 4. Data model (SQLite, `%LOCALAPPDATA%\Kiekbuddy\kiekbuddy.db`)

- `meta(key, value)` — schema version, instance id.
- `settings(key, value_json)` — administrator name/phone, autostart, index roots, flags.
  PIN: Argon2id hash + salt in its own row, never plaintext. (The phone field was
  later removed; contact is e-mail only.)
- `volumes(volume_id PK, serial, label, fs, capacity_bytes, last_letter,
  last_seen_at, connected)` — `volume_id` = normalized volume GUID
  (`\\?\Volume{GUID}\`); fallback serial+label+capacity flagged weak.
  Drive letters are display only.
- `drives(key PK CHECK(A-D), display_name, volume_id, physical_label, active)`
- `plans(id PK, created_at, approved_at, status draft|approved, active,
  unknown_drive_key, bindings_json)`
- `plan_years(plan_id, year_key PK, year NULL, drive_key, est_bytes)` —
  `year_key` is `"2026"` or `"unknown"`.
- `photos(id PK, volume_id, rel_path, rel_path_key, filename, ext, size_bytes,
  mtime_ns, taken_local, taken_year, taken_month, date_source, partial_hash,
  content_hash, thumb_key, thumb_state, missing, first_seen_at, last_seen_at)`
  UNIQUE(volume_id, rel_path_key); indices on (taken_year, taken_month),
  taken_local, size_bytes, partial_hash, content_hash, missing.
  Disconnected drives do NOT mark photos missing; only a connected scan does.
- `albums(id, name UNIQUE NOCASE, origin, created_at)`
- `album_photos(album_id, photo_id, added_at, PK(album_id, photo_id))` — virtual only.
- `jobs(id PK, kind ingest|reorganize|undo, state, source_volume_id, album_id,
  options_json, created_at, updated_at, finished_at, undone_by_job_id)`
- `job_items(id, job_id, seq, op copy|move|delete, source_volume_id, source_path,
  dest_volume_id, dest_path, size_bytes, hash, temp_path, state, decision,
  error_code, photo_id, UNIQUE(job_id, seq))` — the journal drives resume + undo.
- `events(id PK, job_id, event_type, payload_json, created_at)` — for "Vandaag
  gedaan" ("Today's activity").

Thumbnails: `%LOCALAPPDATA%\Kiekbuddy\thumbs\<2hex>\<key>_320.jpg` and `_1600.jpg`;
key = BLAKE3(volume_id, rel_path_key, size, mtime); lazy low-priority pool; LRU cap
3 GB; disposable; offline drives keep their cached thumbnails.

## 5. Core algorithms (rules)

**Physical layout (immutable):** `<drive root>\Foto's\<YYYY>\<YYYY-MM>\<original name>`.
No subject names in physical folders, no renames. Fallback for unknown dates:
`<drive>\Foto's\Onbekende datum\` ("Unknown date", administrator-chosen drive).

**Verified copy (per item):**
```
preflight: resolve year -> drive; require drives online; free space >= job + headroom
name: collision-free, append " (2)", " (3)" case-insensitively BEFORE ext; never overwrite
tmp = dest_dir/.kiekbuddy-part-<job>-<seq>
stream src -> tmp while hashing source (BLAKE3)
fsync tmp; re-read tmp fully; require equal size + hash
rename tmp -> final with no-replace semantics (re-collide if appeared)
commit item 'done' + photo row + album link in one transaction
```
Resume: `copying` without final → delete tmp, redo; final exists with matching
hash → adopt + commit; else pause. Card removed → job paused, completed files stay;
on reinsert of the same volume GUID: re-verify completed destination hashes, then
continue. Never erase the card.

**Duplicates:** group by size; partial BLAKE3 (first 64 KiB + last 64 KiB + LE
size); full BLAKE3 only on partial match. Same-batch duplicates use the same rule.
Exact hash equality only — no visual similarity in v1. One plain question per
conflict ("Deze foto staat al in je kast. Overslaan of toch bewaren?" / "This
photo is already in your cabinet. Skip or save anyway?"), default
Overslaan (Skip), "Geldt voor alle N" ("Applies to all N") only after the first
conflict. Because duplicates need an index, the headless read-only indexer ships
with v1A.

**Dates:** DateTimeOriginal → DateTimeDigitized → DateTime; valid calendar date
1970–2100, camera-local; else `taken_* = NULL`, `date_source = none`. Never use
mtime, filename or folder name as a guess.

**Year→drive planner:** inputs = per-year photo bytes from inventory, non-photo
used bytes per drive, capacity. `usable = capacity − max(10% capacity, 20 GiB) −
non_photo_used`. Years ascending, drives A→D; fill each drive with contiguous
whole years until the next would exceed usable. A year splits by month only if it
alone exceeds every usable drive; otherwise mark overflow for the administrator.
Unknown-date photos go to `unknown_drive_key`. Draft → administrator approves under PIN →
bindings stored against volume GUIDs and printed labels ("A · 2012–2017").
A year outside the plan or a full/offline drive pauses; never silently spills.
Plan edits never move files.

**Undo:** reverse completed items only when the destination still matches the
journal hash and was created by that job; delete, prune empty folders, remove
album links, mark job `undone`; resumable; source card untouched. v1: Recycle Bin
(`trash` crate) or hash-checked delete — decision: hash-checked delete of created
files (documented in UI as "ongedaan maken" / undo).

## 6. Wizard and screens

Main flow: `Idle → Scanning → CardDetected → Review → Choose → Album → Confirm →
Preflight → Conflict* → Copying → Done`. Interrupts: `AwaitDrive`, `PausedCard`,
`PausedFull`, `PausedError`, `Ejecting`, `EjectFailed`. Undo: `UndoConfirm →
Undoing → Undone`. Any state → `HelpOverlay`. A second card arriving during a job
is queued. "Niet nu" ("Not now") returns to Idle and leaves a reopen banner.

Screens (Dutch labels, with English gloss):

| Screen | Copy | Actions |
|---|---|---|
| Start / Mijn foto's ("My photos") | greeting + gallery + "Kaart ingestoken" ("Card inserted") banner when relevant | `Foto's van kaart halen` (Take photos off the card), `Mijn kiekbuddy` (My photo map), `Schijven` (Drives), `Hulp` (Help) |
| Kaart lezen… ("Reading card…") | "Even kijken wat er op de kaart staat…" ("Let's see what's on the card…") | — |
| Er is een kaart ingestoken ("A card is inserted") | "34 foto's gevonden." ("34 photos found.") + date range + samples | `Verder` (Continue), `Niet nu` (Not now) |
| Kies je foto's ("Choose your photos") | thumbnails, "12 van 34 gekozen" ("12 of 34 chosen") | `Alles` (All), `Zelf kiezen` (Choose yourself), `Terug` (Back), `Verder` (Continue) |
| Waar horen de foto's bij? ("Where do the photos belong?") | album tiles: Geen album (No album), existing, Nieuw album (New album) | `Terug` (Back), `Verder` (Continue) |
| Controleer ("Check") | "34 foto's gaan naar Foto-HDD 2 (2018–2021), album \"Vakantie 2024\"." ("34 photos go to Foto-HDD 2 (2018–2021), album \"Holiday 2024\".") | `Terug` (Back), `Kopiëren` (Copy) |
| Bezig met kopiëren ("Copying") | "Foto 12 van 34" ("Photo 12 of 34") | `Stoppen` (Stop; confirm) |
| Conflict | "Deze foto heb je al." ("You already have this photo.") | `Overslaan` (Skip; default), `Toch bewaren` (Save anyway) |
| Paused (card/drive/full/error) | calm explanation + what to do | `Opnieuw proberen` (Try again), `Hulp` (Help) |
| Klaar ("Done") | "34 foto's zijn veilig bewaard." ("34 photos have been saved safely.") | primary `Kaart veilig eruit halen` (Safely remove the card), secondary `Ongedaan maken` (Undo), tertiary `Klaar` (Done) |
| Na eject ("After eject") | "De kaart is veilig. Haal hem eruit." ("The card is safe. You can remove it.") | `Klaar` (Done) |
| Eject failed | "We konden de kaart niet veilig uitwerpen…" ("We couldn't safely eject the card…") | `Opnieuw proberen` (Try again), `Hulp` (Help) |
| Ongedaan maken? ("Undo?") | "De foto's op de kaart blijven staan." ("The photos on the card stay as they are.") | `Ja, ongedaan maken` (Yes, undo), `Nee` (No) |
| Mijn foto's ("My photos") | gallery filters `Maand` (Month), `Album`, `Schijf` (Drive); badge "Staat op schijf E" ("Lives on drive E"); offline action "Sluit schijf E aan" ("Connect drive E"); `Onbekende datum` (Unknown date) bucket | `Terug` (Back), lightbox `Sluiten` (Close) |
| Schijven ("Drives") | name, letter, count, free, connected, last seen | `Opnieuw kijken` (Check again) |
| Hulp ("Help") | administrator name + phone, fixed topics | footer `Ik weet het niet` ("I don't know") on every screen |
| Instellingen ("Settings") | PIN gate | `Schijfplan` (Drive plan), `Plan goedkeuren` (Approve plan), `Schijven koppelen` (Bind drives), `Labels`, `Contactpersoon` (Contact person), `Autostart`, `Mappen om te zoeken` (Folders to search), `Index opnieuw opbouwen` (Rebuild index), `Pincode wijzigen` (Change PIN) |

Design tokens: background `#F6F3EC`, surface `#FFFFFF`, ink `#1E2A32`, muted
`#5A6670`, border `#D8D4CA`, primary `#2F6F73` (hover `#265B5E`), focus `#1D4ED8`,
success `#2F6F4E`, warning `#9A5B13`, danger `#B42318`. Font Atkinson Hyperlegible
Next, fallback Segoe UI. Body 18/28, small 16/24, H1 30/38, H2 24/32. Spacing
4/8/12/16/24/32/48; radius 12 (cards 16); primary buttons 56 px high, secondary 48;
content max 1120 px; 150 ms motion + reduced-motion; visible focus ring; keyboard
paths; 200% scaling; no red alarms in normal flow; no auto-dismiss.

## 7. Windows integration (behind `kiekbuddy-platform` traits)

- **Arrival:** hidden message-only window thread with `RegisterDeviceNotificationW`
  (`DBT_DEVTYP_VOLUME`) + 2 s reconciliation poll via `GetLogicalDrives` /
  `GetDriveTypeW`. A new `DRIVE_REMOVABLE` volume with `DCIM\` opens the wizard;
  known plan drives only update connected state. Startup reconciliation shows a
  passive banner only.
- **Identity:** `GetVolumeNameForVolumeMountPointW` (GUID), `GetVolumeInformationW`
  (serial, label), `GetDiskFreeSpaceExW`.
- **Foreground:** `ShowWindow` + topmost toggle + `SetForegroundWindow`; fallback
  `FlashWindowEx` + tray notification "Kaart ingestoken — klik om te beginnen"
  ("Card inserted — click to start").
- **Eject:** SetupAPI device node → `CM_Request_Device_EjectW`; fallback lock +
  dismount + `IOCTL_STORAGE_EJECT_MEDIA`. Success reported only when volume is
  gone or eject call succeeds.
- **Single instance / autostart:** `tauri-plugin-single-instance` (focus existing
  window), `tauri-plugin-autostart` (HKCU Run; administrator enables; tray menu
  "Kiekbuddy openen / Afsluiten" = "Open / Quit Kiekbuddy").
- **Long paths / no-overwrite:** `longPathAware` manifest, `\\?\` I/O helper,
  `MoveFileExW` without replace.
- **Linux fakes:** `FakeVolumeSource` (temp-dir volumes A–D + card, arrival/removal
  events), `FakeEjector`, `FakeThumbnailer` (`image` crate for JPEG/PNG), debug-only
  dev panel to trigger insert/remove/eject. Fake volume ids in a registry file, not
  on the fake volume.

## 8. Testing

- **Unit (core):** BLAKE3 partial/full, collision naming, EXIF fixtures
  (JPEG/HEIC/RAW/TIFF, missing/invalid dates), planner packing/headroom/split/
  overflow, path builder, journal transitions, undo refusing modified files,
  migrations, help search, PIN.
- **Integration on Linux:** temp dirs + fake volumes; copy/verify/resume with
  injected failure at every phase; card removed mid-copy and reinsert; drive
  full/offline; duplicate skip/keep; undo; index read-only assertion; property tests
  for no-overwrite.
- **Windows CI (`windows-latest`):** `cargo test`, platform wrapper tests, Tauri
  build → NSIS + portable zip, launch smoke test.
- **Manual checklist with user:** install/autostart/tray; card → front;
  year-spanning card; duplicates; pull card mid-copy and reinsert; missing/full
  drive; eject then remove (test each card reader); undo; offline-drive badge;
  first-run index; PIN; keyboard-only + 125–200% scaling; wording review; pilot on
  a 100-photo subset before the full library.

## 9. Defaults and decisions log

| Topic | Decision |
|---|---|
| UI stack | Tauri v2 + Svelte 5 + TS (core UI-agnostic; GPUI possible later) |
| Drive identity | volume GUID primary; letter is display only |
| Duplicate hash | BLAKE3 size → partial (64 KiB head + tail + size) → full |
| Existing library | index in place read-only; no auto moves/renames |
| Drive plan | whole-year bands, 10% headroom (min 20 GiB), administrator approves, never silent spill |
| Unknown dates | "Onbekende datum" (Unknown date) bucket on administrator-chosen drive |
| New photos | land in chosen album or "Geen album" (No album); physical path from date + plan |
| Eject | `CM_Request_Device_EjectW` first, honest failure state |
| HEIC/RAW thumbnails | Windows Shell/WIC; placeholder when codec missing |
| Scale (100k+ photos) | background scan, batched transactions, resumable cursor, lazy thumbs |
| PIN | Argon2id, rate-limited; an administrator gate, not a security boundary |
| LLM | not in v1; deterministic search + question tree first; later read-only, metadata only |
| Autostart | off by default; administrator enables after user test |
| Reorganize ("Opruimhulp" / cleanup helper) | v1.5: proposal preview + administrator approval + batch copy→verify→remove + journal/undo |
| Subject organization | albums only (virtual); optional later event clustering from EXIF time/GPS proposes album names |
| App name | Kiekbuddy (open-source release; originally Fotokast/Fotomap) |

## 10. Build order (implementation steps)

1. **Inventory script** (`scripts/inventory/Kiekbuddy-Inventaris.ps1`) — done; run on user PC. *(1–2 days incl. test)*
2. **Scaffold workspace:** `kiekbuddy-core`, `kiekbuddy-platform`, `kiekbuddy-desktop` crates; Svelte/Vite `ui/`; Linux + Windows CI. *(0.5–1 day)*
3. **Core model + SQLite migrations/repositories**, settings, PIN, plan persistence. *(1–2 days)*
4. **Platform traits + Linux fakes + path helpers:** volume ids, `\\?\`, case-insensitive collisions, no-replace rename. *(1 day)*
5. **Hashing, duplicate detector, EXIF parser** with fixtures. *(1 day)*
6. **Verified copy engine + journal + resume + undo**, crash/fault-injection tests. *(2 days)*
7. **Planner + plan approval/labels** consuming inventory JSON, headroom/split tests. *(1 day)*
8. **Read-only indexer + volume registry** (headless for v1A); read-only integration tests. *(1–2 days)*
9. **Wizard state machine + AppService + Tauri commands/events + thumbnail service.** *(1–2 days)*
10. **Wizard UI (Svelte):** all Kijken/Kiezen/Album/Controle/Conflict/Paused/Klaar screens, tokens, keyboard/accessibility, fake dev mode. *(2–3 days)*
11. **Windows platform:** watcher, eject, foreground, tray/autostart/single-instance, WIC thumbnails, long paths; CI build + hardware test. *(2–3 days)*
12. **v1B surface:** Mijn foto's (My photos) gallery, Schijven, deterministic Hulp, first-run index UI; pilot on user PC, then full index. *(2–3 days)*

## 11. Design review notes

- **Domain / UX review** — undo safety, folder samples, per-file duplicate
  question in v1, index the existing library in place.
- **Systems review** — SQLite schema, planner headroom, honest undo limits,
  autostart default off, Windows Shell thumbnails.
- **Implementation review** — Tauri + Svelte, single `AppService`,
  `Wizard::apply -> effects`, full schema with
  `plans`/`plan_years`/`jobs`/`job_items`, verified-copy + journal commit flow,
  copy-before-delete undo, the initial 12 steps and the inventory-script spec.

---

## 12. Alternatives scan (online research, Dec 2026) — open source first

Question: can we adopt or adapt an existing (mainly open-source) app instead of building from scratch?

| Candidate | License | Stack | Strength for us | Gaps for our case | Verdict |
|---|---|---|---|---|---|
| **Lap** (julyx10/lap) — v0.4.2, ~4.9k★, active | GPL-3.0 | Rust + Tauri 2 + Vue, SQLite, kamadak-exif, image | Same stack we chose; **Dutch locale**; date-organized import (YYYY/YYYY-MM/YYYY-MM-DD) with duplicate-content skipping + progress/continue; library-wide duplicate cleanup; **offline albums stay visible with cached thumbnails**; 100k+ library; safe move/copy/delete; multi-folder libraries | Pro-photographer UI (culling, ratings, compare, maps, AI, editor, collage) — overwhelming for the user; no SD-card auto-detect/auto-forward; no safe eject; no year→drive plan; no PIN gate; no "Onbekende datum" (Unknown date) honesty (falls back to file mtime); no per-conflict duplicate question; ~137k lines to learn if forked | **Closest OSS base / reference.** Fork-and-add "Eenvoudige modus" (Simple mode) is possible but heavy; fresh build borrowing its patterns is cleaner |
| **AlbumCraft** (kbarni/AlbumCraft) — v1.4.0, 150★, active | MIT OR Apache-2.0 | Pure Rust + egui, Fluent i18n | Permissive license; "import from memory card" (grouped by time, existing left out, copied into new folder, never overwrite); folders as-is; fast on slow/external disks; undo moves; no Dutch | No nl locale; editor/sharing/Immich extras dominate; no card auto-detect/eject; egui custom UI | Good reference for import-by-time + permissive pieces; not a base |
| **Trove** (Gilouloum/Trove) — v1.0.0 Sep 2026, 2★ | GPL-3.0 | Electron (JS) | Zero-copy organizer, "Guided Sort" one-question-per-cluster, local AI, dedupe, HEIC/RAW | Very new, tiny community, single maintainer; Electron; no SD ingest/eject; full photo editor + AI bundled; no card auto-detect | Watch list only |
| **PhotoStructure** (proprietary) | EULA, LITE free / PLUS $5 mo or $42 yr | own | Closest product concept: multi-drive volume identity, in-place library, scheduled rescans, auto-organize into date folders + dedupe (PLUS), Windows | Not open source; no simple wizard/SD auto-flow/PIN/administrator plan; web UI | Not adaptable; useful as UX benchmark |
| **digiKam** v9.2 (Nov 2026) | GPL-2.0-or-later | C++/Qt | Mature; Windows card-reader import; collections across drives; date view; duplicate finder; local NL search | Huge power-user UI, jargon, menus — unusable as the user's calm app | Administrator-side power tool at most; not the user app |
| **Immich / PhotoPrism / LibrePhotos / Ente / Nextcloud Memories / Piwigo / PiGallery2** | AGPL/MIT/GPL | web + DB servers (Docker) | Great galleries/search | Server products for phone-first / NAS setups; 4–8 GB RAM, Docker, URLs, ML containers; not a single-user offline Windows app with 5 removable drives and a wizard | No |
| **Rapid Photo Downloader** | GPL-3.0 | Python/Qt | Excellent ingest/timeline/backup | Linux only (Windows via WSL); pro UI | No |
| **Czkawka / Krokiet** (v12.0.2, 36k★) | MIT core / GPL-3.0 frontend | Rust | Fast exact + similar image dedupe, BLAKE3, Recycle Bin | Cleanup utility only | Possible administrator-side tool; idea source |
| **photorg** | MIT | Rust CLI | Two-pass plan + dry run, journal/resume, copy default, dedupe-aware, date folders | CLI, 0★, new | Reference for Opruimhulp (cleanup helper) engine ideas |
| **ColdShelf** | MIT | Go single binary + local web UI | Offline drive catalog, stable drive IDs, snapshots, SHA-256 proof, printable QR labels | No photo thumbnails; utilitarian UI; not user-facing | Prior art / possible administrator tool |
| **Katalog / VVV / EOV FileOrganizer** | GPL-3.0 / GPL-2.0 / MIT | C++/Qt / Java / Windows | Generic disk catalogs across offline drives | Not photo-centric | No |
| **Accessible file managers** (FileDir, Disk Explorer, muCommander, Explorer++, Files) | MIT / GPL / freeware | various | Simpler lists, keyboard-first | Built for blind/keyboard users or still full file managers; no photo workflow, no ingest, no drive plan | No |

Also checked: accessible/easy photo apps for dementia/intellectual disability (Golden Moments, Tab'Lucioles, Soolund, TLC, CanPlan, Adapro, Accessibyte Studio, Crumbit) — none is an open-source Windows photo-library/ingest tool; they are reminiscence, easy-read or simplified-office products.

**Conclusion:** no open-source project is usable as-is for the user. None combines calm guided SD-card ingest, safe eject, stable multi-drive identity, an administrator-approved year→drive plan, and a PIN-gated administrator mode.

**Decision:**
1. Build **Kiekbuddy** fresh, on Rust + Tauri 2 + Svelte 5 + TS (same family as Lap's proven Rust + Tauri 2 + Vue stack). Keep `kiekbuddy-core` UI-agnostic and headless-testable on Linux.
2. Reuse open-source ideas/patterns (and MIT/Apache code where license allows): Lap's date-organized import + offline-album behavior + Tauri command layout; AlbumCraft's card-import flow; photorg's plan/journal/resume model; Czkawka's dedupe UI model (administrator-side). Do not copy GPL code into a permissively licensed project — if Lap code is copied, Kiekbuddy becomes GPL-3.0 (acceptable if the administrator is fine with GPL).
3. Re-evaluate "fork Lap + add an Eenvoudige modus" (Simple mode) if the fresh build of the ingest wizard + index takes longer than expected; the core design keeps that door open.
4. Optional administrator-side companions (free, OSS, no code cost): Lap or digiKam for deep cleanup, Czkawka/Krokiet for duplicate sweeps, ColdShelf for an offline drive catalogue.

---

## 13. Photo viewer (added Dec 2026) — Kiekbuddy as the everyday photo viewer

Why it matters: viewing is the most frequent, low-risk use of the app. It makes
Kiekbuddy the home base for photos (before/after ingest) and gives a quick,
visible win in testing. Viewer ships in **v1**, not v1.5. Build order becomes core+index → gallery +
viewer → ingest wizard → Windows integration.

### Entry points
- Any photo in **Mijn foto's** (My photos; grid, album, month, search results) → click/Enter opens the viewer.
- **Kijken** (View) in the ingest wizard (view card photos before/after choosing).
- **Vandaag gedaan** (Today's activity) and lightbox in gallery reuse the same viewer component.

### Layout
- Photo centred on a calm dark-neutral canvas (`#1B1D1F`, photos pop, less glare than white).
- Bottom bar: `‹ Vorige` (Previous, left) · `Terug naar overzicht` (Back to overview; centre, primary, 56 px) · `Volgende ›` (Next, right).
- Top bar: context line (`Album: Vakantie Frankrijk 2026 · 12 van 84` / "Album: Holiday France 2026 · 12 of 84"), `Diavoorstelling` (Slideshow), `Volledig scherm` (Full screen), `Info`.
- **Info panel** (toggle `i`, off by default): date (`14 juli 2026` / "14 July 2026"), album(s), and where the
  file lives (`Op schijf D · Foto-HDD 2` / "On drive D · Foto-HDD 2").
- Counter always visible: `12 van 84` ("12 of 84"). Optional thumbnail filmstrip is off by default
  (administrator setting can enable it).

### Behaviour
- Keyboard: `←`/`→` prev/next, `Esc` back to overview, `F` full screen, `Space` play/pause
  slideshow, `+`/`-`/scroll zoom, `0` reset, double-click toggles 1:1 zoom. Drag to pan
  when zoomed. Fit-to-window default. EXIF orientation respected.
- **No editing, deleting, moving, renaming or sharing in the viewer.** Viewing only; any
  organization happens in the library, never here. No destructive controls on screen.
- Ends of list: arrows disabled (predictable); slideshow loops within the current context
  by default (administrator setting).
- **Offline drive:** serve the cached 1600 px preview and show a gentle badge
  `Voorbeeld — schijf D is niet aangesloten` ("Preview — drive D is not connected") with `Sluit schijf D aan voor de volledige foto` ("Connect drive D for the full photo").
  If no preview is cached: calm placeholder with drive label and the same hint.
- **Diavoorstelling (slideshow):** full screen, 5 s per photo (administrator setting 3–10 s),
  simple cross-fade 400 ms (reduced-motion: instant), controls appear on mouse move and
  fade after 3 s, `Esc` exits, loops within the current album/month/drive context.
- Auto-hide cursor in full screen/slideshow. No auto-advance outside slideshow.
- Performance: instant from cached 1600 px preview; load original only for zoom / large
  displays; preload next/previous decoded images (small LRU of 3–5); virtualised grid.
- Accessibility: 56 px targets, visible focus ring, alt text (`Foto van 14 juli 2026` / "Photo from 14 July 2026"),
  reduced-motion, 125–200 % scaling, no red in normal flow.

### Core additions (kiekbuddy-core::viewer + commands)
- `viewer::open(photo_id, context_filter)` → ordered list of photo ids in the current context.
- `ViewerState { ids, index, zoom, pan, slideshow, fullscreen, info_open }`,
  `apply(event) -> Vec<ViewerEffect>` (`LoadPreview`, `LoadOriginal`, `PrefetchNeighbours`).
- Tauri commands: `viewer_context(photo_id, filter)`, `image_uri(photo_id, tier)`
  (`thumb` 320 / `preview` 1600 / `original`), `set_fullscreen`, slideshow settings in PIN settings.
- Thumbnail cache gains the `_1600.jpg` preview tier used by viewer + lightbox (same LRU cap 3 GB).
- `CachePolicy`: previews generated lazily when the drive is connected; existing previews keep
  working offline (never deleted when a drive is disconnected).

### Settings (PIN)
- Slideshow interval (default 5 s), loop on/off (default on), filmstrip on/off (default off),
  "start Diavoorstelling (slideshow) always from the beginning" not needed.


---

## 14. Implementation status addendum (v0.1, Dec 2026)

- **Name:** started as *Fotokast* (dropped because “kast” evoked “welke kast?”
  — "which cabinet?"), then *Fotomap*, and finally renamed to **Kiekbuddy** for
  the public release. UI word for albums is **map/mappen** (map/maps).
- **Built:** `kiekbuddy-core`, `kiekbuddy-platform` (fake + Windows FFI + image
  thumbnailer), `kiekbuddy-desktop` (Tauri 2 shell, async commands),
  `ui/` (Svelte 5: home/library with 200-per-page “Meer laden” (Load more), viewer with
  Info/GPS map link/slideshow/fullscreen/zoom, ingest wizard with virtualised
  pick grid, map step with three clear choices [nieuwe map / bestaande map /
  zonder map — new map / existing map / without a map] and date-based name suggestion, Schijven (Drives), Hulp (Help) with question
  capture + e-mail contact, Vandaag gedaan (Today's activity), PIN Settings with questions list,
  plan from inventory, rescan, log viewer). Local log file at
  `%LOCALAPPDATA%\Kiekbuddy\logs\kiekbuddy.log`.
- **Hardening after code review:** safe relative-path join for card
  commands, crash adoption of renamed verified files, failed copies pause
  instead of “done”, undo refuses when a destination drive is offline, free-space
  preflight, incomplete scans never mark photos missing, card-scan cache,
  batch duplicate full-hash only on collisions, unknown-date count fix, mailto
  support. Known limitation: administrator commands are not yet bound to a session
  token after PIN unlock.
- **Open:** first Windows build/CI run, real eject/volume detection on the
  user’s PC, HEIC/RAW thumbnails via Windows Shell, autostart wiring, v1.5
  Opruimhulp (cleanup helper) and in-app moves between maps, optional offline reverse geocoding,
  deterministic help search → optional LLM assistant.
