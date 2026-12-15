// SPDX-FileCopyrightText: 2026 lord007bit
// SPDX-License-Identifier: GPL-3.0-or-later

//! `job.rs` — chunked job engine (PLAN §4.6): atomic `job_state.json`,
//! pause-after-current-chunk, crash/power-cut resume, per-chunk verify,
//! single-command final stitch + verification, immediate temp cleanup, and
//! read-only source enforcement.
//!
//! Layout under `work_dir`:
//! ```text
//! job_state.json          atomic (tmp → fsync → rename); kept after completion
//! job_state.json.tmp      torn-write leftover — discarded on load
//! chunks/chunk_0001.mkv   verified video-only chunks (MKV, concat-safe)
//! chunks/concat.txt       concat demuxer manifest (bare names, §4.6)
//! ```
//!
//! The source is opened read-only everywhere (FFmpeg/FFprobe read access
//! only) and its `(len, mtime)` fingerprint is re-checked before every chunk
//! and before the stitch — any on-disk change is a hard error.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::chunker::{self, PlannedChunk};
use crate::encoder::{self, Vbv};
use crate::priority::PriorityMode;
use crate::probe::{self, ProbeResult};
use crate::tools;

/// Schema version of `job_state.json`.
pub const JOB_STATE_VERSION: u32 = 1;
/// Max encode+verify attempts per chunk (PLAN §4.6 state machine).
pub const MAX_ATTEMPTS: u32 = 3;
/// Final duration tolerance vs master (Fix 2: was ±2 s).
pub const DURATION_TOLERANCE_S: f64 = 0.050;
/// Per-chunk duration tolerance during `verifying` (PLAN §4.6).
pub const CHUNK_DURATION_TOLERANCE_S: f64 = 1.0;

// ---------------------------------------------------------------- state ----

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChunkStatus {
    Pending,
    Encoding,
    Verifying,
    Done,
    VerifyFail,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobPhase {
    Running,
    Paused,
    Stitching,
    Complete,
    Failed,
}

fn default_true() -> bool {
    true
}

/// Total size of the regular files directly inside `dir` (chunk staging
/// usage for the temp-disk bar — one readdir per progress block).
fn dir_size(dir: &Path) -> u64 {
    let mut total = 0u64;
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            if let Ok(md) = e.metadata() {
                if md.is_file() {
                    total += md.len();
                }
            }
        }
    }
    total
}

fn default_priority() -> PriorityMode {
    PriorityMode::Balanced
}

/// Read-only source guarantee: the exact identity of the source at probe time.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SourceFingerprint {
    pub path: String,
    pub len: u64,
    pub mtime_secs: u64,
    pub mtime_nanos: u32,
}

impl SourceFingerprint {
    pub fn capture(path: &Path) -> Result<Self, String> {
        let meta = fs::metadata(path)
            .map_err(|e| format!("source not accessible (read-only check): {e}"))?;
        let mtime = meta
            .modified()
            .map_err(|e| format!("source mtime: {e}"))?
            .duration_since(UNIX_EPOCH)
            .map_err(|e| format!("source mtime epoch: {e}"))?;
        Ok(Self {
            path: path.to_string_lossy().into_owned(),
            len: meta.len(),
            mtime_secs: mtime.as_secs(),
            mtime_nanos: mtime.subsec_nanos(),
        })
    }

