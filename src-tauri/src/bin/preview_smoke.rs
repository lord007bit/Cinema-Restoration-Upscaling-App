// SPDX-FileCopyrightText: 2026 lord007bit
// SPDX-License-Identifier: GPL-3.0-or-later

//! Phase 4 acceptance smoke (Gate 4): frame-aligned preview pair, quick-jump
//! content scan, capped-VBR estimator + 2.2× disk pre-flight, and the
//! WebView2 cache-busting contract.
//!
//! Run: cargo run --manifest-path src-tauri/Cargo.toml --bin preview_smoke
//! Env: FILMSUTRA_FFMPEG / FILMSUTRA_FFPROBE override binary paths.
//!
//! Fixture: 30 s, 640×360, 24 fps, + sine audio — small enough that the
//! full 15 s × 2 (×2 pairs) renders stay fast on both CI platforms.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Instant;

use filmsutra_lib::encoder::{self, QualityTier};
use filmsutra_lib::estimator;
use filmsutra_lib::filtergraph;
use filmsutra_lib::preview::{self, PreviewRequest};
use filmsutra_lib::{probe, tools};

struct Check {
    name: String,
    ok: bool,
    detail: String,
}

fn push(list: &mut Vec<Check>, name: &str, ok: bool, detail: impl Into<String>) {
    list.push(Check {
        name: name.into(),
        ok,
        detail: detail.into(),
    });
}

