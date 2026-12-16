// SPDX-FileCopyrightText: 2026 lord007bit
// SPDX-License-Identifier: GPL-3.0-or-later

//! FilmSutra build script.
//!
//! 1. Runs `tauri_build::build()` (generates context, embeds frontend assets).
//! 2. Sidecar feature check (PLAN §3.4): when `binaries/ffmpeg*` is present at
//!    build time, verify it exposes the filters/encoders FilmSutra requires
//!    (`libplacebo`, `cas`, `deblock`, `hqdn3d`, `bwdif`, `libx264`, `libx265`).
//!    Missing sidecar is a warning (fresh clone / CI) — `scripts/fetch-ffmpeg.ps1`
//!    fills it.
//!
//! STRICTNESS (Gate 2 review fix 2):
//!   - `PROFILE=release` OR `FILMSUTRA_STRICT_SIDECAR=1` → any missing required
//!     filter/encoder on a REAL sidecar is a hard build failure. Release
//!     packages must never ship without libplacebo (the GPU upscale path),
//!     even though dev/CI machines fall back to a system FFmpeg at runtime.
//!   - CI stages STUB sidecars (0-byte .exe / `echo stub` scripts) purely to
//!     satisfy tauri-build's externalBin existence check. Stubs are detected
//!     via `-version` and skipped in debug builds (warning), but a release
//!     build with stubs fails loudly — packaging a stub would produce a
//!     broken app.

fn main() {
    tauri_build::build();

    println!("cargo:rerun-if-env-changed=FILMSUTRA_STRICT_SIDECAR");
    println!("cargo:rerun-if-changed=binaries");
    check_sidecar_features();
}

fn find_sidecar_ffmpeg() -> Option<std::path::PathBuf> {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("binaries");
    let names = [
        "ffmpeg-x86_64-pc-windows-msvc.exe",
        "ffmpeg-x86_64-unknown-linux-gnu",
        "ffmpeg.exe",
        "ffmpeg",
    ];
    names
        .iter()
        .map(|n| base.join(n))
        .find(|p| p.exists())
}

fn check_sidecar_features() {
    let strict_env = std::env::var("FILMSUTRA_STRICT_SIDECAR").is_ok_and(|v| v == "1");
    let release = std::env::var("PROFILE").is_ok_and(|p| p == "release");
    let strict = strict_env || release;

    let Some(ffmpeg) = find_sidecar_ffmpeg() else {
        warn(
            strict,
            "sidecar ffmpeg not found at build time — run scripts/fetch-ffmpeg.ps1 (feature check skipped)",
        );
        return;
    };

    // Stub detection: CI stages placeholder binaries that exit 0 without being
    // FFmpeg. A real sidecar always reports "ffmpeg version" on -version.
    let real = std::process::Command::new(&ffmpeg)
        .args(["-hide_banner", "-version"])
        .output()
        .map(|o| {
            o.status.success() && String::from_utf8_lossy(&o.stdout).contains("ffmpeg version")
        })
        .unwrap_or(false);
    if !real {
        let msg = format!(
            "sidecar at {} is a stub/placeholder — feature check skipped; a REAL sidecar (scripts/fetch-ffmpeg.ps1) is required for release packages",
            ffmpeg.display()
        );
        if release {
            panic!("release build with stub sidecar: {msg}");
        }
        println!("cargo:warning={msg}");
        return;
    }

    let required_filters = ["libplacebo", "cas", "deblock", "hqdn3d", "bwdif", "eq", "noise"];
    let required_encoders = ["libx264", "libx265"];

    if let Ok(out) = std::process::Command::new(&ffmpeg)
        .args(["-hide_banner", "-filters"])
        .output()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        for f in required_filters {
            // `-filters` lines look like: " T.. V.... libplacebo        ..."
            if !text.lines().any(|l| l.split_whitespace().any(|w| w == f)) {
                warn(strict, &format!("sidecar ffmpeg missing required filter: {f}"));
            }
        }
    } else {
        warn(strict, "could not execute sidecar ffmpeg for filter check");
    }

    if let Ok(out) = std::process::Command::new(&ffmpeg)
        .args(["-hide_banner", "-encoders"])
        .output()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        for e in required_encoders {
            if !text.lines().any(|l| l.split_whitespace().any(|w| w == e)) {
                warn(strict, &format!("sidecar ffmpeg missing required encoder: {e}"));
            }
        }
    }
}

fn warn(strict: bool, msg: &str) {
    if strict {
        panic!("strict sidecar guard: {msg}");
    }
    println!("cargo:warning={msg}");
}
