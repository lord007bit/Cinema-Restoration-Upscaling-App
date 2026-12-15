//! Phase 2 CLI smoke test (PLAN §6): encode a 30-second synthetic clip
//! through all 3 Era Presets + Custom Director Mode and verify the output
//! spec — 1920×1080-class target, `yuv420p`, native fps preserved, zero
//! frame dumps.
//!
//! Run (Windows dev machine or CI):
//!   cargo run --manifest-path src-tauri/Cargo.toml --bin smoke
//!
//! Env overrides:
//!   FILMSUTRA_FFMPEG / FILMSUTRA_FFPROBE  — explicit binary paths

use std::path::{Path, PathBuf};
use std::process::Command;

use filmsutra_lib::encoder::{self, QualityTier};
use filmsutra_lib::filtergraph::{self, BuildCtx, DirectorSliders};
use filmsutra_lib::probe;
use filmsutra_lib::tools;

struct Check {
    name: String,
    ok: bool,
    detail: String,
}

fn main() {
    let mut checks: Vec<Check> = Vec::new();

    let ffmpeg = tools::resolve_tool("ffmpeg").expect("resolve ffmpeg");
    let ffprobe = tools::resolve_tool("ffprobe").expect("resolve ffprobe");
    println!("ffmpeg : {}", ffmpeg.display());
    println!("ffprobe: {}", ffprobe.display());

    // 1. Encoder detection — chain walked once, first OK is locked (§2.5/§4.5).
    let mut cache = encoder::EncoderCache::default();
    let report = encoder::detect_and_cache(&ffmpeg, &mut cache).expect("encoder detect");
    println!(
        "\nencoder chain H.264: {:?}",
        encoder::H264_CHAIN
    );
    println!("selected: h264 = {:?}, h265 = {:?}", report.selected_h264, report.selected_h265);
    for p in &report.probes {
        println!("  {:<12} {}", p.encoder, if p.ok { "OK" } else { "FAIL" });
    }
    let h264 = report
        .selected_h264
        .clone()
        .unwrap_or_else(|| "libx264".into());
    checks.push(Check {
        name: "encoder selection (locked)".into(),
        ok: report.selected_h264.is_some(),
        detail: h264.clone(),
    });

    // 2. Synthetic 30 s fixture @ 23.976 fps (native-cadence test).
    // Absolute paths: on the GPU path the encode spawns with cwd = shaders dir
    // (PLAN §4.3 bare-filename shader resolution), so inputs/outputs must not
    // depend on the process cwd.
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let out_dir = cwd.join("tests/fixtures/smoke_out");
    let _ = std::fs::remove_dir_all(&out_dir);
    std::fs::create_dir_all(&out_dir).expect("create out dir");
    let src = cwd.join("tests/fixtures/smoke_source_23976.mp4");
    if !src.exists() {
        let status = Command::new(&ffmpeg)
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
                "48",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-shortest",
            ])
            .arg(&src)
            .status()
            .expect("spawn fixture ffmpeg");
        assert!(status.success(), "fixture generation failed");
        assert!(
            src.exists(),
            "fixture file was not created — is {} a real ffmpeg?",
            ffmpeg.display()
        );
    }
    println!("\nfixture: {}", src.display());

    let probe = probe::probe_file(src.to_str().unwrap()).expect("probe fixture");
    println!(
        "probe   : {}x{} sar={} fps={:.3} interlaced={} keyframes={}",
        probe.width,
        probe.height,
        probe.sar,
        probe.fps,
        probe.interlaced,
        probe.keyframes_s.len()
    );
    checks.push(Check {
        name: "probe reads fixture".into(),
        ok: probe.duration_s > 29.0 && probe.width == 1280,
        detail: format!("{:.1}s {}x{}", probe.duration_s, probe.width, probe.height),
    });

    // 3. GPU availability: libplacebo present AND the PLAN §4.3 Vulkan
    //    pre-flight (init_hw_device + hwupload/hwdownload roundtrip) exits 0.
    //    Headless runners / machines without an ICD take the documented CPU
    //    lanczos fallback (PLAN §7 row 13) — same rule as tests/smoke/run_smoke.mjs.
    let has_libplacebo = tools::capture(&ffmpeg, &["-hide_banner", "-filters"])
        .map(|(out, _, _)| {
            out.lines().any(|l| l.split_whitespace().any(|w| w == "libplacebo"))
        })
        .unwrap_or(false);
    let preflight = has_libplacebo
        && Command::new(&ffmpeg)
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-init_hw_device",
                "vulkan=vk:0",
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
    let mut gpu = preflight;
    let shaders_dir = cwd.join("src-tauri/resources/shaders");
    if gpu && !shaders_dir.is_dir() {
        println!(
            "shaders dir missing ({}) → CPU fallback",
            shaders_dir.display()
        );
        gpu = false;
    }
    println!(
        "libplacebo: {} | vulkan pre-flight: {} → {}",
        if has_libplacebo { "present" } else { "absent" },
        if preflight { "OK" } else { "FAIL" },
        if gpu {
            "Vulkan hwupload path"
        } else {
            "CPU lanczos fallback (PLAN §7 row 13)"
        }
    );
    checks.push(Check {
        name: "libplacebo present OR cpu fallback".into(),
        ok: true,
        detail: if gpu { "gpu".to_string() } else { "cpu-fallback".to_string() },
    });

    // 4. Encode through every preset (Custom uses default Director sliders).
    let (tw, th) = filtergraph::scale_to_target(probe.width, probe.height, &probe.sar);
    let presets = filtergraph::load_presets().expect("presets");
    let vbv = encoder::compute_vbv(
        30.0,
        probe.total_audio_bps,
        None,
        QualityTier::Balanced,
    );
    let (threads, x264_preset) = filmsutra_lib::priority::mapping(
        filmsutra_lib::priority::PriorityMode::Balanced,
    );

    for preset in &presets {
        let ctx = BuildCtx {
            width: tw,
            target_height: th,
            shader: preset.default_shader.clone(),
            use_gpu: gpu,
            interlaced: probe.interlaced,
        };
        let chain = if preset.custom {
            filtergraph::build_custom_filtergraph(&DirectorSliders::default(), &ctx)
        } else {
            filtergraph::build_filtergraph(preset, &ctx)
        };
        let out = out_dir.join(format!("{}.mkv", preset.id));
        let mut args: Vec<String> = vec![
            "-hide_banner".into(),
            "-y".into(),
            "-t".into(),
            "30".into(),
            "-i".into(),
            src.to_string_lossy().into_owned(),
            "-map".into(),
            "0:v:0".into(),
            "-vf".into(),
            chain.clone(),
            "-c:v".into(),
            h264.clone(),
        ];
        args.extend(encoder::encoder_flags(&h264, &vbv, threads, x264_preset));
        args.extend(
            [
                "-pix_fmt".to_string(),
                "yuv420p".to_string(),
                "-r".to_string(),
                probe.r_frame_rate.clone(),
                "-an".to_string(),
                "-f".to_string(),
                "matroska".to_string(),
                "-y".to_string(),
                out.to_string_lossy().into_owned(),
            ]
            .into_iter(),
        );

        print!("encode {:<24} ... ", preset.id);
        let mut cmd = Command::new(&ffmpeg);
        if gpu {
            // PLAN §4.3/fix 3: explicit device handoff for the hwupload path.
            cmd.args([
                "-init_hw_device",
                "vulkan=vk:0",
                "-filter_hw_device",
                "vk",
            ]);
            // Bare shader filenames resolve against cwd (PLAN §3.4).
            cmd.current_dir(&shaders_dir);
        }
        let res = cmd.args(&args).output();
        let encode_ok = matches!(&res, Ok(o) if o.status.success());
        if !encode_ok {
            let err = res
                .map(|o| String::from_utf8_lossy(&o.stderr).lines().rev().take(8).collect::<Vec<_>>().join(" | "))
                .unwrap_or_default();
            println!("FAIL\n  {err}");
            checks.push(Check {
                name: format!("encode {}", preset.id),
                ok: false,
                detail: err,
            });
            continue;
        }

        // Verify output: geometry, pix_fmt, native fps, duration.
        let (vout, _, _) = tools::capture(
            &ffprobe,
            &[
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-count_frames",
                "-show_entries",
                "stream=width,height,pix_fmt,r_frame_rate,nb_read_frames",
                "-of",
                "json",
                out.to_str().unwrap(),
            ],
        )
        .unwrap_or_default();

        #[derive(serde::Deserialize)]
        struct Vs {
            streams: Vec<Vs2>,
        }
        #[derive(serde::Deserialize)]
        struct Vs2 {
            width: Option<u32>,
            height: Option<u32>,
            pix_fmt: Option<String>,
            r_frame_rate: Option<String>,
            nb_read_frames: Option<String>,
        }
        let parsed: Option<Vs> = serde_json::from_str(&vout).ok();
        let s = parsed.and_then(|v| v.streams.into_iter().next());
        let frames: u64 = s
            .as_ref()
            .and_then(|x| x.nb_read_frames.as_ref())
            .and_then(|n| n.parse().ok())
            .unwrap_or(0);

        let ok = match &s {
            Some(s) => {
                s.width == Some(tw)
                    && s.height == Some(th)
                    && s.pix_fmt.as_deref() == Some("yuv420p")
                    && s.r_frame_rate.as_deref() == Some(probe.r_frame_rate.as_str())
                    && frames >= 700
            }
            None => false,
        };
        println!(
            "{} {}x{} {:?} fps={} frames={}",
            if ok { "PASS" } else { "FAIL" },
            s.as_ref().and_then(|x| x.width).unwrap_or(0),
            s.as_ref().and_then(|x| x.height).unwrap_or(0),
            s.as_ref().and_then(|x| x.pix_fmt.as_deref()).unwrap_or("?"),
            s.as_ref().and_then(|x| x.r_frame_rate.as_deref()).unwrap_or("?"),
            frames,
        );
        checks.push(Check {
            name: format!("output spec {}", preset.id),
            ok,
            detail: format!("{tw}x{th} yuv420p {} frames", frames),
        });
    }

    // 5. Zero frame dumps (PLAN hard rule): no PNG/JPG written by encodes.
    let mut pngs = Vec::new();
    for entry in walk(&out_dir) {
        let name = entry.to_string_lossy().to_lowercase();
        if name.ends_with(".png") || name.ends_with(".jpg") || name.ends_with(".jpeg") {
            pngs.push(entry);
        }
    }
    checks.push(Check {
        name: "zero frame dumps (no png/jpg)".into(),
        ok: pngs.is_empty(),
        detail: if pngs.is_empty() { "clean".into() } else { format!("{:?}", pngs) },
    });

    // Summary.
    println!("\n=== SMOKE SUMMARY ===");
    let mut failed = 0;
    for c in &checks {
        println!("[{}] {} — {}", if c.ok { "PASS" } else { "FAIL" }, c.name, c.detail);
        if !c.ok {
            failed += 1;
        }
    }
    if failed > 0 {
        std::process::exit(1);
    }
    println!("\nAll checks passed.");
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walk(&p));
            } else {
                out.push(p);
            }
        }
    }
    out
}
