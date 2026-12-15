// SPDX-FileCopyrightText: 2026 lord007bit
// SPDX-License-Identifier: GPL-3.0-or-later

//! Phase 3 acceptance smoke (Gate 3): long-GOP 2-chunk seam test, atomic
//! pause/crash resume, single-command stitch WITH and WITHOUT subtitle
//! streams, immediate temp cleanup, and read-only source enforcement.
//!
//! Run: cargo run --manifest-path src-tauri/Cargo.toml --bin chunk_smoke
//! Env: FILMSUTRA_FFMPEG / FILMSUTRA_FFPROBE override binary paths.
//!
//! Fixture: 30 s, 1280×720, 23.976 fps, **long GOP (240 frames ≈ 10 s) with
//! B-frames and scenecut disabled** — a realistic film-style stream (not
//! all-intra) whose keyframes land at exactly 0 / 10.01 / 20.02 s, so chunk
//! boundaries are deterministic.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use filmsutra_lib::encoder::{self, QualityTier, Vbv};
use filmsutra_lib::job::{self, JobOutcome, JobRunner, SourceFingerprint};
use filmsutra_lib::priority::PriorityMode;
use filmsutra_lib::{filtergraph, probe, tools};

struct Check {
    name: String,
    ok: bool,
    detail: String,
}