    /// Hard error when the source changed on disk since the fingerprint —
    /// the app never writes the source; anything else touching it invalidates
    /// the job (read-only source enforcement, §4.6).
    pub fn verify_unchanged(&self) -> Result<(), String> {
        let now = Self::capture(Path::new(&self.path))?;
        if now.len != self.len || now.mtime_secs != self.mtime_secs || now.mtime_nanos != self.mtime_nanos
        {
            return Err(format!(
                "source file changed on disk since probe (read-only source guarantee): {} (len {}→{}, mtime {}→{})",
                self.path, self.len, now.len, self.mtime_secs, now.mtime_secs
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChunkState {
    pub index: usize,
    /// Boundary keyframe PTS on the master timeline (seconds).
    pub start_s: f64,
    pub end_s: f64,
    pub status: ChunkStatus,
    pub attempts: u32,
    /// File name inside `chunks/` (bare, e.g. `chunk_0001.mkv`).
    pub output: String,
    /// Verified frame count (0 until `done`).
    pub frame_count: u64,
    /// SHA-256 of the verified chunk file (empty until `done`).
    pub sha256: String,
    /// Verified container duration (seconds).
    pub duration_s: f64,
    pub started_at: u64,
    pub finished_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobState {
    pub version: u32,
    pub job_id: String,
    pub phase: JobPhase,
    pub pause_requested: bool,
    pub source: SourceFingerprint,
    pub probe: ProbeResult,
    /// Display id of the Era Preset (or `custom` / explicit-vf jobs).
    pub preset_id: String,
    /// Full `-vf` chain for every chunk, including `,setpts=PTS-STARTPTS` (§4.6).
    pub vf: String,
    pub encoder: String,
    pub vbv: Vbv,
    pub threads: u32,
    pub x264_preset: String,
    pub use_gpu: bool,
    /// Vulkan instance for `-init_hw_device vulkan=vk:{n}` — probed once at
    /// create (Gate 4 fold-in 2: `vk:0` may be a headless adapter while the
    /// display GPU is `vk:1`). `#[serde(default)]` keeps older
    /// job_state.json files resumable (they resume on vk:0).
    #[serde(default)]
    pub vk_index: u32,
    /// Track toggles from the Import screen (Phase 5). Defaults keep older
    /// job_state.json files fully resumable (both tracks included).
    #[serde(default = "default_true")]
    pub include_audio: bool,
    #[serde(default = "default_true")]
    pub include_subs: bool,
    /// OS priority for resume (Eco/Balanced/Full Speed).
    #[serde(default = "default_priority")]
    pub priority: PriorityMode,
    pub target_chunk_s: f64,
    pub output_path: String,
    pub chunks: Vec<ChunkState>,
    pub last_error: Option<String>,
    pub created_at: u64,
    pub updated_at: u64,
}

pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Crash-safe persistence: `job_state.json.tmp` → fsync → rename (PLAN §4.6).
/// A torn write leaves either the old or the new state, never a corrupt file.
pub fn save_state(state: &JobState, work_dir: &Path) -> Result<(), String> {
    fs::create_dir_all(work_dir).map_err(|e| format!("work dir: {e}"))?;
    let final_path = work_dir.join("job_state.json");
    let tmp_path = work_dir.join("job_state.json.tmp");
    let data = serde_json::to_vec_pretty(state).map_err(|e| format!("state serialize: {e}"))?;
    {
        let mut f = File::create(&tmp_path).map_err(|e| format!("state tmp create: {e}"))?;
        f.write_all(&data).map_err(|e| format!("state tmp write: {e}"))?;
        f.sync_all().map_err(|e| format!("state tmp fsync: {e}"))?;
    }
    fs::rename(&tmp_path, &final_path).map_err(|e| format!("state rename: {e}"))?;
    Ok(())
}

/// Load state, discarding any leftover `job_state.json.tmp` (torn write from
/// a power cut — PLAN §4.6 crash-safe writes).
pub fn load_state(work_dir: &Path) -> Result<JobState, String> {
    let tmp_path = work_dir.join("job_state.json.tmp");
    if tmp_path.exists() {
        let _ = fs::remove_file(&tmp_path);
    }
    let path = work_dir.join("job_state.json");
    let data = fs::read_to_string(&path).map_err(|e| format!("state read ({}): {e}", path.display()))?;
    let state: JobState =
        serde_json::from_str(&data).map_err(|e| format!("state parse: {e}"))?;
    if state.version != JOB_STATE_VERSION {
        return Err(format!(
            "job_state.json version {} unsupported (expected {JOB_STATE_VERSION})",
            state.version
        ));
    }
    Ok(state)
}

/// `<stem>_RESTORED_1080p.<ext>` next to the source (§4.6 — never overwrites
/// the source). MKV is auto-selected whenever subtitle streams exist.
pub fn output_path_for(source: &Path, has_subtitles: bool) -> PathBuf {
    let stem = source
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "output".into());
    let ext = if has_subtitles { "mkv" } else { "mp4" };
    let name = format!("{stem}_RESTORED_1080p.{ext}");
    match source.parent() {
        Some(p) => p.join(name),
        None => PathBuf::from(name),
    }
}

/// Expected frame count for `[start, end)` with rational fps (§4.6 — rational
/// arithmetic so rounding cannot drift across 30–40 chunks).
pub fn expected_frames(start_s: f64, end_s: f64, fps: &str) -> u64 {
    let (num, den) = probe::parse_fraction(fps).unwrap_or((0, 1));
    if num == 0 {
        return 0;
    }
    let frames = (end_s - start_s) * num as f64 / den as f64;
    frames.round().max(0.0) as u64
}

// --------------------------------------------------------------- runner ----

/// Runtime inputs that are NOT persisted (re-supplied on resume).
#[derive(Debug, Clone)]
pub struct JobConfig {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
    pub work_dir: PathBuf,
    /// Bare shader filenames resolve here when `use_gpu` (PLAN §3.4).
    pub shaders_dir: Option<PathBuf>,
    pub target_chunk_s: f64,
    pub priority: PriorityMode,
}

#[derive(Debug, PartialEq, Eq)]
pub enum JobOutcome {
    Complete,
    Paused,
}

/// Events a running job pushes to the UI (commands.rs forwards them to the
/// WebView via `app.emit` — telemetry is push-only, zero polling, §3.2).
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum JobEvent {
    /// Fine-grained FFmpeg progress inside the current chunk (emitted once
    /// per `-progress` block ≈ every 0.5 s — never per line).
    Progress {
        job_id: String,
        chunk_index: usize,
        chunk_total: usize,
        frame: u64,
        fps: f64,
        out_time_s: f64,
        chunk_duration_s: f64,
        temp_bytes: u64,
        free_bytes: u64,
    },
    /// Full chunk-grid snapshot at every state transition (encode/verify/
    /// stitch/pause/fail) — the `01..36` grid renders from this alone.
    Chunks {
        job_id: String,
        phase: JobPhase,
        chunks: Vec<ChunkState>,
        output_path: String,
        last_error: Option<String>,
    },
    /// One FFmpeg stderr line for the collapsible log drawer.
    Log { job_id: String, line: String },
    /// Terminal event: the runner thread is done (and has cleared itself
    /// from the active-job slot).
    Finished {
        job_id: String,
        outcome: String,
        output_path: String,
        error: Option<String>,
    },
}

/// Shared event sink installed by the Tauri command layer.
pub type JobHook = std::sync::Arc<dyn Fn(JobEvent) + Send + Sync>;

pub struct JobRunner {
    pub state: JobState,
    cfg: JobConfig,
    pause: ArcBool,
    /// Test hook: simulate a power cut right after chunk N is persisted.
    crash_after_chunk: Option<usize>,
    /// Test hook: request pause right after chunk N is persisted.
    pause_after_chunk: Option<usize>,
    /// Push-only telemetry sink (Phase 5): installed by the command layer.
    event_hook: Option<JobHook>,
    /// PID of the ffmpeg child currently encoding — `cancel_job` kills it.
    child_pid: std::sync::Arc<std::sync::Mutex<Option<u32>>>,
}

// Local alias so the struct stays readable without importing Arc everywhere.
type ArcBool = std::sync::Arc<AtomicBool>;

impl JobRunner {
    /// Probe the source, plan chunks, persist state BEFORE chunk 0 (§4.6).
    /// `vf` must already end with `,setpts=PTS-STARTPTS` for chunk encoding.
    pub fn create(
        source: &Path,
        preset_id: &str,
        vf: &str,
        encoder: &str,
        vbv: Vbv,
        threads: u32,
        x264_preset: &str,
        use_gpu: bool,
        include_audio: bool,
        include_subs: bool,
        cfg: JobConfig,
    ) -> Result<Self, String> {
        let source = absolute(source);
        let fingerprint = SourceFingerprint::capture(&source)?;
        let probe = probe::probe_file(source.to_str().ok_or("source path not utf-8")?)?;
        if probe.keyframes_s.is_empty() && probe.video_packets == 0 {
            return Err("source has no readable video packets".into());
        }

        let planned: Vec<PlannedChunk> =
            chunker::plan(&probe.keyframes_s, probe.duration_s, cfg.target_chunk_s);
        let chunks = planned
            .iter()
            .map(|p| ChunkState {
                index: p.index,
                start_s: p.start_s,
                end_s: p.end_s,
                status: ChunkStatus::Pending,
                attempts: 0,
                output: format!("chunk_{:04}.mkv", p.index + 1),
                frame_count: 0,
                sha256: String::new(),
                duration_s: 0.0,
                started_at: 0,
                finished_at: 0,
            })
            .collect();

        // Container follows the SUBTITLE TOGGLE (Phase 5 Import screen):
        // subs mapped → MKV, otherwise MP4 + faststart.
        let output = output_path_for(&source, include_subs && !probe.subtitles.is_empty());

        // Gate 4 fold-in 5: hard pre-flight — the job may not start unless
        // the work/output volume holds `2.2 ×` the Hard Max Size Cap (chunk
        // staging peaks at ~2× the final size). Checked on the actual
        // directories the job writes to, resolved to their existing
        // ancestor (⇒ correct volume even before dirs are created).
        let est = crate::estimator::estimate_size(&vbv, probe.duration_s, probe.total_audio_bps);
        let mut volume_checks: Vec<PathBuf> = vec![cfg.work_dir.clone()];
        if let Some(parent) = output.parent() {
            volume_checks.push(parent.to_path_buf());
        }
        for dir in &volume_checks {
            let disk = crate::estimator::check_disk_space(dir, est.max_cap_bytes)
                .map_err(|e| format!("disk pre-flight: {e}"))?;
            if !disk.ok {
                return Err(format!(
                    "insufficient disk space: {} bytes free on {}, need {} bytes (2.2 × {} byte hard cap) — free space before starting the job",
                    disk.free_bytes, disk.path, disk.required_bytes, disk.max_cap_bytes
                ));
            }
        }

        let job_id = format!(
            "job_{}",
            now_unix()
        );
        // Fold-in 2: resolve the Vulkan instance ONCE per job (preflight
        // round-trip per candidate index) and persist it for every chunk.
        let vk_index = if use_gpu {
            tools::gpu_path_status(&cfg.ffmpeg)
                .device
                .unwrap_or(0)
        } else {
            0
        };
        let mut state = JobState {
            version: JOB_STATE_VERSION,
            job_id,
            phase: JobPhase::Running,
            pause_requested: false,
            source: fingerprint,
            probe,
            preset_id: preset_id.to_string(),
            vf: vf.to_string(),
            encoder: encoder.to_string(),
            vbv,
            threads,
            x264_preset: x264_preset.to_string(),
            use_gpu,
            vk_index,
            include_audio,
            include_subs,
            priority: cfg.priority,
            target_chunk_s: cfg.target_chunk_s,
            output_path: output.to_string_lossy().into_owned(),
            chunks,
            last_error: None,
            created_at: now_unix(),
            updated_at: now_unix(),
        };
        state.pause_requested = false;
        let runner = Self::from_state(state, cfg)?;
        // Persist the full plan before encoding chunk 0 (PLAN §4.6 step 5).
        runner.save()?;
        Ok(runner)
    }

    /// Resume path: load `job_state.json` (discarding torn tmp writes) and
    /// re-validate the source fingerprint before touching anything.
    pub fn open(cfg: JobConfig) -> Result<Self, String> {
        let state = load_state(&cfg.work_dir)?;
        state.source.verify_unchanged()?;
        Self::from_state(state, cfg)
    }

    fn from_state(state: JobState, cfg: JobConfig) -> Result<Self, String> {
        fs::create_dir_all(cfg.work_dir.join("chunks")).map_err(|e| format!("chunks dir: {e}"))?;
        let pause = ArcBool::new(AtomicBool::new(state.pause_requested));
        Ok(Self {
            state,
            cfg,
            pause,
            crash_after_chunk: None,
            pause_after_chunk: None,
            event_hook: None,
            child_pid: std::sync::Arc::new(std::sync::Mutex::new(None)),
        })
    }

    /// Install the push-only telemetry sink (Phase 5 — no polling).
    pub fn set_event_hook(&mut self, hook: JobHook) {
        self.event_hook = Some(hook);
    }

    /// Shared pause flag — the command layer can request a clean stop
    /// between chunks from another thread without `&mut self`.
    pub fn pause_flag(&self) -> ArcBool {
        self.pause.clone()
    }

    /// Shared slot holding the PID of the ffmpeg child currently encoding
    /// (cancel kills it; cleared when the child exits).
    pub fn child_pid_slot(&self) -> std::sync::Arc<std::sync::Mutex<Option<u32>>> {
        self.child_pid.clone()
    }

    /// Forward one event if a sink is installed.
    pub fn emit(&self, ev: JobEvent) {
        if let Some(hook) = &self.event_hook {
            hook(ev);
        }
    }

    /// Snapshot of the chunk grid + phase for a `JobEvent::Chunks`.
    pub fn emit_chunks(&self) {
        let phase = self.state.phase;
        self.emit(JobEvent::Chunks {
            job_id: self.state.job_id.clone(),
            phase,
            chunks: self.state.chunks.clone(),
            output_path: self.state.output_path.clone(),
            last_error: self.state.last_error.clone(),
        });
    }

    pub fn set_crash_after_chunk(&mut self, index: Option<usize>) {
        self.crash_after_chunk = index;
    }

    pub fn set_pause_after_chunk(&mut self, index: Option<usize>) {
        self.pause_after_chunk = index;
    }

    /// Pause After Current Chunk (PLAN §4.6): flag in memory + persisted
    /// `pause_requested`; the loop checks it between chunks and stops cleanly.
    pub fn request_pause(&mut self) -> Result<(), String> {
        self.pause.store(true, Ordering::SeqCst);
        self.state.pause_requested = true;
        self.save()
    }

    pub fn clear_pause(&mut self) -> Result<(), String> {
        self.pause.store(false, Ordering::SeqCst);
        self.state.pause_requested = false;
        self.save()
    }

    fn save(&self) -> Result<(), String> {
        save_state(&self.state, &self.cfg.work_dir)
    }

    /// Job work dir (state + chunks live here; used by the command layer).
    pub fn work_dir(&self) -> &Path {
        &self.cfg.work_dir
    }

    /// Drive the job: encode → verify → (pause?) … → stitch → verify → purge.
    /// Returns `Complete` when the final output passed verification, `Paused`
    /// when a pause request was honored between chunks.
    pub fn run(&mut self) -> Result<JobOutcome, String> {
        if self.state.phase == JobPhase::Complete {
            return Ok(JobOutcome::Complete);
        }
        if self.state.phase == JobPhase::Failed {
            // Allow explicit retry: reset phase; exhausted chunks still fail.
            self.state.phase = JobPhase::Running;
        }
        self.emit_chunks();

        loop {
            // Pause is honored AFTER the current chunk, before starting the
            // next one (and before the stitch if all chunks are done).
            if self.pause.load(Ordering::SeqCst) {
                self.state.phase = JobPhase::Paused;
                self.state.pause_requested = true;
                self.save()?;
                self.emit_chunks();
                return Ok(JobOutcome::Paused);
            }

            // First chunk that is not done → encode it (crash leftovers
            // `encoding`/`verifying` are simply redone from scratch).
            let next = self.state.chunks.iter().position(|c| c.status != ChunkStatus::Done);
            let Some(idx) = next else { break };

            if self.state.chunks[idx].status == ChunkStatus::Failed
                && self.state.chunks[idx].attempts >= MAX_ATTEMPTS
            {
                let msg = self
                    .state
                    .last_error
                    .clone()
                    .unwrap_or_else(|| format!("chunk {} failed permanently", idx + 1));
                self.state.phase = JobPhase::Failed;
                self.save()?;
                self.emit_chunks();
                return Err(msg);
            }

            // Reconcile pass before stitch: a chunk whose frame count drifts
            // from its rational expectation gets re-encoded (§4.6).
            if self.state.chunks[idx].status == ChunkStatus::Done {
                // unreachable (position picked non-Done) — kept for clarity
                continue;
            }

            match self.encode_and_verify(idx) {
                Ok(()) => {
                    self.save()?;
                    self.emit_chunks();
                    if self.crash_after_chunk == Some(idx) {
                        // Simulated power cut: state on disk already has this
                        // chunk `done`; nothing else is written.
                        return Err(format!("simulated power cut after chunk {}", idx + 1));
                    }
                    if self.pause_after_chunk == Some(idx) {
                        self.pause.store(true, Ordering::SeqCst);
                    }
                }
                Err(msg) => {
                    let ch = &mut self.state.chunks[idx];
                    ch.attempts += 1;
                    if ch.attempts >= MAX_ATTEMPTS {
                        ch.status = ChunkStatus::Failed;
                        self.state.phase = JobPhase::Failed;
                        self.state.last_error = Some(msg.clone());
                        self.save()?;
                        self.emit_chunks();
                        return Err(format!(
                            "chunk {} failed after {MAX_ATTEMPTS} attempts: {msg}",
                            idx + 1
                        ));
                    }
                    ch.status = ChunkStatus::Pending;
                    self.state.last_error = Some(msg.clone());
                    self.save()?;
                    self.emit_chunks();
                }
            }
        }

        // All chunks done → pre-stitch sum check (§4.6): sum(frame_count)
        // must equal round(total_duration × fps) within ±1 frame.
        self.reconcile_frame_sum()?;

        // Single-command stitch (§4.6) + final verification + purge.
        self.state.phase = JobPhase::Stitching;
        self.save()?;
        self.emit_chunks();
        self.state.source.verify_unchanged()?;
        self.stitch()?;
        let summary = self.verify_stitch()?;
        // Purge only AFTER verification passes (§4.6): chunks + concat.txt
        // go; job_state.json stays (marked complete) for audit.
        self.purge_temp()?;
        self.state.phase = JobPhase::Complete;
        self.state.last_error = Some(format!(
            "verified: {} frames, {:.3}s (tolerance {}s)",
            summary.frames, summary.duration_s, DURATION_TOLERANCE_S
        ));
        self.save()?;
        self.emit_chunks();
        Ok(JobOutcome::Complete)
    }

    // ------------------------------------------------------------ encode ----

    fn chunk_path(&self, ch: &ChunkState) -> PathBuf {
        self.cfg.work_dir.join("chunks").join(&ch.output)
    }

    fn encode_and_verify(&mut self, idx: usize) -> Result<(), String> {
        self.state.source.verify_unchanged()?;

        let start = self.state.chunks[idx].start_s;
        let end = self.state.chunks[idx].end_s;
        let out = self.chunk_path(&self.state.chunks[idx]);

        // Drop any partial from a previous crash before re-encoding.
        if out.exists() {
            let _ = fs::remove_file(&out);
        }

        {
            let ch = &mut self.state.chunks[idx];
            ch.status = ChunkStatus::Encoding;
            ch.started_at = now_unix();
        }
        self.save()?;

        // ---- ffmpeg argv (PLAN §4.6 per-chunk encode) ----
        // `-progress pipe:2`: machine-readable telemetry on stderr (the
        // single push-only source, §3.2); `-nostats` drops the \r spam so
        // stderr = progress blocks + real log/error lines only.
        let mut args: Vec<String> = vec![
            "-hide_banner".into(),
            "-y".into(),
            "-progress".into(),
            "pipe:2".into(),
            "-nostats".into(),
        ];
        if self.state.use_gpu {
            // PLAN fix 3: explicit device handoff for the hwupload path.
            // Fold-in 2: instance index resolved by preflight at create.
            args.push("-init_hw_device".into());
            args.push(format!("vulkan=vk:{}", self.state.vk_index));
            args.push("-filter_hw_device".into());
            args.push("vk".into());
        }
        if start > 0.0 {
            // Input seek (BEFORE -i): frame-accurate, decoded — never -c copy.
            // µs-floor: never round a keyframe PTS up (see chunker::ss_arg).
            args.push("-ss".into());
            args.push(chunker::ss_arg(start));
        }
        args.push("-t".into());
        // Non-final chunks read strictly BEFORE the next chunk's boundary
        // frame: `-t <exact boundary>` inclusion of the equality edge is
        // build-dependent (observed: one FFmpeg build includes the boundary
        // keyframe → duplicated seam frame). A 1 ms guard can never drop a
        // real frame (native fps ≥ 10 → frame spacing ≥ 100 ms) while making
        // the boundary frame belong to exactly one chunk.
        let mut read_dur = end - start;
        if idx + 1 < self.state.chunks.len() {
            read_dur -= 0.001;
        }
        args.push(chunker::dur_arg(read_dur));
        args.push("-i".into());
        args.push(self.state.source.path.clone());
        args.push("-map".into());
        args.push("0:v:0".into());
        args.push("-vf".into());
        args.push(self.state.vf.clone());
        args.push("-c:v".into());
        args.push(self.state.encoder.clone());
        args.extend(encoder::encoder_flags(
            &self.state.encoder,
            &self.state.vbv,
            self.state.threads,
            &self.state.x264_preset,
        ));
        args.push("-pix_fmt".into());
        args.push("yuv420p".into());
        // NO `-r`: forcing the native rate re-clocks the chunk through the
        // fps filter, and MKV sources carry ms-rounded timestamps that sit
        // slightly off the exact rate grid — the CFR pass then inserts a
        // fill frame per chunk (observed: 481 vs 480), which would pile up
        // across dozens of chunks. Preserving source PTS keeps native
        // cadence exactly (and stays faithful for VFR sources).
        //
        // Gate 4 fold-in 1: explicitly forbid ANY retiming on the mux side
        // too — `-fps_mode passthrough` kills the MKV muxer's ms-grid CFR
        // fill (+1 mid-chunk frame observed in Linux job B) at the source.
        args.push("-fps_mode".into());
        args.push("passthrough".into());
        args.push("-an".into());
        args.push("-f".into());
        args.push("matroska".into());
        args.push(out.to_string_lossy().into_owned());

        let mut cmd = Command::new(&self.cfg.ffmpeg);
        cmd.args(&args);
        cmd.stderr(std::process::Stdio::piped()); // live telemetry (§3.2)
        if self.state.use_gpu {
            if let Some(dir) = &self.cfg.shaders_dir {
                cmd.current_dir(dir);
            }
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("spawn ffmpeg for chunk {}: {e}", idx + 1))?;
        let _ = crate::priority::apply_to_pid(child.id(), self.cfg.priority);
        {
            let mut slot = self.child_pid.lock().unwrap_or_else(|e| e.into_inner());
            *slot = Some(child.id());
        }

        // Reader thread owns the child: drains stderr, parses `-progress`
        // blocks (one Progress event ≈ every 0.5 s), forwards real log
        // lines, then waits for exit. The main thread just joins — so the
        // UI stream never blocks chunk processing.
        let hook = self.event_hook.clone();
        let job_id = self.state.job_id.clone();
        let chunk_index = idx;
        let chunk_total = self.state.chunks.len();
        let chunk_duration_s = end - start;
        let out_path = out.clone();
        let work_dir = self.cfg.work_dir.clone();
        let base_temp = dir_size(&self.cfg.work_dir.join("chunks"));
        let pid_slot = self.child_pid.clone();
        let reader = std::thread::spawn(move || {
            let stderr = child.stderr.take().expect("stderr piped");
            let mut prog = crate::telemetry::Progress::default();
            let mut tail: Vec<String> = Vec::new();
            {
                use std::io::BufRead;
                let buf = std::io::BufReader::new(stderr);
                for line in buf.lines().map_while(Result::ok) {
                    if line.trim_start().starts_with("progress=") {
                        crate::telemetry::parse_line(&line, &mut prog);
                        if let Some(hook) = &hook {
                            let temp = base_temp
                                + std::fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0);
                            let free = fs2::available_space(&work_dir).unwrap_or(0);
                            hook(JobEvent::Progress {
                                job_id: job_id.clone(),
                                chunk_index,
                                chunk_total,
                                frame: prog.frame,
                                fps: prog.fps,
                                out_time_s: prog.out_time_us as f64 / 1e6,
                                chunk_duration_s,
                                temp_bytes: temp,
                                free_bytes: free,
                            });
                        }
                    } else if !line.trim().is_empty()
                        && !crate::telemetry::is_progress_line(&line)
                    {
                        if let Some(hook) = &hook {
                            hook(JobEvent::Log {
                                job_id: job_id.clone(),
                                line: line.clone(),
                            });
                        }
                        tail.push(line);
                        if tail.len() > 40 {
                            tail.remove(0);
                        }
                    }
                }
            }
            let status = child.wait();
            {
                let mut slot = pid_slot.lock().unwrap_or_else(|e| e.into_inner());
                *slot = None;
            }
            (tail, status)
        });
        let (tail_lines, wait_res) = reader
            .join()
            .map_err(|_| "ffmpeg reader thread panicked".to_string())?;
        let status = wait_res.map_err(|e| format!("wait ffmpeg chunk {}: {e}", idx + 1))?;
        if !status.success() {
            let tail = tail_lines.join(" | ");
            let _ = fs::remove_file(&out); // purge partial immediately
            return Err(format!("ffmpeg exit {:?}: {tail}", status.code()));
        }

        {
            let ch = &mut self.state.chunks[idx];
            ch.status = ChunkStatus::Verifying;
        }
        self.save()?;

        let expected_dur = end - start;
        let (frames, dur, sha) = verify_chunk(&self.cfg, &out, expected_dur)?;
        let ch = &mut self.state.chunks[idx];
        ch.status = ChunkStatus::Done;
        ch.frame_count = frames;
        ch.duration_s = dur;
        ch.sha256 = sha;
        ch.finished_at = now_unix();
        purge_chunk_temp(&self.cfg.work_dir)?; // §4.6: purge on `done`
        Ok(())
    }

    /// §4.6: sum(frame_count) vs round(D × fps), ±1 frame. On a larger
    /// mismatch, re-encode the chunk that deviates most from its own rational
    /// expectation (mark verify-fail → attempts++ → pending).
    fn reconcile_frame_sum(&mut self) -> Result<(), String> {
        let fps = self.state.probe.r_frame_rate.clone();
        let total_expected = expected_frames(
            self.state.chunks.first().map(|c| c.start_s).unwrap_or(0.0),
            self.state.probe.duration_s,
            &fps,
        );
        let sum: u64 = self.state.chunks.iter().map(|c| c.frame_count).sum();
        let diff = sum.abs_diff(total_expected);
        if diff <= 1 {
            return Ok(());
        }
        // Find the worst per-chunk deviation.
        let mut worst: Option<(usize, u64)> = None;
        for (i, c) in self.state.chunks.iter().enumerate() {
            let exp = expected_frames(c.start_s, c.end_s, &fps);
            let d = c.frame_count.abs_diff(exp);
            if worst.map(|(_, wd)| d > wd).unwrap_or(true) {
                worst = Some((i, d));
            }
        }
        let Some((worst_i, _)) = worst else {
            return Ok(());
        };
        let ch = &mut self.state.chunks[worst_i];
        ch.status = ChunkStatus::VerifyFail;
        ch.attempts += 1;
        if ch.attempts >= MAX_ATTEMPTS {
            let msg = format!(
                "frame sum {sum} vs expected {total_expected} (Δ{diff}) and chunk {} exhausted retries",
                worst_i + 1
            );
            self.state.phase = JobPhase::Failed;
            self.state.last_error = Some(msg.clone());
            self.save()?;
            return Err(msg);
        }
        // Loop back: run() will pick this chunk up (status != Done).
        // We signal by returning Ok after marking; run() re-enters the loop.
        // To actually re-enter, we emulate by returning a special marker —
        // simplest: perform the re-encode inline.
        self.save()?;
        let idx = worst_i;
        match self.encode_and_verify(idx) {
            Ok(()) => self.save(),
            Err(msg) => {
                let ch = &mut self.state.chunks[idx];
                ch.attempts += 1;
                if ch.attempts >= MAX_ATTEMPTS {
                    ch.status = ChunkStatus::Failed;
                    self.state.phase = JobPhase::Failed;
                } else {
                    ch.status = ChunkStatus::Pending;
                }
                self.state.last_error = Some(msg);
                self.save()
            }
        }
    }

    // ----------------------------------------------------------- stitch ----

    /// Single-command stitch: concat demuxer (verified chunks) + master
    /// audio/subtitle remux in ONE FFmpeg run — no intermediate final video
    /// ever exists (peak temp ≈ 2× final size, Fix 1).
    fn stitch(&self) -> Result<(), String> {
        let chunks_dir = self.cfg.work_dir.join("chunks");
        let concat = chunks_dir.join("concat.txt");
        // Bare filenames relative to the list file (smelt PR #15 lesson).
        let mut manifest = String::new();
        for ch in &self.state.chunks {
            manifest.push_str(&format!("file '{}'\n", ch.output));
        }
        fs::write(&concat, manifest).map_err(|e| format!("concat.txt: {e}"))?;

        // Track toggles (Phase 5 Import screen): when a track is toggled
        // OFF its `-map` is omitted entirely — with any `-map` present,
        // FFmpeg's automatic stream selection never re-adds it.
        let subs_mapped = self.state.include_subs && !self.state.probe.subtitles.is_empty();
        let output = Path::new(&self.state.output_path);
        let mut args: Vec<String> = vec![
            "-hide_banner".into(),
            "-y".into(),
            "-f".into(),
            "concat".into(),
            "-safe".into(),
            "0".into(),
            "-i".into(),
            concat.to_string_lossy().into_owned(),
            "-i".into(),
            self.state.source.path.clone(),
            "-map".into(),
            "0:v:0".into(),
        ];
        if self.state.include_audio {
            args.push("-map".into());
            args.push("1:a?".into());
        }
        args.push("-c:v".into());
        args.push("copy".into());
        if self.state.include_audio {
            args.push("-c:a".into());
            args.push("copy".into());
        }
        if subs_mapped {
            args.push("-map".into());
            args.push("1:s?".into());
            // MKV path: subtitle streams copy verbatim (Fix 1: `-c:s copy`
            // is only ever used for MKV — SRT into MP4 is never attempted).
            args.push("-c:s".into());
            args.push("copy".into());
        } else {
            // MP4 path (no subtitle streams mapped): faststart moov.
            args.push("-movflags".into());
            args.push("+faststart".into());
        }
        args.push(output.to_string_lossy().into_owned());

        let res = Command::new(&self.cfg.ffmpeg)
            .args(&args)
            .output()
            .map_err(|e| format!("spawn stitch: {e}"))?;
        if !res.status.success() {
            let tail = String::from_utf8_lossy(&res.stderr)
                .lines()
                .rev()
                .take(6)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join(" | ");
            return Err(format!("stitch ffmpeg exit {:?}: {tail}", res.status.code()));
        }
        Ok(())
    }

    /// Final verification (Fix 2): |duration_final − duration_master| ≤ 50 ms,
    /// video present (+audio iff master has audio, +subs iff master has subs),
    /// frame count vs sum(chunk frames) and vs master packets within ±1,
    /// decode probe passing, and MP4 faststart (moov before mdat).
    fn verify_stitch(&self) -> Result<StitchSummary, String> {
        let out = &self.state.output_path;
        let (json, _, ok) = tools::capture(
            &self.cfg.ffprobe,
            &[
                "-v",
                "error",
                "-show_format",
                "-show_streams",
                "-of",
                "json",
                out,
            ],
        )?;
        if !ok {
            return Err("ffprobe failed on final output".into());
        }
        #[derive(Deserialize)]
        struct Ff {
            duration: Option<String>,
        }
        #[derive(Deserialize)]
        struct Fs {
            codec_type: Option<String>,
            width: Option<u32>,
        }
        #[derive(Deserialize)]
        struct Fj {
            format: Option<Ff>,
            streams: Vec<Fs>,
        }
        let parsed: Fj = serde_json::from_str(&json).map_err(|e| format!("ffprobe json: {e}"))?;
        let out_dur: f64 = parsed
            .format
            .and_then(|f| f.duration)
            .and_then(|d| d.parse().ok())
            .unwrap_or(0.0);
        let master_dur = self.state.probe.duration_s;
        if (out_dur - master_dur).abs() > DURATION_TOLERANCE_S {
            return Err(format!(
                "final duration {out_dur:.3}s vs master {master_dur:.3}s exceeds ±{DURATION_TOLERANCE_S}s"
            ));
        }
        let has_video = parsed
            .streams
            .iter()
            .any(|s| s.codec_type.as_deref() == Some("video") && s.width.unwrap_or(0) > 0);
        if !has_video {
            return Err("final output has no video stream".into());
        }
        let has_audio = parsed
            .streams
            .iter()
            .any(|s| s.codec_type.as_deref() == Some("audio"));
        if self.state.include_audio && !self.state.probe.audio.is_empty() && !has_audio {
            return Err("final output lost the master's audio".into());
        }
        let has_subs = parsed
            .streams
            .iter()
            .any(|s| s.codec_type.as_deref() == Some("subtitle"));
        if self.state.include_subs && !self.state.probe.subtitles.is_empty() && !has_subs {
            return Err("final output lost the master's subtitles".into());
        }
        if !self.state.include_subs && has_subs {
            return Err("subtitle toggle is OFF but the output carries subtitles".into());
        }

        // Frame count: final vs sum(chunk frame_count) ±1, and vs the
        // master's packet count ±1 (both must hold — Fix 2 / §4.6).
        let (frames, _, ok) = tools::capture(
            &self.cfg.ffprobe,
            &[
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-count_frames",
                "-show_entries",
                "stream=nb_read_frames",
                "-of",
                "csv=p=0",
                out,
            ],
        )?;
        if !ok {
            return Err("frame count probe failed".into());
        }
        let final_frames: u64 = frames
            .trim()
            .lines()
            .next()
            .and_then(|l| l.trim().parse().ok())
            .unwrap_or(0);
        if final_frames == 0 {
            return Err("final output reports zero frames".into());
        }
        let sum_chunks: u64 = self.state.chunks.iter().map(|c| c.frame_count).sum();
        if final_frames.abs_diff(sum_chunks) > 1 {
            return Err(format!(
                "final frames {final_frames} vs sum(chunks) {sum_chunks} differs by more than 1"
            ));
        }
        let master_packets = self.state.probe.video_packets;
        if master_packets > 0 && final_frames.abs_diff(master_packets) > 1 {
            return Err(format!(
                "final frames {final_frames} vs master packets {master_packets} differs by more than 1"
            ));
        }

        // Decode probe: the whole file must decode cleanly.
        let dec = Command::new(&self.cfg.ffmpeg)
            .args(["-v", "error", "-i", out.as_str(), "-f", "null", "-"])
            .output()
            .map_err(|e| format!("decode probe spawn: {e}"))?;
        if !dec.status.success() {
            let tail = String::from_utf8_lossy(&dec.stderr);
            return Err(format!("decode probe failed: {}", tail.lines().next().unwrap_or("")));
        }

        // MP4 faststart: `moov` must appear before `mdat` in the first MiB.
        if out.ends_with(".mp4") {
            check_faststart(Path::new(out))?;
        }

        Ok(StitchSummary {
            frames: final_frames,
            duration_s: out_dur,
        })
    }

    /// Immediate temp cleanup AFTER verification: chunks + concat.txt.
    /// `job_state.json` is kept (marked complete) for audit (§4.6).
    fn purge_temp(&self) -> Result<(), String> {
        let chunks_dir = self.cfg.work_dir.join("chunks");
        if chunks_dir.exists() {
            fs::remove_dir_all(&chunks_dir).map_err(|e| format!("purge chunks: {e}"))?;
        }
        Ok(())
    }
}

pub struct StitchSummary {
    pub frames: u64,
    pub duration_s: f64,
}

/// `moov` atom must precede `mdat` for HTTP/faststart playback.
pub fn check_faststart(path: &Path) -> Result<(), String> {
    let mut f = File::open(path).map_err(|e| format!("faststart open: {e}"))?;
    let mut buf = vec![0u8; 1024 * 1024];
    let n = f.read(&mut buf).map_err(|e| format!("faststart read: {e}"))?;
    buf.truncate(n);
    let moov = find_bytes(&buf, b"moov");
    let mdat = find_bytes(&buf, b"mdat");
    match (moov, mdat) {
        (Some(moov), Some(mdat)) if moov < mdat => Ok(()),
        (Some(_), Some(_)) => Err("MP4 is not faststart (moov after mdat)".into()),
        (None, _) => Err("MP4 moov atom not found in first MiB — not faststart".into()),
        (Some(_), None) => Ok(()), // moov first, mdat beyond 1 MiB — fine
    }
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|w| w == needle)
}

/// Per-chunk verify (PLAN §4.6 `verifying`): video stream exists, duration
/// within ±1 s of expected, frame count > 0, decode probe passes.
/// Returns `(frames, duration_s, sha256)`.
fn verify_chunk(cfg: &JobConfig, out: &Path, expected_dur: f64) -> Result<(u64, f64, String), String> {
    let (json, _, ok) = tools::capture(
        &cfg.ffprobe,
        &[
            "-v",
            "error",
            "-show_format",
            "-show_streams",
            "-of",
            "json",
            out.to_str().ok_or("chunk path not utf-8")?,
        ],
    )?;
    if !ok {
        return Err("ffprobe failed on chunk".into());
    }
    #[derive(Deserialize)]
    struct Ff {
        duration: Option<String>,
    }
    #[derive(Deserialize)]
    struct Fs {
        codec_type: Option<String>,
        width: Option<u32>,
    }
    #[derive(Deserialize)]
    struct Fj {
        format: Option<Ff>,
        streams: Vec<Fs>,
    }
    let parsed: Fj = serde_json::from_str(&json).map_err(|e| format!("chunk json: {e}"))?;
    let has_video = parsed
        .streams
        .iter()
        .any(|s| s.codec_type.as_deref() == Some("video") && s.width.unwrap_or(0) > 0);
    if !has_video {
        return Err("chunk has no video stream".into());
    }
    let dur: f64 = parsed
        .format
        .and_then(|f| f.duration)
        .and_then(|d| d.parse().ok())
        .unwrap_or(0.0);
    if (dur - expected_dur).abs() > CHUNK_DURATION_TOLERANCE_S {
        return Err(format!(
            "chunk duration {dur:.3}s vs expected {expected_dur:.3}s outside ±{CHUNK_DURATION_TOLERANCE_S}s"
        ));
    }

    let (frames_csv, _, ok) = tools::capture(
        &cfg.ffprobe,
        &[
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-count_frames",
            "-show_entries",
            "stream=nb_read_frames",
            "-of",
            "csv=p=0",
            out.to_str().ok_or("chunk path not utf-8")?,
        ],
    )?;
    if !ok {
        return Err("chunk frame count probe failed".into());
    }
    let frames: u64 = frames_csv
        .trim()
        .lines()
        .next()
        .and_then(|l| l.trim().parse().ok())
        .unwrap_or(0);
    if frames == 0 {
        return Err("chunk reports zero frames".into());
    }

    let dec = Command::new(&cfg.ffmpeg)
        .args(["-v", "error", "-i", out.to_str().ok_or("chunk path not utf-8")?, "-f", "null", "-"])
        .output()
        .map_err(|e| format!("chunk decode probe spawn: {e}"))?;
    if !dec.status.success() {
        return Err("chunk decode probe failed".into());
    }

    let sha = sha256_file(out)?;
    Ok((frames, dur, sha))
}

pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut f = File::open(path).map_err(|e| format!("sha256 open: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).map_err(|e| format!("sha256 read: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

/// Delete leftover temp artifacts inside `chunks/` (PLAN §4.6
/// `purge_chunk_temp()` — called on every `done` transition).
fn purge_chunk_temp(work_dir: &Path) -> Result<(), String> {
    let chunks_dir = work_dir.join("chunks");
    if !chunks_dir.exists() {
        return Ok(());
    }
    for entry in fs::read_dir(&chunks_dir).map_err(|e| format!("purge read: {e}"))? {
        let entry = entry.map_err(|e| format!("purge entry: {e}"))?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.ends_with(".tmp") || name.ends_with(".partial") {
            fs::remove_file(entry.path()).map_err(|e| format!("purge {name}: {e}"))?;
        }
    }
    Ok(())
}

fn absolute(p: &Path) -> PathBuf {
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Phase 6 fold-in 1: `job-event` payloads are FLAT — serde
    /// `tag = "kind"` with struct variants puts every field at the top
    /// level (no `event` wrapper) with snake_case keys. The React listener
    /// reads exactly this shape; a rename or a nesting change would
    /// silently desync the UI from the encoder, so this locks the contract.
    #[test]
    fn job_event_json_contract_is_flat() {
        let keys_of = |v: &serde_json::Value| {
            let mut k: Vec<String> = v
                .as_object()
                .expect("event must be a JSON object")
                .keys()
                .cloned()
                .collect();
            k.sort();
            k
        };

        let progress = JobEvent::Progress {
            job_id: "job_1".into(),
            chunk_index: 2,
            chunk_total: 36,
            frame: 1234,
            fps: 48.5,
            out_time_s: 12.5,
            chunk_duration_s: 300.0,
            temp_bytes: 100,
            free_bytes: 200,
        };
        let v = serde_json::to_value(&progress).unwrap();
        assert_eq!(v["kind"], "progress");
        assert!(v.get("event").is_none(), "no `event` wrapper — flat contract");
        assert_eq!(
            keys_of(&v),
            [
                "chunk_duration_s",
                "chunk_index",
                "chunk_total",
                "fps",
                "frame",
                "free_bytes",
                "job_id",
                "kind",
                "out_time_s",
                "temp_bytes",
            ]
        );
        assert_eq!(v["chunk_index"], 2);
        assert_eq!(v["fps"], 48.5);

        let chunks = JobEvent::Chunks {
            job_id: "job_1".into(),
            phase: JobPhase::Paused,
            chunks: vec![minimal_state().chunks[0].clone()],
            output_path: "/o.mp4".into(),
            last_error: None,
        };
        let v = serde_json::to_value(&chunks).unwrap();
        assert_eq!(v["kind"], "chunks");
        assert_eq!(v["phase"], "paused", "JobPhase must serialize snake_case");
        assert!(v["chunks"].is_array());
        assert_eq!(v["output_path"], "/o.mp4");
        assert!(v.get("event").is_none());
        let row = &v["chunks"][0];
        let mut row_keys: Vec<String> = row.as_object().unwrap().keys().cloned().collect();
        row_keys.sort();
        assert_eq!(
            row_keys,
            [
                "attempts",
                "duration_s",
                "end_s",
                "finished_at",
                "frame_count",
                "index",
                "output",
                "sha256",
                "start_s",
                "started_at",
                "status",
            ],
            "ChunkState field names are part of the UI contract"
        );
        assert_eq!(row["status"], "pending", "ChunkStatus snake_case");

        let log = JobEvent::Log { job_id: "job_1".into(), line: "frame=1 fps=2".into() };
        let v = serde_json::to_value(&log).unwrap();
        assert_eq!(keys_of(&v), ["job_id", "kind", "line"]);

        let fin = JobEvent::Finished {
            job_id: "job_1".into(),
            outcome: "complete".into(),
            output_path: "/o.mp4".into(),
            error: None,
        };
        let v = serde_json::to_value(&fin).unwrap();
        assert_eq!(v["kind"], "finished");
        assert_eq!(v["outcome"], "complete");
        assert!(v.get("event").is_none());
    }

    #[test]
    fn state_roundtrip_is_atomic_and_discards_torn_tmp() {
        let dir = std::env::temp_dir().join(format!("filmsutra_state_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let mut state = minimal_state();
        state.phase = JobPhase::Running;
        save_state(&state, &dir).unwrap();

        // Simulate a torn write: leftover tmp must be discarded on load.
        fs::write(dir.join("job_state.json.tmp"), "{torn").unwrap();
        let loaded = load_state(&dir).unwrap();
        assert_eq!(loaded.job_id, state.job_id);
        assert_eq!(loaded.phase, JobPhase::Running);
        assert!(!dir.join("job_state.json.tmp").exists());

        state.phase = JobPhase::Paused;
        save_state(&state, &dir).unwrap();
        let loaded = load_state(&dir).unwrap();
        assert_eq!(loaded.phase, JobPhase::Paused);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn output_naming_auto_selects_mkv_for_subs() {
        let src = Path::new("/movies/Some_Film.mkv");
        assert_eq!(
            output_path_for(src, false),
            PathBuf::from("/movies/Some_Film_RESTORED_1080p.mp4")
        );
        assert_eq!(
            output_path_for(src, true),
            PathBuf::from("/movies/Some_Film_RESTORED_1080p.mkv")
        );
    }

    #[test]
    fn fingerprint_detects_len_change() {
        let f = std::env::temp_dir().join(format!("filmsutra_fp_test_{}", std::process::id()));
        fs::write(&f, b"abc").unwrap();
        let fp = SourceFingerprint::capture(&f).unwrap();
        fp.verify_unchanged().unwrap();
        fs::write(&f, b"abcd").unwrap(); // grew by one byte
        assert!(fp.verify_unchanged().unwrap_err().contains("read-only"));
        let _ = fs::remove_file(&f);
    }

    #[test]
    fn expected_frames_rational_math() {
        // 10 s at 24000/1001 → 239.76 → 240
        assert_eq!(expected_frames(0.0, 10.0, "24000/1001"), 240);
        assert_eq!(expected_frames(0.0, 30.0, "24000/1001"), 719); // 719.28 → 719
        assert_eq!(expected_frames(0.0, 10.0, "25/1"), 250);
    }

    #[test]
    fn faststart_check_orders_moov_before_mdat() {
        let dir = std::env::temp_dir().join(format!("filmsutra_fs_test_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let good = dir.join("good.mp4");
        fs::write(&good, b"\0\0\0 ftypmp42 moov some bytes mdat payload").unwrap();
        check_faststart(&good).unwrap();
        let bad = dir.join("bad.mp4");
        fs::write(&bad, b"\0\0\0 ftypmp42 mdat payload then moov later").unwrap();
        assert!(check_faststart(&bad).unwrap_err().contains("faststart"));
        let _ = fs::remove_dir_all(&dir);
    }

    fn minimal_state() -> JobState {
        JobState {
            version: JOB_STATE_VERSION,
            job_id: "job_test".into(),
            phase: JobPhase::Running,
            pause_requested: false,
            source: SourceFingerprint {
                path: "/movies/x.mkv".into(),
                len: 1,
                mtime_secs: 0,
                mtime_nanos: 0,
            },
            probe: ProbeResult {
                path: "/movies/x.mkv".into(),
                duration_s: 30.0,
                width: 1280,
                height: 720,
                sar: "1:1".into(),
                display_width: 1280.0,
                r_frame_rate: "24000/1001".into(),
                avg_frame_rate: "24000/1001".into(),
                fps: 23.976,
                vfr: false,
                field_order: "progressive".into(),
                interlaced: false,
                codec_name: "h264".into(),
                pix_fmt: Some("yuv420p".into()),
                color_transfer: None,
                audio: vec![],
                subtitles: vec![],
                keyframes_s: vec![0.0],
                video_packets: 720,
                total_audio_bps: 128_000,
            },
            preset_id: "test".into(),
            vf: "scale=1920:1080,setpts=PTS-STARTPTS".into(),
            encoder: "libx264".into(),
            vbv: encoder::compute_vbv(30.0, 128_000, None, encoder::QualityTier::Balanced),
            threads: 0,
            x264_preset: "medium".into(),
            use_gpu: false,
            vk_index: 0,
            include_audio: true,
            include_subs: true,
            priority: PriorityMode::Balanced,
            target_chunk_s: 300.0,
            output_path: "/movies/x_RESTORED_1080p.mp4".into(),
            chunks: vec![ChunkState {
                index: 0,
                start_s: 0.0,
                end_s: 30.0,
                status: ChunkStatus::Pending,
                attempts: 0,
                output: "chunk_0001.mkv".into(),
                frame_count: 0,
                sha256: String::new(),
                duration_s: 0.0,
                started_at: 0,
                finished_at: 0,
            }],
            last_error: None,
            created_at: 0,
            updated_at: 0,
        }
    }
}
