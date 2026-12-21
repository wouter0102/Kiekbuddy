# Kiekbuddy — installing on a Windows PC

Three things: (1) build the Windows installer, (2) get it onto the user's PC
without a USB stick, and (3) be able to support the PC remotely later. The
recommended route is **GitHub Actions → GitHub Release → Tailscale + OpenSSH**,
with a Cloudflare tunnel as an alternative for the transfer.

The app is **English by default**; Dutch can be selected in Settings. UI
labels below use the English UI, with the Dutch label in parentheses on first
use. The installer offers both languages (English first).

## 0. Downloads for users

- **Normal download (GitHub Releases):**
  <https://github.com/wouter0102/Kiekbuddy/releases/latest> →
  `Kiekbuddy_<version>_x64-setup.exe`. Install it per-user; Kiekbuddy keeps
  itself up to date afterwards via **Settings → General → Updates → Check for
  updates** (signed in-app update from the same Release's `latest.json`).
- **Portable download via tunnel** (for testing a local build without GitHub):

The Windows `Kiekbuddy.exe` is cross-compiled locally (PE32+ x86-64, ± 14 MB) and
packaged as a portable zip (`Kiekbuddy-portable.zip`, ± 4.9 MB). While the tunnel
is running on the serving machine:

- Download page: **https://keywords-batman-circle-chief.trycloudflare.com**
- PowerShell one-liner (recommended): `irm https://keywords-batman-circle-chief.trycloudflare.com/install.ps1 | iex`
- SHA-256 of the zip: `5C9AD530FFE3D3C62DF98A7486D581135949826537A8E9C60E3BFFA97BAABB10`

`install.ps1` downloads the zip, verifies the SHA-256, extracts it to
`%LOCALAPPDATA%\Kiekbuddy\app`, creates a **Kiekbuddy** shortcut on the desktop and
starts `Kiekbuddy.exe`. On first start SmartScreen warns (unsigned exe):
**More info → Run anyway** (Dutch Windows: **Meer informatie → Toch uitvoeren**).
The tunnel runs with `--protocol http2` (TCP); the default QUIC/UDP tunnel kept
dropping on some networks (Cloudflare error 1033). The tunnel stops when the
machine or the process stops; after that, the GitHub Release route below is the
permanent download location.

## 1. Building the installer

### Recommended: GitHub Actions (`windows-latest`)

The workflow `.github/workflows/release.yml` builds the UI, runs the tests,
creates the NSIS installer (Dutch, per-user, no admin required) and attaches it
to a GitHub Release. A `v0.1.0` tag starts everything.

```bash
# once: log in (opens browser / one-time code)
gh auth login --hostname github.com --git-protocol https --web

# create the repo and push (public or private)
cd <repo path>
gh repo create kiekbuddy --public --source=. --remote=origin --push

# build the release
git tag v0.1.0 && git push origin v0.1.0
# progress: gh run watch   → then the installer is on the Releases page
```

The release notes include the SHA-256 of the installer. A public repo makes the
download link usable without a GitHub login; with a private repo you have to be
logged in (or serve the installer via the tunnel below).

### Alternative: local cross-compilation from Linux (`cargo-xwin`)

Prerequisites on the Linux build machine: Rust, Node 22, an MSVC-compatible
LLVM/clang toolchain, `cargo-xwin`, and the MSVC SDK cache (for example
`~/.cache/cargo-xwin`):

```bash
cd <repo path>
(cd ui && npm run build)
export XWIN_ARCH=x86_64
cd crates/kiekbuddy-desktop
cargo xwin build --release --target x86_64-pc-windows-msvc --features custom-protocol
# → ../../target/x86_64-pc-windows-msvc/release/kiekbuddy-desktop.exe  (rename to Kiekbuddy.exe)
```

NSIS bundling on Linux: `npx --yes @tauri-apps/cli@^2 build --runner cargo-xwin
--target x86_64-pc-windows-msvc` (tries to download the NSIS tooling). If that
doesn't work, use the portable `Kiekbuddy.exe` in a zip, or the GitHub Actions
route.

## 2. Getting it onto the user's PC (no USB stick)

### Recommended: GitHub Release link

The administrator (or the user together with their administrator) opens the
Release page in Edge and downloads `Kiekbuddy_0.1.0_x64-setup.exe`. Or via
PowerShell:

```powershell
$url  = "https://github.com/<owner>/kiekbuddy/releases/download/v0.1.0/Kiekbuddy_0.1.0_x64-setup.exe"
$file = "$env:USERPROFILE\Downloads\Kiekbuddy-setup.exe"
Invoke-WebRequest $url -OutFile $file
(Get-FileHash $file -Algorithm SHA256).Hash   # compare with the release notes
Unblock-File $file
Start-Process $file -Wait
```

**SmartScreen** (the installer is unsigned): "Windows protected your PC"
(Dutch: "Windows heeft uw pc beschermd") → **More info** → **Run anyway**
(**Meer informatie** → **Toch uitvoeren**). Do this together with the
administrator, never by the user alone. Never turn SmartScreen off.

### Alternative: one-off download via Cloudflare Quick Tunnel

Useful if the installer was built locally and you don't want to use a GitHub
release. `cloudflared` must be installed and on your `PATH`.

```bash
mkdir -p ~/Projects/Kiekbuddy/dist-download
cp <installer or Kiekbuddy.zip> ~/Projects/Kiekbuddy/dist-download/
cd ~/Projects/Kiekbuddy/dist-download
python3 -m http.server 8787 --bind 127.0.0.1 &
cloudflared tunnel --url http://127.0.0.1:8787
# → prints https://<random>.trycloudflare.com  (only lives while this runs)
```

On the user's PC: open the link in the browser, or

```powershell
$u = "https://<random>.trycloudflare.com/Kiekbuddy-setup.exe"
$f = "$env:USERPROFILE\Downloads\Kiekbuddy-setup.exe"
Invoke-WebRequest $u -OutFile $f
Get-FileHash $f -Algorithm SHA256
Unblock-File $f; Start-Process $f
```

`dist-download/install.ps1` downloads, verifies the hash and starts the file in
one go. Then stop the tunnel and the http server. Tailscale Funnel also works,
but requires enabling Funnel in the Tailscale admin console. If the user's PC
can reach a LAN share or a private tailnet host, the installer can also be put
there (the user's PC must then be able to reach it via the local network or
tailnet).

## 3. First-time setup (administrator, on the user's PC)

1. Start **Kiekbuddy**. Connect the drives and the card reader (everything that is
   normally connected). The app discovers fixed drives, USB drives, SD cards and
   (network) drives by itself; every choice is recorded in **Settings → Log**
   (*Instellingen → Logboek*).
2. **Settings** (*Instellingen*) → choose a PIN (required for the administrator
   settings).
3. **Locations** (*Locaties*; one card, three steps):
   - **1. Which drives hold your photos?** tick the drives; per drive you can
     also toggle the top-level folders that contain photos (e.g. only `Foto's`).
   - **2. Where should new photos go?** choose the destination drive.
   - **3. Which drive do you usually use to transfer photos?** choose the usual
     ingest drive (card reader or portable drive). It is remembered by the
     drive itself (volume GUID), not by drive letter — an extra drive that
     shifts letters changes nothing. Automatic = any card with DCIM.
   - Click **“Save locations and count photos”**: saves, enables autostart and
     indexes the ticked connected drives with per-drive progress.
4. **General** (*Algemeen*): enter the administrator's name and e-mail address
   for **Help** (*Hulp*). **“Start Kiekbuddy automatically at sign-in”** is on
   by default. The **Taal / Language** setting here switches the UI between
   English (default) and Dutch.
5. Transfer: **“Get photos off the card”** (*Foto's van de kaart halen*) first
   opens **“Where are the new photos?”** (*Waar staan de nieuwe foto's?*) with
   the currently connected cards/drives (ingest drive first with a badge). Pick
   the source for this import — it may differ each time — and walk through the
   wizard. A card inserted while the app is running opens the wizard by itself;
   via **Drives** (*Schijven*) or the strip on the home screen you can also
   start it directly.
6. Test with a real SD card: insert card → wizard → a few photos into a new map
   → **Safely eject card** (*Kaart veilig eruit halen*). Then check
   **Done today** (*Vandaag gedaan*) and **Log** (*Logboek*).

## 4. Remote support later

1. **Install Tailscale on the user's PC** (e.g. via
   `winget install Tailscale.Tailscale` or the installer) and sign in with a
   tailnet auth key restricted to this support PC (ACL).
2. **Enable OpenSSH Server** (admin PowerShell) and allow key-only login:

   ```powershell
   Add-WindowsCapability -Online -Name OpenSSH.Server~~~~0.0.1.0
   Set-Service sshd -StartupType Automatic
   Start-Service sshd
   # public key of the support PC in C:\ProgramData\ssh\administrators_authorized_keys
   # sshd_config: PasswordAuthentication no, PubkeyAuthentication yes
   # firewall: sshd reachable only via the tailnet
   Set-NetFirewallRule -Name OpenSSH-Server-In-TCP -Enabled False
   New-NetFirewallRule -Name Kiekbuddy-SSH -Direction Inbound -Protocol TCP -LocalPort 22 -RemoteAddress 100.64.0.0/10 -Action Allow
   ```

3. From the admin PC: `ssh <user>@<user-pc>.<tailnet>.ts.net` → read the log
   (`%LOCALAPPDATA%\Kiekbuddy\logs\kiekbuddy.log`), install a new version, reproduce
   problems.
4. For screen sharing: **Windows Quick Assist** (the user starts the session
   and approves) or RustDesk. No RDP (Windows 11 Home doesn't support it as a
   host) and no OpenCode server on their PC.
5. For later updates, prefer the **Tauri updater** with its own signing key and
   a `latest.json` on GitHub Releases, instead of copying files manually.

## Security / points of attention

- The installer is unsigned: always verify the hash and do not turn SmartScreen
  off. Code signing (Authenticode) can come later.
- Tailscale ACL: only the admin PC may reach the user's PC; no public
  SSH/RDP ports.
- The user may be vulnerable: support happens in consultation, preferably with
  him present; the "Ik weet het niet" (“I don't know”) button and the question
  list remain the safe route.
