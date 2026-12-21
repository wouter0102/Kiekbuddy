#!/usr/bin/env bash
# Serve the built Kiekbuddy Windows app (portable zip or NSIS setup exe) through a
# Cloudflare Quick Tunnel for a one-off download on the user's PC.
#
# Usage:
#   scripts/dist/publish-download.sh [path-to-artifact]
#   scripts/dist/stop-download.sh
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
DIST="$ROOT/dist-download"
PORT="${PORT:-8787}"
CLOUDFLARED="${CLOUDFLARED:-/tmp/opencode/bin/cloudflared}"
RUN_DIR="/tmp/opencode/kiekbuddy-download"
mkdir -p "$DIST" "$RUN_DIR"

if [ "${1:-}" != "" ]; then
  SRC_ABS="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
  DST_ABS="$DIST/$(basename "$1")"
  if [ "$SRC_ABS" != "$DST_ABS" ]; then
    cp "$1" "$DST_ABS"
  fi
fi

ARTIFACT="$(ls -t "$DIST"/*-setup.exe "$DIST"/Kiekbuddy-setup.exe "$DIST"/Kiekbuddy-portable.zip 2>/dev/null | head -1 || true)"
if [ -z "${ARTIFACT:-}" ]; then
  echo "No installer or zip found in $DIST." >&2
  exit 1
fi
NAME="$(basename "$ARTIFACT")"
HASH="$(sha256sum "$ARTIFACT" | awk '{print toupper($1)}')"
SIZE="$(du -h "$ARTIFACT" | cut -f1)"

"$ROOT/scripts/dist/stop-download.sh" >/dev/null 2>&1 || true

( cd "$DIST" && setsid nohup python3 -m http.server "$PORT" --bind 127.0.0.1 > "$RUN_DIR/http.log" 2>&1 < /dev/null & echo $! > "$RUN_DIR/http.pid" )

# --protocol http2 uses TCP; the default QUIC/UDP tunnel was unstable on some networks.
setsid nohup "$CLOUDFLARED" tunnel --no-autoupdate --protocol http2 --url "http://127.0.0.1:$PORT" > "$RUN_DIR/tunnel.log" 2>&1 < /dev/null &
echo $! > "$RUN_DIR/tunnel.pid"

URL=""
for _ in $(seq 1 45); do
  URL="$(tr -d '\000' < "$RUN_DIR/tunnel.log" | grep -a -Eo 'https://[a-zA-Z0-9-]+\.trycloudflare\.com' | head -1 || true)"
  [ -n "$URL" ] && break
  sleep 1
done
if [ -z "$URL" ]; then
  echo "Could not find a tunnel URL; see $RUN_DIR/tunnel.log" >&2
  exit 1
fi
FILE_URL="$URL/$NAME"

if [[ "$NAME" == *.zip ]]; then
  # Generated install.ps1 is user-facing (English, the app's default language).
  cat > "$DIST/install.ps1" <<EOF
# Kiekbuddy (portable version) — downloads the zip, checks the SHA-256, extracts it and starts Kiekbuddy.
\$ErrorActionPreference = "Stop"
\$url = "$FILE_URL"
\$sha = "$HASH"
\$zip = Join-Path \$env:USERPROFILE "Downloads\\Kiekbuddy-portable.zip"
\$dir = Join-Path \$env:LOCALAPPDATA "Kiekbuddy\\app"
Write-Host "Downloading Kiekbuddy..."
Invoke-WebRequest -Uri \$url -OutFile \$zip -UseBasicParsing
\$actual = (Get-FileHash \$zip -Algorithm SHA256).Hash
if (\$actual -ne \$sha) { Remove-Item \$zip -Force; throw "Checksum mismatch! Expected \$sha, got \$actual." }
Write-Host "Checksum OK: \$actual" -ForegroundColor Green
Unblock-File -Path \$zip
New-Item -ItemType Directory -Path \$dir -Force | Out-Null
Expand-Archive -Path \$zip -DestinationPath \$dir -Force
\$exe = Join-Path \$dir "Kiekbuddy\\Kiekbuddy.exe"
if (-not (Test-Path \$exe)) { throw "Kiekbuddy.exe was not found after extracting." }
\$ws = New-Object -ComObject WScript.Shell
\$lnk = \$ws.CreateShortcut((Join-Path ([Environment]::GetFolderPath('Desktop')) 'Kiekbuddy.lnk'))
\$lnk.TargetPath = \$exe
\$lnk.WorkingDirectory = (Split-Path \$exe)
\$lnk.Description = "Kiekbuddy"
\$lnk.Save()
Write-Host "Starting Kiekbuddy... If Windows warns, choose 'More info' and then 'Run anyway'." -ForegroundColor Yellow
Start-Process -FilePath \$exe
Write-Host "Done. Kiekbuddy is now also on your desktop."
EOF
  BUTTON="Download Kiekbuddy (Windows, zip $SIZE)"
  EXPLAIN="Portable version: extracts to <code>%LOCALAPPDATA%\\Kiekbuddy\\app</code>, creates a desktop shortcut and starts Kiekbuddy."
