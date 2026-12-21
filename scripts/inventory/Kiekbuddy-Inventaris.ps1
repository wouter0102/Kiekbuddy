<#
.SYNOPSIS
  Kiekbuddy inventory - read-only scan of all photo files on the PC's drives.
.DESCRIPTION
  Scans fixed and removable drives (or the drives passed with -Drives) for photo
  files and writes a JSON report plus CSV files to the output folder.
  Nothing on disk is modified. No admin rights are needed.

  Reports:
    - per drive: letter, label, filesystem, volume GUID, serial, capacity, free space
    - photo count and GB per year (EXIF "date taken"; unknown dates in bucket 0)
    - photo count and GB per format category (standard / heic / raw)
    - duplicate estimate (size -> partial hash -> full hash, SHA-256)
    - single-copy estimate (photos whose content exists on only one drive)
    - folder name samples (leaf folder names, top-level folders per drive)

  Works on Windows PowerShell 5.1 (built into Windows 10/11) and PowerShell 7+.
  Compatible with -NoShellDates (skip Windows Shell metadata lookups, faster)
  and -SkipDuplicates (skip hashing, fastest).

.EXAMPLE
  powershell -NoProfile -ExecutionPolicy Bypass -File .\Kiekbuddy-Inventaris.ps1
.EXAMPLE
  powershell -NoProfile -ExecutionPolicy Bypass -File .\Kiekbuddy-Inventaris.ps1 -Drives C,E,F,G,H,I
