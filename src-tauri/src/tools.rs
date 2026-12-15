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