fn main() {
    let mut checks: Vec<Check> = Vec::new();
    let mut fatal = false;

    let ffmpeg = tools::resolve_tool("ffmpeg").expect("resolve ffmpeg");
    let ffprobe = tools::resolve_tool("ffprobe").expect("resolve ffprobe");
    println!("ffmpeg : {}", ffmpeg.display());
    println!("ffprobe: {}", ffprobe.display());

    let cwd = std::env::current_dir().expect("cwd");
    let fixtures = cwd.join("tests/fixtures");
    let work_root = fixtures.join("chunk_smoke");
    let _ = fs::remove_dir_all(&work_root);
    fs::create_dir_all(&work_root).expect("work root");

    // ------------------------------------------------------------
    // 1. Long-GOP H.264 fixture with B-frames (Gate 3 fix 3).
    // ------------------------------------------------------------
    let master_a = fixtures.join("chunk_master_nosubs.mp4");
    let master_b = fixtures.join("chunk_master_subs.mkv");
    let srt = fixtures.join("chunk_master.srt");
    let _ = fs::remove_file(&master_a);
    let _ = fs::remove_file(&master_b);
    fs::write(
        &srt,
        "1\n00:00:01,000 --> 00:00:04,000\nFilmSutra seam test\n",
    )
    .expect("srt");

    let st = Command::new(&ffmpeg)
        .args([
            "-hide_banner",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=1280x720:rate=24000/1001:duration=30",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=30",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-g",
            "240",
            "-bf",
            "3",
            "-x264-params",
            "scenecut=0",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-shortest",
            master_a.to_str().unwrap(),
        ])
        .status()
        .expect("spawn fixture");
    assert!(st.success(), "fixture generation failed");

    // Master WITH a subtitle stream (stitch-with-subs path).
    let st = Command::new(&ffmpeg)
        .args([
            "-hide_banner",
            "-y",
            "-i",
            master_a.to_str().unwrap(),
            "-i",
            srt.to_str().unwrap(),
            "-map",
            "0:v:0",
            "-map",
            "0:a:0",
            "-map",
            "1:0",
            "-c:v",
            "copy",
            "-c:a",
            "copy",
            "-c:s",
            "srt",
            master_b.to_str().unwrap(),
        ])
        .status()
        .expect("spawn subs master");
    assert!(st.success(), "subs master generation failed");
    println!(
        "fixtures: {} | {}",
        master_a.file_name().unwrap().to_string_lossy(),
        master_b.file_name().unwrap().to_string_lossy()
    );

    // ------------------------------------------------------------
    // 2. Probe: long-GOP structure must be as designed.
    // ------------------------------------------------------------
    let probe_a = probe::probe_file(master_a.to_str().unwrap()).expect("probe master A");
    println!(
        "probe A : {}x{} fps={} dur={:.3}s keyframes={:?} packets={}",
        probe_a.width,
        probe_a.height,
        probe_a.r_frame_rate,
        probe_a.duration_s,
        probe_a.keyframes_s,
        probe_a.video_packets
    );
    let gop_ok = probe_a.keyframes_s.len() == 3
        && (probe_a.keyframes_s[1] - 10.01).abs() < 0.01
        && (probe_a.keyframes_s[2] - 20.02).abs() < 0.01;
    checks.push(Check {
        name: "long-GOP fixture (GOP 240, B-frames, kfs 0/10.01/20.02)".into(),
        ok: gop_ok,
        detail: format!("{:?}", probe_a.keyframes_s),
    });
    if !gop_ok {
        fatal = true;
    }

    // ------------------------------------------------------------
    // 3. Single-pass reference encode (same chain + encoder flags as jobs).
    // ------------------------------------------------------------
    let (tw, th) = filtergraph::scale_to_target(probe_a.width, probe_a.height, &probe_a.sar);
    let vf = format!(
        "scale={tw}:{th}:flags=lanczos,format=yuv420p,setsar=1,setpts=PTS-STARTPTS"
    );
    let vbv: Vbv = encoder::compute_vbv(probe_a.duration_s, probe_a.total_audio_bps, None, QualityTier::Balanced);
    let (threads, _) = filmsutra_lib::priority::mapping(PriorityMode::Balanced);
    let x264_preset = "ultrafast";
    let ref_out = work_root.join("reference.mkv");
    let ref_frames = single_pass_encode(
        &ffmpeg,
        &master_a,
        &ref_out,
        &vf,
        &vbv,
        threads,
        x264_preset,
        &probe_a.r_frame_rate,
    );
    checks.push(Check {
        name: "single-pass reference encode".into(),
        ok: ref_frames > 0,
        detail: format!("{tw}x{th} frames={ref_frames}"),
    });
    if ref_frames == 0 {
        fatal = true;
    }
    let ref_pts = frame_pts(&ffprobe, &ref_out);
    // Master pts is the ground truth the stitched output must reproduce —
    // the single-pass reference is kept for the ±1 count acceptance (Fix 3)
    // but its own grid can vary with the FFmpeg build's CFR handling.
    let master_pts = frame_pts(&ffprobe, &master_a);
    let half_frame = 0.5 * 1001.0 / 24000.0;

    // ------------------------------------------------------------
    // 4. Job A — NO subtitles → MP4 (+faststart), with power-cut + pause.
    // ------------------------------------------------------------
    let work_a = work_root.join("jobA");
    let cfg_a = job::JobConfig {
        ffmpeg: ffmpeg.clone(),
        ffprobe: ffprobe.clone(),
        work_dir: work_a.clone(),
        shaders_dir: Some(cwd.join("src-tauri/resources/shaders")),
        target_chunk_s: 20.0, // forces exactly 2 chunks on the 30 s master
        priority: PriorityMode::Balanced,
    };
    let use_gpu = tools::vulkan_available(&ffmpeg);

    let fingerprint_a = SourceFingerprint::capture(&master_a).expect("fp A");
    let mut runner = JobRunner::create(
        &master_a,
        "chunk_smoke_light",
        &vf,
        "libx264",
        vbv.clone(),
        threads,
        x264_preset,
        use_gpu,
        true, true,
        cfg_a.clone(),
    )
    .expect("create job A");

    // Plan: exactly 2 chunks, boundary snapped forward onto a keyframe.
    let plan_ok = runner.state.chunks.len() == 2
        && runner.state.chunks[0].start_s == 0.0
        && probe_a
            .keyframes_s
            .iter()
            .any(|k| (k - runner.state.chunks[1].start_s).abs() < 1e-6);
    checks.push(Check {
        name: "2-chunk plan, boundary on keyframe".into(),
        ok: plan_ok,
        detail: format!(
            "chunks={} boundary={:.3}s",
            runner.state.chunks.len(),
            runner.state.chunks[1].start_s
        ),
    });
    let boundary = runner.state.chunks[1].start_s;
    if !plan_ok {
        fatal = true;
    }

    // 4a. Power cut after chunk 0 is persisted.
    runner.set_crash_after_chunk(Some(0));
    let crash_err = runner.run().unwrap_err();
    let st = job::load_state(&work_a).expect("load after crash");
    let c0 = &st.chunks[0];
    let c1 = &st.chunks[1];
    let chunk0_path = work_a.join("chunks").join(&c0.output);
    let c0_mtime = fs::metadata(&chunk0_path).map(|m| m.modified().ok()).unwrap_or(None);
    let crash_ok = crash_err.contains("simulated power cut")
        && c0.status == job::ChunkStatus::Done
        && c1.status == job::ChunkStatus::Pending
        && st.phase == job::JobPhase::Running
        && !work_a.join("chunks").join(&c1.output).exists();
    checks.push(Check {
        name: "power-cut: state atomic, chunk0 done / chunk1 pending".into(),
        ok: crash_ok,
        detail: format!("c0={:?} c1={:?} phase={:?}", c0.status, c1.status, st.phase),
    });
    if !crash_ok {
        fatal = true;
    }

    // 4b. Resume + pause-after-current-chunk (before the stitch).
    let mut runner = JobRunner::open(cfg_a.clone()).expect("reopen after crash");
    runner.set_pause_after_chunk(Some(1));
    let outcome = runner.run().expect("pause-step run");
    let st = job::load_state(&work_a).expect("load after pause");
    let c0_now = fs::metadata(&chunk0_path).map(|m| m.modified().ok()).unwrap_or(None);
    let pause_ok = outcome == JobOutcome::Paused
        && st.phase == job::JobPhase::Paused
        && st.chunks.iter().all(|c| c.status == job::ChunkStatus::Done)
        && c0_now.is_some()
        && c0_now == c0_mtime; // chunk0 never re-encoded on resume
    checks.push(Check {
        name: "pause-after-current-chunk + resume skips done chunks".into(),
        ok: pause_ok,
        detail: format!(
            "outcome={outcome:?} phase={:?} chunk0 re-encoded={}",
            st.phase,
            c0_now != c0_mtime
        ),
    });
    if !pause_ok {
        fatal = true;
    }

    // 4c. Resume → stitch → verify → purge → Complete.
    let mut runner = JobRunner::open(cfg_a.clone()).expect("reopen for stitch");
    runner.clear_pause().expect("clear pause");
    let outcome = runner.run().expect("final run A");
    let out_a = PathBuf::from(&runner.state.output_path);
    checks.push(Check {
        name: "job A completes (stitch + verify + purge)".into(),
        ok: outcome == JobOutcome::Complete && out_a.exists(),
        detail: format!("outcome={outcome:?} out={}", out_a.display()),
    });
    if outcome != JobOutcome::Complete || !out_a.exists() {
        fatal = true;
    }

    // ------------------------------------------------------------
    // 5. Job A output assertions (no-subs MP4 path).
    // ------------------------------------------------------------
    let st = job::load_state(&work_a).expect("load complete A");
    let chunks_gone = !work_a.join("chunks").exists();
    let state_kept = work_a.join("job_state.json").exists();
    checks.push(Check {
        name: "immediate temp cleanup (chunks purged, state kept)".into(),
        ok: chunks_gone && state_kept && st.phase == job::JobPhase::Complete,
        detail: format!("chunks_gone={chunks_gone} state_kept={state_kept} phase={:?}", st.phase),
    });

    let out_a_streams = stream_info(&ffprobe, &out_a);
    let no_subs_ok = out_a_streams.has_video
        && out_a_streams.has_audio
        && !out_a_streams.has_subs
        && out_a.extension().map(|e| e == "mp4").unwrap_or(false);
    checks.push(Check {
        name: "stitch WITHOUT subs → MP4: video+audio, no subs".into(),
        ok: no_subs_ok,
        detail: out_a_streams.summary(),
    });

    let faststart_ok = job::check_faststart(&out_a).is_ok();
    checks.push(Check {
        name: "MP4 faststart (moov before mdat)".into(),
        ok: faststart_ok,
        detail: if faststart_ok { "ok".into() } else { "moov after mdat".into() },
    });

    let a_pts = frame_pts(&ffprobe, &out_a);
    let (a_frames, a_dur) = (
        count_frames(&ffprobe, &out_a),
        media_duration(&ffprobe, &out_a),
    );
    let diag_a = format!(
        "stitched_true={} master_pkts={} master_grid={}({:.6},{:.6}) ref_true={} chunk0={} chunk1={}",
        a_frames,
        probe_a.video_packets,
        master_pts.len(),
        master_pts.first().copied().unwrap_or(-1.0),
        master_pts.get(1).copied().unwrap_or(-1.0),
        ref_frames,
        st.chunks.first().map(|c| c.frame_count).unwrap_or(0),
        st.chunks.get(1).map(|c| c.frame_count).unwrap_or(0),
    );
    let seam = seam_report(&a_pts, &master_pts, boundary, half_frame, &diag_a);
    checks.push(Check {
        name: "job A: zero dup/missing frames at seam (pts vs master)".into(),
        ok: seam.0,
        detail: seam.1,
    });
    checks.push(Check {
        name: "job A: frames within ±1 of single-pass reference AND master".into(),
        ok: (a_frames - ref_frames).abs() <= 1
            && (a_frames as i64 - probe_a.video_packets as i64).abs() <= 1,
        detail: format!("stitched={a_frames} reference={ref_frames} master_pkts={}", probe_a.video_packets),
    });
    let dur_ok = (a_dur - probe_a.duration_s).abs() <= job::DURATION_TOLERANCE_S;
    checks.push(Check {
        name: "job A: duration within 50 ms of master".into(),
        ok: dur_ok,
        detail: format!("out={a_dur:.3}s master={:.3}s", probe_a.duration_s),
    });

    // Read-only source: job A never touched the master.
    let fp_after_a = fingerprint_a.verify_unchanged();
    checks.push(Check {
        name: "read-only source after job A (len+mtime unchanged)".into(),
        ok: fp_after_a.is_ok(),
        detail: fp_after_a.err().unwrap_or_default(),
    });

    // ------------------------------------------------------------
    // 6. Job B — WITH subtitles → MKV (auto container rule, Fix 1).
    // ------------------------------------------------------------
    let work_b = work_root.join("jobB");
    let cfg_b = job::JobConfig {
        work_dir: work_b.clone(),
        ..cfg_a.clone()
    };
    let fingerprint_b = SourceFingerprint::capture(&master_b).expect("fp B");
    let mut runner = JobRunner::create(
        &master_b,
        "chunk_smoke_light",
        &vf,
        "libx264",
        vbv.clone(),
        threads,
        x264_preset,
        use_gpu,
        true, true,
        cfg_b.clone(),
    )
    .expect("create job B");
    let outcome = runner.run().expect("run job B");
    let out_b = PathBuf::from(&runner.state.output_path);
    checks.push(Check {
        name: "job B completes (straight run)".into(),
        ok: outcome == JobOutcome::Complete && out_b.exists(),
        detail: format!("outcome={outcome:?}"),
    });

    let b_streams = stream_info(&ffprobe, &out_b);
    let subs_ok = out_b.extension().map(|e| e == "mkv").unwrap_or(false)
        && b_streams.has_video
        && b_streams.has_audio
        && b_streams.has_subs;
    checks.push(Check {
        name: "stitch WITH subs → MKV: -map 1:s? copied".into(),
        ok: subs_ok,
        detail: b_streams.summary(),
    });

    let b_pts = frame_pts(&ffprobe, &out_b);
    let (b_frames, b_dur) = (
        count_frames(&ffprobe, &out_b),
        media_duration(&ffprobe, &out_b),
    );
    let diag_b = format!(
        "stitched_true={} master_pkts={} master_grid={}({:.6},{:.6}) ref_true={} chunk0={} chunk1={}",
        b_frames,
        probe_a.video_packets,
        master_pts.len(),
        master_pts.first().copied().unwrap_or(-1.0),
        master_pts.get(1).copied().unwrap_or(-1.0),
        ref_frames,
        runner.state.chunks.first().map(|c| c.frame_count).unwrap_or(0),
        runner.state.chunks.get(1).map(|c| c.frame_count).unwrap_or(0),
    );
    let seam_b = seam_report(&b_pts, &master_pts, boundary, half_frame, &diag_b);
    checks.push(Check {
        name: "job B: zero dup/missing frames at seam (pts vs master)".into(),
        ok: seam_b.0,
        detail: seam_b.1,
    });
    checks.push(Check {
        name: "job B: frames within ±1 of single-pass reference AND master".into(),
        ok: (b_frames - ref_frames).abs() <= 1
            && (b_frames as i64 - probe_a.video_packets as i64).abs() <= 1,
        detail: format!("stitched={b_frames} reference={ref_frames} master_pkts={}", probe_a.video_packets),
    });
    let dur_ok_b = (b_dur - probe_a.duration_s).abs() <= job::DURATION_TOLERANCE_S;
    checks.push(Check {
        name: "job B: duration within 50 ms of master".into(),
        ok: dur_ok_b,
        detail: format!("out={b_dur:.3}s master={:.3}s", probe_a.duration_s),
    });
    checks.push(Check {
        name: "immediate temp cleanup (job B)".into(),
        ok: !work_b.join("chunks").exists() && work_b.join("job_state.json").exists(),
        detail: String::new(),
    });
    let fp_after_b = fingerprint_b.verify_unchanged();
    checks.push(Check {
        name: "read-only source after job B (len+mtime unchanged)".into(),
        ok: fp_after_b.is_ok(),
        detail: fp_after_b.err().unwrap_or_default(),
    });

    // ------------------------------------------------------------
    // 7. Read-only enforcement: a source modified after probe is a hard
    //    error before any chunk is encoded.
    // ------------------------------------------------------------
    let tamper = fixtures.join("chunk_tamper.mp4");
    let _ = fs::copy(&master_a, &tamper).expect("copy tamper");
    let work_c = work_root.join("jobC");
    let cfg_c = job::JobConfig {
        work_dir: work_c.clone(),
        ..cfg_a.clone()
    };
    let mut runner = JobRunner::create(
        &tamper,
        "chunk_smoke_light",
        &vf,
        "libx264",
        vbv,
        threads,
        x264_preset,
        use_gpu,
        true, true,
        cfg_c,
    )
    .expect("create tamper job");
    // Tamper AFTER probe (simulates another process writing the source).
    let mut f = fs::OpenOptions::new().append(true).open(&tamper).expect("open");
    f.write_all(b"X").expect("append");
    drop(f);
    let err = runner.run().unwrap_err();
    let any_chunk = fs::read_dir(work_c.join("chunks"))
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .any(|e| e.path().extension().map(|x| x == "mkv").unwrap_or(false))
        })
        .unwrap_or(false);
    checks.push(Check {
        name: "read-only enforcement: modified source → hard error, no encode".into(),
        ok: err.contains("read-only source guarantee") && !any_chunk,
        detail: err.chars().take(140).collect::<String>(),
    });

    // ------------------------------------------------------------
    // 8. Zero frame dumps.
    // ------------------------------------------------------------
    let pngs = collect_ext(&fixtures, &["png", "jpg", "jpeg"]);
    checks.push(Check {
        name: "zero frame dumps (no png/jpg)".into(),
        ok: pngs.is_empty(),
        detail: if pngs.is_empty() { "clean".into() } else { format!("{pngs:?}") },
    });

    // ------------------------------------------------------------
    // Summary.
    // ------------------------------------------------------------
    println!("\n=== CHUNK SMOKE SUMMARY: {} ===", checks.len());
    for c in &checks {
        println!("[{}] {} — {}", if c.ok { "PASS" } else { "FAIL" }, c.name, c.detail);
    }
    let failed = checks.iter().filter(|c| !c.ok).count();
    if failed > 0 || fatal {
        println!("\n{failed} check(s) FAILED");
        std::process::exit(1);
    }
    println!("\nAll Phase 3 chunk/stitch checks passed.");
}

