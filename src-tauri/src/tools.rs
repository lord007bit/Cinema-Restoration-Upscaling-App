// SPDX-FileCopyrightText: 2026 lord007bit
// SPDX-License-Identifier: GPL-3.0-or-later

//! Tool resolution + process helpers shared by probe/encoder/smoke.
//!
//! Resolution order (PLAN §3.4):
//! 1. `FILMSUTRA_FFMPEG` / `FILMSUTRA_FFPROBE` env override (dev + smoke tests)
//! 2. Sidecar next to the running executable (`ffmpeg-<target-triple>[.exe]`)
//! 3. Dev layout under the working directory (`src-tauri/binaries/…`)
//! 4. Plain name → PATH lookup (system ffmpeg, CI runners)

use std::path::{Path, PathBuf};
use std::process::Command;

pub fn resolve_tool(name: &str) -> Result<PathBuf, String> {
    let env_key = format!("FILMSUTRA_{}", name.to_uppercase());
    if let Ok(p) = std::env::var(&env_key) {
        if !p.is_empty() {
            // Windows: `command -v` may resolve to an extensionless shell shim
            // (e.g. Chocolatey's Git-Bash shim) that CreateProcess cannot spawn —
            // prefer the real `*.exe` sitting next to it when one exists.
            if Path::new(&p).extension().is_none() {
                let exe = format!("{p}.exe");
                if Path::new(&exe).exists() {
                    return Ok(PathBuf::from(exe));
                }
            }
            return Ok(PathBuf::from(p));
        }
    }

    let candidates = |base: &Path| -> Vec<PathBuf> {
        let mut v = Vec::new();
        for triple in ["x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu"] {
            v.push(base.join(format!("{name}-{triple}.exe")));
            v.push(base.join(format!("{name}-{triple}")));
        }
        v.push(base.join(format!("{name}.exe")));
        v.push(base.join(name));
        v
    };

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for c in candidates(dir) {
                if c.exists() {
                    return Ok(c);
                }
            }
        }
    }

    if let Ok(cwd) = std::env::current_dir() {
        for base in [
            cwd.join("src-tauri").join("binaries"),
            cwd.join("binaries"),
            cwd.join("src-tauri"),
        ] {
            for c in candidates(&base) {
                if c.exists() {
                    return Ok(c);
                }
            }
        }
    }

    // Fall back to PATH — `Command::new("ffmpeg")` resolves it.
    Ok(PathBuf::from(name))
}

/// GPU availability: `libplacebo` in `-filters` AND a Vulkan instance that
/// survives the `init_hw_device` + `format=yuv420p,hwupload,hwdownload`
/// round-trip (PLAN §4.3 pre-flight). Headless runners / machines without an
/// ICD report `device: None` and callers take the documented CPU lanczos
/// fallback (PLAN §7 row 13).
///
/// Gate 4 fold-in 2: probe `vk:0` first, then `vk:1` — hybrid-laptop stacks
/// often expose a headless adapter as instance 0 while the display GPU (the
/// one that can actually run the shader chain) is instance 1.
pub struct GpuStatus {
    pub libplacebo: bool,
    pub device: Option<u32>,
}

pub fn gpu_path_status(ffmpeg: &Path) -> GpuStatus {
    let has_libplacebo = capture(ffmpeg, &["-hide_banner", "-filters"])
        .map(|(out, _, _)| {
            out.lines()
                .any(|l| l.split_whitespace().any(|w| w == "libplacebo"))
        })
        .unwrap_or(false);
    if !has_libplacebo {
        return GpuStatus { libplacebo: false, device: None };
    }
    for index in [0u32, 1u32] {
        let device = format!("vulkan=vk:{index}");
        let ok = Command::new(ffmpeg)
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-init_hw_device",
                device.as_str(),
                "-filter_hw_device",
                "vk",
                "-f",
                "lavfi",
                "-i",
                "color=s=64x64:d=0.1",
                "-vf",
                "format=yuv420p,hwupload,hwdownload",
                "-f",
                "null",
                "-",
            ])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if ok {
            return GpuStatus { libplacebo: true, device: Some(index) };
        }
    }
    GpuStatus { libplacebo: true, device: None }
}

/// GPU path usable? (see [`gpu_path_status`].)
pub fn vulkan_available(ffmpeg: &Path) -> bool {
    gpu_path_status(ffmpeg).device.is_some()
}

/// Run a tool, capture stdout/stderr, return (stdout, stderr, success).
pub fn capture(program: &Path, args: &[&str]) -> Result<(String, String, bool), String> {
    let out = Command::new(program)
        .args(args)
        .output()
        .map_err(|e| format!("failed to run {}: {e}", program.display()))?;
    Ok((
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.success(),
    ))
}
