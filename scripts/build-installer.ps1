# SPDX-FileCopyrightText: 2026 lord007bit
# SPDX-License-Identifier: GPL-3.0-or-later

# FilmSutra release packaging (Phase 6) - produces BOTH:
#   1. per-user NSIS installer (no admin, no PATH pollution)
#   2. self-contained portable ZIP (exe + pinned sidecar + shaders + licenses)
#
# Diagnostics: every failure path emits a GitHub Actions ::error annotation
# (release job logs are unreachable from the sandbox), and each phase emits
# a ::notice so a hard failure can be located even without error text.
#
# Prerequisites (run once per release machine):
#   1. Pin the sidecar (Gate-2 fix 1 - never a rolling URL):
#        powershell -File scripts/fetch-ffmpeg.ps1 -PrintHash
#      paste the hash into $PinnedSha256, re-run WITHOUT -PrintHash.
#   2. Node 22+ and the Rust MSVC toolchain.
#
# Usage:
#   powershell -ExecutionPolicy Bypass -File scripts/build-installer.ps1
#   powershell -File scripts/build-installer.ps1 -SkipSidecarCheck   # dev only

param(
    [switch]$SkipSidecarCheck
)

$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path -Parent $PSScriptRoot
$Triple   = "x86_64-pc-windows-msvc"
$Sidecar  = Join-Path $RepoRoot "src-tauri\binaries\ffmpeg-$Triple.exe"
$Ffprobe  = Join-Path $RepoRoot "src-tauri\binaries\ffprobe-$Triple.exe"

function Notice([string]$Msg) {
    Write-Output "::notice title=build-installer::$Msg"
}
function Fail([string]$Msg) {
    Write-Output "::error title=build-installer::$Msg"
    exit 1
}

Write-Host "== FilmSutra release build ==" -ForegroundColor Cyan

