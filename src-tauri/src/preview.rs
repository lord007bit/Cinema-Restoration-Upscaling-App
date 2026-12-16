// SPDX-FileCopyrightText: 2026 lord007bit
// SPDX-License-Identifier: GPL-3.0-or-later

//! Preview Studio backend (PLAN §4.7) — Phase 4.
//!
//! * `render_pair` — frame-aligned before/after 15 s clips with strictly
//!   identical input seeks (Gate 4 fold-in 3): µs-floored `-ss/-t` input
//!   seek on BOTH sides, `setpts=PTS-STARTPTS`, `yuv420p`,
//!   `-fps_mode passthrough`, `-movflags +faststart`, equal frame grids
//!   (verified after render — a mismatch is a hard error).
//! * `quick_jump` — fast multi-point content scan across the middle 60%
//!   of the film (Gate 4 fold-in 4): ~1–2 s on 3.5-h multi-GB sources.
//!
//! No frame dumps: metrics come from tiny `rawvideo gray` pipes.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::chunker;

/// Preview pair length (PLAN §4.7 — 15 s split-screen clip).
pub const PREVIEW_SECONDS: f64 = 15.0;
/// Quick-jump probe raster (tiny → ~1 s of decode per point).
pub const PROBE_W: usize = 64;
pub const PROBE_H: usize = 36;
/// Points sampled across the middle 60% (Gate 4 fold-in 4; **16 / batch 4
/// since Gate 5 fold-in 3** — HDD-safe: ≤4 concurrent seeks keeps spinning
/// external USB drives from thrashing while a scan still finishes fast).
pub const QUICK_JUMP_POINTS: usize = 16;
/// Luma (0–255) below which the darkest point counts as a real "dark" scene.
pub const DARK_LUMA_THRESHOLD: f64 = 64.0;
/// Concurrent probes per batch (Gate 5 fold-in 3: 4 — HDD-safe).
const PROBE_BATCH: usize = 4;

/// One rendered preview pair. `render_id` is unique per render — the
/// frontend appends `?v={render_id}` to the asset URLs and re-keys the
/// `<video>` elements on it, busting the WebView2 media cache (fold-in 3).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreviewPair {
    pub before_path: String,
    pub restored_path: String,
    pub render_id: String,
    pub timestamp_s: f64,
    pub duration_s: f64,
    pub fps: f64,
    /// Identical on both sides (alignment is enforced post-render).
    pub frames: u64,
    pub target_width: u32,
    pub target_height: u32,
    pub use_gpu: bool,
    pub elapsed_ms: u64,
}

/// Content landmarks for the timeline (fold-in 4).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuickJump {
    pub mid_s: f64,
    pub dark_s: f64,
    pub closeup_s: f64,
    /// True when the darkest sampled point is genuinely dark
    /// (`< DARK_LUMA_THRESHOLD`); otherwise it is just the darkest of a
    /// bright film and should be labelled honestly in the UI.
    pub dark_is_dark: bool,
    pub points: usize,
    pub sampled: usize,
    pub dark_luma: f64,
    pub closeup_sharpness: f64,
    pub elapsed_ms: u64,
}