#>
[CmdletBinding()]
param(
    [string[]]$Drives,
    [string]$OutDir = (Join-Path ([Environment]::GetFolderPath('MyDocuments')) 'Kiekbuddy-inventaris'),
    [int]$SampleFolderCount = 25,
    [switch]$NoShellDates,
    [switch]$SkipDuplicates
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'Continue'
$script:Version = '1.0.0'

# ---------------------------------------------------------------------------
# Native helpers (C# 5 compatible so Windows PowerShell 5.1 can compile it)
# ---------------------------------------------------------------------------
Add-Type -AssemblyName System.Drawing
$nativeSource = @'
using System;
using System.Text;
using System.Runtime.InteropServices;
using System.Drawing;
using System.Globalization;

public static class KiekbuddyNative
{
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool GetVolumeNameForVolumeMountPointW(string lpszVolumeMountPoint, StringBuilder lpszVolumeName, uint cchBufferLength);

    public static string GetVolumeGuid(string root)
    {
        try
        {
            StringBuilder sb = new StringBuilder(128);
            if (GetVolumeNameForVolumeMountPointW(root, sb, (uint)sb.Capacity))
            {
                return sb.ToString();
            }
        }
        catch { }
        return "";
    }

    // Reads EXIF DateTimeOriginal (0x9003), DateTimeDigitized (0x9004), DateTime (0x0132).
    // Returns "yyyy-MM-ddTHH:mm:ss" or "" when no valid date is found.
    public static string GetExifDate(string path)
    {
        try
        {
            using (Image img = Image.FromFile(path))
            {
                int[] ids = new int[] { 0x9003, 0x9004, 0x0132 };
                PropertyItem[] items = img.PropertyItems;
                for (int k = 0; k < ids.Length; k++)
                {
                    for (int i = 0; i < items.Length; i++)
                    {
                        if (items[i].Id == ids[k] && items[i].Value != null && items[i].Value.Length >= 19)
                        {
                            string s = Encoding.ASCII.GetString(items[i].Value).Trim('\0', ' ', '\r', '\n');
                            if (s.Length >= 19)
                            {
                                DateTime dt;
                                if (DateTime.TryParseExact(s.Substring(0, 19), "yyyy:MM:dd HH:mm:ss", CultureInfo.InvariantCulture, DateTimeStyles.None, out dt))
                                {
                                    if (dt.Year >= 1970 && dt.Year <= 2100)
                                    {
                                        return dt.ToString("yyyy-MM-ddTHH:mm:ss", CultureInfo.InvariantCulture);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        catch { }
        return "";
    }
}
'@
if (-not ('KiekbuddyNative' -as [type])) {
    Add-Type -TypeDefinition $nativeSource -ReferencedAssemblies 'System.Drawing' -Language CSharp
}

# ---------------------------------------------------------------------------
# Constants and small helpers
# ---------------------------------------------------------------------------
$ExtCategory = @{}
foreach ($e in @('.jpg', '.jpeg', '.png', '.tif', '.tiff', '.bmp', '.gif', '.webp')) { $ExtCategory[$e] = 'standard' }
foreach ($e in @('.heic', '.heif', '.avif')) { $ExtCategory[$e] = 'heic' }
foreach ($e in @('.dng', '.cr2', '.cr3', '.nef', '.arw', '.orf', '.rw2', '.raf', '.pef', '.srw', '.3fr', '.iiq', '.x3f')) { $ExtCategory[$e] = 'raw' }

$SkipAny = @('$RECYCLE.BIN', 'System Volume Information')
$SkipTop = @(
    'Windows', 'Program Files', 'Program Files (x86)', 'ProgramData', '$Recycle.Bin',
    'System Volume Information', 'Recovery', 'PerfLogs', 'MSOCache', 'Config.Msi',
    'Documents and Settings', '$WinREAgent', '$Windows.~BT', '$Windows.~WS', 'OneDriveTemp'
)

function Format-GB([double]$bytes) {
    if ($null -eq $bytes) { return 0 }
    return [math]::Round($bytes / 1GB, 2)
}

# ---------------------------------------------------------------------------
# Windows Shell fallback for dates on formats GDI+ cannot decode (HEIC, RAW, WEBP)
# ---------------------------------------------------------------------------
$script:ShellApp = $null
$script:ShellFolder = $null
$script:ShellFolderPath = $null

function Get-ShellDateTaken {
    param([string]$FullPath)
    if ($NoShellDates) { return $null }
    try {
        if ($null -eq $script:ShellApp) {
            $script:ShellApp = New-Object -ComObject Shell.Application
        }
        $dir = [System.IO.Path]::GetDirectoryName($FullPath)
        if ($script:ShellFolderPath -ne $dir) {
            $script:ShellFolder = $script:ShellApp.Namespace($dir)
            $script:ShellFolderPath = $dir
        }
        if ($null -eq $script:ShellFolder) { return $null }
        $item = $script:ShellFolder.ParseName([System.IO.Path]::GetFileName($FullPath))
        if ($null -eq $item) { return $null }
        $v = $item.ExtendedProperty('System.Photo.DateTaken')
        if ($null -eq $v) { return $null }
        $dt = $null
        if ($v -is [datetime]) { $dt = $v }
        else { try { $dt = [datetime]$v } catch { return $null } }
        if ($dt.Year -ge 1970 -and $dt.Year -le 2100) { return $dt }
    } catch { }
    return $null
}

# ---------------------------------------------------------------------------
# Hashing
# ---------------------------------------------------------------------------
function Get-PartialHash {
    param([string]$Path, [long]$Size)
    $sha = [System.Security.Cryptography.SHA256]::Create()
    $fs = $null
    try {
        $fs = [System.IO.File]::Open($Path, [System.IO.FileMode]::Open, [System.IO.FileAccess]::Read, [System.IO.FileShare]::ReadWrite)
        $chunk = 65536
        $firstLen = [int][math]::Min([long]$chunk, $Size)
        $buf = New-Object byte[] $firstLen
        $read = 0
        while ($read -lt $firstLen) {
            $n = $fs.Read($buf, $read, $firstLen - $read)
            if ($n -le 0) { break }
            $read += $n
        }
        [void]$sha.TransformBlock($buf, 0, $read, $null, 0)
        if ($Size -gt $chunk) {
            $tailLen = [int][math]::Min([long]$chunk, ($Size - $chunk))
            [void]$fs.Seek(-$tailLen, [System.IO.SeekOrigin]::End)
            $buf2 = New-Object byte[] $tailLen
            $read2 = 0
            while ($read2 -lt $tailLen) {
                $n = $fs.Read($buf2, $read2, $tailLen - $read2)
                if ($n -le 0) { break }
                $read2 += $n
            }
            [void]$sha.TransformBlock($buf2, 0, $read2, $null, 0)
        }
        $sizeBytes = [BitConverter]::GetBytes([long]$Size)
        [void]$sha.TransformBlock($sizeBytes, 0, 8, $null, 0)
        [void]$sha.TransformFinalBlock((New-Object byte[] 0), 0, 0)
        return [BitConverter]::ToString($sha.Hash).Replace('-', '').ToLowerInvariant()
    } catch {
        return 'ERR'
    } finally {
        if ($null -ne $fs) { $fs.Dispose() }
        $sha.Dispose()
    }
}

function Get-FullHash {
    param([string]$Path)
    $sha = [System.Security.Cryptography.SHA256]::Create()
    $fs = $null
    try {
        $fs = [System.IO.File]::Open($Path, [System.IO.FileMode]::Open, [System.IO.FileAccess]::Read, [System.IO.FileShare]::ReadWrite)
        $buf = New-Object byte[] 1048576
        while ($true) {
            $n = $fs.Read($buf, 0, $buf.Length)
            if ($n -le 0) { break }
            [void]$sha.TransformBlock($buf, 0, $n, $null, 0)
        }
        [void]$sha.TransformFinalBlock((New-Object byte[] 0), 0, 0)
        return [BitConverter]::ToString($sha.Hash).Replace('-', '').ToLowerInvariant()
    } catch {
        return 'ERR'
    } finally {
        if ($null -ne $fs) { $fs.Dispose() }
        $sha.Dispose()
    }
}

# ---------------------------------------------------------------------------
# Drive list
# ---------------------------------------------------------------------------
Write-Host ''
Write-Host 'Kiekbuddy inventory' -ForegroundColor Cyan
Write-Host ('Read-only scan. Nothing on disk is changed. Output: ' + $OutDir)

$allDisks = @(Get-CimInstance -ClassName Win32_LogicalDisk -ErrorAction Stop)
$selected = @()
if ($Drives -and $Drives.Count -gt 0) {
    foreach ($d in $Drives) {
        $letter = $d.Trim().TrimEnd('\', ':', '/')
        if ($letter.Length -gt 1) { $letter = $letter.Substring(0, 1) }
        $letter = $letter.ToUpperInvariant()
        $disk = $allDisks | Where-Object { $_.DeviceID -eq ($letter + ':') } | Select-Object -First 1
        if ($null -eq $disk) { Write-Warning ("Drive {0}: not found, skipped." -f $letter); continue }
        if ($disk.DriveType -notin @(2, 3)) { Write-Warning ("Drive {0}: is not a fixed or removable disk, skipped." -f $letter); continue }
        $selected += $disk
    }
} else {
    $selected = @($allDisks | Where-Object { $_.DriveType -in @(2, 3) })
}

if ($selected.Count -eq 0) { Write-Error 'No drives to scan.'; exit 1 }

$driveInfos = @()
foreach ($disk in $selected) {
    $root = $disk.DeviceID + '\'
    $guid = ''
    try { $guid = [KiekbuddyNative]::GetVolumeGuid($root) } catch { $guid = '' }
    $driveInfos += [PSCustomObject]@{
        Letter    = $disk.DeviceID
        Root      = $root
        Label     = [string]$disk.VolumeName
        FileSystem= [string]$disk.FileSystem
        DriveType = $(if ($disk.DriveType -eq 2) { 'Removable' } else { 'Fixed' })
        VolumeGuid= $guid
        Serial    = [string]$disk.VolumeSerialNumber
        SizeBytes = [long]$disk.Size
        FreeBytes = [long]$disk.FreeSpace
        IsSystem  = (Test-Path -LiteralPath (Join-Path $root 'Windows\System32\kernel32.dll'))
    }
}

# ---------------------------------------------------------------------------
# Scan
# ---------------------------------------------------------------------------
$photos = New-Object System.Collections.Generic.List[object]
$errors = New-Object System.Collections.Generic.List[object]
$script:FilesSeen = 0
$script:DirsSeen = 0
$script:TotalDirsEstimate = 0
$script:StartTime = Get-Date

function Add-ScanError([string]$Path, [string]$Message) {
    if ($errors.Count -lt 200) {
        $errors.Add([PSCustomObject]@{ Path = $Path; Error = $Message }) | Out-Null
    } else {
        $script:ErrorCountExtra++
    }
}
$script:ErrorCountExtra = 0

foreach ($di in $driveInfos) {
    Write-Host ''
    Write-Host ("Scanning {0} {1} ({2}, {3} GB free of {4} GB) ..." -f $di.Letter, $di.Label, $di.DriveType, (Format-GB $di.FreeBytes), (Format-GB $di.SizeBytes))
    $stack = New-Object System.Collections.Stack
    $stack.Push($di.Root)
    $rootLen = $di.Root.Length

    while ($stack.Count -gt 0) {
        $dir = [string]$stack.Pop()

        try {
            $subdirs = [System.IO.Directory]::GetDirectories($dir)
        } catch {
            Add-ScanError $dir $_.Exception.Message
            $subdirs = @()
        }
        foreach ($sd in $subdirs) {
            $leaf = [System.IO.Path]::GetFileName($sd)
            if ($SkipAny -contains $leaf) { continue }
            $isTop = ($dir.Length -eq $rootLen)
            if ($isTop -and $di.IsSystem -and ($SkipTop -contains $leaf)) { continue }
            try {
                $attr = [System.IO.File]::GetAttributes($sd)
                if (($attr -band [System.IO.FileAttributes]::ReparsePoint) -ne 0) { continue }
            } catch {
                Add-ScanError $sd $_.Exception.Message
                continue
            }
            $stack.Push($sd)
        }

        try {
            $files = [System.IO.Directory]::GetFiles($dir)
        } catch {
            Add-ScanError $dir $_.Exception.Message
            $files = @()
        }
        foreach ($f in $files) {
            $ext = [System.IO.Path]::GetExtension($f).ToLowerInvariant()
            if (-not $ExtCategory.ContainsKey($ext)) { continue }
            $cat = $ExtCategory[$ext]
            try {
                $fi = New-Object System.IO.FileInfo($f)
                $size = [long]$fi.Length
            } catch {
                Add-ScanError $f $_.Exception.Message
                continue
            }
            $takenAt = ''
            $src = 'none'
            if ($cat -eq 'standard' -and $ext -ne '.webp') {
                try { $takenAt = [string][KiekbuddyNative]::GetExifDate($f) } catch { $takenAt = '' }
                if ($takenAt) { $src = 'exif' }
            }
            if (-not $takenAt -and -not $NoShellDates) {
                $d = Get-ShellDateTaken $f
                if ($null -ne $d) {
                    $takenAt = $d.ToString('yyyy-MM-ddTHH:mm:ss')
                    $src = 'shell'
                }
            }
            $year = 0
            if ($takenAt) { $year = [int]$takenAt.Substring(0, 4) }
            $folder = [System.IO.Path]::GetDirectoryName($f)
            $leafName = [System.IO.Path]::GetFileName($folder)
            $rel = $f.Substring($rootLen)
            $parts = $rel.Split('\')
            $top = ''
            if ($parts.Length -gt 1) { $top = $parts[0] }
            $photos.Add([PSCustomObject]@{
                Drive      = $di.Letter
                Root       = $di.Root
                FullName   = $f
                Folder     = $folder
                LeafFolder = $leafName
                TopFolder  = $top
                Name       = [System.IO.Path]::GetFileName($f)
                Ext        = $ext
                Category   = $cat
                Size       = $size
                TakenAt    = $takenAt
                Year       = $year
                DateSource = $src
                Partial    = $null
                Full       = $null
            }) | Out-Null

            $script:FilesSeen++
            if (($script:FilesSeen % 200) -eq 0) {
                $elapsed = (Get-Date) - $script:StartTime
                Write-Progress -Activity 'Kiekbuddy inventory' -Status ("Drive {0}: {1} photos found ({2} folders seen)" -f $di.Letter, $script:FilesSeen, $script:DirsSeen) -CurrentOperation $dir -PercentComplete -1
            }
        }
        $script:DirsSeen++
    }
    Write-Progress -Activity 'Kiekbuddy inventory' -Completed
    $onDrive = @($photos | Where-Object { $_.Drive -eq $di.Letter })
    $driveBytes = 0
    foreach ($p in $onDrive) { $driveBytes += $p.Size }
    Write-Host ("  -> {0} photos, {1} GB" -f $onDrive.Count, (Format-GB $driveBytes))
}
Write-Progress -Activity 'Kiekbuddy inventory' -Completed

$scanSeconds = [math]::Round(((Get-Date) - $script:StartTime).TotalSeconds, 1)
Write-Host ''
Write-Host ("Found {0} photo files in {1} seconds. Analysing..." -f $photos.Count, $scanSeconds)

# ---------------------------------------------------------------------------
# Summaries: drives, formats, years
# ---------------------------------------------------------------------------
$driveSummary = @()
foreach ($di in $driveInfos) {
    $onDrive = @($photos | Where-Object { $_.Drive -eq $di.Letter })
    $bytes = 0; $unknown = 0
    foreach ($p in $onDrive) { $bytes += $p.Size; if ($p.Year -eq 0) { $unknown++ } }
    $driveSummary += [PSCustomObject]@{
        letter          = $di.Letter
        label           = $di.Label
        driveType       = $di.DriveType
        fileSystem      = $di.FileSystem
        volumeGuid      = $di.VolumeGuid
        serial          = $di.Serial
        sizeGB          = Format-GB $di.SizeBytes
        freeGB          = Format-GB $di.FreeBytes
        photos          = $onDrive.Count
        photoGB         = Format-GB $bytes
        unknownDate     = $unknown
    }
}

$formatSummary = @()
foreach ($cat in @('standard', 'heic', 'raw')) {
    $onCat = @($photos | Where-Object { $_.Category -eq $cat })
    $bytes = 0
    foreach ($p in $onCat) { $bytes += $p.Size }
    $formatSummary += [PSCustomObject]@{ category = $cat; photos = $onCat.Count; gb = Format-GB $bytes }
}

# Years per drive
$yearDrive = @{}
foreach ($p in $photos) {
    $key = ('{0}|{1}' -f $p.Year, $p.Drive)
    if (-not $yearDrive.ContainsKey($key)) { $yearDrive[$key] = @{ Photos = 0; Bytes = [long]0 } }
    $yearDrive[$key].Photos++
    $yearDrive[$key].Bytes += $p.Size
}
$allYears = @{}
foreach ($p in $photos) {
    if (-not $allYears.ContainsKey($p.Year)) { $allYears[$p.Year] = @{ Photos = 0; Bytes = [long]0 } }
    $allYears[$p.Year].Photos++
    $allYears[$p.Year].Bytes += $p.Size
}
$yearSummary = @()
foreach ($y in ($allYears.Keys | Sort-Object)) {
    $byDrive = @{}
    foreach ($di in $driveInfos) {
        $k = ('{0}|{1}' -f $y, $di.Letter)
        if ($yearDrive.ContainsKey($k)) {
            $byDrive[$di.Letter] = [PSCustomObject]@{ photos = $yearDrive[$k].Photos; gb = Format-GB $yearDrive[$k].Bytes }
        }
    }
    $yearSummary += [PSCustomObject][ordered]@{
        year     = $(if ($y -eq 0) { 'unknown' } else { [string]$y })
        photos   = $allYears[$y].Photos
        gb       = Format-GB $allYears[$y].Bytes
        byDrive  = $byDrive
    }
}

# Date source counts
$dsSummary = @()
foreach ($ds in @('exif', 'shell', 'none')) {
    $c = @($photos | Where-Object { $_.DateSource -eq $ds }).Count
    $dsSummary += [PSCustomObject]@{ source = $ds; photos = $c }
}

# ---------------------------------------------------------------------------
# Folder samples
# ---------------------------------------------------------------------------
$leafCounts = @{}
$topCounts = @{}
foreach ($p in $photos) {
    if ($p.LeafFolder) {
        $k = $p.LeafFolder.ToLowerInvariant()
        if (-not $leafCounts.ContainsKey($k)) { $leafCounts[$k] = @{ Name = $p.LeafFolder; Photos = 0; Drives = @{} } }
        $leafCounts[$k].Photos++
        $leafCounts[$k].Drives[$p.Drive] = $true
    }
    if ($p.TopFolder) {
        $k2 = $p.Drive + '|' + $p.TopFolder.ToLowerInvariant()
        if (-not $topCounts.ContainsKey($k2)) { $topCounts[$k2] = @{ Drive = $p.Drive; Name = $p.TopFolder; Photos = 0; Bytes = [long]0 } }
        $topCounts[$k2].Photos++
        $topCounts[$k2].Bytes += $p.Size
    }
}
$leafSamples = @($leafCounts.Values | Sort-Object { $_.Photos } -Descending | Select-Object -First $SampleFolderCount | ForEach-Object {
    [PSCustomObject]@{ folderName = $_.Name; photos = $_.Photos; drives = (@($_.Drives.Keys | Sort-Object) -join ',') }
})
$topSamples = @($topCounts.Values | Sort-Object { $_.Photos } -Descending | Select-Object -First ($SampleFolderCount * 2) | ForEach-Object {
    [PSCustomObject]@{ drive = $_.Drive; topFolder = $_.Name; photos = $_.Photos; gb = Format-GB $_.Bytes }
})

# ---------------------------------------------------------------------------
# Duplicate estimate
# ---------------------------------------------------------------------------
$dupStats = [ordered]@{
    computed           = $false
    groups             = 0
    filesInGroups      = 0
    reclaimableBytes   = [long]0
    reclaimableGB      = 0
    singleCopyBytes    = [long]0
    singleCopyGB       = 0
    uniqueContents     = 0
    crossDriveGroups   = 0
    hashErrors         = 0
}
$dupRows = New-Object System.Collections.Generic.List[object]

if (-not $SkipDuplicates -and $photos.Count -gt 0) {
    Write-Host 'Checking duplicates (size -> partial hash -> full hash)...'
    $sizeGroups = @{}
    foreach ($p in $photos) {
        $k = [string]$p.Size
        if (-not $sizeGroups.ContainsKey($k)) { $sizeGroups[$k] = New-Object System.Collections.ArrayList }
        [void]$sizeGroups[$k].Add($p)
    }

    # Files whose size is unique are unique content immediately.
    $candidateCount = 0
    foreach ($k in $sizeGroups.Keys) {
        if ($sizeGroups[$k].Count -eq 1) {
            $dupStats.uniqueContents++
            $dupStats.singleCopyBytes += [long]$sizeGroups[$k][0].Size
        } else {
            $candidateCount += $sizeGroups[$k].Count
        }
    }
    Write-Host ("   {0} files share a size with another file; hashing those..." -f $candidateCount)

    $partialGroups = @{}
    $done = 0
    foreach ($k in $sizeGroups.Keys) {
        $arr = $sizeGroups[$k]
        if ($arr.Count -lt 2) { continue }
        foreach ($p in $arr) {
            $p.Partial = Get-PartialHash -Path $p.FullName -Size $p.Size
            if ($p.Partial -eq 'ERR') { $dupStats.hashErrors++ }
            $pk = [string]$p.Size + '|' + [string]$p.Partial
            if (-not $partialGroups.ContainsKey($pk)) { $partialGroups[$pk] = New-Object System.Collections.ArrayList }
            [void]$partialGroups[$pk].Add($p)
            $done++
            if (($done % 50) -eq 0) {
                Write-Progress -Activity 'Kiekbuddy inventory - duplicates' -Status ("Partial hash: {0} of {1}" -f $done, $candidateCount) -PercentComplete -1
            }
        }
    }

    $fullGroups = @{}
    $fullTodo = 0
    foreach ($pk in $partialGroups.Keys) {
        if ($partialGroups[$pk].Count -gt 1) { $fullTodo += $partialGroups[$pk].Count } else {
            $dupStats.uniqueContents++
            $dupStats.singleCopyBytes += [long]$partialGroups[$pk][0].Size
        }
    }
    Write-Host ("   {0} files share a partial hash; computing full hashes..." -f $fullTodo)
    $done = 0
    foreach ($pk in $partialGroups.Keys) {
        $arr = $partialGroups[$pk]
        if ($arr.Count -lt 2) { continue }
        foreach ($p in $arr) {
            $p.Full = Get-FullHash -Path $p.FullName
            if ($p.Full -eq 'ERR') { $dupStats.hashErrors++ }
            $fk = [string]$p.Full
            if (-not $fullGroups.ContainsKey($fk)) { $fullGroups[$fk] = New-Object System.Collections.ArrayList }
            [void]$fullGroups[$fk].Add($p)
            $done++
            if (($done % 25) -eq 0) {
                Write-Progress -Activity 'Kiekbuddy inventory - duplicates' -Status ("Full hash: {0} of {1}" -f $done, $fullTodo) -PercentComplete -1
            }
        }
    }
    Write-Progress -Activity 'Kiekbuddy inventory - duplicates' -Completed

    foreach ($fk in $fullGroups.Keys) {
        $arr = $fullGroups[$fk]
        $dupStats.uniqueContents++
        if ($arr.Count -eq 1 -or $fk -eq 'ERR') {
            $dupStats.singleCopyBytes += [long]$arr[0].Size
            continue
        }
        $drives = @{}
        foreach ($p in $arr) { $drives[$p.Drive] = $true }
        $driveList = @($drives.Keys | Sort-Object)
        $size = [long]$arr[0].Size
        $reclaim = $size * ($arr.Count - 1)
        $dupStats.groups++
        $dupStats.filesInGroups += $arr.Count
        $dupStats.reclaimableBytes += $reclaim
        if ($driveList.Count -gt 1) { $dupStats.crossDriveGroups++ }
        if ($driveList.Count -eq 1) { $dupStats.singleCopyBytes += $size }
        if ($dupRows.Count -lt 1000) {
            $samples = @($arr | Select-Object -First 4 | ForEach-Object { $_.FullName }) -join ' | '
            $dupRows.Add([PSCustomObject]@{
                hash      = $fk
                sizeBytes = $size
                sizeGB    = Format-GB $size
                copies    = $arr.Count
                drives    = ($driveList -join ',')
                samples   = $samples
            }) | Out-Null
        }
    }
    $dupStats.computed = $true
    $dupStats.reclaimableGB = Format-GB $dupStats.reclaimableBytes
    $dupStats.singleCopyGB = Format-GB $dupStats.singleCopyBytes
}

# ---------------------------------------------------------------------------
# Write reports
# ---------------------------------------------------------------------------
if (-not (Test-Path -LiteralPath $OutDir)) { New-Item -ItemType Directory -Path $OutDir -Force | Out-Null }
$stamp = Get-Date -Format 'yyyyMMdd-HHmmss'

$report = [ordered]@{
    schemaVersion = 1
    scriptVersion = $script:Version
    generatedAt   = (Get-Date).ToString('yyyy-MM-ddTHH:mm:ss')
    computer      = $env:COMPUTERNAME
    user          = $env:USERNAME
    options       = [ordered]@{ shellDates = (-not $NoShellDates); duplicates = (-not $SkipDuplicates); sampleFolderCount = $SampleFolderCount }
    totals        = [ordered]@{
        photos        = $photos.Count
        gb            = Format-GB (($photos | Measure-Object -Property Size -Sum).Sum)
        foldersSeen   = $script:DirsSeen
        scanSeconds   = $scanSeconds
        scanErrors    = ($errors.Count + $script:ErrorCountExtra)
    }
    drives        = $driveSummary
    formats       = $formatSummary
    dateSources   = $dsSummary
    years         = $yearSummary
    duplicates    = $dupStats
    folderSamples = [ordered]@{ leafNames = $leafSamples; topFolders = $topSamples }
    scanErrors    = [ordered]@{ count = ($errors.Count + $script:ErrorCountExtra); samples = @($errors | Select-Object -First 25) }
}

$jsonPath = Join-Path $OutDir ("kiekbuddy-inventaris-{0}.json" -f $stamp)
$report | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath $jsonPath -Encoding UTF8

$csvDrive = Join-Path $OutDir 'drive-summary.csv'
$csvYear = Join-Path $OutDir 'year-summary.csv'
$csvFolder = Join-Path $OutDir 'folder-samples.csv'
$csvDup = Join-Path $OutDir 'duplicates.csv'

$driveSummary | Export-Csv -LiteralPath $csvDrive -NoTypeInformation -Encoding UTF8
$yearSummary | ForEach-Object {
    [PSCustomObject]@{ year = $_.year; photos = $_.photos; gb = $_.gb }
} | Export-Csv -LiteralPath $csvYear -NoTypeInformation -Encoding UTF8
$leafSamples | Export-Csv -LiteralPath $csvFolder -NoTypeInformation -Encoding UTF8
if ($dupRows.Count -gt 0) {
    $dupRows | Export-Csv -LiteralPath $csvDup -NoTypeInformation -Encoding UTF8
} else {
    @([PSCustomObject]@{ hash = ''; sizeBytes = 0; sizeGB = 0; copies = 0; drives = ''; samples = '' }) | Export-Csv -LiteralPath $csvDup -NoTypeInformation -Encoding UTF8
}

# ---------------------------------------------------------------------------
# Console summary
# ---------------------------------------------------------------------------
Write-Host ''
Write-Host 'Drives' -ForegroundColor Cyan
$driveSummary | Format-Table letter, label, driveType, sizeGB, freeGB, photos, photoGB, unknownDate -AutoSize | Out-String -Width 200 | Write-Host

Write-Host 'Photos per year' -ForegroundColor Cyan
$yearSummary | ForEach-Object { [PSCustomObject]@{ year = $_.year; photos = $_.photos; gb = $_.gb } } | Format-Table -AutoSize | Out-String -Width 200 | Write-Host

Write-Host 'Formats' -ForegroundColor Cyan
$formatSummary | Format-Table category, photos, gb -AutoSize | Out-String -Width 200 | Write-Host

if ($dupStats.computed) {
    Write-Host 'Duplicates' -ForegroundColor Cyan
    Write-Host ("  duplicate groups: {0} ({1} files, {2} GB reclaimable, {3} groups span multiple drives)" -f $dupStats.groups, $dupStats.filesInGroups, $dupStats.reclaimableGB, $dupStats.crossDriveGroups)
    Write-Host ("  single-copy content: {0} GB ({1} unique contents total)" -f $dupStats.singleCopyGB, $dupStats.uniqueContents)
    if ($dupStats.hashErrors -gt 0) { Write-Host ("  hash errors (unreadable/locked): {0}" -f $dupStats.hashErrors) -ForegroundColor Yellow }
}

Write-Host ''
Write-Host ("Done in {0} s. Report: {1}" -f [math]::Round(((Get-Date) - $script:StartTime).TotalSeconds, 1), $jsonPath) -ForegroundColor Green
Write-Host ("CSV files: {0}, {1}, {2}, {3}" -f $csvDrive, $csvYear, $csvFolder, $csvDup)
