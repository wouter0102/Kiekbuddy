# Accessibility in Kiekbuddy

Kiekbuddy aims to be usable by older and non-technical people, including people
who rely on keyboard navigation, screen readers, zoom/magnification or reduced
motion. The target standard is **WCAG 2.2 Level AA** (and the equivalent
EN 301 549 criteria for desktop apps).

## Current status

**Kiekbuddy is not yet formally certified as WCAG compliant.** An automated
axe-core scan of the main flows reports **0 WCAG A/AA violations**, and the
keyboard/dialog behaviour has been checked manually, but a formal audit and
screen-reader testing on real Windows and Linux machines are still required.

Automated scan covered (mock backend, Chromium): library, date picker, folder
browser (drives, drive root, nested folder), photo viewer (image, info panel,
video), ingest wizard (source picker, card overview, photo picker), drives,
help, history and settings. See “Known limitations” below for items that an
automated scan cannot prove.

## What is in place

- **Language**: English (default) and Dutch everywhere; `<html lang>` follows the
  active language and the choice persists.
- **Contrast**: body text, muted text, buttons, chips, badges, alerts and the
  dark viewer all exceed WCAG AA contrast ratios. Placeholder labels were
  darkened to pass as well.
- **Keyboard operation**:
  - Every control is a native button/link/input/select/textarea with a visible
    label and accessible name; a visible focus ring (`:focus-visible`) is shown.
  - Viewer shortcuts: arrows for previous/next, Space for slideshow, `F`
    fullscreen, `I` info, `+`/`-`/`0` zoom, `Esc` close. They only act while the
    viewer dialog has focus.
  - Side arrows in the viewer are the single navigation control (no duplicate
    bottom buttons); the bottom shows the position counter.
  - Date picker and folder browser are fully keyboard operable; folder
    navigation moves focus to the new folder heading.
- **Dialogs** (viewer and ingest wizard): `role="dialog"` + `aria-modal`,
  initial focus moves into the dialog, Tab/Shift+Tab are trapped inside,
  `Esc` closes where allowed, the background app is `inert` and hidden from
  assistive technology, and focus returns to the control that opened it.
- **Status messages**: toasts and progress updates use live regions
  (`role="status"`, `aria-live`, `role="alert"` for errors, progress bars with
  `aria-valuenow`). The photo viewer announces the current position, zoom level
  and offline/loading state.
- **Motion**: animations and transitions are reduced to near-zero with
  `prefers-reduced-motion: reduce`; slideshow can be paused/stopped.
- **Images/videos**: thumbnails have descriptive labels (filename/date); viewer
  media has date alt/aria labels; video error states explain when a codec is
  unsupported and offer “Open in another app”.

## Known limitations / open items

These are the honest gaps before claiming full WCAG 2.2 AA conformance:

1. **No formal audit or screen-reader test yet.** The app has not been tested
   with NVDA/Narrator/JAWS on Windows or Orca on Linux/WebKitGTK, nor with
   people who use assistive technology. Automated tools only catch a subset of
   WCAG.
2. **Video captions/transcripts (WCAG 1.2.2).** Kiekbuddy plays the user's own
   videos but does not provide captions or transcripts for their audio. If a
   video contains meaningful speech, a caption/transcript workflow is needed.
3. **Reflow / 400% zoom (WCAG 1.4.10).** Kiekbuddy is a desktop window with a
   minimum width of 960 px. Layout behaviour at 320 CSS px equivalent zoom and
   at extreme Windows display scaling has not been verified.
4. **Settings folder tree.** The tree in Settings → Locations works with
   Tab/Enter/Space and checkboxes, but does not implement the full ARIA tree
   arrow-key roving-focus pattern. The library folder browser deliberately uses
   a simpler one-level list instead of a tree.
5. **Alt text for user photos.** Viewer alt text is generated from capture
   date/filename; there is no per-photo custom description field yet.
6. **Live-region coverage.** Major progress and error messages are announced;
   not every asynchronous background change (e.g. polling updates) is
   guaranteed to be announced in every screen reader.
7. **Automated scan environment.** The axe-core scan ran against the browser
   mock backend in Chromium, not inside the real Windows WebView2 or Linux
   WebKitGTK shell.

## Before claiming compliance

1. Run a full WCAG 2.2 AA audit (manual + automated) on the real Windows and
   Linux builds.
2. Test with NVDA/Narrator and Orca, keyboard-only, 200%/400% zoom and high
   contrast mode.
3. Decide how user videos with audio are handled (captions/transcript or a
   clear supported-content statement).
4. Verify reflow at narrow widths / high zoom settings.
5. Publish a dated accessibility statement / conformance report (VPAT/ACR if
   required).
