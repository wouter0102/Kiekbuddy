# Kiekbuddy — installing and building on Linux (Fedora)

Windows instructions live in `docs/INSTALL_WINDOWS.md`.

## Install from GitHub Releases

<https://github.com/wouter0102/Kiekbuddy/releases/latest> publishes three Linux
packages per release (built on Ubuntu 22.04 x86_64):

| Package | How to install | In-app updates |
|---|---|---|
| `Kiekbuddy-<version>-1.x86_64.rpm` | `sudo dnf install ./Kiekbuddy-<version>-1.x86_64.rpm` | **Yes** — Settings → General → Updates (asks for administrator password via polkit/rpm) |
| `Kiekbuddy_<version>_amd64.AppImage` | `chmod +x Kiekbuddy_*_amd64.AppImage && ./Kiekbuddy_*_amd64.AppImage` | **Yes** — Settings → General → Updates (no admin needed) |
| `Kiekbuddy_<version>_amd64.deb` | `sudo apt install ./Kiekbuddy_*_amd64.deb` (Debian/Ubuntu) | **Yes** — Settings → General → Updates (asks for administrator password via polkit/dpkg) |

Notes for Fedora:

- The **AppImage** uses the system's **WebKitGTK 4.1 and GTK 3** (the same
  libraries as the RPM/DEB), so it is small and avoids the older bundled
  WebKitGTK that could crash with newer fonts on Fedora 44. Make sure
  `webkit2gtk4.1` and `gtk3` are installed (both are normally present on
  Fedora Workstation). It also needs FUSE 2 (`fuse-libs` / `libfuse2`); without
  it, run `./Kiekbuddy_*_amd64.AppImage --appimage-extract-and-run`. For
  self-updating the AppImage must be writable (keep it in your home folder,
  e.g. `~/Apps/`).
- **RPM** installs a normal desktop entry in the applications menu (menu name
  *Kiekbuddy*). The RPM is unsigned; `sudo dnf install --nogpgcheck` may be
  needed if your dnf config enforces signatures.
- Data lives in `~/.local/share/Kiekbuddy` (database, thumbnails) and
  `~/.cache/Kiekbuddy`; the log is `~/.local/share/Kiekbuddy/logs/kiekbuddy.log`
  (also visible in Settings → Log). A legacy `~/.local/share/Fotomap` /
  `~/.cache/Fotomap` folder is migrated on first start.

## How drives work on Linux

- In **Settings → Locations** each drive is counted as a whole or only in the
  folders you tick in the file-browser-style folder tree.
- Drives come from `/proc/self/mounts`: every mounted block-device filesystem
  except `/boot*`, snap/loop mounts, container mounts, `overlay`/`squashfs`/
  `tmpfs` and other pseudo filesystems (each skipped mount is logged).
- A drive's identity is the filesystem **UUID** (`/dev/disk/by-uuid`), never
  the mount point or device letter; a new mount point or reboot changes
  nothing. One physical filesystem is shown **once**: when it is mounted at
  several places (e.g. Fedora's btrfs `subvol=/root` on `/` and
  `subvol=/home` on `/home`), the shallowest mount point (`/`) is used so the
  drive is not listed twice.
- Removable drives and SD cards are recognised via
  `/sys/class/block/<dev>/…/removable`; a volume with a `DCIM` folder is treated
  as a camera card (and auto-opens the wizard when inserted).
- **Safely eject** uses `udisksctl unmount --block-device …` followed by a
  best-effort `udisksctl power-off` on the whole disk — the same as the GNOME
  Files eject button. `udisks2` is installed by default on Fedora Workstation.
- Autostart writes `~/.config/autostart/nl.kiekbuddy.desktop`.

## Build / run from source on Fedora

```bash
sudo dnf install webkit2gtk4.1-devel libsoup3-devel gtk3-devel \
  javascriptcoregtk4.1-devel openssl-devel librsvg2-devel patchelf rpm-build
# Rust (stable) + Node 22 are required as well.

cd ui && npm install && npm run build && cd ..
cd crates/kiekbuddy-desktop
npx --yes @tauri-apps/cli@^2 build --bundles rpm,appimage   # also: deb
```

For development: `npx --yes @tauri-apps/cli@^2 dev` (after building the UI once).
Set `KIEKBUDDY_FAKE_VOLUMES=<registry.json>` to use fake test volumes instead
of real drives.

## Troubleshooting

- **A drive is missing:** open Settings → Log — every found and skipped mount is
  logged with the reason. Only block-device filesystems under `/dev/` are
  considered; NFS/CIFS network shares and unmounted cards are not listed.
- **Eject says udisksctl failed:** make sure `udisks2` is installed and the
  drive is mounted in your user session (the normal desktop case); unmount it
  manually with `udisksctl unmount -b /dev/sdX1` to see the error.
