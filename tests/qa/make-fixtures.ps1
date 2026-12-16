# SPDX-FileCopyrightText: 2026 lord007bit
# SPDX-License-Identifier: GPL-3.0-or-later

# FilmSutra synthetic QA fixtures (Phase 6) - generates small sources in
# every shape the Smart-TV matrix needs, using the bundled/system FFmpeg.
# These are for pipeline/TV smoke runs; the REAL acceptance runs use your
# 2-3.5 h movies (see SMART-TV-QA.md).
#
# Usage:
#   powershell -ExecutionPolicy Bypass -File tests/qa/make-fixtures.ps1
#   powershell -File tests/qa/make-fixtures.ps1 -Ffmpeg "C:\path\ffmpeg.exe"

param(
    [string]$Ffmpeg = "ffmpeg",
    [int]$DurationSec = 30
)

$ErrorActionPreference = "Stop"
$Out = Join-Path (Split-Path -Parent $PSScriptRoot) "fixtures"
New-Item -ItemType Directory -Force -Path $Out | Out-Null

function New-Fixture {
    param([string]$Name, [string]$Size, [string]$Rate, [string]$Sar,
          [int]$Audio, [bool]$Subs)
    $out = Join-Path $Out "$Name.mkv"
    $args = @("-hide_banner", "-y", "-f", "lavfi", "-i",
              "testsrc2=size=$Size`:$Rate`:$DurationSec")
    for ($i = 0; $i -lt $Audio; $i++) {
        $freq = 440 + $i * 440
        $args += @("-f", "lavfi", "-i", "sine=frequency=$freq`:$DurationSec")
    }
    $srtPath = $null
    if ($Subs) {
        $srtPath = Join-Path $Out "$Name.srt"
        Set-Content -Path $srtPath -Value "1`n00:00:01,000 --> 00:00:04,000`nFilmSutra QA fixture`n" -Encoding ASCII
        $args += @("-i", $srtPath)
    }
    if ($Sar) { $args += @("-vf", "setsar=$Sar") }
    $args += @("-c:v", "libx264", "-preset", "ultrafast", "-g", "48",
               "-pix_fmt", "yuv420p", "-map", "0:v")
    for ($i = 0; $i -lt $Audio; $i++) {
        $args += @("-map", "$($i + 1):a", "-c:a", "aac", "-b:a", "128k")
    }
    if ($Subs) { $args += @("-map", "$($Audio + 1):s", "-c:s", "srt") }
    $args += $out
    Write-Host "-> $Name ($Size @ $Rate, audio=$Audio, subs=$Subs)" -ForegroundColor DarkGray
    & $Ffmpeg @args
    if ($LASTEXITCODE -ne 0) { throw "fixture $Name failed" }
}

# name                          size        rate        sar     audio subs
New-Fixture "43_23976"          "640x480"   "24000/1001" $null   1     $false
New-Fixture "239_24"            "1440x600"  "24"         $null   1     $false
New-Fixture "PAL_25_dual_subs"  "720x576"   "25"         "16/15" 2     $true
New-Fixture "HD1080_23976"      "1920x1080" "24000/1001" $null   0     $false
New-Fixture "anamorphic_25"     "720x576"   "25"         "64/45" 1     $true

Write-Host ""
Write-Host "Fixtures written to $Out" -ForegroundColor Green
Write-Host "Run each through FilmSutra (Import -> Preview -> Encode), then tick"
Write-Host "the matching rows in tests/qa/SMART-TV-QA.md."