fn main() {
    let mut checks: Vec<Check> = Vec::new();

    let ffmpeg = tools::resolve_tool("ffmpeg").expect("resolve ffmpeg");
    let ffprobe = tools::resolve_tool("ffprobe").expect("resolve ffprobe");
    println!("ffmpeg : {}", ffmpeg.display());
    println!("ffprobe: {}", ffprobe.display());

    let cwd = std::env::current_dir().expect("cwd");
    let fixtures = cwd.join("tests/fixtures");
    let work_root = fixtures.join("preview_smoke");
    let _ = fs::remove_dir_all(&work_root);
    fs::create_dir_all(&work_root).expect("work root");

    // ---------------------------------------------------------- fixture ----
    let source = fixtures.join("preview_source.mkv");
    let _ = fs::remove_file(&source);
    let st = Command::new(&ffmpeg)
        .args([
            "-hide_banner",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=640x360:rate=24:duration=30",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=30",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-shortest",
        ])
        .arg(&source)
        .status()
        .expect("spawn fixture");
    assert!(st.success(), "fixture generation failed");
    println!("fixture: {}", source.display());

    let p = probe::probe_file(source.to_str().unwrap()).expect("probe fixture");
    push(
        &mut checks,
        "fixture probed (30 s / 24 fps)",
        (p.duration_s - 30.0).abs() < 1.0 && (p.fps - 24.0).abs() < 0.5,
        format!("duration {:.2}s fps {:.3}", p.duration_s, p.fps),
    );

    // ------------------------------------------------------- quick jump ----
    let qj = preview::quick_jump(&source, p.duration_s, &ffmpeg);
    let qj = match qj {
        Ok(q) => q,
        Err(e) => {
            push(&mut checks, "quick_jump scan", false, e);
            report(&checks);
            std::process::exit(1);
        }
    };
    let (lo, hi) = (p.duration_s * 0.2 - 0.1, p.duration_s * 0.8 + 0.1);
    push(
        &mut checks,
        "quick_jump landmarks inside middle 60%",
        (qj.mid_s - p.duration_s / 2.0).abs() < 0.01
            && (lo..hi).contains(&qj.dark_s)
            && (lo..hi).contains(&qj.closeup_s),
        format!(
            "mid {:.2} dark {:.2} closeup {:.2} (window {lo:.1}..{hi:.1})",
            qj.mid_s, qj.dark_s, qj.closeup_s
        ),
    );
    push(
        &mut checks,
        "quick_jump sampled enough points",
        qj.points == preview::QUICK_JUMP_POINTS && qj.sampled >= qj.points / 2,
        format!("{}/{} points in {:.0} ms", qj.sampled, qj.points, qj.elapsed_ms),
    );
    push(
        &mut checks,
        "quick_jump metrics sane",
        (0.0..=255.0).contains(&qj.dark_luma) && qj.closeup_sharpness >= 0.0,
        format!(
            "dark_luma {:.1} (is_dark {}) sharpness {:.2}",
            qj.dark_luma, qj.dark_is_dark, qj.closeup_sharpness
        ),
    );
    // Fold-in 4 target: ~1–2 s on 3.5-h files → a 30 s fixture must be
    // far under that; generous ceiling keeps CI noise from flaking it.
    push(
        &mut checks,
        "quick_jump fast (batched probes)",
        qj.elapsed_ms < 20_000,
        format!("{} ms wall (batch of 8)", qj.elapsed_ms),
    );

    // ------------------------------------------------ preview arg contract --
    let args = preview::build_preview_args(
        Path::new("/movies/x.mkv"),
        10.0,
        "scale=1920:1080,setsar=1",
        Path::new("/tmp/p.mp4"),
        None,
    );
    push(
        &mut checks,
        "preview args: passthrough + faststart + setpts",
        args.iter().any(|s| s == "passthrough")
            && args.iter().any(|s| s == "+faststart")
            && args
                .iter()
                .any(|s| s.ends_with(",setpts=PTS-STARTPTS")),
        args.join(" "),
    );

    // ------------------------------------------------------- render pair ----
    let presets = filtergraph::load_presets().expect("presets");
    let era = presets.iter().find(|p| !p.custom).expect("era preset");
    let ctx = filtergraph::BuildCtx {
        width: 1920,
        target_height: 1080,
        shader: era.default_shader.clone(),
        use_gpu: false, // CI has no Vulkan ICD → CPU lanczos fallback path
        interlaced: false,
    };
    let restored_vf = filtergraph::build_filtergraph(era, &ctx);
    let out_dir = work_root.join("preview");
    let req = PreviewRequest {
        source: &source,
        timestamp_s: 10.0,
        restored_vf,
        out_dir: &out_dir,
        ffmpeg: &ffmpeg,
        ffprobe: &ffprobe,
        shaders_dir: Some(cwd.join("src-tauri/resources/shaders")),
        use_gpu: false,
        vk_index: 0,
        target_width: 1920,
        target_height: 1080,
    };
    let r_t0 = Instant::now();
    let pair = preview::render_pair(&req);
    let pair = match pair {
        Ok(pr) => pr,
        Err(e) => {
            push(&mut checks, "render_pair (era preset)", false, e);
            report(&checks);
            std::process::exit(1);
        }
    };
    push(
        &mut checks,
        "render_pair produced both files",
        Path::new(&pair.before_path).is_file() && Path::new(&pair.restored_path).is_file(),
        format!(
            "before + restored in {:.0} ms",
            r_t0.elapsed().as_millis()
        ),
    );
    // Fold-in 3: identical frame grids (render_pair hard-errors on mismatch;
    // re-assert the observable contract here for the evidence log).
    let fb = count_frames(&ffprobe, Path::new(&pair.before_path));
    let fr = count_frames(&ffprobe, Path::new(&pair.restored_path));
    push(
        &mut checks,
        "pair frame-aligned (identical grids)",
        fb == fr && fb > 0,
        format!("before {fb} vs restored {fr} frames"),
    );
    push(
        &mut checks,
        "pair holds ~15 s at native 24 fps",
        (350..=370).contains(&pair.frames) && (pair.fps - 24.0).abs() < 0.5,
        format!("{} frames @ {:.3} fps", pair.frames, pair.fps),
    );
    push(
        &mut checks,
        "pair targets exact job geometry (fit, no bars)",
        pair.target_width == 1920 && pair.target_height == 1080
            && pair.before_path.contains("preview_before")
            && pair.restored_path.contains("preview_restored"),
        format!("{}×{}", pair.target_width, pair.target_height),
    );
    for f in [&pair.before_path, &pair.restored_path] {
        let bytes = fs::read(f).unwrap_or_default();
        let moov = find(&bytes, b"moov");
        let mdat = find(&bytes, b"mdat");
        push(
            &mut checks,
            &format!("faststart: moov before mdat — {}", base_name(f)),
            matches!((moov, mdat), (Some(m), Some(d)) if m < d),
            format!("moov @{moov:?} mdat @{mdat:?}"),
        );
        let dur = format_duration(&ffprobe, Path::new(f));
        push(
            &mut checks,
            &format!("duration ≈15 s — {}", base_name(f)),
            matches!(dur, Some(d) if (13.5..=16.5).contains(&d)),
            format!("{dur:?}"),
        );
    }

    // ------------------------------------------- custom director render -----
    let custom = presets.iter().find(|p| p.custom).expect("custom preset");
    let ctx_c = filtergraph::BuildCtx {
        width: 1920,
        target_height: 1080,
        shader: custom.default_shader.clone(),
        use_gpu: false,
        interlaced: false,
    };
    let req_c = PreviewRequest {
        restored_vf: filtergraph::build_custom_filtergraph(
            &filtergraph::DirectorSliders::default(),
            &ctx_c,
        ),
        ..req_for(&source, &out_dir, &ffmpeg, &ffprobe, &cwd)
    };
    let pair_c = preview::render_pair(&req_c);
    push(
        &mut checks,
        "render_pair (Custom Director chain)",
        matches!(&pair_c, Ok(p) if p.frames == pair.frames && p.render_id != pair.render_id),
        match &pair_c {
            Ok(p) => format!("{} frames, render_id {}", p.frames, p.render_id),
            Err(e) => e.clone(),
        },
    );

    // -------------------------------------------------- estimator/disks ----
    let vbv = encoder::compute_vbv(p.duration_s, p.total_audio_bps, None, QualityTier::Balanced);
    let est = estimator::estimate_size(&vbv, p.duration_s, p.total_audio_bps);
    push(
        &mut checks,
        "estimate: hard cap bounds typical (capped VBR)",
        est.max_cap_bytes > est.typical_bytes && est.typical_video_kbps > 0,
        format!(
            "typical {} MiB vs HARD CAP {} MiB ({} vs {} kbps)",
            est.typical_bytes / (1 << 20),
            est.max_cap_bytes / (1 << 20),
            est.typical_video_kbps,
            est.max_video_kbps
        ),
    );
    let budget_vbv = encoder::compute_vbv(p.duration_s, p.total_audio_bps, Some(8.0), QualityTier::Balanced);
    let budget_est = estimator::estimate_size(&budget_vbv, p.duration_s, p.total_audio_bps);
    push(
        &mut checks,
        "estimate: budget mode from_budget + cap ≤ budget",
        budget_est.from_budget
            && budget_est.max_cap_bytes <= 8_000_000_000
            && budget_est.max_cap_bytes >= 6_000_000_000,
        format!("cap {} GB", budget_est.max_cap_bytes as f64 / 1e9),
    );
    let disk = estimator::check_disk_space(&work_root, est.max_cap_bytes);
    push(
        &mut checks,
        "disk pre-flight measures 2.2× on the work volume",
        matches!(&disk, Ok(d) if d.required_bytes == ((est.max_cap_bytes as f64 * 2.2).round() as u64)
            && Path::new(&d.path).exists()
            && d.ok == (d.free_bytes >= d.required_bytes)),
        match &disk {
            Ok(d) => format!(
                "need {:.1} MiB free on {} → {}",
                d.required_bytes as f64 / (1024.0 * 1024.0),
                d.path,
                if d.ok { "OK" } else { "INSUFFICIENT" }
            ),
            Err(e) => e.clone(),
        },
    );

    report(&checks);
}

