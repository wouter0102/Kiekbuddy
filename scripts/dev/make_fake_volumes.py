#!/usr/bin/env python3
"""Create fake Kiekbuddy volumes (SD card + photo HDD) for local testing.

Usage:
    python3 scripts/dev/make_fake_volumes.py [target-dir]
    # default target-dir: /tmp/kiekbuddy-dev

Then start the real desktop shell with the fake volume registry:
    XDG_DATA_HOME="$TARGET/data" XDG_CACHE_HOME="$TARGET/cache" \
    KIEKBUDDY_FAKE_VOLUMES="$TARGET/volumes.json" \
      ~/.local/bin/Kiekbuddy.AppImage

Simulate plugging/unplugging the card by renaming its folder:
    mv "$TARGET/card" "$TARGET/card.off"   # unplug
    mv "$TARGET/card.off" "$TARGET/card"   # plug back in (wizard opens)

Eject in the app removes the fake volume from the running process registry.
The browser mock backend (`cd ui && npm run dev`) is also available with a
built-in 240-photo fake card and 208-photo library.
"""
from __future__ import annotations

import json
import sys
from datetime import datetime, timedelta
from pathlib import Path

try:
    from PIL import Image, ImageDraw
except ImportError:  # pragma: no cover
    sys.exit("Pillow is required: install it with `pip install pillow` or `sudo dnf install python3-pillow`.")


def make_photo(path: Path, color: tuple[int, int, int], taken: str | None, label: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    img = Image.new("RGB", (960, 640), color)
    d = ImageDraw.Draw(img)
    d.ellipse((720, 50, 850, 180), fill=(246, 213, 142))
    d.polygon([(0, 640), (220, 380), (470, 640)], fill=tuple(min(255, c + 35) for c in color))
    d.polygon([(300, 640), (650, 330), (960, 640)], fill=tuple(max(0, c - 35) for c in color))
    d.text((28, 28), label, fill=(255, 255, 255))
    exif = Image.Exif()
    if taken:
        exif[0x0132] = taken  # DateTime
        exif[0x9003] = taken  # DateTimeOriginal
        exif[0x9004] = taken  # DateTimeDigitized
    img.save(path, "JPEG", quality=86, exif=exif)


def main() -> None:
    target = Path(sys.argv[1] if len(sys.argv) > 1 else "/tmp/kiekbuddy-dev").resolve()
    card = target / "card"
    hdd = target / "hdd"
    for d in (card, hdd):
        if d.exists():
            import shutil

            shutil.rmtree(d)
        d.mkdir(parents=True)

    # 24 camera-card photos: 22 dated in December 2026, 2 without a date.
    base = datetime(2026, 12, 5, 10, 30, 0)
    colors = [
        (90, 140, 165), (180, 130, 95), (105, 150, 115), (190, 120, 115),
        (135, 125, 175), (195, 160, 100), (100, 160, 155), (175, 120, 150),
    ]
    for i in range(24):
        taken = None if i >= 22 else (base + timedelta(hours=7 * i)).strftime("%Y:%m:%d %H:%M:%S")
        make_photo(card / "DCIM" / "100CANON" / f"IMG_{1000 + i}.JPG", colors[i % len(colors)], taken, f"IMG_{1000 + i}")

    # A few photos already in the fake library on the HDD.
    for i in range(8):
        taken = (datetime(2026, 11, 1, 9, 0, 0) + timedelta(hours=9 * i)).strftime("%Y:%m:%d %H:%M:%S")
        year, month = taken[:4], taken[5:7]
        make_photo(
            hdd / "Foto's" / year / f"{year}-{month}" / f"IMG_LIB_{2000 + i}.JPG",
            colors[(i + 3) % len(colors)], taken, f"LIB_{2000 + i}",
        )

    specs = [
        {
            "id": "fake:card",
            "root": str(card),
            "label": "SD-kaart",
            "fs": "FAT32",
            "capacity_bytes": 32 * 1024**3,
            "free_bytes": 0,
            "letter": "F",
            "is_removable": True,
            "looks_like_card": None,
        },
        {
            "id": "fake:hdd",
            "root": str(hdd),
            "label": "Seagate",
            "fs": "NTFS",
            "capacity_bytes": 5 * 1024**4,
            "free_bytes": 0,
            "letter": "E",
            "is_removable": True,
            "looks_like_card": False,
            "worker_name": "Schijf B",
        },
    ]
    registry = target / "volumes.json"
    registry.write_text(json.dumps(specs, indent=2) + "\n")
    print(f"Fake volumes created in {target}")
    print(f"  card: {card}  (24 photos, DCIM/100CANON)")
    print(f"  hdd:  {hdd}  (8 library photos in Foto's/2026/2026-11)")
    print(f"  registry: {registry}")
    print("\nStart the real desktop shell with:")
    print(
        f'  XDG_DATA_HOME="{target}/data" XDG_CACHE_HOME="{target}/cache" '
        f'KIEKBUDDY_FAKE_VOLUMES="{registry}" ~/.local/bin/Kiekbuddy.AppImage'
    )
    print(f'\nUnplug/replug the card: mv "{card}" "{card}.off"  /  mv "{card}.off" "{card}"')


if __name__ == "__main__":
    main()
