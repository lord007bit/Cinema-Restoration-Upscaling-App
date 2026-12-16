// SPDX-FileCopyrightText: 2026 lord007bit
// SPDX-License-Identifier: GPL-3.0-or-later

//! Hardware encoder detection + locked-encoder selection + VBV math
//! (PLAN §2.5 / §4.5 — Gate-1 patch 2 & 5).
//!
//! - Probe-once, cache, never guess: trial encode per candidate encoder.
//! - The chain is walked **once before chunk 0**; the winner is locked for the
//!   whole job. Mid-job permanent failure → prompt restart (never mix
//!   SPS/PPS from two encoders in a `-c:v copy` concat).
//! - Rate control is **capped CRF/VBR** (CRF/CQ + `-maxrate` + `-bufsize`);
//!   `-minrate` / `nal-hrd=cbr` are never used.

use serde::{Deserialize, Serialize};
use std::path::Path;

use crate::tools;

pub const H264_CHAIN: [&str; 4] = ["h264_nvenc", "h264_qsv", "h264_amf", "libx264"];
pub const H265_CHAIN: [&str; 4] = ["hevc_nvenc", "hevc_qsv", "hevc_amf", "libx265"];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EncoderProbe {
    pub encoder: String,
    pub ok: bool,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct EncoderCache {
    /// FFmpeg binary fingerprint (version line + FNV-1a of the binary).
    pub fingerprint: String,
    pub h264: Vec<EncoderProbe>,
    pub h265: Vec<EncoderProbe>,
    /// Locked selections — first encoder in the chain that probed OK.
    pub selected_h264: Option<String>,
    pub selected_h265: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EncoderReport {
    pub fingerprint: String,
    pub selected_h264: Option<String>,
    pub selected_h265: Option<String>,
    pub probes: Vec<EncoderProbe>,
}

impl EncoderCache {
    /// Load from `%LOCALAPPDATA%\FilmSutra\settings.json` (atomic writes).
    pub fn load() -> Self {
        if let Some(dir) = app_data_dir() {
            let p = dir.join("settings.json");
            if let Ok(text) = std::fs::read_to_string(&p) {
                if let Ok(c) = serde_json::from_str::<EncoderCache>(&text) {
                    return c;
                }
            }
        }
        Self::default()
    }

    pub fn save(&self) -> Result<(), String> {
        let dir = app_data_dir().ok_or("cannot resolve app data dir")?;
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join("settings.json");
        let tmp = dir.join("settings.json.tmp");
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        // rename is atomic on Windows (replace) and POSIX.
        std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
    }
}

fn app_data_dir() -> Option<std::path::PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("LOCALAPPDATA")
            .map(std::path::PathBuf::from)
            .map(|d| d.join("FilmSutra"))
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("XDG_DATA_HOME")
            .map(std::path::PathBuf::from)
            .map(|d| d.join("filmsutra"))
            .or_else(|| {
                std::env::var_os("HOME").map(|h| {
                    std::path::PathBuf::from(h).join(".local/share/filmsutra")
                })
            })
    }
}

/// Cheap FFmpeg identity: version line + FNV-1a hash of the binary bytes.
/// Cache entries are invalidated when this changes (PLAN §3.4 runtime fingerprint).
pub fn ffmpeg_fingerprint(ffmpeg: &Path) -> String {
    let version = tools::capture(ffmpeg, &["-hide_banner", "-version"])
        .map(|(out, _, _)| out.lines().next().unwrap_or("").to_string())
        .unwrap_or_default();
    let mut hash: u64 = 0xcbf29ce484222325;
    if let Ok(bytes) = std::fs::read(ffmpeg) {
        for b in bytes.iter().step_by(4096) {
            hash ^= *b as u64;
            hash = hash.wrapping_mul(0x100000001b3);
        }
    }
    format!("{version}|{hash:016x}")
}

/// One-frame trial encode (§2.5): exit 0 = usable.
pub fn probe_encoder(ffmpeg: &Path, encoder: &str) -> EncoderProbe {
    let result = tools::capture(
        ffmpeg,
        &[
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=s=256x256:d=0.1",
            "-c:v",
            encoder,
            "-f",
            "null",
            "-",
        ],
    );
    match result {
        Ok((_, stderr, ok)) => EncoderProbe {
            encoder: encoder.to_string(),
            ok,
            error: if ok { None } else { Some(stderr.trim().to_string()) },
        },
        Err(e) => EncoderProbe {
            encoder: encoder.to_string(),
            ok: false,
            error: Some(e),
        },
    }
}

