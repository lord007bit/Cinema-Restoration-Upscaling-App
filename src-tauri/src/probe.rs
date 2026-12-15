// SPDX-FileCopyrightText: 2026 lord007bit
// SPDX-License-Identifier: GPL-3.0-or-later

//! `ffprobe` wrapper (PLAN §4.1) — read-only, never writes to the source.
//!
//! Produces everything the pipeline needs: stream inventory, duration,
//! keyframe list (chunk boundaries), interlace verdict, fps/VFR reality check.

use serde::{Deserialize, Serialize};
use std::path::Path;

use crate::tools;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AudioStream {
    pub index: i64,
    pub codec_name: String,
    #[serde(default)]
    pub channels: Option<i64>,
    #[serde(default)]
    pub sample_rate: Option<String>,
    #[serde(default)]
    pub bit_rate: Option<i64>,
    #[serde(default)]
    pub language: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SubtitleStream {
    pub index: i64,
    pub codec_name: String,
    #[serde(default)]
    pub language: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeResult {
    pub path: String,
    pub duration_s: f64,
    pub width: u32,
    pub height: u32,
    /// Sample aspect ratio as reported ("1:1", "8:9", …).
    pub sar: String,
    /// Display width = width × SAR (used by the §4.4 scaling math).
    pub display_width: f64,
    pub r_frame_rate: String,
    pub avg_frame_rate: String,
    /// Numeric fps parsed from `r_frame_rate` (e.g. 23.976).
    pub fps: f64,
    /// Coarse VFR flag: r_frame_rate != avg_frame_rate.
    pub vfr: bool,
    pub field_order: String,
    pub interlaced: bool,
    pub codec_name: String,
    #[serde(default)]
    pub pix_fmt: Option<String>,
    #[serde(default)]
    pub color_transfer: Option<String>,
    pub audio: Vec<AudioStream>,
    pub subtitles: Vec<SubtitleStream>,
    /// Sorted keyframe timestamps in seconds (chunk boundaries, §4.6).
    pub keyframes_s: Vec<f64>,
    /// Total video packet count (≈ frame count) from the same scan — used by
    /// the final stitch verification (§4.6: `sum(chunk frames) ± 1`).
    #[serde(default)]
    pub video_packets: u64,
    /// Sum of all audio stream bitrates (bps) — size estimator input.
    pub total_audio_bps: i64,
}

// ---- raw ffprobe JSON shapes (tolerant: everything optional) ----

/// ffprobe ≤8.x writes some integers (`bit_rate`, `index`, `channels`) as JSON
/// *strings*; 9.x writes numbers. Accept both (and null).
fn lenient_opt_i64<'de, D>(deserializer: D) -> Result<Option<i64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::de::{self, Visitor};
    struct Lenient;
    impl<'de> Visitor<'de> for Lenient {
        type Value = Option<i64>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("integer, numeric string, or null")
        }
        fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
            Ok(Some(v))
        }
        fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
            Ok(Some(v as i64))
        }
        fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
            Ok(v.trim().parse().ok())
        }
        fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_some<D2: de::Deserializer<'de>>(
            self,
            d: D2,
        ) -> Result<Self::Value, D2::Error> {
            d.deserialize_any(Lenient)
        }
    }
    deserializer.deserialize_any(Lenient)
}

