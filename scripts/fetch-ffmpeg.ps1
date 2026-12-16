# SPDX-FileCopyrightText: 2026 lord007bit
# SPDX-License-Identifier: GPL-3.0-or-later

# FilmSutra - pinned BtbN FFmpeg sidecar fetcher (PLAN ?3.4).
#
# Downloads an EXACT BtbN win64-gpl build, verifies SHA-256 when a pin
# is present, and stages ffmpeg.exe + ffprobe.exe as Tauri sidecars:
#   src-tauri/binaries/ffmpeg-x86_64-pc-windows-msvc.exe
#   src-tauri/binaries/ffprobe-x86_64-pc-windows-msvc.exe
#
# PIN POLICY (Gate 2 review fix 1 - no rolling URLs):
#   BtbN retention (their README): daily autobuilds are DELETED after 14 days
#   and the floating "latest" release rewrites its assets in place - pinning
#   either breaks builds within ~2 weeks. The LAST build of each month is
#   kept for TWO YEARS, so we pin a monthly tag:
#     release : autobuild-2026-11-30-12-45   (November 2026 monthly, kept to 2028-11)
#     asset   : ffmpeg-n8.1.3-1018-g945159fc5b-win64-gpl-8.1.zip  (FFmpeg 8.1 release branch, static GPL)
#               Branch note: the 9.1-branch assets of the same monthlies were
#               probed WITHOUT the libplacebo filter (the strict release guard
#               would refuse them); the 8.1-branch asset passes every required
#               filter + encoder (probe-libplacebo.yml, ALLPASS).
#   Re-pin procedure (before the 2-year window lapses, or to upgrade):
#     pick the newest tag named autobuild-YYYY-MM-31-* (or -30/-29) from
#     https://github.com/FFmpeg-Builds/ffmpeg-builds/releases , take its
#     *-win64-gpl-<branch>.zip release-branch asset, update the two constants
#     below, run -PrintHash, paste the hash.
#   Why not gyan.dev: choco/gyan "essentials" (what Windows CI installs) has
#   no libplacebo (observed in CI), and BtbN's build scripts are the ones that
#   ship 50-libplacebo.sh - the strict release guard in build.rs requires it.
#
# SHA-256 pinning: run once with -PrintHash to compute the hash of the pinned
# asset, then paste it into $PinnedSha256 below (fail-closed on mismatch).
# The app itself never downloads anything at runtime (offline guarantee).

param(
    [switch]$PrintHash,
    [switch]$Force
)

$ErrorActionPreference = "Stop"

$ReleaseTag  = "autobuild-2026-11-30-12-45"   # monthly tag - kept 2 years (BtbN retention policy)
$AssetName   = "ffmpeg-n8.1.3-1018-g945159fc5b-win64-gpl-8.1.zip"
$BaseUrl     = "https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/$ReleaseTag/$AssetName"

# SHA-256 of $AssetName (GitHub release-asset digest, sha256:69f58130...762264;
# equals -PrintHash output - ALLPASS: libplacebo/cas/deblock/hqdn3d/bwdif/
# eq/noise filters + libx264/libx265 encoders, probed by probe-libplacebo.yml).
$PinnedSha256 = "69f58130894c67902d03a475cc3faec8ed621118f803b32a954d430035762264"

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
    $earlySha = (Get-FileHash -Algorithm SHA256 $FfmpegOut).Hash.ToLower()
    $earlyVer = (& $FfmpegOut -hide_banner -version 2>&1 | Select-Object -First 1)
    Write-Output "::notice title=fetch::early-exit exe_sha=$earlySha ver=$earlyVer"
    exit 0
}

New-Item -ItemType Directory -Force -Path $BinDir | Out-Null
New-Item -ItemType Directory -Force -Path $CacheDir | Out-Null

if (-not (Test-Path $ZipPath)) {
    Write-Host "Downloading $AssetName ..." -ForegroundColor Cyan
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    # curl.exe (ships with Windows 10+/runners): resumable, retries, no IE
    # engine - Invoke-WebRequest on a 200 MB asset is the fragile path.
    & curl.exe -fsSL --retry 3 --retry-delay 2 --connect-timeout 30 `
        -o $ZipPath $BaseUrl
    if ($LASTEXITCODE -ne 0) {
        if (Test-Path $ZipPath) { Remove-Item -Force $ZipPath }
        throw "download failed (curl exit $LASTEXITCODE): $BaseUrl"
    }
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
    throw "SHA-256 MISMATCH - refusing to stage binaries. expected=$PinnedSha256 actual=$ActualSha256"
}
if ($PinnedSha256 -eq "") {
    Write-Warning "No SHA-256 pin configured yet - run with -PrintHash and paste the value into `$PinnedSha256 (PLAN ?3.4 fail-closed policy applies to release builds)."
}

Write-Host "Extracting ffmpeg.exe + ffprobe.exe ..." -ForegroundColor Cyan
$ExtractDir = Join-Path $CacheDir "extract"
if (Test-Path $ExtractDir) { Remove-Item -Recurse -Force $ExtractDir }
Expand-Archive -Path $ZipPath -DestinationPath $ExtractDir -Force

# Archive layout: <root>/bin/ffmpeg.exe, <root>/bin/ffprobe.exe.
# -Path is MANDATORY: without it Get-ChildItem recurses from the process cwd
# (the repo root in CI) and silently picks node_modules/@ffmpeg-installer's
# ancient ffmpeg.exe instead of the extracted sidecar.
$FfmpegSrc  = Get-ChildItem -Recurse -Path $ExtractDir -Filter "ffmpeg.exe"  | Select-Object -First 1
$FfprobeSrc = Get-ChildItem -Recurse -Path $ExtractDir -Filter "ffprobe.exe" | Select-Object -First 1
if (-not $FfmpegSrc -or -not $FfprobeSrc) {
    throw "ffmpeg.exe/ffprobe.exe not found inside the archive"
}
if ($FfmpegSrc.FullName -notlike "$ExtractDir*") {
    throw "extracted ffmpeg.exe resolved outside the extract dir: $($FfmpegSrc.FullName)"
}

Copy-Item $FfmpegSrc.FullName  $FfmpegOut  -Force
Copy-Item $FfprobeSrc.FullName $FfprobeOut -Force

$stagedSha = (Get-FileHash -Algorithm SHA256 $FfmpegOut).Hash.ToLower()
$stagedVer = (& $FfmpegOut -hide_banner -version 2>&1 | Select-Object -First 1)
Write-Output "::notice title=fetch::staged $AssetName zip_sha=$($ActualSha256.ToLower()) exe_sha=$stagedSha src=$($FfmpegSrc.FullName) ver=$stagedVer"

Write-Host ""
Write-Host "Staged sidecars (Tauri externalBin):" -ForegroundColor Green
& $FfmpegOut  -hide_banner -version | Select-Object -First 1
& $FfprobeOut -hide_banner -version | Select-Object -First 1

# PLAN ?3.4 build-time feature check (mirrors src-tauri/build.rs).
$filters = & $FfmpegOut -hide_banner -filters 2>&1 | Out-String
foreach ($f in @("libplacebo", "cas", "deblock", "hqdn3d", "bwdif")) {
    if ($filters -notmatch "\s$f\s") {
        Write-Warning "sidecar is missing required filter: $f"
    }
}
Write-Host "Feature check complete." -ForegroundColor Green
