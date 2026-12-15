//! Tauri commands (PLAN §3.2) — the only surface the frontend can invoke.
//! The frontend never spawns processes; every FFmpeg interaction goes here.

use std::path::{Path, PathBuf};

use tauri::{AppHandle, Manager, State};

use crate::encoder::{self, EncoderReport, QualityTier};
use crate::estimator::{self, DiskCheck, SizeEstimate};
use crate::filtergraph::{self, Preset};
use crate::preview::{self, PreviewPair, QuickJump};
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

/// Preview Studio pair (PLAN §4.7): frame-aligned before/after 15 s clips at
/// `timestamp_s`, written to the app-local `preview/` dir (asset-protocol
/// scoped). `preset_id` selects an era preset; passing `custom` sliders
/// overrides it with the Custom Director chain. GPU path resolves
/// vk:0 → vk:1 → CPU lanczos (fold-in 2) exactly like a real job.
#[tauri::command]
pub fn render_preview(
    app: AppHandle,
    source: String,
    timestamp_s: f64,
    preset_id: Option<String>,
    custom: Option<filtergraph::DirectorSliders>,
) -> Result<PreviewPair, String> {
    let src = PathBuf::from(&source);
    let probe = probe::probe_file(&source)?;
    if probe.duration_s <= 0.0 {
        return Err("source has no video duration".into());
    }
    if !(0.0..probe.duration_s).contains(&timestamp_s) {
        return Err(format!(
            "timestamp {timestamp_s:.2}s outside source (0..{:.2}s)",
            probe.duration_s
        ));
    }
    let (target_width, target_height) =
        filtergraph::scale_to_target(probe.width, probe.height, &probe.sar);
    let presets = filtergraph::load_presets()?;

    let ffmpeg = crate::tools::resolve_tool("ffmpeg")?;
    let ffprobe = crate::tools::resolve_tool("ffprobe")?;
    let gpu = crate::tools::gpu_path_status(&ffmpeg);
    let use_gpu = gpu.device.is_some();
    let vk_index = gpu.device.unwrap_or(0);

    // Chain: explicit Custom sliders > requested preset > first era preset.
    let restored_vf = if let Some(sliders) = custom {
        let shader = presets
            .iter()
            .find(|p| p.custom)
            .map(|p| p.default_shader.clone())
            .unwrap_or_else(|| "FSRCNNX_x2_16-0-4-1.glsl".to_string());
        let ctx = filtergraph::BuildCtx {
            width: target_width,
            target_height,
            shader,
            use_gpu,
            interlaced: probe.interlaced,
        };
        filtergraph::build_custom_filtergraph(&sliders, &ctx)
    } else {
        let preset = presets
            .iter()
            .find(|p| Some(&p.id) == preset_id.as_ref())
            .or_else(|| presets.iter().find(|p| !p.custom))
            .ok_or_else(|| "no presets loaded".to_string())?;
        let ctx = filtergraph::BuildCtx {
            width: target_width,
            target_height,
            shader: preset.default_shader.clone(),
            use_gpu,
            interlaced: probe.interlaced,
        };
        if preset.custom {
            // The custom preset entry carries no steps — its chain IS the
            // Director sliders (default values when none were supplied).
            filtergraph::build_custom_filtergraph(&filtergraph::DirectorSliders::default(), &ctx)
        } else {
            filtergraph::build_filtergraph(preset, &ctx)
        }
    };

    let out_dir = app
        .path()
        .app_local_data_dir()
        .map_err(|e| e.to_string())?
        .join("preview");
    // Same Tauri resolver as the `assetProtocol.scope` entry
    // `$APPLOCALDATA/preview/**/*` — on Windows both yield
    // `%LOCALAPPDATA%\com.filmsutra.app\preview`, so the served path can
    // never drift from the rendered path (Gate 5 fold-in 2).
    // Bundled shaders (production resource dir) with the repo-relative
    // path as the dev/CI fallback — same rule as the smoke binaries.
    let shaders_dir = app
        .path()
        .resource_dir()
        .ok()
        .map(|d| d.join("shaders"))
        .filter(|d| d.is_dir())
        .or_else(|| {
            let p = PathBuf::from("src-tauri/resources/shaders");
            p.is_dir().then_some(p)
        });

    preview::render_pair(&preview::PreviewRequest {
        source: &src,
        timestamp_s,
        restored_vf,
        out_dir: &out_dir,
        ffmpeg: &ffmpeg,
        ffprobe: &ffprobe,
        shaders_dir,
        use_gpu,
        vk_index,
        target_width,
        target_height,
    })
}

/// Quick-jump scan (Gate 4 fold-in 4, Gate 5 fold-in 3: 16 points,
/// batches of 4 — HDD-safe): middle 60% → mid / dark / close-up landmarks.
#[tauri::command]
pub fn quick_jump_scan(source: String) -> Result<QuickJump, String> {
    let probe = probe::probe_file(&source)?;
    let ffmpeg = crate::tools::resolve_tool("ffmpeg")?;
    preview::quick_jump(Path::new(&source), probe.duration_s, &ffmpeg)
}

/// Live capped-VBR size estimate (PLAN §4.5): typical size + Hard Max Size
/// Cap beside it (fold-in 5). `budget_gb: null` → tier nominal bitrate.
#[tauri::command]
pub fn estimate_size(
    duration_s: f64,
    audio_bps: i64,
    budget_gb: Option<f64>,
    tier: Option<QualityTier>,
) -> Result<SizeEstimate, String> {
    if duration_s <= 0.0 {
        return Err("estimate: duration must be > 0".into());
    }
    let vbv = encoder::compute_vbv(
        duration_s,
        audio_bps,
        budget_gb,
        tier.unwrap_or(QualityTier::Balanced),
    );
    Ok(estimator::estimate_size(&vbv, duration_s, audio_bps))
}

/// Pre-flight free-space guard (fold-in 5): `free ≥ 2.2 × hard cap` on the
/// volume that will hold work + output. Refuse to start the job otherwise.
#[tauri::command]
pub fn check_disk_space(path: String, max_cap_bytes: u64) -> Result<DiskCheck, String> {
    estimator::check_disk_space(Path::new(&path), max_cap_bytes)
}

/// Drop stale preview renders (Gate 5 fold-in 2): called when the source
/// movie changes and before an encode starts, so the WebView2 media cache
/// can never resurrect frames from another movie.
#[tauri::command]
pub fn clear_preview(app: AppHandle) -> Result<u64, String> {
    let out_dir = app
        .path()
        .app_local_data_dir()
        .map_err(|e| e.to_string())?
        .join("preview");
    Ok(preview::purge(&out_dir)? as u64)
}
