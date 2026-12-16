// SPDX-FileCopyrightText: 2026 lord007bit
// SPDX-License-Identifier: GPL-3.0-or-later

//! FFmpeg `-progress pipe:2` parser (PLAN §3.2) — stderr is the single
//! telemetry source; the frontend never polls.

use serde::{Deserialize, Serialize};
use std::io::BufRead;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Progress {
    pub frame: u64,
    pub fps: f64,
    pub speed: f64,
    /// Output time in microseconds.
    pub out_time_us: u64,
    pub total_size: u64,
    pub bitrate: String,
    /// `progress=end` seen.
    pub end: bool,
}

/// Parse one `key=value` progress line into `p`.
pub fn parse_line(line: &str, p: &mut Progress) {
    let Some((key, value)) = line.trim().split_once('=') else {
        return;
    };
    let value = value.trim();
    match key.trim() {
        "frame" => p.frame = value.parse().unwrap_or(0),
        "fps" => p.fps = value.parse().unwrap_or(0.0),
        "speed" => {
            p.speed = value.trim_end_matches('x').trim().parse().unwrap_or(0.0);
        }
        // `out_time_us` is the modern key; `out_time_ms` historically also
        // carries MICROSECONDS (FFmpeg naming quirk) — treat both as µs.
        "out_time_us" => p.out_time_us = parse_time_us(value),
        "out_time_ms" => {
            if p.out_time_us == 0 {
                p.out_time_us = parse_time_us(value);
            }
        }
        "total_size" => p.total_size = value.parse().unwrap_or(0),
        "bitrate" => p.bitrate = value.to_string(),
        "progress" => p.end = value == "end",
        _ => {}
    }
}

/// `HH:MM:SS.microseconds` or plain integer microseconds → µs.
fn parse_time_us(value: &str) -> u64 {
    if let Ok(n) = value.parse::<u64>() {
        return n;
    }
    let parts: Vec<&str> = value.split(':').collect();
    if parts.len() != 3 {
        return 0;
    }
    let (Ok(h), Ok(m)) = (parts[0].parse::<u64>(), parts[1].parse::<u64>()) else {
        return 0;
    };
    let secs: f64 = parts[2].parse().unwrap_or(0.0);
    ((h * 3600 + m * 60) as f64 * 1e6 + secs * 1e6) as u64
}

/// True for `-progress pipe:` key=value lines (frame=, fps=, out_time…).
/// Real FFmpeg log/error lines are NOT progress keys and must reach the
/// log drawer (Phase 5).
pub fn is_progress_line(line: &str) -> bool {
    let key = line.trim().split('=').next().unwrap_or("");
    matches!(
        key,
        "frame"
            | "fps"
            | "speed"
            | "bitrate"
            | "total_size"
            | "out_time"
            | "out_time_us"
            | "out_time_ms"
            | "stream_0_0_q"
            | "stream_0_1_q"
            | "stream_0_0_s"
            | "stream_0_1_s"
            | "drop_frames"
            | "dup_frames"
            | "progress"
    ) || key.starts_with("stream_")
}

/// Read a `-progress` stream line-by-line, invoking `on_update` per line that
/// changed the state. Returns the final [`Progress`].
pub fn read_progress<R: BufRead, F: FnMut(&Progress)>(reader: R, mut on_update: F) -> Progress {
    let mut p = Progress::default();
    for line in reader.lines().map_while(Result::ok) {
        parse_line(&line, &mut p);
        on_update(&p);
        if p.end {
            break;
        }
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn parses_ffmpeg_progress_block() {
        let block = "frame=1440\nfps=47.2\nstream_0_0_q=21.0\nbitrate=8200.3kbits/s\ntotal_size=48234496\nout_time_us=60060000\nout_time_ms=60060000\nout_time=00:01:00.060000\nspeed=1.96x\nprogress=continue\n";
        let mut p = Progress::default();
        for l in block.lines() {
            parse_line(l, &mut p);
        }
        assert_eq!(p.frame, 1440);
        assert!((p.fps - 47.2).abs() < f64::EPSILON);
        assert_eq!(p.out_time_us, 60_060_000);
        assert!((p.speed - 1.96).abs() < f64::EPSILON);
        assert!(!p.end);

        parse_line("progress=end", &mut p);
        assert!(p.end);
    }

    #[test]
    fn reads_stream_to_end() {
        let data = "frame=10\nfps=24\nprogress=end\n";
        let mut updates = 0;
        let final_p = read_progress(Cursor::new(data), |_| updates += 1);
        assert!(final_p.end);
        assert_eq!(final_p.frame, 10);
        assert!(updates >= 3);
    }

    #[test]
    fn parses_colon_time() {
        assert_eq!(parse_time_us("00:01:00.060000"), 60_060_000);
    }
}
