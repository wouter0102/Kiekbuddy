# Privacy policy

Kiekbuddy is a local-first desktop photo manager. **This program will not
transfer any information to other networked systems unless specifically
requested by the user or the person installing or operating it.**

## What is stored on your computer

Kiekbuddy keeps everything in its local data and cache directories:

- **Windows:** `%LOCALAPPDATA%\Kiekbuddy` (database, logs) and the local cache
  directory used for thumbnails/previews (normally under `%LOCALAPPDATA%` or
  `%LOCALAPPDATA%\Kiekbuddy`).
- **Linux:** `~/.local/share/Kiekbuddy` (database, logs) and the XDG cache
  directory (normally `~/.cache/Kiekbuddy`).

This includes:

- a SQLite index of photos/videos on the drives you chose (file paths, dates,
  GPS coordinates from EXIF when present, hashes, map/album links);
- your settings, optional PIN hash (Argon2id) and any questions you saved in
  Help;
- local log files for troubleshooting;
- cached JPEG thumbnails/previews (these can be deleted at any time;
  Kiekbuddy rebuilds them from the originals).

Kiekbuddy never uploads your photos, index, GPS data, questions or logs.

## Network connections

Kiekbuddy makes network connections only when you ask it to:

- **Updates:** when you click **Check for updates** or **Install update** in
  Settings, Kiekbuddy requests `https://github.com/wouter0102/Kiekbuddy/releases/latest/download/latest.json`
  and, if you confirm, downloads the installer/AppImage from the GitHub
  Releases page. GitHub receives the usual request metadata (IP address, user
  agent) as with any download.
- **Help e-mail:** the **E-mail this question** button opens your default mail
  app with a `mailto:` link. Kiekbuddy itself does not send the e-mail.
- **Map links:** **View on the map** opens OpenStreetMap in your default
  browser. Kiekbuddy itself does not request the map.
- **Open in another app:** opens a local file with your operating system's
  default application. Kiekbuddy itself does not transfer anything.

There is **no telemetry, analytics, crash reporting, advertising, account
system or cloud sync** in Kiekbuddy.

## Third-party services

- **GitHub** hosts the source code and release downloads/updates.
- **SignPath.io / SignPath Foundation** provide code signing for Windows
  releases; signing happens in the build pipeline and does not receive data
  from users.
- Your browser, e-mail app or map service has its own privacy policy when you
  choose to open a link.

## Removing your data

Uninstall Kiekbuddy like any other application, then delete
`%LOCALAPPDATA%\Kiekbuddy` on Windows or `~/.local/share/Kiekbuddy` and
`~/.cache/Kiekbuddy` on Linux. Your original photos on your drives are never
modified by uninstalling; Kiekbuddy does not delete source photos.

## Questions

Questions about privacy can be raised privately via the repository's
[security advisory form](https://github.com/wouter0102/Kiekbuddy/security/advisories/new)
or in a GitHub issue that does not contain personal information.