else
  # Generated install.ps1 is user-facing (English, the app's default language).
  cat > "$DIST/install.ps1" <<EOF
# Kiekbuddy installer — downloads the installer, checks the SHA-256 and starts it.
\$ErrorActionPreference = "Stop"
\$url = "$FILE_URL"
\$sha = "$HASH"
\$out = Join-Path \$env:USERPROFILE "Downloads\\Kiekbuddy-setup.exe"
Write-Host "Downloading the Kiekbuddy installer..."
Invoke-WebRequest -Uri \$url -OutFile \$out -UseBasicParsing
\$actual = (Get-FileHash \$out -Algorithm SHA256).Hash
if (\$actual -ne \$sha) { Remove-Item \$out -Force; throw "Checksum mismatch! Expected \$sha, got \$actual." }
Write-Host "Checksum OK: \$actual" -ForegroundColor Green
Unblock-File -Path \$out
Write-Host "Starting the installer... If Windows warns, choose 'More info' and then 'Run anyway'." -ForegroundColor Yellow
Start-Process -FilePath \$out -Wait
Write-Host "Done. Open Kiekbuddy from Start or the desktop."
EOF
  BUTTON="Download Kiekbuddy-setup.exe ($SIZE)"
  EXPLAIN="Downloads the installer to Downloads, starts it and asks for permission."
fi

# Generated download page is user-facing (English, the app's default language).
cat > "$DIST/index.html" <<EOF
<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Download Kiekbuddy</title>
<style>
 body{font-family:'Segoe UI',system-ui,sans-serif;background:#f6f3ec;color:#1e2a32;max-width:760px;margin:40px auto;padding:0 20px;line-height:1.55}
 h1{margin-bottom:4px} .card{background:#fff;border:1px solid #d8d4ca;border-radius:16px;padding:20px 24px;margin:16px 0}
 a.btn{display:inline-block;background:#2f6f73;color:#fff;padding:14px 22px;border-radius:12px;font-weight:700;text-decoration:none;font-size:18px}
 code,pre{background:#ece8de;border-radius:8px;padding:2px 6px;font-size:14px} pre{padding:12px 14px;overflow:auto;white-space:pre-wrap;word-break:break-all}
 .muted{color:#5a6670;font-size:15px}
</style></head><body>
<h1>Kiekbuddy</h1>
<p class="muted">Windows 11 · $NAME · $SIZE</p>
<div class="card">
 <p><a class="btn" href="$FILE_URL">$BUTTON</a></p>
 <p class="muted">$EXPLAIN</p>
 <p class="muted">SHA-256: <code>$HASH</code></p>
 <p class="muted">Not signed: Windows SmartScreen may warn. Choose <strong>More info</strong> → <strong>Run anyway</strong>.</p>
</div>
<div class="card">
 <h3>Or in one go with PowerShell</h3>
 <pre>irm $URL/install.ps1 | iex</pre>
 <p class="muted">Downloads the file, checks the SHA-256, extracts it (for the zip), creates a shortcut and starts Kiekbuddy.</p>
</div>
</body></html>
EOF

echo "URL: $URL"
echo "FILE: $FILE_URL"
echo "SHA-256: $HASH"
echo "ONE-LINER: irm $URL/install.ps1 | iex"
