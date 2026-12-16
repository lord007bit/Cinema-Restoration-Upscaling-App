// SPDX-FileCopyrightText: 2026 lord007bit
// SPDX-License-Identifier: GPL-3.0-or-later

//! `chunker.rs` — keyframe-aligned chunk planning (PLAN §4.6).
//!
//! Boundaries snap to keyframes so every chunk starts on an IDR and the
//! concat demuxer joins cleanly. Chunks are encoded straight from the master
//! with input `-ss/-t` (decoded, frame-accurate) — never via `-c copy`
//! pre-splitting (smelt PR #15 lesson: copy-splitting drops leading B-frames
//! on open-GOP streams).

/// Default target chunk length (PLAN §4.6): ~5 minutes.
pub const TARGET_CHUNK_S: f64 = 300.0;

/// One planned chunk on the master timeline: `[start_s, end_s)`.
#[derive(Debug, Clone, PartialEq)]
pub struct PlannedChunk {
    pub index: usize,
    pub start_s: f64,
    pub end_s: f64,
}

/// Microsecond-floor `-ss` argument for a keyframe timestamp (Gate 2 review
/// fix 3): formatting must never round a keyframe PTS *up* — an `-ss` value
/// even 1 µs above the keyframe makes accurate input-seek discard that
/// keyframe and the chunk would start on the NEXT frame (a missing frame at
/// the seam). Flooring to whole microseconds lands at or before the keyframe;
/// accurate seek then keeps exactly that keyframe as the first output frame,
/// so the seam can never duplicate or drop a frame, and can never snap back
/// to an earlier keyframe (all earlier frames are still discarded by `-ss`).
///
/// The f64→µs direction is deliberately always downward: a value printed as
/// exactly N µs may sit at N−ε in binary floating point; flooring then yields
/// N−1 µs, which is still safe (the keyframe at N µs remains ≥ `-ss` and is
/// kept). Rounding upward is the only dangerous direction and never happens.
pub fn ss_arg(pts_s: f64) -> String {
    let us = (pts_s * 1_000_000.0).floor() as i64;
    let us = us.max(0);
    format!("{}.{:06}", us / 1_000_000, us % 1_000_000)
}

/// Format a duration for `-t` (µs precision, truncated — never rounded up
/// past the boundary frame that belongs to the next chunk).
pub fn dur_arg(seconds: f64) -> String {
    let us = (seconds * 1_000_000.0).floor().max(0.0) as i64;
    format!("{}.{:06}", us / 1_000_000, us % 1_000_000)
}

