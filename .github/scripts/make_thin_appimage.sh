#!/usr/bin/env bash
# Repack a Tauri AppImage so it uses the host's system WebKitGTK 4.1 / GTK 3
# instead of the Ubuntu 22.04 WebKitGTK copy bundled by linuxdeploy.
#
# The bundled old WebKit crashes on newer distros (e.g. Fedora 44 with Noto
# COLRv1 color emoji) and the RPM/DEB packages already use the system WebKit.
# Usage: make_thin_appimage.sh <AppImage> <absolute path to appimagetool>
set -euo pipefail

appimage="$(readlink -f "$1")"
appimagetool="$(readlink -f "$2")"
workdir="$(mktemp -d)"
trap 'rm -rf "$workdir"' EXIT

(
  cd "$workdir"
  "$appimage" --appimage-extract >/dev/null
  mv squashfs-root appdir
  rm -rf appdir/usr/lib appdir/apprun-hooks
  cat > appdir/AppRun <<'RUN'
#!/bin/sh
set -eu
this_dir="$(dirname "$(readlink -f "$0")")"
export APPDIR="$this_dir"
exec "$this_dir/usr/bin/kiekbuddy-desktop" "$@"
RUN
  chmod +x appdir/AppRun
  chmod -R a+rX appdir
  ARCH=x86_64 "$appimagetool" -n appdir "$workdir/out.AppImage" >/dev/null
)

mv "$workdir/out.AppImage" "$appimage.new"
chmod +x "$appimage.new"
mv "$appimage.new" "$appimage"