fn req_for<'a>(
    source: &'a Path,
    out_dir: &'a Path,
    ffmpeg: &'a Path,
    ffprobe: &'a Path,
    cwd: &'a Path,
) -> PreviewRequest<'a> {
    PreviewRequest {
        source,
        timestamp_s: 10.0,
        restored_vf: String::new(),
        out_dir,
        ffmpeg,
        ffprobe,
        shaders_dir: Some(cwd.join("src-tauri/resources/shaders")),
        use_gpu: false,
        vk_index: 0,
        target_width: 1920,
        target_height: 1080,
    }
}

fn count_frames(ffprobe: &Path, file: &Path) -> u64 {
    let out = Command::new(ffprobe)
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-count_frames",
            "-show_entries",
            "stream=nb_read_frames",
            "-of",
            "default=nw=1:nk=1",
        ])
        .arg(file)
        .output()
        .expect("ffprobe");
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse::<u64>()
        .unwrap_or(0)
}

fn format_duration(ffprobe: &Path, file: &Path) -> Option<f64> {
    let out = Command::new(ffprobe)
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "default=nw=1:nk=1",
        ])
        .arg(file)
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse::<f64>().ok()
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|w| w == needle)
}

fn base_name(p: &str) -> String {
    Path::new(p)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.to_string())
}

fn report(checks: &[Check]) {
    let mut passed = 0;
    let mut failed = 0;
    for c in checks {
        let mark = if c.ok { "ok  " } else { "FAIL" };
        if c.ok {
            passed += 1;
        } else {
            failed += 1;
        }
        let detail: String = c.detail.chars().take(160).collect();
        println!("{mark}  {} — {detail}", c.name);
    }
    println!("preview_smoke: {passed} passed, {failed} failed");
    if failed > 0 {
        std::process::exit(1);
    }
}