/// Walk both chains, cache results, return the locked selections (§4.5).
pub fn detect_and_cache(ffmpeg: &Path, cache: &mut EncoderCache) -> Result<EncoderReport, String> {
    let fp = ffmpeg_fingerprint(ffmpeg);
    if cache.fingerprint != fp {
        cache.fingerprint = fp.clone();
        cache.h264 = H264_CHAIN.iter().map(|e| probe_encoder(ffmpeg, e)).collect();
        cache.h265 = H265_CHAIN.iter().map(|e| probe_encoder(ffmpeg, e)).collect();
        cache.selected_h264 = cache.h264.iter().find(|p| p.ok).map(|p| p.encoder.clone());
        cache.selected_h265 = cache.h265.iter().find(|p| p.ok).map(|p| p.encoder.clone());
        let _ = cache.save();
    }
    let mut probes = cache.h264.clone();
    probes.extend(cache.h265.clone());
    Ok(EncoderReport {
        fingerprint: cache.fingerprint.clone(),
        selected_h264: cache.selected_h264.clone(),
        selected_h265: cache.selected_h265.clone(),
        probes,
    })
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum QualityTier {
    High,
    Balanced,
    Compact,
}

/// VBV ceiling + quality mapping (PLAN §4.5 — capped CRF/VBR, NOT CBR).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Vbv {
    pub video_kbps: u64,
    pub maxrate_kbps: u64,
    pub bufsize_kbps: u64,
    /// libx264 CRF / libx265 CRF.
    pub crf: u8,
    /// NVENC `-cq` / QSV `-global_quality`.
    pub cq: u8,
    pub tier: QualityTier,
    /// True when derived from a user size budget (bitrate = the cap).
    pub from_budget: bool,
}

fn tier_crf(tier: QualityTier) -> (u8, u8) {
    // (h264 crf, h265 crf); cq ≈ h265 crf + 1.
    match tier {
        QualityTier::High => (18, 20),
        QualityTier::Balanced => (21, 23),
        QualityTier::Compact => (24, 26),
    }
}

/// `budget_gb = Some(x)` → bitrate derived from the size budget (worked
/// example in §4.5); otherwise bitrate comes from the quality tier table.
pub fn compute_vbv(
    duration_s: f64,
    audio_bps: i64,
    budget_gb: Option<f64>,
    tier: QualityTier,
) -> Vbv {
    let audio_kbps = (audio_bps / 1000).max(0) as u64;
    let (crf, cq) = tier_crf(tier);

    let (video_kbps, from_budget) = match budget_gb {
        Some(gb) if gb > 0.0 && duration_s > 0.0 => {
            // Gate 5 fold-in 1: the Hard Max Size Cap must be ≤ the chosen
            // budget. Derive the nominal rate only AFTER subtracting audio,
            // container overhead (÷ 1.02 — mirrors
            // estimator::CONTAINER_OVERHEAD) and the VBV buffer slack
            // (bufsize = 2×rate ⇒ +2 s of video). Decimal GB (10^9)
            // everywhere — backend and UI show the same unit.
            //   cap = (video×(dur+2) + audio) × 1.02 ≤ budget
            //   ⇒ video ≤ (budget/1.02 − audio_bytes) × 8/1000 / (dur+2)
            // FLOOR (never round up): rounding up can push the cap over
            // the budget by up to one kbps of slack.
            let budget_bytes = gb * 1_000_000_000.0;
            let audio_bytes = (audio_kbps as f64) * 1000.0 / 8.0 * duration_s;
            let headroom = (budget_bytes / 1.02 - audio_bytes).max(0.0);
            let kbps = (headroom * 8.0 / 1000.0 / (duration_s + 2.0))
                .floor()
                .max(800.0);
            (kbps as u64, true)
        }
        _ => {
            let kbps = match (tier, true) {
                (QualityTier::High, _) => 12_000,
                (QualityTier::Balanced, _) => 8_000,
                (QualityTier::Compact, _) => 5_000,
            };
            (kbps, false)
        }
    };

    Vbv {
        video_kbps,
        maxrate_kbps: video_kbps,
        bufsize_kbps: video_kbps * 2,
        crf,
        cq,
        tier,
        from_budget,
    }
}

