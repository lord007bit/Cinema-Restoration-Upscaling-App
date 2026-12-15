// SPDX-FileCopyrightText: 2026 lord007bit
// SPDX-License-Identifier: GPL-3.0-or-later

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
    let shaders_dir = Some(resolve_shaders_dir(&app));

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

// ======================================================= Phase 5: jobs ====

use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use tauri::Emitter;

use crate::job::{self, JobEvent, JobOutcome, JobRunner, JobState};
use crate::priority::PriorityMode;

/// One encode job in flight. `Arc` so the runner thread can clear its own
/// slot when it finishes (no self-join, no polling).
#[derive(Clone, Default)]
pub struct ActiveJob(pub Arc<Mutex<Option<JobHandle>>>);

/// Runtime handles a command needs to talk to the runner thread.
#[derive(Clone)]
pub struct JobHandle {
    pub job_id: String,
    pub work_dir: PathBuf,
    pub output_path: String,
    /// Shared pause flag — clean stop after the current chunk.
    pub pause: Arc<AtomicBool>,
    /// PID slot of the ffmpeg child currently encoding (cancel kills it).
    pub child_pid: Arc<Mutex<Option<u32>>>,
    /// True while the runner thread is inside `run()`.
    pub running: Arc<AtomicBool>,
}

/// Everything the Import/Encode screens need about a job.
#[derive(Debug, Clone, serde::Serialize)]
pub struct JobSummary {
    pub job_id: String,
    pub work_dir: String,
    /// `running` / `paused` / `stitching` / `complete` / `failed`.
    pub phase: String,
    pub source: String,
    pub preset_id: String,
    pub chunks_done: usize,
    pub chunks_total: usize,
    pub output_path: String,
    pub last_error: Option<String>,
    pub created_at: u64,
}

fn phase_string(p: job::JobPhase) -> String {
    serde_json::to_value(p)
        .ok()
        .and_then(|v| v.as_str().map(String::from))
        .unwrap_or_default()
}

fn summarize(state: &JobState, work_dir: &Path) -> JobSummary {
    JobSummary {
        job_id: state.job_id.clone(),
        work_dir: work_dir.to_string_lossy().into_owned(),
        phase: phase_string(state.phase),
        source: state.source.path.clone(),
        preset_id: state.preset_id.clone(),
        chunks_done: state.chunks.iter().filter(|c| c.status == job::ChunkStatus::Done).count(),
        chunks_total: state.chunks.len(),
        output_path: state.output_path.clone(),
        last_error: state.last_error.clone(),
        created_at: state.created_at,
    }
}

fn jobs_root(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app
        .path()
        .app_local_data_dir()
        .map_err(|e| e.to_string())?
        .join("jobs"))
}

/// Shared filtergraph builder for preview + job (single source of truth).
fn build_chain(
    presets: &[Preset],
    preset_id: Option<&str>,
    custom: Option<&filtergraph::DirectorSliders>,
    shader_override: Option<&str>,
    width: u32,
    target_height: u32,
    use_gpu: bool,
    interlaced: bool,
) -> Result<String, String> {
    if let Some(sliders) = custom {
        let shader = shader_override
            .map(str::to_string)
            .or_else(|| presets.iter().find(|p| p.custom).map(|p| p.default_shader.clone()))
            .unwrap_or_else(|| "FSRCNNX_x2_16-0-4-1.glsl".to_string());
        let ctx = filtergraph::BuildCtx { width, target_height, shader, use_gpu, interlaced };
        return Ok(filtergraph::build_custom_filtergraph(sliders, &ctx));
    }
    let preset = presets
        .iter()
        .find(|p| preset_id == Some(p.id.as_str()))
        .or_else(|| presets.iter().find(|p| !p.custom))
        .ok_or_else(|| "no presets loaded".to_string())?;
    let shader = shader_override.unwrap_or(&preset.default_shader).to_string();
    let ctx = filtergraph::BuildCtx { width, target_height, shader, use_gpu, interlaced };
    if preset.custom {
        // The custom entry carries no steps — its chain IS the sliders.
        Ok(filtergraph::build_custom_filtergraph(
            &filtergraph::DirectorSliders::default(),
            &ctx,
        ))
    } else {
        Ok(filtergraph::build_filtergraph(preset, &ctx))
    }
}

