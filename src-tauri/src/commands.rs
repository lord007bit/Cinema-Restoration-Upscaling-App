//! Tauri commands (PLAN §3.2) — the only surface the frontend can invoke.
//! The frontend never spawns processes; every FFmpeg interaction goes here.

use tauri::State;

use crate::encoder::{self, EncoderReport};
use crate::filtergraph::{self, Preset};
use crate::probe::{self, ProbeResult};
use crate::EncoderCache;

#[derive(serde::Serialize)]
pub struct ScaleTarget {
    pub width: u32,
    pub height: u32,
}

/// Probe a source file read-only: stream inventory, keyframes, interlace, fps.
#[tauri::command]
pub fn probe_file(path: String) -> Result<ProbeResult, String> {
    probe::probe_file(&path)
}

/// Walk the HW encoder chains once, cache, return locked selections (§2.5).
#[tauri::command]
pub fn detect_encoders(
    state: State<'_, EncoderCache>,
    ffmpeg: Option<String>,
) -> Result<EncoderReport, String> {
    let mut cache = state.0.lock().map_err(|e| format!("cache lock: {e}"))?;
    let ffmpeg_path = match ffmpeg {
        Some(p) => std::path::PathBuf::from(p),
        None => crate::tools::resolve_tool("ffmpeg")?,
    };
    encoder::detect_and_cache(&ffmpeg_path, &mut cache)
}

/// Era Preset definitions (single source of truth: resources/presets.json).
#[tauri::command]
pub fn list_presets() -> Result<Vec<Preset>, String> {
    filtergraph::load_presets()
}

/// Aspect-preserving target dimensions (PLAN §4.4) — no pad, no stretch.
#[tauri::command]
pub fn scale_target(width: u32, height: u32, sar: String) -> Result<ScaleTarget, String> {
    if width == 0 || height == 0 {
        return Err("invalid source geometry".into());
    }
    let (w, h) = filtergraph::scale_to_target(width, height, &sar);
    Ok(ScaleTarget { width: w, height: h })
}