/// Encoder-specific capped-VBR flags (PLAN §4.5). No `-minrate`, no
/// `nal-hrd=cbr` — VBV ceiling alone enforces the size budget.
pub fn encoder_flags(encoder: &str, vbv: &Vbv, threads: u32, x264_preset: &str) -> Vec<String> {
    let max = format!("{}k", vbv.maxrate_kbps);
    let buf = format!("{}k", vbv.bufsize_kbps);
    let mut f: Vec<String> = Vec::new();

    if encoder.starts_with("libx264") {
        f.push("-crf".into());
        f.push(vbv.crf.to_string());
        f.push("-maxrate".into());
        f.push(max);
        f.push("-bufsize".into());
        f.push(buf);
        f.push("-preset".into());
        f.push(x264_preset.to_string());
        f.push("-profile:v".into());
        f.push("high".into());
        f.push("-level:v".into());
        f.push("4.2".into());
    } else if encoder.starts_with("libx265") {
        f.push("-crf".into());
        f.push((vbv.crf + 2).to_string());
        f.push("-maxrate".into());
        f.push(max);
        f.push("-bufsize".into());
        f.push(buf);
        f.push("-preset".into());
        f.push(x264_preset.to_string());
        f.push("-profile:v".into());
        f.push("main".into());
    } else if encoder.contains("nvenc") {
        f.push("-preset".into());
        f.push("p4".into());
        f.push("-rc".into());
        f.push("vbr".into());
        f.push("-cq".into());
        f.push(vbv.cq.to_string());
        f.push("-maxrate".into());
        f.push(max);
        f.push("-bufsize".into());
        f.push(buf);
        f.push("-profile:v".into());
        f.push(if encoder.starts_with("hevc") { "main" } else { "high" }.into());
        f.push("-level:v".into());
        f.push("4.2".into());
    } else if encoder.contains("qsv") {
        f.push("-global_quality".into());
        f.push(vbv.cq.to_string());
        f.push("-maxrate".into());
        f.push(max);
        f.push("-bufsize".into());
        f.push(buf);
        f.push("-preset".into());
        f.push("medium".into());
    } else if encoder.contains("amf") {
        f.push("-quality".into());
        f.push("balanced".into());
        f.push("-rc".into());
        f.push("vbr_peak".into());
        f.push("-b:v".into());
        f.push(format!("{}k", vbv.video_kbps));
        f.push("-maxrate".into());
        f.push(max);
        f.push("-bufsize".into());
        f.push(buf);
    } else {
        // Unknown/safe default: capped VBR via generic options.
        f.push("-maxrate".into());
        f.push(max);
        f.push("-bufsize".into());
        f.push(buf);
    }

    if threads > 0 {
        f.push("-threads".into());
        f.push(threads.to_string());
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_worked_example() {
        // §4.5 (Gate 5 fold-in 1): 2.5 h movie, 3 GB (decimal) budget,
        // 192 kbps audio. Nominal is derived so the HARD CAP
        // (video×(dur+2) + audio) × 1.02 lands at/below 3e9 bytes:
        //   audio_bytes = 192e3/8 × 9000 = 216,000,000
        //   headroom    = 3e9/1.02 − 216e6 = 2,725,176,470
        //   video       = floor(2,725,176,470 × 8/1000 / 9002) = 2421 kbps
        let v = compute_vbv(9000.0, 192_000, Some(3.0), QualityTier::Balanced);
        assert!(
            (v.video_kbps as i64 - 2421).abs() <= 2,
            "got {}",
            v.video_kbps
        );
        assert_eq!(v.maxrate_kbps, v.video_kbps);
        assert_eq!(v.bufsize_kbps, v.video_kbps * 2);
        assert!(v.from_budget);
        // The promise: hard cap ≤ budget (audio + overhead + VBV slack
        // were all subtracted before deriving the rate).
        let cap_bytes = ((v.maxrate_kbps as f64 * 9000.0 + v.bufsize_kbps as f64)
            * 1000.0
            / 8.0
            + 192_000.0 / 8.0 * 9000.0)
            * 1.02;
        assert!(
            cap_bytes <= 3_000_000_000.0,
            "cap {cap_bytes} must be ≤ 3 GB budget"
        );
    }

    #[test]
    fn quality_tier_table() {
        let v = compute_vbv(9000.0, 192_000, None, QualityTier::Balanced);
        assert_eq!(v.video_kbps, 8_000);
        let v = compute_vbv(9000.0, 0, None, QualityTier::Compact);
        assert_eq!(v.video_kbps, 5_000);
    }

    #[test]
    fn capped_vbr_flags_no_cbr_leftovers() {
        let v = compute_vbv(9000.0, 192_000, Some(3.0), QualityTier::Balanced);
        for enc in ["libx264", "libx265", "h264_nvenc", "h264_qsv", "h264_amf"] {
            let flags = encoder_flags(enc, &v, 0, "medium");
            let joined = flags.join(" ");
            assert!(joined.contains("-maxrate"), "{enc}");
            assert!(joined.contains("-bufsize"), "{enc}");
            assert!(!joined.contains("-minrate"), "{enc}");
            assert!(!joined.contains("nal-hrd"), "{enc}");
            assert!(!joined.contains("cbr"), "{enc}");
        }
        // NVENC uses `-preset p4` (Gate-1 patch 2).
        let nv = encoder_flags("h264_nvenc", &v, 0, "medium");
        let i = nv.iter().position(|x| x == "-preset").expect("-preset");
        assert_eq!(nv[i + 1], "p4");
    }

    #[test]
    fn chain_order_locked() {
        assert_eq!(H264_CHAIN[3], "libx264");
        assert_eq!(H265_CHAIN[3], "libx265");
        assert!(H264_CHAIN[0].ends_with("nvenc"));
    }
}