/// argv for ONE side of the pair — pure so tests can pin the contract.
///
/// Both sides are built from this single function with the same
/// `source`/`timestamp`/`out`-independent flags, which is what makes the
/// grids identical: µs-floored input seek, `-t 15`, `setpts=PTS-STARTPTS`,
/// `yuv420p`, `-fps_mode passthrough`, `-movflags +faststart` (fold-in 3).
/// `vk` only adds the GPU device init (never present on the CPU `before`
/// chain) and does not touch seek/timing.
pub fn build_preview_args(
    source: &Path,
    timestamp_s: f64,
    vf: &str,
    out: &Path,
    vk: Option<u32>,
) -> Vec<String> {
    let mut args: Vec<String> = vec!["-hide_banner".into(), "-y".into()];
    if let Some(index) = vk {
        // PLAN fix 3 / fold-in 2: explicit device handoff for libplacebo.
        args.push("-init_hw_device".into());
        args.push(format!("vulkan=vk:{index}"));
        args.push("-filter_hw_device".into());
        args.push("vk".into());
    }
    args.extend([
        // Identical input seek on both sides (fold-in 3): µs-FLOOR, never
        // round a keyframe PTS up (chunker::ss_arg), and `-t` as an input
        // option counts from the seek point → exactly 15 s of input.
        "-ss".into(),
        chunker::ss_arg(timestamp_s),
        "-t".into(),
        PREVIEW_SECONDS.to_string(),
        "-i".into(),
        source.to_string_lossy().into_owned(),
        "-map".into(),
        "0:v:0".into(),
        "-vf".into(),
        // Caller chain first, then normalize the clock so both sides start
        // at PTS 0 — frame N of one side is frame N of the other.
        format!("{vf},setpts=PTS-STARTPTS"),
        "-c:v".into(),
        "libx264".into(),
        "-preset".into(),
        "ultrafast".into(),
        "-crf".into(),
        "18".into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        // Native cadence preserved — no CFR retiming, ever (fold-in 1/3).
        "-fps_mode".into(),
        "passthrough".into(),
        "-movflags".into(),
        "+faststart".into(),
        "-an".into(),
        out.to_string_lossy().into_owned(),
    ]);
    args
}

/// Remove every rendered preview artifact from `out_dir` (Gate 5 fold-in 2:
/// switching movies or starting an encode must never leave stale frames
/// behind for the WebView2 media cache to find).
pub fn purge(out_dir: &Path) -> Result<usize, String> {
    let mut removed = 0usize;
    if !out_dir.is_dir() {
        return Ok(0);
    }
    let entries = std::fs::read_dir(out_dir)
        .map_err(|e| format!("preview purge read {}: {e}", out_dir.display()))?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.extension().map(|e| e == "mp4").unwrap_or(false) {
            if std::fs::remove_file(&p).is_ok() {
                removed += 1;
            }
        }
    }
    Ok(removed)
}

/// Parameters for one preview render. Core is Tauri-free so `preview_smoke`
/// (CI, both platforms) exercises the exact production code path.
pub struct PreviewRequest<'a> {
    pub source: &'a Path,
    pub timestamp_s: f64,
    /// Full restored chain from `filtergraph::build_*` (GPU or the CPU
    /// lanczos fallback — whatever the current machine resolves to).
    pub restored_vf: String,
    pub out_dir: &'a Path,
    pub ffmpeg: &'a Path,
    pub ffprobe: &'a Path,
    /// Bare shader filenames resolve here when the chain contains libplacebo.
    pub shaders_dir: Option<PathBuf>,
    pub use_gpu: bool,
    pub vk_index: u32,
    /// Target geometry (fit, no bars — same `<W>×<H>` as the job output).
    pub target_width: u32,
    pub target_height: u32,
}