/// Locate the bundled shaders folder across every layout we ship:
/// portable (`<exe>/shaders` or `<exe>/resources/shaders`), NSIS
/// (`<install>/resources/shaders`), dev from repo root or `src-tauri/`
/// (Phase 6 fold-in 3/4 — was resource_dir/shaders only, which never
/// matches the bundle entry `resources/shaders`).
fn resolve_shaders_dir(app: &AppHandle) -> PathBuf {
    let res = app.path().resource_dir().ok();
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(r) = &res {
        candidates.push(r.join("shaders"));
        candidates.push(r.join("resources").join("shaders"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("shaders"));
            candidates.push(dir.join("resources").join("shaders"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("src-tauri").join("resources").join("shaders"));
        candidates.push(cwd.join("resources").join("shaders"));
    }
    candidates
        .into_iter()
        .find(|d| d.join("FSRCNNX_x2_16-0-4-1.glsl").is_file())
        .unwrap_or_else(|| PathBuf::from("src-tauri/resources/shaders"))
}

fn event_hook(app: &AppHandle) -> job::JobHook {
    let app = app.clone();
    Arc::new(move |ev: JobEvent| {
        let _ = app.emit("job-event", &ev);
    })
}

/// Move the freshly-created runner onto its own thread: push-only events,
/// self-clearing active slot, terminal `Finished` always emitted.
fn spawn_runner(app: &AppHandle, active: &ActiveJob, mut runner: JobRunner) -> JobHandle {
    let handle = JobHandle {
        job_id: runner.state.job_id.clone(),
        work_dir: runner.work_dir().to_path_buf(),
        output_path: runner.state.output_path.clone(),
        pause: runner.pause_flag(),
        child_pid: runner.child_pid_slot(),
        running: Arc::new(AtomicBool::new(true)),
    };
    runner.set_event_hook(event_hook(app));
    let app = app.clone();
    let active = active.clone();
    let h = handle.clone();
    let returned = handle.clone();
    let job_id = handle.job_id.clone();
    let output_path = handle.output_path.clone();
    *active.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(handle);
    std::thread::spawn(move || {
        // Phase 6 fold-in 2: keep the machine awake for the whole job
        // (display may sleep), reset on EVERY terminal path below.
        crate::power::keep_awake(true);
        let result = runner.run();
        crate::power::keep_awake(false);
        runner.emit_chunks();
        h.running.store(false, Ordering::SeqCst);
        if let Ok(mut slot) = active.0.lock() {
            if slot.as_ref().map(|x| x.job_id == job_id).unwrap_or(false) {
                *slot = None;
            }
        }
        let (outcome, error) = match &result {
            Ok(JobOutcome::Complete) => ("complete".to_string(), None),
            Ok(JobOutcome::Paused) => ("paused".to_string(), None),
            Err(e) => ("failed".to_string(), Some(e.clone())),
        };
        let _ = app.emit(
            "job-event",
            JobEvent::Finished { job_id, outcome, output_path, error },
        );
    });
    returned
}

/// Close-request companion (Phase 6 fold-in 2).
///
/// * `mode = "pause"` — set the pause flag only; the runner honors it at
///   the next chunk boundary and the frontend exits on `Finished`.
/// * `mode = "cancel"` — kill the child NOW, wait for the runner thread
///   to finish its own state save (so `finalize_cancel` is the last
///   writer), purge temp chunks, and mark the job cancelled.
#[tauri::command]
pub fn exit_job(active: State<'_, ActiveJob>, mode: String) -> Result<(), String> {
    let handle = {
        let slot = active.0.lock().unwrap_or_else(|e| e.into_inner());
        slot.clone()
    };
    let Some(h) = handle else {
        return Ok(()); // nothing in flight — plain close is fine
    };
    if mode == "cancel" {
        h.pause.store(true, Ordering::SeqCst);
        if let Ok(g) = h.child_pid.lock() {
            if let Some(pid) = *g {
                kill_pid(pid);
            }
        }
        for _ in 0..50 {
            if !h.running.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        finalize_cancel(&h.work_dir)?;
    } else {
        // "Pause after chunk" — the runner thread resets keep-awake when
        // run() returns; nothing else to do here.
        h.pause.store(true, Ordering::SeqCst);
    }
    Ok(())
}

/// Final exit path: guarantee no ffmpeg child outlives the app
/// (Phase 6 fold-in 2), then leave regardless of the close prompt.
#[tauri::command]
pub fn exit_app(app: AppHandle, active: State<'_, ActiveJob>) {
    {
        let slot = active.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(h) = slot.as_ref() {
            if h.running.load(Ordering::SeqCst) {
                h.pause.store(true, Ordering::SeqCst);
                if let Ok(g) = h.child_pid.lock() {
                    if let Some(pid) = *g {
                        kill_pid(pid);
                    }
                }
            }
        }
    }
    app.exit(0);
}

fn kill_pid(pid: u32) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .status();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .status();
    }
}

/// Start a brand-new job (Import → Encode). Blocking work (probe, encoder
/// walk, disk pre-flight, plan) runs inside the async command so the UI
/// thread and other commands stay responsive; the encode itself runs on
/// the runner thread with push-only events.
#[tauri::command]
pub async fn start_job(
    app: AppHandle,
    active: State<'_, ActiveJob>,
    cache: State<'_, EncoderCache>,
    source: String,
    preset_id: Option<String>,
    custom: Option<filtergraph::DirectorSliders>,
    shader: Option<String>,
    tier: Option<encoder::QualityTier>,
    budget_gb: Option<f64>,
    priority: Option<PriorityMode>,
    codec: Option<String>,
    include_audio: Option<bool>,
    include_subs: Option<bool>,
) -> Result<JobSummary, String> {
    let priority = priority.unwrap_or(PriorityMode::Balanced);
    let include_audio = include_audio.unwrap_or(true);
    let include_subs = include_subs.unwrap_or(true);

    // One job at a time.
    {
        let slot = active.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(h) = slot.as_ref() {
            if h.running.load(Ordering::SeqCst) {
                return Err("an encode is already running — pause or cancel it first".into());
            }
        }
    }

    let src = PathBuf::from(&source);
    let probe = probe::probe_file(&source)?;
    if probe.duration_s <= 0.0 {
        return Err("source has no video duration".into());
    }
    let (tw, th) = filtergraph::scale_to_target(probe.width, probe.height, &probe.sar);
    let presets = filtergraph::load_presets()?;
    let ffmpeg = crate::tools::resolve_tool("ffmpeg")?;
    let ffprobe = crate::tools::resolve_tool("ffprobe")?;
    let gpu = crate::tools::gpu_path_status(&ffmpeg);
    let use_gpu = gpu.device.is_some();

    // Encoder locked for the whole job (Fix 2) — walk/cache once.
    let mut cache_guard = cache.0.lock().map_err(|e| format!("cache lock: {e}"))?;
    let report = encoder::detect_and_cache(&ffmpeg, &mut cache_guard)?;
    drop(cache_guard);
    let want_h265 = codec.as_deref() == Some("h265");
    let chosen = if want_h265 {
        report.selected_h265.clone().or_else(|| Some("libx265".into()))
    } else {
        report.selected_h264.clone().or_else(|| Some("libx264".into()))
    }
    .ok_or("no usable encoder found — see Encoder panel")?;

    let restored_vf = build_chain(
        &presets,
        preset_id.as_deref(),
        custom.as_ref(),
        shader.as_deref(),
        tw,
        th,
        use_gpu,
        probe.interlaced,
    )?;
    let vf = format!("{restored_vf},setpts=PTS-STARTPTS");

    let vbv = encoder::compute_vbv(
        probe.duration_s,
        probe.total_audio_bps,
        budget_gb,
        tier.unwrap_or(encoder::QualityTier::Balanced),
    );

    // Fold-in 2: starting an encode purges every stale preview render.
    let preview_dir = app
        .path()
        .app_local_data_dir()
        .map_err(|e| e.to_string())?
        .join("preview");
    let _ = preview::purge(&preview_dir);

    // Work dir: `<app local data>/jobs/job_<unix>` (state + chunks; the
    // source itself is never written to).
    let root = jobs_root(&app)?;
    let work_dir = root.join(format!("job_{}", job::now_unix()));
    let (threads, x264_preset) = crate::priority::mapping(priority);

    let cfg = job::JobConfig {
        ffmpeg,
        ffprobe,
        work_dir: work_dir.clone(),
        shaders_dir: Some(resolve_shaders_dir(&app)),
        target_chunk_s: 300.0,
        priority,
    };

    let runner = JobRunner::create(
        &src,
        preset_id.as_deref().unwrap_or(if custom.is_some() { "custom_director" } else { "classic_70s_80s" }),
        &vf,
        &chosen,
        vbv,
        threads,
        x264_preset,
        use_gpu,
        include_audio,
        include_subs,
        cfg,
    )?;
    let handle = spawn_runner(&app, &active.inner().clone(), runner);
    let state = job::load_state(&handle.work_dir)?;
    Ok(summarize(&state, &handle.work_dir))
}

/// Resume (or retry) the job that lives in `work_dir` — pause, power-cut,
/// or failure. Skips probe/split: the plan is already persisted (§4.6).
#[tauri::command]
pub async fn resume_job(
    app: AppHandle,
    active: State<'_, ActiveJob>,
    work_dir: String,
) -> Result<JobSummary, String> {
    {
        let slot = active.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(h) = slot.as_ref() {
            if h.running.load(Ordering::SeqCst) {
                return Err("an encode is already running".into());
            }
        }
    }
    let dir = PathBuf::from(&work_dir);
    let state = job::load_state(&dir)?;
    if state.phase == job::JobPhase::Complete {
        return Err("that job already completed".into());
    }
    let src_exists = Path::new(&state.source.path).is_file();
    if !src_exists {
        return Err(format!("source file missing: {}", state.source.path));
    }

    // Fold-in 2: an encode start purges stale previews.
    let preview_dir = app
        .path()
        .app_local_data_dir()
        .map_err(|e| e.to_string())?
        .join("preview");
    let _ = preview::purge(&preview_dir);

    let ffmpeg = crate::tools::resolve_tool("ffmpeg")?;
    let ffprobe = crate::tools::resolve_tool("ffprobe")?;
    let cfg = job::JobConfig {
        ffmpeg,
        ffprobe,
        work_dir: dir.clone(),
        shaders_dir: Some(resolve_shaders_dir(&app)),
        target_chunk_s: state.target_chunk_s,
        priority: state.priority,
    };
    let mut runner = JobRunner::open(cfg)?;
    runner.clear_pause()?; // a resumed job always starts un-paused
    let handle = spawn_runner(&app, &active.inner().clone(), runner);
    let st = job::load_state(&handle.work_dir)?;
    Ok(summarize(&st, &handle.work_dir))
}

/// Pause After Current Chunk — honored between chunks, never mid-frame.
#[tauri::command]
pub fn pause_job(active: State<'_, ActiveJob>) -> Result<String, String> {
    let slot = active.0.lock().unwrap_or_else(|e| e.into_inner());
    let Some(h) = slot.as_ref() else {
        return Err("no active job".into());
    };
    if !h.running.load(Ordering::SeqCst) {
        return Err("job is not running".into());
    }
    h.pause.store(true, Ordering::SeqCst);
    Ok("pause requested — stopping after the current chunk".into())
}

/// Cancel: kill the current ffmpeg immediately, then discard temp chunks
/// once the runner has wound down. The job is marked `failed/cancelled`
/// and is never offered for resume.
#[tauri::command]
pub async fn cancel_job(
    active: State<'_, ActiveJob>,
) -> Result<String, String> {
    let handle = {
        let mut slot = active.0.lock().unwrap_or_else(|e| e.into_inner());
        match slot.take() {
            Some(h) if h.running.load(Ordering::SeqCst) => h,
            Some(h) => {
                // Not running (paused/idle): cancel synchronously.
                drop(slot);
                finalize_cancel(&h.work_dir)?;
                return Ok("cancelled".into());
            }
            None => return Err("no active job".into()),
        }
    };
    handle.pause.store(true, Ordering::SeqCst);
    if let Ok(guard) = handle.child_pid.lock() {
        if let Some(pid) = *guard {
            kill_pid(pid);
        }
    }
    // Watcher: once the runner winds down, discard temp + mark cancelled.
    let work_dir = handle.work_dir.clone();
    std::thread::spawn(move || {
        for _ in 0..300 {
            if !handle.running.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let _ = finalize_cancel(&work_dir);
    });
    Ok("cancelling — killing the current chunk".into())
}

fn finalize_cancel(work_dir: &Path) -> Result<(), String> {
    let mut state = job::load_state(work_dir)?;
    if state.phase == job::JobPhase::Complete {
        return Ok(()); // finished before the cancel landed — leave it
    }
    // Discard temp chunks + concat (output never existed yet).
    let _ = fs::remove_dir_all(work_dir.join("chunks"));
    state.phase = job::JobPhase::Failed;
    state.last_error = Some("cancelled by user".into());
    for ch in &mut state.chunks {
        if ch.status != job::ChunkStatus::Done {
            ch.status = job::ChunkStatus::Pending;
        }
    }
    job::save_state(&state, work_dir)
}

/// Startup banner: newest interrupted/failed job with a live source.
#[tauri::command]
pub fn find_interrupted_job(app: AppHandle) -> Result<Option<JobSummary>, String> {
    let root = jobs_root(&app)?;
    let mut best: Option<JobSummary> = None;
    let Ok(rd) = fs::read_dir(&root) else {
        return Ok(None);
    };
    for entry in rd.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let Ok(state) = job::load_state(&dir) else {
            continue; // torn/absent state — load_state already discards tmp
        };
        let interruptible = matches!(
            state.phase,
            job::JobPhase::Running | job::JobPhase::Paused | job::JobPhase::Failed
        );
        if !interruptible {
            continue;
        }
        if !Path::new(&state.source.path).is_file() {
            continue;
        }
        // Cancelled jobs are terminal by design — never offer them again.
        if state.last_error.as_deref() == Some("cancelled by user") {
            continue;
        }
        if state.chunks.iter().all(|c| c.status == job::ChunkStatus::Done) {
            continue; // nothing left to do — not an interruption
        }
        let sum = summarize(&state, &dir);
        if best.as_ref().map(|b| sum.created_at > b.created_at).unwrap_or(true) {
            best = Some(sum);
        }
    }
    Ok(best)
}

/// Open the output file's folder in the OS file manager (Done screen).
#[tauri::command]
pub fn reveal_output(path: String) -> Result<(), String> {
    let p = PathBuf::from(&path);
    #[cfg(windows)]
    {
        let arg = format!("/select,{}", p.display());
        std::process::Command::new("explorer")
            .arg(arg)
            .spawn()
            .map_err(|e| format!("explorer: {e}"))?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let dir = if p.is_dir() { p.clone() } else {
            p.parent().map(Path::to_path_buf).unwrap_or(p.clone())
        };
        std::process::Command::new("xdg-open")
            .arg(dir)
            .spawn()
            .map_err(|e| format!("xdg-open: {e}"))?;
        Ok(())
    }
}

// ==================================================== About (Phase 6) ===

/// License texts compiled in (same pattern as `presets.json`) so the
/// About dialog works offline no matter how resources are laid out.
const LICENSE_TEXT: &str = include_str!("../../LICENSE");
const SHADER_LICENSES_TEXT: &str = include_str!("../resources/shaders/SHADER-LICENSES.txt");

/// About / System Info payload (Phase 6 fold-in 3).
#[derive(Debug, Clone, serde::Serialize)]
pub struct SystemInfo {
    pub app_version: String,
    pub ffmpeg_path: String,
    /// First line of `ffmpeg -version` (e.g. "ffmpeg version n9.1-…").
    pub ffmpeg_version: String,
    /// The `configuration:` line — the full build flags of the pinned sidecar.
    pub ffmpeg_buildconf: String,
    pub gpu_libplacebo: bool,
    /// Vulkan device index probed at startup (None = CPU fallback).
    pub gpu_device: Option<u32>,
    pub license_text: String,
    pub shader_license_text: String,
}

#[tauri::command]
pub fn system_info() -> Result<SystemInfo, String> {
    let ffmpeg = crate::tools::resolve_tool("ffmpeg")?;
    let (out, _, ok) = crate::tools::capture(&ffmpeg, &["-hide_banner", "-version"])?;
    let mut version_line = "unavailable".to_string();
    let mut buildconf = "unavailable".to_string();
    if ok {
        for line in out.lines() {
            if line.starts_with("ffmpeg version") {
                version_line = line.trim().to_string();
            }
            if line.trim_start().starts_with("configuration:") {
                buildconf = line.trim().to_string();
            }
        }
    }
    let gpu = crate::tools::gpu_path_status(&ffmpeg);
    Ok(SystemInfo {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        ffmpeg_path: ffmpeg.display().to_string(),
        ffmpeg_version: version_line,
        ffmpeg_buildconf: buildconf,
        gpu_libplacebo: gpu.libplacebo,
        gpu_device: gpu.device,
        license_text: LICENSE_TEXT.to_string(),
        shader_license_text: SHADER_LICENSES_TEXT.to_string(),
    })
}

/// Bundled GLSL shaders for the Custom Director shader picker.
#[tauri::command]
pub fn list_shaders(app: AppHandle) -> Result<Vec<String>, String> {
    let dir = resolve_shaders_dir(&app);
    let mut out = Vec::new();
    if let Ok(rd) = fs::read_dir(&dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().map(|x| x == "glsl").unwrap_or(false) {
                if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                    out.push(name.to_string());
                }
            }
        }
    }
    out.sort();
    Ok(out)
}
