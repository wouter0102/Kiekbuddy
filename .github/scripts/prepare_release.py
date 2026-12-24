#!/usr/bin/env python3
"""Prepare a Kiekbuddy release: latest.json (Windows + Linux), SHA256SUMS.txt
and release-notes.md from the downloaded workflow artifacts.

Expects:
  artifacts/windows/*-setup.exe  (+ .sig)
  artifacts/linux/*.AppImage     (+ .sig), *.deb, *.rpm
Writes latest.json, SHA256SUMS.txt and release-notes.md in the current directory.
"""

import glob
import hashlib
import json
import os
import sys
from datetime import datetime, timezone


def fail(message: str) -> None:
    print(f"prepare_release: {message}", file=sys.stderr)
    sys.exit(1)


def find(pattern: str, required: bool = True) -> str | None:
    files = [f for f in glob.glob(pattern) if os.path.isfile(f)]
    if not files:
        if required:
            fail(f"missing artifact: {pattern}")
        return None
    return sorted(files, key=os.path.getmtime)[-1]


def sha256(path: str) -> str:
    digest = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest().upper()


def main() -> None:
    tag = os.environ.get("GITHUB_REF_NAME", "")
    repo = os.environ.get("GITHUB_REPOSITORY", "")
    if not tag:
        fail("GITHUB_REF_NAME is not set")
    if not repo:
        fail("GITHUB_REPOSITORY is not set")

    with open("crates/kiekbuddy-desktop/tauri.conf.json", encoding="utf-8") as f:
        version = json.load(f)["version"]
    # One version string for Cargo and Tauri: keep them in sync.
    with open("Cargo.toml", encoding="utf-8") as f:
        cargo = f.read()
    if f'version = "{version}"' not in cargo:
        fail(f"Cargo.toml workspace version does not match tauri.conf.json ({version})")
    if tag not in (f"v{version}", version):
        fail(f"Tag {tag} does not match version {version} in tauri.conf.json")

    exe = find("artifacts/windows/Kiekbuddy_*-setup.exe")
    exe_sig = exe + ".sig"
    if not os.path.isfile(exe_sig):
        fail(f"missing Windows updater signature: {exe_sig}")

    appimage = find("artifacts/linux/Kiekbuddy_*.AppImage")
    if "linuxdeploy" in os.path.basename(appimage):
        fail("unexpected helper AppImage selected as the update artifact")
    appimage_sig = appimage + ".sig"
    if not os.path.isfile(appimage_sig):
        fail(f"missing AppImage updater signature: {appimage_sig} (is TAURI_SIGNING_PRIVATE_KEY set?)")
    deb = find("artifacts/linux/Kiekbuddy_*.deb")
    rpm = find("artifacts/linux/Kiekbuddy-*.rpm")
    deb_sig = deb + ".sig"
    if not os.path.isfile(deb_sig):
        fail(f"missing DEB updater signature: {deb_sig}")
    rpm_sig = rpm + ".sig"
    if not os.path.isfile(rpm_sig):
        fail(f"missing RPM updater signature: {rpm_sig}")

    def download_url(path: str) -> str:
        return f"https://github.com/{repo}/releases/download/{tag}/{os.path.basename(path)}"

    def signature(path: str) -> str:
        with open(path, encoding="utf-8") as f:
            return f.read().strip()

    latest = {
        "version": version,
        "notes": f"Kiekbuddy {tag}",
        "pub_date": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "platforms": {
            "windows-x86_64": {
                "signature": signature(exe_sig),
                "url": download_url(exe),
            },
            "linux-x86_64": {
                "signature": signature(appimage_sig),
                "url": download_url(appimage),
            },
            "linux-x86_64-appimage": {
                "signature": signature(appimage_sig),
                "url": download_url(appimage),
            },
            "linux-x86_64-deb": {
                "signature": signature(deb_sig),
                "url": download_url(deb),
            },
            "linux-x86_64-rpm": {
                "signature": signature(rpm_sig),
                "url": download_url(rpm),
            },
        },
    }
    with open("latest.json", "w", encoding="utf-8") as f:
        json.dump(latest, f, indent=2)
        f.write("\n")

    assets = [exe, exe_sig, deb, deb_sig, rpm, rpm_sig, appimage, appimage_sig]
    lines = [f"{sha256(path)}  {os.path.basename(path)}" for path in assets]
    with open("SHA256SUMS.txt", "w", encoding="utf-8") as f:
        f.write("\n".join(lines) + "\n")

    code_signed = os.environ.get("WINDOWS_CODE_SIGNED") == "true"
    if code_signed:
        signing_note = (
            "The Windows installer is code-signed (Authenticode) via SignPath.io; "
            "certificate by SignPath Foundation. SmartScreen reputation can still "
            "take time for new releases."
        )
    else:
        signing_note = (
            "The Windows installer is currently unsigned. Windows SmartScreen may "
            "warn: choose 'More info' and then 'Run anyway'."
        )
    notes = [
        f"Kiekbuddy {tag} — Windows and Linux.",
        "",
    ]
    highlights_path = f"docs/release-notes/{version}.md"
    if os.path.isfile(highlights_path):
        with open(highlights_path, encoding="utf-8") as f:
            notes.extend([f.read().rstrip(), ""])
    notes.extend([
        "**Windows:** download `Kiekbuddy_" + version + "_x64-setup.exe` and run it.",
        "Kiekbuddy keeps itself up to date from then on "
        "(Settings -> General -> Updates -> Check for updates).",
        "",
        "**Fedora / Linux:**",
        f"- Install `{os.path.basename(rpm)}` with `sudo dnf install ./{os.path.basename(rpm)}` (system install; in-app updates ask for an administrator password).",
        f"- Or run `{os.path.basename(appimage)}` (AppImage; in-app updates via Settings -> General -> Updates, no admin needed).",
        f"- Also available: `{os.path.basename(deb)}` (Debian/Ubuntu; in-app updates ask for an administrator password).",
        "",
        "`latest.json` contains the signed update manifests for Windows and Linux.",
        "",
        "SHA-256:",
        "",
        "```",
        *lines,
        "```",
        "",
        signing_note,
        "",
        "**Code signing policy & privacy:**",
        f"- https://github.com/{repo}#code-signing-policy",
        f"- https://github.com/{repo}/blob/main/PRIVACY.md",
    ])
    with open("release-notes.md", "w", encoding="utf-8") as f:
        f.write("\n".join(notes) + "\n")

    print(f"release {version}:")
    for path in assets:
        print(f"  {os.path.basename(path)}")


if __name__ == "__main__":
    main()
