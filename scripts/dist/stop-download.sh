#!/usr/bin/env bash
# Stop the local download server + cloudflared quick tunnel started by publish-download.sh.
RUN_DIR="/tmp/opencode/kiekbuddy-download"
for f in tunnel.pid http.pid; do
  if [ -f "$RUN_DIR/$f" ]; then
    kill "$(cat "$RUN_DIR/$f")" 2>/dev/null || true
    rm -f "$RUN_DIR/$f"
  fi
done
echo "Download server and tunnel stopped."
