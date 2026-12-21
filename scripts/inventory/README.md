# Kiekbuddy inventory script

`Kiekbuddy-Inventaris.ps1` is a **read-only** scan of a PC that tells us how big
the library is, where it lives, and what the folder mess looks like. It changes nothing
on disk and needs no admin rights.

Its output is the input for the **year → drive plan** and decides the v1 scope
(indexing time, thumbnail volume, HEIC/RAW share, duplicates, single-copy risk).

## Run it on the target PC

1. Copy the single file `Kiekbuddy-Inventaris.ps1` to the PC (USB stick or download).
2. Open **Start → Windows PowerShell** (no admin needed) and run:

   ```powershell
   cd $HOME\Downloads          # or wherever the script is
   powershell -NoProfile -ExecutionPolicy Bypass -File .\Kiekbuddy-Inventaris.ps1
   ```

   Plug in all 5 external drives first if possible (or run it once per set of drives).
   To limit which drives are scanned:

   ```powershell
   powershell -NoProfile -ExecutionPolicy Bypass -File .\Kiekbuddy-Inventaris.ps1 -Drives C,D,E,F,G,H
   ```

3. When it finishes, the results are in `Documents\Kiekbuddy-inventaris\`.
   Send back `kiekbuddy-inventaris-<stamp>.json` (and the CSVs if convenient).

### Options

| Option | Effect |
|---|---|
| `-Drives C,E,F` | Scan only these drives (default: all fixed + removable drives) |
| `-OutDir <path>` | Where to write the reports (default: `Documents\Kiekbuddy-inventaris`) |
| `-NoShellDates` | Skip Windows Shell metadata fallback for HEIC/RAW/WEBP (faster, fewer dates) |
| `-SkipDuplicates` | Skip the hashing phase entirely (fastest, no duplicate numbers) |
| `-SampleFolderCount 25` | How many folder-name samples to output |

Notes:
- Works with the built-in **Windows PowerShell 5.1** and with PowerShell 7+.
- Run it when the PC is otherwise idle; on a very large library it can take a while
  (the progress line shows how many photos have been found).
- Photos with no readable "date taken" are counted in year `unknown` — never guessed.
- Skip system folders on the Windows drive automatically.

## What it measures

- **Per drive:** letter, label, fixed/removable, filesystem, volume GUID, serial,
  capacity, free space, photo count, photo GB, photos with unknown date.
- **Per year** (from EXIF date taken, Windows Shell date taken as fallback):
  photo count, GB, and breakdown per drive.
- **Per format category:** `standard` (jpg/png/tiff/bmp/gif/webp), `heic`
  (heic/heif/avif), `raw` (dng/cr2/cr3/nef/arw/orf/rw2/raf/pef/srw/...).
- **Duplicate estimate:** groups by size → SHA-256 of first + last 64 KiB + size →
  full SHA-256 only on partial matches. Reports duplicate groups, files in groups,
  reclaimable GB, cross-drive groups, and **single-copy GB** (content that exists
  on only one drive).
- **Folder samples:** top 25 leaf folder names by photo count and top 50 top-level
  folders per drive (count + GB).
- **Scan errors:** count and first 25 samples (locked/unreadable/long paths).

## Output schema (JSON, `schemaVersion: 1`)

```jsonc
{
  "schemaVersion": 1,
  "generatedAt": "2026-12-21T16:00:00",
  "totals": { "photos": 0, "gb": 0, "foldersSeen": 0, "scanSeconds": 0, "scanErrors": 0 },
  "drives": [
    { "letter": "D:", "label": "Foto-HDD 1", "driveType": "Removable",
      "fileSystem": "NTFS", "volumeGuid": "\\\\?\\Volume{...}\\", "serial": "1A2B3C4D",
      "sizeGB": 3726.0, "freeGB": 810.5, "photos": 0, "photoGB": 0, "unknownDate": 0 }
  ],
  "formats": [ { "category": "standard", "photos": 0, "gb": 0 } ],
  "dateSources": [ { "source": "exif", "photos": 0 } ],
  "years": [
    { "year": "2024", "photos": 0, "gb": 0, "byDrive": { "D:": { "photos": 0, "gb": 0 } } }
  ],
  "duplicates": {
    "computed": true, "groups": 0, "filesInGroups": 0,
    "reclaimableBytes": 0, "reclaimableGB": 0,
    "singleCopyBytes": 0, "singleCopyGB": 0,
    "uniqueContents": 0, "crossDriveGroups": 0, "hashErrors": 0
  },
  "folderSamples": {
    "leafNames": [ { "folderName": "Vakantie", "photos": 0, "drives": "D:,E:" } ],
    "topFolders": [ { "drive": "D:", "topFolder": "Foto's", "photos": 0, "gb": 0 } ]
  },
  "scanErrors": { "count": 0, "samples": [ { "path": "...", "error": "..." } ] }
}
```

CSV files: `drive-summary.csv`, `year-summary.csv`, `folder-samples.csv`,
`duplicates.csv` (first 1000 duplicate groups, with up to 4 sample paths each).