/// Render `preview_before.mp4` + `preview_restored.mp4` into `out_dir`.
/// Stale outputs are deleted FIRST so a failed render can never leave the
/// WebView2 serving an old frame (fold-in 3 cache discipline).
pub fn render_pair(req: &PreviewRequest<'_>) -> Result<PreviewPair, String> {
    let t0 = Instant::now();
    std::fs::create_dir_all(req.out_dir)
        .map_err(|e| format!("preview dir create failed: {e}"))?;

    // PLAN §4.7 BEFORE chain: plain proportional fit — never pad, never
    // bars, exact target `<W>×<H>`.
    let before_vf = format!(
        "scale={}:{}:flags=lanczos,format=yuv420p,setsar=1",
        req.target_width, req.target_height
    );

    let before_out = req.out_dir.join("preview_before.mp4");
    let restored_out = req.out_dir.join("preview_restored.mp4");
    for stale in [&before_out, &restored_out] {
        let _ = std::fs::remove_file(stale);
    }

    let gpu_on_chain = req.use_gpu && req.restored_vf.contains("libplacebo");
    let sides: [(&str, &str, &PathBuf); 2] = [
        ("before", &before_vf, &before_out),
        ("restored", &req.restored_vf, &restored_out),
    ];
    for (label, vf, out) in sides {
        let vk = if label == "restored" && gpu_on_chain {
            Some(req.vk_index)
        } else {
            None
        };
        let args = build_preview_args(req.source, req.timestamp_s, vf, out, vk);
        let mut cmd = Command::new(req.ffmpeg);
        cmd.args(&args);
        if vk.is_some() {
            if let Some(dir) = &req.shaders_dir {
                cmd.current_dir(dir);
            }
        }
        let res = cmd
            .output()
            .map_err(|e| format!("preview {label}: failed to spawn ffmpeg: {e}"))?;
        if !res.status.success() {
            let tail = String::from_utf8_lossy(&res.stderr)
                .lines()
                .rev()
                .take(8)
                .collect::<Vec<_>>()
                .join(" | ");
            return Err(format!("preview {label} encode failed: {tail}"));
        }
    }

    // Fold-in 3 alignment guarantee: identical frame grids, hard error if
    // the two sides ever disagree (they must not — same seek, same input).
    let before = probe_grid(req.ffprobe, &before_out)?;
    let restored = probe_grid(req.ffprobe, &restored_out)?;
    if before.frames == 0 || restored.frames == 0 {
        return Err("preview rendered zero frames".into());
    }
    if before.frames != restored.frames {
        return Err(format!(
            "preview alignment broken: before={} frames vs restored={} frames",
            before.frames, restored.frames
        ));
    }

    Ok(PreviewPair {
        before_path: before_out.to_string_lossy().into_owned(),
        restored_path: restored_out.to_string_lossy().into_owned(),
        render_id: now_millis().to_string(),
        timestamp_s: req.timestamp_s,
        duration_s: PREVIEW_SECONDS,
        fps: before.fps,
        frames: before.frames,
        target_width: req.target_width,
        target_height: req.target_height,
        use_gpu: gpu_on_chain,
        elapsed_ms: t0.elapsed().as_millis() as u64,
    })
}

struct Grid {
    frames: u64,
    fps: f64,
}