/// PLAN §4.6 chunk plan generation:
///   1. `N = ceil(duration / target)` (e.g. 2.5 h / 300 s → 30 chunks);
///   2. chunk 0 starts at 0; interior boundary `i` = **smallest keyframe ≥
///      `i × target`** (snap forward onto a keyframe so the encoder starts
///      on an IDR and concat joins cleanly);
///   3. the last chunk ends at exactly `duration`.
///
/// Guards: a boundary must lie strictly after the previous one and strictly
/// before `duration`; when no qualifying keyframe exists (open-GOP scan gap,
/// sparse keyframes) the tail is absorbed into one trailing chunk instead of
/// producing an unalignable split — never fewer than one chunk, never an
/// overlap. Returns at least one chunk.
pub fn plan(keyframes: &[f64], duration_s: f64, target_s: f64) -> Vec<PlannedChunk> {
    let target_s = if target_s > 0.0 { target_s } else { TARGET_CHUNK_S };
    let duration_s = duration_s.max(0.0);

    // Keyframe list must start at (or contain) 0 for chunk 0; a missing 0
    // entry is injected — the first chunk always starts at the beginning.
    let mut kf: Vec<f64> = keyframes.to_vec();
    kf.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    kf.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    if kf.first().map(|k| *k > 1e-6).unwrap_or(true) {
        kf.insert(0, 0.0);
    }

    let n = ((duration_s / target_s).ceil() as usize).max(1);
    let mut chunks = Vec::new();
    let mut cursor = 0.0;
    let mut index = 0usize;

    for i in 1..n {
        let ideal = (i as f64) * target_s;
        // Smallest keyframe at or after the ideal mark…
        let boundary = kf
            .iter()
            .copied()
            .find(|k| *k >= ideal - 1e-9 && *k > cursor + 1e-6 && *k < duration_s - 1e-6);
        let Some(boundary) = boundary else {
            break; // no alignable keyframe — tail becomes the final chunk
        };
        chunks.push(PlannedChunk {
            index,
            start_s: cursor,
            end_s: boundary,
        });
        index += 1;
        cursor = boundary;
    }

    chunks.push(PlannedChunk {
        index,
        start_s: cursor,
        end_s: duration_s,
    });
    chunks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kfs(step: f64, count: usize) -> Vec<f64> {
        (0..count).map(|i| i as f64 * step).collect()
    }

    #[test]
    fn short_source_is_single_chunk() {
        let p = plan(&kfs(10.0, 4), 30.0, 300.0);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].start_s, 0.0);
        assert_eq!(p[0].end_s, 30.0);
    }

    #[test]
    fn two_chunks_at_keyframe_boundary() {
        // PLAN §4.6: N = ceil(30/20) = 2 → one interior boundary = smallest
        // keyframe ≥ 20 = 20.0 → [0,20) + [20,30).
        let p = plan(&kfs(10.0, 4), 30.0, 20.0);
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].start_s, 0.0);
        assert_eq!(p[0].end_s, 20.0);
        assert_eq!(p[1].start_s, 20.0);
        assert_eq!(p[1].end_s, 30.0);
    }

    #[test]
    fn boundaries_are_keyframes_and_cover_exactly() {
        let kf = kfs(7.0, 30); // 0..203
        let p = plan(&kf, 203.0, 30.0);
        assert!(p.len() > 3);
        // full coverage, no overlap
        assert_eq!(p[0].start_s, 0.0);
        for w in p.windows(2) {
            assert_eq!(w[0].end_s, w[1].start_s);
        }
        assert_eq!(p.last().unwrap().end_s, 203.0);
        // every interior boundary is a keyframe
        for c in &p[1..] {
            assert!(
                kf.iter().any(|k| (k - c.start_s).abs() < 1e-6),
                "start {} not a keyframe",
                c.start_s
            );
        }
    }

    #[test]
    fn no_interior_keyframes_falls_back_to_single_chunk() {
        // Only a keyframe at 0 (open-GOP style scan that found nothing else)
        let p = plan(&[0.0], 900.0, 300.0);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].end_s, 900.0);
    }

    #[test]
    fn progress_with_sparse_keyframes_beyond_target() {
        // Keyframes only at 0 and 500; target 300, duration 900.
        // No kf in (0,300] → take first past ideal = 500 → then tail 400 > 300
        // but no further interior kf → trailing chunk.
        let p = plan(&[0.0, 500.0], 900.0, 300.0);
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].end_s, 500.0);
        assert_eq!(p[1].start_s, 500.0);
        assert_eq!(p[1].end_s, 900.0);
    }

    #[test]
    fn ss_arg_floors_to_microseconds() {
        // The guarantee: the emitted string, parsed back as f64, NEVER
        // exceeds the keyframe PTS — `-ss` can land on the keyframe or a
        // hair before it, never after it (no backward snap to an earlier
        // keyframe, no skipped IDR at a chunk seam).
        for pts in [
            10.01, // exact keyframe PTS at GOP boundary (240 frames @24000/1001)
            20.02, // second boundary
            0.0,
            0.041708333333333336, // frame 1 — has a sub-µs fraction
            0.20854166666666666,   // half-frame
            5.0,
            29.987999999999995,    // last frame of a 30 s 23.976 clip
        ] {
            let s = ss_arg(pts);
            let back: f64 = s.parse().expect("ss_arg must emit a parseable number");
            assert!(
                back <= pts,
                "ss_arg({pts}) = {s} parses to {back} which EXCEEDS the keyframe PTS"
            );
        }
        // Fractional PTS floor down to the whole microsecond (never round up).
        assert_eq!(ss_arg(0.041708333333333336), "0.041708");
        assert_eq!(ss_arg(0.20854166666666666), "0.208541");
        assert_eq!(ss_arg(0.0), "0.000000");
        // Exact-µs keyframes round-trip onto themselves (10.01×1e6 is exactly
        // 10010000.0 in f64) — the seek hits that keyframe precisely.
        assert_eq!(ss_arg(10.01), "10.010000");
        assert_eq!(ss_arg(10.01).parse::<f64>().unwrap(), 10.01);
    }

    #[test]
    fn dur_arg_never_rounds_up() {
        assert_eq!(dur_arg(19.99), "19.990000");
        assert!(dur_arg(0.0417083333).parse::<f64>().unwrap() <= 0.0417083333);
    }
}