try {
    # ------------------------------------------------------ sidecar ----
    Notice "phase 1/4: sidecar check"
    if (-not ((Test-Path $Sidecar) -and (Test-Path $Ffprobe))) {
        if ($SkipSidecarCheck) { throw "Sidecar missing and -SkipSidecarCheck given." }
        Write-Host "Sidecar not staged - running scripts/fetch-ffmpeg.ps1 ..." -ForegroundColor Yellow
        & (Join-Path $PSScriptRoot "fetch-ffmpeg.ps1")
        if ($LASTEXITCODE -ne 0) { throw "fetch-ffmpeg.ps1 failed (exit $LASTEXITCODE)" }
    }
    if (-not $SkipSidecarCheck) {
        # Fail-closed for release builds: the pin must be configured (Fix 1/2).
        $fetchSrc = Get-Content -Raw (Join-Path $PSScriptRoot "fetch-ffmpeg.ps1")
        if ($fetchSrc -match '\$PinnedSha256\s*=\s*""') {
            throw "No SHA-256 pin in scripts/fetch-ffmpeg.ps1 - run fetch-ffmpeg.ps1 -PrintHash and paste the value first (release builds must be pinned)."
        }
        Write-Host "Sidecar SHA-256 pin present." -ForegroundColor Green
        # Identity instrumentation: which binary is actually being tested.
        $exeSha = (Get-FileHash -Algorithm SHA256 $Sidecar).Hash.ToLower()
        $exeVer = (& $Sidecar -hide_banner -version 2>&1 | Select-Object -First 1)
        Notice "sidecar=$Sidecar exe_sha=$exeSha ver=$exeVer"
        # Strict feature check (Fix 2): libplacebo must exist in the sidecar.
        # Mirrors src-tauri/build.rs: exact token match on the -filters list.
        $filters = & $Sidecar -hide_banner -filters 2>&1 | Out-String
        $ffExit = $LASTEXITCODE
        $tokens = @($filters -split '\s+' | Where-Object { $_ -ne '' })
        $hasLp = $tokens -contains 'libplacebo'
        Notice "ffmpeg -filters: exit=$ffExit tokens=$($tokens.Count) libplacebo=$hasLp"
        if (-not $hasLp) {
            $head = ($filters -replace '\s+', ' ').Trim()
            if ($head.Length -gt 1200) { $head = $head.Substring(0, 1200) }
            throw "Sidecar is missing libplacebo - refusing to package (release hard-fail, PLAN 3.4). ffmpeg -filters output: $head"
        }
        Write-Host "libplacebo present in sidecar." -ForegroundColor Green
    }

    # --------------------------------------------------- frontend + tauri
    Notice "phase 2/4: frontend deps + build (npm install, npm run build)"
    Push-Location $RepoRoot
    try {
        npm install
        if ($LASTEXITCODE -ne 0) { throw "npm install failed (exit $LASTEXITCODE)" }
        npm run build
        if ($LASTEXITCODE -ne 0) { throw "npm run build failed (exit $LASTEXITCODE)" }

        # bundle.targets = ["nsis"] in tauri.conf.json -> per-user installer.
        Notice "phase 3/4: tauri build (cargo release + NSIS bundling, ~10 min)"
        $tb = npx tauri build 2>&1
        $tbCode = $LASTEXITCODE
        $tb | ForEach-Object { Write-Host "$_" }
        # Full log as a CI artifact (job logs are unreachable from the sandbox).
        $logDir = Join-Path $RepoRoot "build-logs"
        New-Item -ItemType Directory -Force -Path $logDir | Out-Null
        $tb | Set-Content -Path (Join-Path $logDir "tauri-build.log")
        if ($tbCode -ne 0) {
            # Annotations truncate at newlines - collapse the tail to one line.
            $tail = (($tb | Select-Object -Last 30) -join ' | ') -replace '\s+', ' '
            if ($tail.Length -gt 3000) { $tail = $tail.Substring($tail.Length - 3000) }
            throw "npx tauri build failed (exit $tbCode): $tail"
        }
    }
    finally {
        Pop-Location
    }

    # --------------------------------------------------------- bundles ---
    Notice "phase 4/4: collecting NSIS installer + portable ZIP"
    $nsisDir = Join-Path $RepoRoot "src-tauri\target\release\bundle\nsis"
    $installer = Get-ChildItem -Path $nsisDir -Filter "*.exe" -ErrorAction SilentlyContinue |
        Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if (-not $installer) {
        $tree = (Get-ChildItem -Recurse (Join-Path $RepoRoot "src-tauri\target\release\bundle") -ErrorAction SilentlyContinue |
            ForEach-Object { $_.FullName }) -join "; "
        throw "NSIS installer not found in $nsisDir. bundle tree: $tree"
    }
    Write-Host "NSIS installer: $($installer.FullName)" -ForegroundColor Green

    # ---------------------------------------------------------- portable ----
    $portableRoot = Join-Path $RepoRoot "src-tauri\target\release\bundle\portable"
    $portableDir  = Join-Path $portableRoot "FilmSutra"
    if (Test-Path $portableDir) { Remove-Item -Recurse -Force $portableDir }
    New-Item -ItemType Directory -Force -Path $portableDir | Out-Null

    # App exe + Tauri sidecars (resolve_tool looks next to current_exe first).
    Copy-Item (Join-Path $RepoRoot "src-tauri\target\release\filmsutra.exe") $portableDir
    Copy-Item $Sidecar $portableDir
    Copy-Item $Ffprobe $portableDir

    # Shaders (resolve_shaders_dir checks <exe>/shaders) + licenses.
    Copy-Item -Recurse (Join-Path $RepoRoot "src-tauri\resources\shaders") (Join-Path $portableDir "shaders")
    Copy-Item (Join-Path $RepoRoot "LICENSE") $portableDir
    Copy-Item (Join-Path $RepoRoot "README.md") $portableDir

    # Presets are compiled into the exe (include_str!) - nothing else needed.
    $zip = Join-Path $portableRoot "FilmSutra-portable.zip"
    if (Test-Path $zip) { Remove-Item -Force $zip }
    Compress-Archive -Path $portableDir -DestinationPath $zip -CompressionLevel Optimal
    Write-Host "Portable ZIP:    $zip" -ForegroundColor Green

    Write-Host ""
    Write-Host "Deliverables:" -ForegroundColor Cyan
    Write-Host "  1. $($installer.FullName)"
    Write-Host "  2. $zip"
    Notice "done: $($installer.Name) + FilmSutra-portable.zip"
}
catch {
    Fail $_.Exception.Message
}
