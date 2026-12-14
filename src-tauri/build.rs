//! FilmSutra build script.
//!
//! 1. Runs `tauri_build::build()` (generates context, embeds frontend assets).
//! 2. Sidecar feature check (PLAN §3.4): when `binaries/ffmpeg*` is present at
//!    build time, verify it exposes the filters/encoders FilmSutra requires
//!    (`libplacebo`, `cas`, `deblock`, `hqdn3d`, `bwdif`, `libx264`, `libx265`).
//!    Missing sidecar is a warning (fresh clone / CI) — `scripts/fetch-ffmpeg.ps1`
//!    fills it. Set `FILMSUTRA_STRICT_SIDECAR=1` to turn warnings into hard
//!    failures for release builds.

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
    let strict = std::env::var("FILMSUTRA_STRICT_SIDECAR").is_ok_and(|v| v == "1");

    let Some(ffmpeg) = find_sidecar_ffmpeg() else {
        warn(
            strict,
            "sidecar ffmpeg not found at build time — run scripts/fetch-ffmpeg.ps1 (feature check skipped)",
        );
        return;
    };

    let required_filters = ["libplacebo", "cas", "deblock", "hqdn3d", "bwdif", "eq", "noise"];
    let required_encoders = ["libx264", "libx265"];

    if let Ok(out) = std::process::Command::new(&ffmpeg)
        .args(["-hide_banner", "-filters"])
        .output()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        for f in required_filters {
            if !text.contains(&format!(" {f} ")) && !text.contains(&format!(" {f}\n")) {
                // `-filters` lines look like: " T.. V.... libplacebo        ..."
                if !text.lines().any(|l| l.split_whitespace().any(|w| w == f)) {
                    warn(strict, &format!("sidecar ffmpeg missing required filter: {f}"));
                }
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
        panic!("FILMSUTRA_STRICT_SIDECAR: {msg}");
    }
    println!("cargo:warning={msg}");
}