fn probe_grid(ffprobe: &Path, file: &Path) -> Result<Grid, String> {
    let out = Command::new(ffprobe)
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-count_frames",
            "-show_entries",
            "stream=nb_read_frames,r_frame_rate",
            "-of",
            "json",
        ])
        .arg(file)
        .output()
        .map_err(|e| format!("ffprobe spawn failed: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "ffprobe failed on {}: {}",
            file.display(),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    let json: serde_json::Value =
        serde_json::from_slice(&out.stdout).map_err(|e| format!("ffprobe json: {e}"))?;
    let stream = json
        .get("streams")
        .and_then(|s| s.as_array())
        .and_then(|a| a.first())
        .ok_or("ffprobe returned no video stream")?;
    let frames = stream
        .get("nb_read_frames")
        .and_then(|v| v.as_str())
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let fps = stream
        .get("r_frame_rate")
        .and_then(|v| v.as_str())
        .and_then(parse_rate)
        .unwrap_or(0.0);
    Ok(Grid { frames, fps })
}

fn parse_rate(s: &str) -> Option<f64> {
    let (n, d) = s.split_once('/')?;
    let n: f64 = n.parse().ok()?;
    let d: f64 = d.parse().ok()?;
    if d == 0.0 {
        return None;
    }
    Some(n / d)
}

// ------------------------------------------------------------ quick jump ----

struct Sample {
    t: f64,
    luma: f64,
    sharpness: f64,
}

/// Fold-in 4: multi-point 1-second probes across `[0.2D, 0.8D]` (credits
/// skipped) → `mid` (exact 50%), `dark` (min mean luma — PLAN §4.7
/// signalstats-YAVG equivalent on the tiny gray pipe), `closeup` (max
/// center-region gradient energy). Batches of 8 concurrent probes keep a
/// 24-point scan at ~1–2 s even on 3.5-h multi-GB files.
pub fn quick_jump(source: &Path, duration_s: f64, ffmpeg: &Path) -> Result<QuickJump, String> {
    let t0 = Instant::now();
    if duration_s <= 0.0 || !source.is_file() {
        return Err("quick-jump: source unreadable or zero duration".into());
    }
    let lo = duration_s * 0.2;
    let hi = duration_s * 0.8;
    let n = QUICK_JUMP_POINTS.max(3);
    let points: Vec<f64> = (0..n)
        .map(|i| lo + (hi - lo) * i as f64 / (n - 1) as f64)
        .collect();

    let mut samples: Vec<Sample> = Vec::with_capacity(points.len());
    for batch in points.chunks(PROBE_BATCH) {
        let handles: Vec<_> = batch
            .iter()
            .map(|&t| {
                let src = source.to_path_buf();
                let ff = ffmpeg.to_path_buf();
                // Command::output() drains its own pipes → no deadlock at
                // 60 fps (30 frames × 2304 B would overflow a raw pipe).
                std::thread::spawn(move || probe_point(&ff, &src, t))
            })
            .collect();
        for h in handles {
            // A failed probe degrades the sample count, never the scan.
            if let Ok(Ok(sample)) = h.join() {
                samples.push(sample);
            }
        }
    }
    if samples.is_empty() {
        return Err("quick-jump: every probe failed".into());
    }

    let darkest = samples
        .iter()
        .min_by(|a, b| a.luma.total_cmp(&b.luma))
        .expect("non-empty");
    let sharpest = samples
        .iter()
        .max_by(|a, b| a.sharpness.total_cmp(&b.sharpness))
        .expect("non-empty");

    Ok(QuickJump {
        mid_s: duration_s / 2.0,
        dark_s: darkest.t,
        closeup_s: sharpest.t,
        dark_is_dark: darkest.luma < DARK_LUMA_THRESHOLD,
        points: points.len(),
        sampled: samples.len(),
        dark_luma: darkest.luma,
        closeup_sharpness: sharpest.sharpness,
        elapsed_ms: t0.elapsed().as_millis() as u64,
    })
}

/// Decode 1 s at `t` (input seek — keyframe-accurate, fast) down to a
/// 64×36 gray pipe: mean luma ≈ signalstats YAVG, gradient energy over the
/// center half ≈ close-up sharpness. Zero frame dumps — the bytes never
/// touch disk.
fn probe_point(ffmpeg: &Path, source: &Path, t: f64) -> Result<Sample, String> {
    let vf = format!("scale={PROBE_W}:{PROBE_H}");
    let ss = chunker::ss_arg(t);
    let out = Command::new(ffmpeg)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-ss",
            ss.as_str(),
            "-t",
            "1",
            "-i",
        ])
        .arg(source)
        .args([
            "-map",
            "0:v:0",
            "-an",
            "-sn",
            "-vf",
            &vf,
            "-f",
            "rawvideo",
            "-pix_fmt",
            "gray",
            "-",
        ])
        .output()
        .map_err(|e| format!("probe spawn failed: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "probe at {t:.2}s failed: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    let frame_len = PROBE_W * PROBE_H;
    if out.stdout.len() < frame_len {
        return Err(format!("probe at {t:.2}s returned no frames"));
    }
    let frames = out.stdout.len() / frame_len;

    let mut luma_sum = 0f64;
    let mut grad_sum = 0f64;
    let mut grad_px = 0f64;
    for f in 0..frames {
        let fb = &out.stdout[f * frame_len..(f + 1) * frame_len];
        luma_sum += fb.iter().map(|&x| x as f64).sum::<f64>();
        // Center region (rows 9..27, cols 16..48 of 64×36): close-ups put
        // detail there; letterbox bars (all-zero rows) stay outside.
        for r in 9..27 {
            for c in 16..47 {
                let px = fb[r * PROBE_W + c] as i32;
                let right = fb[r * PROBE_W + c + 1] as i32;
                let down = fb[(r + 1) * PROBE_W + c] as i32;
                grad_sum += (px - right).abs() as f64 + (px - down).abs() as f64;
                grad_px += 2.0;
            }
        }
    }
    Ok(Sample {
        t,
        luma: luma_sum / (frames as f64 * frame_len as f64),
        sharpness: if grad_px > 0.0 { grad_sum / grad_px } else { 0.0 },
    })
}

fn now_millis() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sides_share_identical_seek_and_timing() {
        // Fold-in 3: byte-identical seek/timing/normalization flags on the
        // before and restored argv — only the filter chain and (optionally)
        // the GPU init may differ.
        let src = Path::new("/movies/film.mkv");
        let out_b = Path::new("/tmp/preview_before.mp4");
        let out_r = Path::new("/tmp/preview_restored.mp4");
        let before = build_preview_args(src, 5213.777_777, "scale=1920:1080,setsar=1", out_b, None);
        let restored = build_preview_args(
            src,
            5213.777_777,
            "scale=1920:1080,setsar=1,libplacebo",
            out_r,
            Some(1),
        );

        let timing = |a: &[String]| -> Vec<String> {
            // Everything except the -vf chain, output path, and GPU init.
            let mut skip_vf = false;
            a.iter()
                .filter(|s| {
                    if skip_vf {
                        skip_vf = false;
                        return false;
                    }
                    if *s == "-vf" {
                        skip_vf = true;
                        return false;
                    }
                    !s.contains("init_hw_device")
                        && !s.contains("filter_hw_device")
                        && *s != "vk"
                        && !s.ends_with("preview_before.mp4")
                        && !s.ends_with("preview_restored.mp4")
                        && !s.starts_with("vulkan=")
                })
                .cloned()
                .collect()
        };
        assert_eq!(timing(&before), timing(&restored), "seek/timing must be byte-identical");

        // The shared timing flags themselves:
        for args in [&before, &restored] {
            let ss = args.iter().position(|s| s == "-ss").expect("-ss present");
            assert_eq!(args[ss + 1], chunker::ss_arg(5213.777_777), "µs-floored seek");
            assert_eq!(args[ss + 2], "-t");
            assert_eq!(args[ss + 3], "15");
            let vf = args.iter().position(|s| s == "-vf").expect("-vf present");
            assert!(args[vf + 1].ends_with(",setpts=PTS-STARTPTS"));
            for flag in [
                "-fps_mode",
                "passthrough",
                "-pix_fmt",
                "yuv420p",
                "-movflags",
                "+faststart",
                "-an",
            ] {
                assert!(args.iter().any(|s| s == flag), "missing {flag}");
            }
            // -i comes AFTER -t (input seek semantics).
            let i = args.iter().position(|s| s == "-i").expect("-i present");
            assert!(i > ss + 2);
        }
        // GPU init only on the restored side, and it precedes -ss.
        assert!(!before.iter().any(|s| s == "-init_hw_device"));
        let r_init = restored.iter().position(|s| s == "-init_hw_device").unwrap();
        let r_ss = restored.iter().position(|s| s == "-ss").unwrap();
        assert!(r_init < r_ss);
        assert!(restored.iter().any(|s| s == "vulkan=vk:1"));
    }

    #[test]
    fn preview_duration_is_15_and_unique_outputs() {
        let a = build_preview_args(Path::new("x.mkv"), 0.0, "null", Path::new("a.mp4"), None);
        assert!(a.iter().any(|s| s == "15"));
        let b = build_preview_args(Path::new("x.mkv"), 0.0, "null", Path::new("b.mp4"), None);
        assert_ne!(a.last(), b.last(), "distinct output paths");
    }
}