#[derive(Debug, Deserialize)]
struct RawTags {
    #[serde(default)]
    language: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawStream {
    #[serde(default, deserialize_with = "lenient_opt_i64")]
    index: Option<i64>,
    #[serde(default)]
    codec_name: Option<String>,
    #[serde(default)]
    codec_type: Option<String>,
    #[serde(default)]
    width: Option<u32>,
    #[serde(default)]
    height: Option<u32>,
    #[serde(default)]
    sample_aspect_ratio: Option<String>,
    #[serde(default)]
    r_frame_rate: Option<String>,
    #[serde(default)]
    avg_frame_rate: Option<String>,
    #[serde(default)]
    field_order: Option<String>,
    #[serde(default)]
    pix_fmt: Option<String>,
    #[serde(default)]
    color_transfer: Option<String>,
    #[serde(default, deserialize_with = "lenient_opt_i64")]
    bit_rate: Option<i64>,
    #[serde(default, deserialize_with = "lenient_opt_i64")]
    channels: Option<i64>,
    #[serde(default)]
    sample_rate: Option<String>,
    #[serde(default)]
    tags: Option<RawTags>,
}

#[derive(Debug, Deserialize)]
struct RawFormat {
    #[serde(default)]
    duration: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawProbe {
    #[serde(default)]
    streams: Vec<RawStream>,
    #[serde(default)]
    format: Option<RawFormat>,
}

/// Parse a ffprobe fraction. Frame rates use `/` ("24000/1001"); sample
/// aspect ratios use `:` ("8:9", "1:1"). Both separators accepted.
pub fn parse_fraction(s: &str) -> Option<(u64, u64)> {
    let sep = if s.contains('/') {
        '/'
    } else if s.contains(':') {
        ':'
    } else {
        return None;
    };
    let (n, d) = s.split_once(sep)?;
    let num: u64 = n.trim().parse().ok()?;
    let den: u64 = d.trim().parse().ok()?;
    if den == 0 {
        return None;
    }
    Some((num, den))
}

fn fraction_to_f64(s: &str) -> Option<f64> {
    parse_fraction(s).map(|(n, d)| n as f64 / d as f64)
}

/// Full probe of a source file (PLAN §4.1).
pub fn probe_file(path: &str) -> Result<ProbeResult, String> {
    let src = Path::new(path);
    if !src.exists() {
        return Err(format!("source not found: {path}"));
    }
    let ffprobe = tools::resolve_tool("ffprobe")?;

    // 1. Stream inventory.
    let (stdout, stderr, ok) = tools::capture(
        &ffprobe,
        &[
            "-v",
            "error",
            "-show_format",
            "-show_streams",
            "-of",
            "json",
            path,
        ],
    )?;
    if !ok {
        return Err(format!("ffprobe failed: {stderr}"));
    }
    let raw: RawProbe =
        serde_json::from_str(&stdout).map_err(|e| format!("ffprobe JSON parse: {e}"))?;

    let mut width = 0u32;
    let mut height = 0u32;
    let mut sar = String::from("1:1");
    let mut rfr = String::from("0/0");
    let mut afr = String::from("0/0");
    let mut field_order = String::from("unknown");
    let mut codec_name = String::new();
    let mut pix_fmt = None;
    let mut color_transfer = None;
    let mut audio = Vec::new();
    let mut subtitles = Vec::new();

    for s in &raw.streams {
        match s.codec_type.as_deref() {
            Some("video") if codec_name.is_empty() => {
                width = s.width.unwrap_or(0);
                height = s.height.unwrap_or(0);
                sar = s
                    .sample_aspect_ratio
                    .clone()
                    .filter(|v| v != "0:1" && v != "N/A")
                    .unwrap_or_else(|| "1:1".into());
                rfr = s.r_frame_rate.clone().unwrap_or_else(|| "0/0".into());
                afr = s.avg_frame_rate.clone().unwrap_or_else(|| rfr.clone());
                field_order = s
                    .field_order
                    .clone()
                    .unwrap_or_else(|| "unknown".into())
                    .to_lowercase();
                codec_name = s.codec_name.clone().unwrap_or_default();
                pix_fmt = s.pix_fmt.clone();
                color_transfer = s.color_transfer.clone();
            }
            Some("audio") => {
                audio.push(AudioStream {
                    index: s.index.unwrap_or(-1),
                    codec_name: s.codec_name.clone().unwrap_or_default(),
                    channels: s.channels,
                    sample_rate: s.sample_rate.clone(),
                    bit_rate: s.bit_rate,
                    language: s.tags.as_ref().and_then(|t| t.language.clone()),
                });
            }
            Some("subtitle") => {
                subtitles.push(SubtitleStream {
                    index: s.index.unwrap_or(-1),
                    codec_name: s.codec_name.clone().unwrap_or_default(),
                    language: s.tags.as_ref().and_then(|t| t.language.clone()),
                });
            }
            _ => {}
        }
    }

    if width == 0 || height == 0 {
        return Err("no video stream found (or unreadable geometry)".into());
    }

    let duration_s = raw
        .format
        .as_ref()
        .and_then(|f| f.duration.as_ref())
        .and_then(|d| d.parse::<f64>().ok())
        .unwrap_or(0.0);
    if duration_s <= 0.0 {
        return Err("source duration is zero/unknown".into());
    }

    let fps = fraction_to_f64(&rfr).unwrap_or(0.0);
    let avg_fps = fraction_to_f64(&afr).unwrap_or(fps);
    let vfr = fps > 0.0 && avg_fps > 0.0 && (fps - avg_fps).abs() / fps > 0.001;

    let display_num;
    let display_den;
    match parse_fraction(&sar) {
        Some((n, d)) => {
            display_num = n;
            display_den = d;
        }
        None => {
            display_num = 1;
            display_den = 1;
        }
    }
    let display_width = width as f64 * display_num as f64 / display_den as f64;

    // 2. Keyframe scan (packets, fast) → chunk boundary candidates.
    let (keyframes_s, video_packets) = scan_keyframes(&ffprobe, path)?;

    // 3. Interlace verdict: field_order hint + authoritative idet pass (§4.1).
    let interlaced = detect_interlace(path, &field_order)?;

    let total_audio_bps = audio.iter().map(|a| a.bit_rate.unwrap_or(0)).sum();

    Ok(ProbeResult {
        path: path.to_string(),
        duration_s,
        width,
        height,
        sar,
        display_width,
        r_frame_rate: rfr,
        avg_frame_rate: afr,
        fps,
        vfr,
        field_order,
        interlaced,
        codec_name,
        pix_fmt,
        color_transfer,
        audio,
        subtitles,
        keyframes_s,
        video_packets,
        total_audio_bps,
    })
}

/// Sorted list of video keyframe timestamps (seconds) + total packet count.
pub fn scan_keyframes(ffprobe: &Path, path: &str) -> Result<(Vec<f64>, u64), String> {
    let (stdout, stderr, ok) = tools::capture(
        ffprobe,
        &[
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "packet=pts_time,flags",
            "-of",
            "csv=print_section=0",
            path,
        ],
    )?;
    if !ok {
        return Err(format!("keyframe scan failed: {stderr}"));
    }
    let mut packets: u64 = 0;
    let mut kfs: Vec<f64> = stdout
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|line| {
            packets += 1;
            let mut parts = line.split(',');
            let pts = parts.next()?.trim();
            let flags = parts.next().unwrap_or("");
            if flags.contains('K') {
                pts.parse::<f64>().ok()
            } else {
                None
            }
        })
        .collect();
    kfs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    kfs.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    Ok((kfs, packets))
}

/// `idet` on the first 10 s. `field_order` alone is not trusted (many rips lie).
fn detect_interlace(path: &str, field_order: &str) -> Result<bool, String> {
    let ffmpeg = tools::resolve_tool("ffmpeg")?;
    let (_out, err, _ok) = tools::capture(
        &ffmpeg,
        &[
            "-hide_banner",
            "-ss",
            "0",
            "-t",
            "10",
            "-i",
            path,
            "-vf",
            "idet",
            "-f",
            "null",
            "-",
        ],
    )?;

    // Prefer idet's "Single frame:" verdict when present.
    let mut tff = 0i64;
    let mut bff = 0i64;
    let mut prog = 0i64;
    for line in err.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("Single frame:") {
            let mut val = 0i64;
            let mut kind = "";
            for tok in rest.split(':') {
                let tok = tok.trim();
                if let Ok(n) = tok.parse::<i64>() {
                    val = n;
                } else if tok == "TFF" || tok == "BFF" || tok == "Progressive" {
                    kind = tok;
                }
            }
            match kind {
                "TFF" => tff = val,
                "BFF" => bff = val,
                "Progressive" => prog = val,
                _ => {}
            }
        }
    }
    if tff + bff + prog > 0 {
        return Ok(tff + bff > prog);
    }

    // idet inconclusive → fall back to the container hint.
    Ok(matches!(field_order, "tt" | "bb" | "tb" | "bt"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ntsc_rate() {
        assert_eq!(parse_fraction("24000/1001"), Some((24000, 1001)));
        assert!((fraction_to_f64("24000/1001").unwrap() - 23.976).abs() < 0.001);
    }

    #[test]
    fn rejects_zero_denominator() {
        assert_eq!(parse_fraction("0/0"), None);
        assert_eq!(parse_fraction("garbage"), None);
    }
}
