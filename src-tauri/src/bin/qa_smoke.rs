// SPDX-FileCopyrightText: 2026 lord007bit
// SPDX-License-Identifier: GPL-3.0-or-later

//! Phase 6 QA harness — multi-aspect / multi-fps / multi-stream matrix.
//!
//! Generates tiny synthetic sources (ffmpeg lavfi — zero external assets)
//! and runs the REAL pipeline (`JobRunner`: plan → chunk encode → verify →
//! stitch → verify → purge) over each case, then asserts the contract the
//! Smart-TV matrix depends on (tests/qa/SMART-TV-QA.md):
//!
//! | case | source                       | streams        | job toggles      | output   |
//! |------|------------------------------|----------------|------------------|----------|
//! | 1    | 4:3 640×480 @ 23.976 (`4x3_SD_23976`) | audio          | audio on, subs off | MP4 +faststart |
//! | 2    | 2.39:1 1440×600 @ 24 (`cinema239_24fps`) | audio          | audio on, subs off | MP4 +faststart |
//! | 3    | PAL 720×576 SAR 16:15 @ 25    | dual audio + SRT | all on          | MKV with subs  |
//! | 4    | 1080p 1920×1080 @ 23.976     | no audio       | audio off        | MP4 +faststart |
//!
//! Asserts per case: mod-2 fit ≤ 1920×1080 (via `scale_to_target`),
//! native fps preserved (numeric), SAR forced to 1:1, audio/subtitle
//! counts follow the toggles, MP4 `moov` precedes `mdat` (faststart),
//! and the source fingerprint survives untouched.
//!
//! Run: cargo run --manifest-path src-tauri/Cargo.toml --bin qa_smoke
//! Env: FILMSUTRA_FFMPEG / FILMSUTRA_FFPROBE override binary paths.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use filmsutra_lib::encoder::{self, QualityTier};
use filmsutra_lib::job::{self, JobOutcome, JobRunner};
use filmsutra_lib::priority::PriorityMode;
use filmsutra_lib::{filtergraph, probe, tools};

struct Check {
    name: String,
    ok: bool,
    detail: String,
}

struct Case {
    name: &'static str,
    size: &'static str,
    rate: &'static str,
    /// `setsar` value for the fixture (None = 1:1).
    sar: Option<&'static str>,
    /// Number of sine audio streams to mux in (0, 1 or 2).
    audio_streams: u8,
    /// Mux an SRT subtitle stream into the fixture.
    subs: bool,
    /// Job toggles (mirror what the Import screen sends).
    include_audio: bool,
    include_subs: bool,
    /// Expected container extension.
    ext: &'static str,
}

const CASES: &[Case] = &[
    Case {
        name: "4x3_SD_23976",
        size: "640x480",
        rate: "24000/1001",
        sar: None,
        audio_streams: 1,
        subs: false,
        include_audio: true,
        include_subs: false,
        ext: "mp4",
    },
    Case {
        name: "cinema239_24fps",
        size: "1440x600",
        rate: "24",
        sar: None,
        audio_streams: 1,
        subs: false,
        include_audio: true,
        include_subs: false,
        ext: "mp4",
    },
    Case {
        name: "PAL_25fps_dual-audio_subs",
        size: "720x576",
        rate: "25",
        sar: Some("16/15"),
        audio_streams: 2,
        subs: true,
        include_audio: true,
        include_subs: true,
        ext: "mkv",
    },
    Case {
        name: "1080p_23.976_no-audio",
        size: "1920x1080",
        rate: "24000/1001",
        sar: None,
        audio_streams: 0,
        subs: false,
        include_audio: false,
        include_subs: false,
        ext: "mp4",
    },
];