// ------------------------------------------------------------- helpers ----

struct Streams {
    has_video: bool,
    has_audio: bool,
    has_subs: bool,
}

impl Streams {
    fn summary(&self) -> String {
        format!(
            "video={} audio={} subs={}",
            self.has_video, self.has_audio, self.has_subs
        )
    }
}

fn stream_info(ffprobe: &Path, file: &Path) -> Streams {
    let (out, _, ok) = tools::capture(
        ffprobe,
        &[
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type",
            "-of",
            "csv=p=0",
            file.to_str().unwrap(),
        ],
    )
    .unwrap_or_default();
    let mut s = Streams {
        has_video: false,
        has_audio: false,
        has_subs: false,
    };
    if ok {
        for line in out.lines() {
            match line.trim() {
                "video" => s.has_video = true,
                "audio" => s.has_audio = true,
                "subtitle" => s.has_subs = true,
                _ => {}
            }
        }
    }
    s
}

/// Presentation-order PTS list (seconds) of every video frame — read from
/// CONTAINER PACKETS (`packet=pts_time`). The frame-level export silently
/// omits pts for some frames on older FFmpeg builds (observed on 6.1: first
/// frame + one arbitrary frame hidden), which corrupted grid comparisons;
/// packet pts are always present for MP4/MKV.
fn frame_pts(ffprobe: &Path, file: &Path) -> Vec<f64> {
    let (out, _, ok) = tools::capture(
        ffprobe,
        &[
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "packet=pts_time",
            "-of",
            "csv=p=0",
            file.to_str().unwrap(),
        ],
    )
    .unwrap_or_default();
    if !ok {
        return vec![];
    }
    let mut dropped = 0usize;
    let mut pts: Vec<f64> = out
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| match l.trim().parse::<f64>() {
            Ok(v) => Some(v),
            Err(_) => {
                dropped += 1;
                None
            }
        })
        .collect();
    if dropped > 0 {
        println!(
            "WARNING: {dropped} frame pts_time line(s) unparseable in {} (ffprobe emitted N/A?)",
            file.display()
        );
    }
    pts.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    pts
}

