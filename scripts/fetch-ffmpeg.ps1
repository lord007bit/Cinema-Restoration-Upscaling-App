# FilmSutra — pinned BtbN FFmpeg sidecar fetcher (PLAN §3.4).
#
# Downloads an EXACT dated BtbN win64-gpl build, verifies SHA-256 when a pin
# is present, and stages ffmpeg.exe + ffprobe.exe as Tauri sidecars:
#   src-tauri/binaries/ffmpeg-x86_64-pc-windows-msvc.exe
#   src-tauri/binaries/ffprobe-x86_64-pc-windows-msvc.exe
#
# Pinned release (autobuild 2026-12-13): asset
#   ffmpeg-n8.1.4-18-g22b33bc196-win64-gpl.zip
#
# SHA-256 pinning: run once with -PrintHash to compute the hash of the pinned
# asset, then paste it into $PinnedSha256 below (fail-closed on mismatch).
# The app itself never downloads anything at runtime (offline guarantee).

param(
    [switch]$PrintHash,
    [switch]$Force
)

$ErrorActionPreference = "Stop"

$ReleaseTag  = "autobuild-2026-12-13-12-49"
$AssetName   = "ffmpeg-n8.1.4-18-g22b33bc196-win64-gpl.zip"
$BaseUrl     = "https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/$ReleaseTag/$AssetName"

# TODO(pin): paste the SHA-256 of $AssetName here (see -PrintHash).
$PinnedSha256 = ""

$RepoRoot    = Split-Path -Parent $PSScriptRoot
$BinDir      = Join-Path $RepoRoot "src-tauri\binaries"
$CacheDir    = Join-Path $RepoRoot "src-tauri\.fetch-cache"
$ZipPath     = Join-Path $CacheDir $AssetName

$TargetTriple = "x86_64-pc-windows-msvc"
$FfmpegOut    = Join-Path $BinDir "ffmpeg-$TargetTriple.exe"
$FfprobeOut   = Join-Path $BinDir "ffprobe-$TargetTriple.exe"

if ((Test-Path $FfmpegOut) -and (Test-Path $FfprobeOut) -and -not $Force) {
    Write-Host "Sidecars already staged:" -ForegroundColor Green
    Write-Host "  $FfmpegOut"
    Write-Host "  $FfprobeOut"
    Write-Host "Use -Force to re-fetch."
    exit 0
}

New-Item -ItemType Directory -Force -Path $BinDir | Out-Null
New-Item -ItemType Directory -Force -Path $CacheDir | Out-Null

if (-not (Test-Path $ZipPath)) {
    Write-Host "Downloading $AssetName ..." -ForegroundColor Cyan
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    Invoke-WebRequest -Uri $BaseUrl -OutFile $ZipPath -UseBasicParsing
} else {
    Write-Host "Using cached $ZipPath" -ForegroundColor DarkGray
}

$ActualSha256 = (Get-FileHash -Algorithm SHA256 $ZipPath).Hash.ToLower()
Write-Host "SHA-256: $ActualSha256"

if ($PrintHash) {
    Write-Host ""
    Write-Host "Paste this into `$PinnedSha256 in scripts/fetch-ffmpeg.ps1:" -ForegroundColor Yellow
    Write-Host $ActualSha256 -ForegroundColor Yellow
    exit 0
}

if ($PinnedSha256 -ne "" -and $ActualSha256 -ne $PinnedSha256.ToLower()) {
    throw "SHA-256 MISMATCH — refusing to stage binaries. expected=$PinnedSha256 actual=$ActualSha256"
}
if ($PinnedSha256 -eq "") {
    Write-Warning "No SHA-256 pin configured yet — run with -PrintHash and paste the value into `$PinnedSha256 (PLAN §3.4 fail-closed policy applies to release builds)."
}

Write-Host "Extracting ffmpeg.exe + ffprobe.exe ..." -ForegroundColor Cyan
$ExtractDir = Join-Path $CacheDir "extract"
if (Test-Path $ExtractDir) { Remove-Item -Recurse -Force $ExtractDir }
Expand-Archive -Path $ZipPath -DestinationPath $ExtractDir -Force

# Archive layout: <root>/bin/ffmpeg.exe, <root>/bin/ffprobe.exe
$FfmpegSrc  = Get-ChildItem -Recurse -Filter "ffmpeg.exe"  | Select-Object -First 1
$FfprobeSrc = Get-ChildItem -Recurse -Filter "ffprobe.exe" | Select-Object -First 1
if (-not $FfmpegSrc -or -not $FfprobeSrc) {
    throw "ffmpeg.exe/ffprobe.exe not found inside the archive"
}

Copy-Item $FfmpegSrc.FullName  $FfmpegOut  -Force
Copy-Item $FfprobeSrc.FullName $FfprobeOut -Force

Write-Host ""
Write-Host "Staged sidecars (Tauri externalBin):" -ForegroundColor Green
& $FfmpegOut  -hide_banner -version | Select-Object -First 1
& $FfprobeOut -hide_banner -version | Select-Object -First 1

# PLAN §3.4 build-time feature check (mirrors src-tauri/build.rs).
$filters = & $FfmpegOut -hide_banner -filters 2>&1 | Out-String
foreach ($f in @("libplacebo", "cas", "deblock", "hqdn3d", "bwdif")) {
    if ($filters -notmatch "\s$f\s") {
        Write-Warning "sidecar is missing required filter: $f"
    }
}
Write-Host "Feature check complete." -ForegroundColor Green