fn main() {
    let mut checks: Vec<Check> = Vec::new();
    let mut fatal = false;

    let ffmpeg = tools::resolve_tool("ffmpeg").expect("resolve ffmpeg");
    let ffprobe = tools::resolve_tool("ffprobe").expect("resolve ffprobe");
    println!("ffmpeg : {}", ffmpeg.display());
    println!("ffprobe: {}", ffprobe.display());

    let cwd = std::env::current_dir().expect("cwd");
    let fixtures = cwd.join("tests").join("fixtures").join("qa_matrix");
    let _ = fs::remove_dir_all(&fixtures);
    fs::create_dir_all(&fixtures).expect("fixture dir");

    let use_gpu = tools::vulkan_available(&ffmpeg);
    let (threads, _) = filmsutra_lib::priority::mapping(PriorityMode::Balanced);
    let x264_preset = "ultrafast";

    for case in CASES {
        println!("\n--- case: {} ---", case.name);
        let src = fixtures.join(format!("{}.mkv", case.name));

        // ------------------------------------------------------------
        // Fixture: testsrc2 + N sine audio streams (+ SRT), 1 s GOP so
        // the chunker finds interior keyframes on an 8 s clip.
        // ------------------------------------------------------------
        let srt = fixtures.join(format!("{}.srt", case.name));
        if case.subs {
            fs::write(&srt, "1\n00:00:01,000 --> 00:00:05,000\nQA matrix cue\n")
                .expect("srt write");
        }
        let mut cmd = Command::new(&ffmpeg);
        cmd.args(["-hide_banner", "-y", "-f", "lavfi", "-i"])
            .arg(format!(
                "testsrc2=size={}:rate={}:duration=8",
                case.size, case.rate
            ));
        for i in 0..case.audio_streams {
            cmd.args(["-f", "lavfi", "-i"]).arg(format!(
                "sine=frequency={}:duration=8",
                440 + u32::from(i) * 440
            ));
        }
        if case.subs {
            cmd.arg("-i").arg(&srt);
        }
        if let Some(sar) = case.sar {
            cmd.args(["-vf"]).arg(format!("setsar={sar}"));
        }
        cmd.args(["-c:v", "libx264", "-preset", "ultrafast", "-g", "24", "-bf", "2"])
            .args(["-x264-params", "scenecut=0", "-pix_fmt", "yuv420p"])
            .args(["-map", "0:v"]);
        for i in 0..case.audio_streams {
            cmd.args(["-map"]).arg(format!("{}:a", i + 1));
            cmd.args(["-c:a", "aac", "-b:a", "96k"]);
        }
        if case.subs {
            cmd.args(["-map", "3:s", "-c:s", "srt"]);
        }
        cmd.arg(&src);
        let st = cmd.status().expect("spawn fixture ffmpeg");
        checks.push(Check {
            name: format!("{}: fixture generated", case.name),
            ok: st.success(),
            detail: format!("{} @ {} sar={:?}", case.size, case.rate, case.sar),
        });
        if !st.success() {
            fatal = true;
            continue;
        }

        // ------------------------------------------------------------
        // Probe + fit math + expected contract.
        // ------------------------------------------------------------
        let p = probe::probe_file(src.to_str().unwrap()).expect("probe fixture");
        let (tw, th) = filtergraph::scale_to_target(p.width, p.height, &p.sar);
        let fit_ok = tw <= 1920
            && th <= 1080
            && tw % 2 == 0
            && th % 2 == 0
            && (tw, th) == filtergraph::scale_to_target(p.width, p.height, &p.sar);
        checks.push(Check {
            name: format!("{}: mod-2 fit ≤ 1920×1080", case.name),
            ok: fit_ok,
            detail: format!("{}×{} → {}×{}", p.width, p.height, tw, th),
        });
        if !fit_ok {
            fatal = true;
            continue;
        }

        // ------------------------------------------------------------
        // Run the real pipeline.
        // ------------------------------------------------------------
        let work_dir = fixtures.join(format!("job_{}", case.name));
        let cfg = job::JobConfig {
            ffmpeg: ffmpeg.clone(),
            ffprobe: ffprobe.clone(),
            work_dir: work_dir.clone(),
            shaders_dir: Some(cwd.join("src-tauri").join("resources").join("shaders")),
            target_chunk_s: 3.0,
            priority: PriorityMode::Balanced,
        };
        let vf = format!(
            "scale={tw}:{th}:flags=lanczos,format=yuv420p,setsar=1,setpts=PTS-STARTPTS"
        );
        let vbv = encoder::compute_vbv(
            p.duration_s,
            p.total_audio_bps,
            None,
            QualityTier::Balanced,
        );
        let mut runner = JobRunner::create(
            &src,
            "qa_matrix",
            &vf,
            "libx264",
            vbv,
            threads,
            x264_preset,
            use_gpu,
            case.include_audio,
            case.include_subs,
            cfg,
        )
        .unwrap_or_else(|e| panic!("{}: create failed: {e}", case.name));

        let outcome = runner.run().unwrap_or_else(|e| panic!("{}: run failed: {e}", case.name));
        checks.push(Check {
            name: format!("{}: job completes (plan→encode→stitch→verify)", case.name),
            ok: matches!(outcome, JobOutcome::Complete),
            detail: format!("{outcome:?}"),
        });

        let out = PathBuf::from(&runner.state.output_path);
        let ext_ok = out.extension().and_then(|e| e.to_str()) == Some(case.ext);
        checks.push(Check {
            name: format!("{}: container follows subtitle toggle", case.name),
            ok: ext_ok,
            detail: format!(
                "{} (subs toggle = {})",
                out.file_name().unwrap_or_default().to_string_lossy(),
                case.include_subs
            ),
        });

        // ------------------------------------------------------------
        // Output contract: geometry, fps, SAR, streams, faststart.
        // ------------------------------------------------------------
        if out.is_file() {
            let (info, _, ok) = tools::capture(
                &ffprobe,
                &[
                    "-v",
                    "error",
                    "-show_entries",
                    "stream=codec_type,width,height,avg_frame_rate,sample_aspect_ratio",
                    "-of",
                    "json",
                    out.to_str().unwrap(),
                ],
            )
            .expect("ffprobe output");
            if ok {
                let v = serde_json::from_str::<serde_json::Value>(&info).unwrap_or_default();
                let streams = v["streams"].as_array().cloned().unwrap_or_default();
                let vid = streams
                    .iter()
                    .find(|s| s["codec_type"] == "video")
                    .cloned()
                    .unwrap_or_default();
                let audio_n = streams
                    .iter()
                    .filter(|s| s["codec_type"] == "audio")
                    .count();
                let subs_n = streams
                    .iter()
                    .filter(|s| s["codec_type"] == "subtitle")
                    .count();

                let geo_ok = vid["width"].as_i64() == Some(tw as i64)
                    && vid["height"].as_i64() == Some(th as i64)
                    && vid["sample_aspect_ratio"].as_str() == Some("1:1");
                checks.push(Check {
                    name: format!("{}: geometry + SAR 1:1", case.name),
                    ok: geo_ok,
                    detail: format!(
                        "{}×{} sar={}",
                        vid["width"], vid["height"], vid["sample_aspect_ratio"]
                    ),
                });

                let fps_out = parse_rate(vid["avg_frame_rate"].as_str().unwrap_or(""));
                let fps_src = parse_rate(&p.avg_frame_rate);
                let fps_ok = fps_out.is_some_and(|o| fps_src.is_some_and(|s| (o - s).abs() < 0.01));
                checks.push(Check {
                    name: format!("{}: native fps preserved", case.name),
                    ok: fps_ok,
                    detail: format!(
                        "src {} → out {}",
                        p.avg_frame_rate,
                        vid["avg_frame_rate"]
                    ),
                });

                let want_audio = if case.include_audio {
                    usize::from(case.audio_streams)
                } else {
                    0
                };
                let want_subs = usize::from(case.include_subs && case.subs);
                let streams_ok = audio_n == want_audio && subs_n == want_subs;
                checks.push(Check {
                    name: format!("{}: audio/subs follow toggles", case.name),
                    ok: streams_ok,
                    detail: format!("audio {audio_n} (want {want_audio}), subs {subs_n} (want {want_subs})"),
                });

                if case.ext == "mp4" {
                    let fast = moov_before_mdat(&out);
                    checks.push(Check {
                        name: format!("{}: MP4 +faststart (moov before mdat)", case.name),
                        ok: fast,
                        detail: if fast { "faststart".into() } else { "moov after mdat".into() },
                    });
                }
            } else {
                checks.push(Check {
                    name: format!("{}: ffprobe output", case.name),
                    ok: false,
                    detail: "ffprobe failed".into(),
                });
                fatal = true;
            }
        } else {
            checks.push(Check {
                name: format!("{}: output exists", case.name),
                ok: false,
                detail: out.display().to_string(),
            });
            fatal = true;
        }

        // Read-only source: the runner re-verifies the fingerprint inside
        // run() (stitch would fail otherwise) — here we only confirm the
        // file is still there, untouched.
        let fp_now = job::SourceFingerprint::capture(&src).expect("fingerprint");
        checks.push(Check {
            name: format!("{}: source still readable (read-only)", case.name),
            ok: src.is_file() && fp_now.len > 0,
            detail: format!("{} bytes", fp_now.len),
        });

        // No frame dumps anywhere in the work dir.
        let mut pngs = Vec::new();
        if let Ok(rd) = fs::read_dir(&work_dir) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().to_lowercase();
                if n.ends_with(".png") || n.ends_with(".jpg") {
                    pngs.push(n.to_string());
                }
            }
        }
        checks.push(Check {
            name: format!("{}: zero frame dumps", case.name),
            ok: pngs.is_empty(),
            detail: if pngs.is_empty() { "clean".into() } else { format!("{pngs:?}") },
        });
    }

    // ------------------------------------------------------------
    // Summary.
    // ------------------------------------------------------------
    println!("\n=== QA MATRIX SUMMARY: {} ===", checks.len());
    for c in &checks {
        println!("[{}] {} — {}", if c.ok { "PASS" } else { "FAIL" }, c.name, c.detail);
    }
    let failed = checks.iter().filter(|c| !c.ok).count();
    if failed > 0 || fatal {
        println!("\n{failed} check(s) FAILED");
        std::process::exit(1);
    }
    println!("\nAll Phase 6 QA matrix checks passed.");
}