/// True decoded frame count (`-count_frames`) — the number the ±1 acceptance
/// compares; independent of pts export quirks.
fn count_frames(ffprobe: &Path, file: &Path) -> i64 {
    let (out, _, ok) = tools::capture(
        ffprobe,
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
            file.to_str().unwrap(),
        ],
    )
    .unwrap_or_default();
    if ok {
        out.trim()
            .lines()
            .next()
            .and_then(|l| l.trim().parse().ok())
            .unwrap_or(0)
    } else {
        0
    }
}

fn media_duration(ffprobe: &Path, file: &Path) -> f64 {
    let (out, _, ok) = tools::capture(
        ffprobe,
        &[
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "csv=p=0",
            file.to_str().unwrap(),
        ],
    )
    .unwrap_or_default();
    if ok {
        out.trim().parse().unwrap_or(0.0)
    } else {
        0.0
    }
}

/// Seam + grid verification against the MASTER pts (ground truth of what the
/// chunked encode must reproduce):
///  1. **Seam strictness (Fix 3):** the boundary keyframe and its immediate
///     neighbours must each appear in the stitched output **exactly once** —
///     zero duplicate, zero missing frames at the seam.
///  2. **Global grid:** a two-pointer walk against master allowing at most
///     one missing/extra frame overall (matches the ±1 count tolerance); a
///     duplicated or dropped frame anywhere shifts the rest of the grid and
///     is reported with a diagnostic window.
/// `diag` carries counts (master/ref/chunks) for the failure message.
fn seam_report(
    stitched: &[f64],
    master: &[f64],
    boundary: f64,
    half_frame: f64,
    diag: &str,
) -> (bool, String) {
    if stitched.is_empty() || master.is_empty() {
        return (false, format!("empty pts list ({diag})"));
    }

    // --- 1. Seam triplet: master[k-1], master[k]=boundary, master[k+1].
    let Some(k) = master.iter().position(|p| (p - boundary).abs() <= half_frame)
    else {
        return (false, format!("boundary {boundary:.3}s missing from master pts ({diag})"));
    };
    if k == 0 || k + 1 >= master.len() {
        return (false, format!("boundary at edge of master grid ({diag})"));
    }
    for idx in [k - 1, k, k + 1] {
        let want = master[idx];
        let hits = stitched
            .iter()
            .filter(|s| (**s - want).abs() <= half_frame)
            .count();
        if hits != 1 {
            let near = stitched
                .iter()
                .enumerate()
                .min_by(|a, b| {
                    (a.1 - want)
                        .abs()
                        .partial_cmp(&(b.1 - want).abs())
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .map(|(i, _)| i)
                .unwrap_or(0);
            return (
                false,
                format!(
                    "seam frame master[{idx}] pts={want:.6}s appears {hits}× in stitched (need exactly 1); master[..]={} stitched near={}; first_master={:.6},{:.6} ({diag})",
                    window_of(master, idx, 3),
                    window_of(stitched, near, 3),
                    master.first().copied().unwrap_or(-1.0),
                    master.get(1).copied().unwrap_or(-1.0),
                ),
            );
        }
    }

    // --- 2. Global two-pointer walk vs master (±1 tolerance).
    let (mut i, mut j) = (0usize, 0usize);
    let (mut skip_s, mut skip_m) = (0usize, 0usize);
    let mut first_div: Option<(usize, usize)> = None;
    while i < stitched.len() && j < master.len() {
        let d = stitched[i] - master[j];
        if d.abs() <= half_frame {
            i += 1;
            j += 1;
        } else if d < 0.0 {
            if first_div.is_none() {
                first_div = Some((i, j));
            }
            skip_s += 1; // extra frame in stitched
            i += 1;
        } else {
            if first_div.is_none() {
                first_div = Some((i, j));
            }
            skip_m += 1; // master frame missing from stitched
            j += 1;
        }
    }
    skip_s += stitched.len() - i;
    skip_m += master.len() - j;
    if skip_m > 1 || skip_s > 1 {
        let mut window = String::new();
        if let Some((fi, fj)) = first_div {
            let sw = window_of(stitched, fi, 2);
            let mw = window_of(master, fj, 2);
            window = format!(" | first divergence: stitched[{fi}..]={sw} master[{fj}..]={mw}");
        }
        return (
            false,
            format!(
                "grid vs master: {skip_m} missing / {skip_s} extra frames (stitched={} master={}){window} ({diag})",
                stitched.len(),
                master.len()
            ),
        );
    }
    if (stitched.len() as i64 - master.len() as i64).abs() > 1 {
        return (
            false,
            format!(
                "counts: stitched={} master={} (Δ>1) ({diag})",
                stitched.len(),
                master.len()
            ),
        );
    }
    (
        true,
        format!(
            "seam triplet exact-once; {} frames aligned to master (skips missing={skip_m} extra={skip_s}) ({diag})",
            stitched.len()
        ),
    )
}

fn window_of(v: &[f64], center: usize, radius: usize) -> String {
    let lo = center.saturating_sub(radius);
    let hi = (center + radius + 1).min(v.len());
    v[lo..hi]
        .iter()
        .map(|x| format!("{x:.6}"))
        .collect::<Vec<_>>()
        .join(",")
}

fn single_pass_encode(
    ffmpeg: &Path,
    src: &Path,
    out: &Path,
    vf: &str,
    vbv: &Vbv,
    threads: u32,
    x264_preset: &str,
    r_frame_rate: &str,
) -> i64 {
    let mut args: Vec<String> = vec![
        "-hide_banner".into(),
        "-y".into(),
        "-i".into(),
        src.to_string_lossy().into_owned(),
        "-map".into(),
        "0:v:0".into(),
        "-vf".into(),
        vf.to_string(),
        "-c:v".into(),
        "libx264".into(),
    ];
    args.extend(encoder::encoder_flags("libx264", vbv, threads, x264_preset));
    args.extend([
        "-pix_fmt".into(),
        "yuv420p".into(),
        "-r".into(),
        r_frame_rate.to_string(),
        "-an".into(),
        "-f".into(),
        "matroska".into(),
        out.to_string_lossy().into_owned(),
    ]);
    let res = Command::new(ffmpeg).args(&args).output().expect("spawn ref");
    if !res.status.success() {
        let tail = String::from_utf8_lossy(&res.stderr);
        eprintln!("reference encode failed:\n{}", tail.lines().rev().take(8).collect::<Vec<_>>().join("\n"));
        return 0;
    }
    let ffprobe = tools::resolve_tool("ffprobe").expect("ffprobe");
    count_frames(&ffprobe, out)
}

fn collect_ext(dir: &Path, exts: &[&str]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for e in rd.filter_map(|e| e.ok()) {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p
                .extension()
                .map(|x| exts.iter().any(|e| x.eq_ignore_ascii_case(e)))
                .unwrap_or(false)
            {
                found.push(p);
            }
        }
    }
    found
}