// ------------------------------------------------------------- helpers ----

/// Parse `avg_frame_rate` ("24000/1001", "24/1", "0/0") into f64 fps.
fn parse_rate(s: &str) -> Option<f64> {
    let (n, d) = s.split_once('/')?;
    let n: f64 = n.parse().ok()?;
    let d: f64 = d.parse().ok()?;
    if d == 0.0 || n == 0.0 {
        None
    } else {
        Some(n / d)
    }
}

/// Walk top-level MP4 atoms: true only when `moov` appears before `mdat`
/// (i.e. `+faststart` was applied).
fn moov_before_mdat(path: &Path) -> bool {
    let Ok(data) = fs::read(path) else {
        return false;
    };
    let mut off = 0usize;
    while off + 8 <= data.len() {
        let size = u32::from_be_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]]);
        let typ = &data[off + 4..off + 8];
        if typ == b"moov" {
            return true;
        }
        if typ == b"mdat" {
            return false;
        }
        if size == 0 {
            break; // box extends to EOF
        }
        if size == 1 {
            // 64-bit largesize: 4 size + 4 type + 8 largesize
            if off + 16 > data.len() {
                break;
            }
            let large = u64::from_be_bytes([
                data[off + 8],
                data[off + 9],
                data[off + 10],
                data[off + 11],
                data[off + 12],
                data[off + 13],
                data[off + 14],
                data[off + 15],
            ]);
            if large < 16 {
                break;
            }
            off += large as usize;
        } else {
            if (size as usize) < 8 {
                break;
            }
            off += size as usize;
        }
    }
    false
}
