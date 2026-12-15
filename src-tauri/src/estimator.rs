// SPDX-FileCopyrightText: 2026 lord007bit
// SPDX-License-Identifier: GPL-3.0-or-later

//! Capped-VBR size estimator + pre-flight disk guard (PLAN §4.5, §4.6).
//!
//! Gate 4 fold-in 5: the UI must show the **Hard Max Size Cap** beside the
//! estimate (capped VBR means the muxed output is bounded — CRF under a VBV
//! ceiling can never outrun `maxrate × duration + bufsize`), and starting a
//! job requires `DISK_PRE_FLIGHT_FACTOR × cap` free on the volume that will
//! hold the work + output files.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::encoder::Vbv;

/// Pre-flight factor: free space must cover `2.2 ×` the hard size cap —
/// peak temp is ~2× (chunk staging + output) with headroom (PLAN §4.6).
pub const DISK_PRE_FLIGHT_FACTOR: f64 = 2.2;
/// Container + packetization overhead allowance on top of media bytes.
pub const CONTAINER_OVERHEAD: f64 = 0.02;

/// Live size estimate for the current preset/tier/budget settings.
/// (PartialEq only — `duration_s` is f64, which is not Eq.)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SizeEstimate {
    pub duration_s: f64,
    pub audio_kbps: u64,
    /// Capped-VBR nominal video bitrate (CRF quality target under the VBV ceiling).
    pub typical_video_kbps: u64,
    /// VBV ceiling (`maxrate`) the encoder may never exceed.
    pub max_video_kbps: u64,
    /// Expected output size at the nominal rate (+2% container overhead).
    pub typical_bytes: u64,
    /// HARD upper bound on the muxed output: rate ≤ maxrate for the whole
    /// job plus one bufsize of instantaneous slack. The UI shows this beside
    /// the estimate — capped VBR makes it a promise, not a guess.
    pub max_cap_bytes: u64,
    /// True when the video bitrate came from a user disk budget instead of
    /// the tier nominal.
    pub from_budget: bool,
}

/// Honest capped-VBR estimate (PLAN §4.5): typical = nominal VBV rate;
/// hard cap = VBV ceiling math. Never reports an uncapped "CRF might be
/// anything" number as the size.
pub fn estimate_size(vbv: &Vbv, duration_s: f64, audio_bps: i64) -> SizeEstimate {
    let duration_s = duration_s.max(0.0);
    let audio_kbps = (audio_bps.max(0) as u64) / 1000;

    let typical_media_bytes =
        (vbv.video_kbps as f64) * 1000.0 / 8.0 * duration_s
            + (audio_kbps as f64) * 1000.0 / 8.0 * duration_s;
    // VBV ceiling: average ≤ maxrate across the job + one bufsize burst.
    let cap_media_bytes =
        ((vbv.maxrate_kbps as f64) * duration_s + vbv.bufsize_kbps as f64) * 1000.0 / 8.0
            + (audio_kbps as f64) * 1000.0 / 8.0 * duration_s;

    SizeEstimate {
        duration_s,
        audio_kbps,
        typical_video_kbps: vbv.video_kbps,
        max_video_kbps: vbv.maxrate_kbps,
        typical_bytes: (typical_media_bytes * (1.0 + CONTAINER_OVERHEAD)).round() as u64,
        max_cap_bytes: (cap_media_bytes * (1.0 + CONTAINER_OVERHEAD)).round() as u64,
        from_budget: vbv.from_budget,
    }
}

/// Result of the 2.2× pre-flight free-space check on the work/output volume.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskCheck {
    /// Existing directory the space was measured on (the path's nearest
    /// existing ancestor — the job writes there, so that's the volume).
    pub path: String,
    /// `DISK_PRE_FLIGHT_FACTOR × max_cap_bytes`.
    pub required_bytes: u64,
    pub free_bytes: u64,
    pub max_cap_bytes: u64,
    pub ok: bool,
}

/// Nearest existing ancestor of `p` (a not-yet-created output file resolves
/// to its closest existing directory → correct volume, any platform).
fn first_existing_ancestor(p: &Path) -> PathBuf {
    let mut cur = if p.is_dir() {
        p.to_path_buf()
    } else {
        p.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."))
    };
    while !cur.exists() {
        match cur.parent() {
            Some(par) if !par.as_os_str().is_empty() => cur = par.to_path_buf(),
            _ => break,
        }
    }
    cur
}

/// Gate 4 fold-in 5 pre-flight: `free ≥ 2.2 × hard cap` on the volume that
/// will hold work + output, else the job must not start.
pub fn check_disk_space(path: &Path, max_cap_bytes: u64) -> Result<DiskCheck, String> {
    let dir = first_existing_ancestor(path);
    let free_bytes = fs2::available_space(&dir)
        .map_err(|e| format!("free-space check failed on {}: {e}", dir.display()))?;
    let required_bytes = ((max_cap_bytes as f64) * DISK_PRE_FLIGHT_FACTOR).round() as u64;
    Ok(DiskCheck {
        path: dir.to_string_lossy().into_owned(),
        required_bytes,
        free_bytes,
        max_cap_bytes,
        ok: free_bytes >= required_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vbv() -> Vbv {
        crate::encoder::compute_vbv(10_800.0, 192_000, None, crate::encoder::QualityTier::Balanced)
    }

    #[test]
    fn hard_cap_bounds_typical() {
        let e = estimate_size(&vbv(), 10_800.0, 192_000);
        // The promise of capped VBR: the hard cap is never below the
        // expected size (the bufsize burst term pushes it above typical),
        // and the ceiling never sits below the nominal rate.
        assert!(e.max_cap_bytes > e.typical_bytes, "cap {} must exceed typical {}", e.max_cap_bytes, e.typical_bytes);
        assert!(e.typical_video_kbps > 0 && e.max_video_kbps >= e.typical_video_kbps);
        assert!(!e.from_budget);
    }

    #[test]
    fn hard_cap_matches_vbv_ceiling_math() {
        let v = vbv();
        let e = estimate_size(&v, 10_800.0, 192_000);
        let expected = ((v.maxrate_kbps as f64) * 10_800.0 + v.bufsize_kbps as f64) * 1000.0 / 8.0
            + 192_000.0 / 8.0 * 10_800.0;
        let expected = (expected * (1.0 + CONTAINER_OVERHEAD)).round() as u64;
        assert_eq!(e.max_cap_bytes, expected);
    }

    #[test]
    fn budget_mode_hard_cap_within_budget() {
        let v = crate::encoder::compute_vbv(10_800.0, 192_000, Some(8.0), crate::encoder::QualityTier::Balanced);
        let e = estimate_size(&v, 10_800.0, 192_000);
        assert!(e.from_budget);
        // Gate 5 fold-in 1: in budget mode the Hard Max Size Cap must be
        // ≤ the user's budget (audio + container overhead + VBV buffer
        // slack subtracted before deriving the rate), and still land in a
        // useful range — not a token under-run.
        assert!(
            e.max_cap_bytes <= 8_000_000_000,
            "cap {} must be ≤ 8 GB budget",
            e.max_cap_bytes
        );
        assert!(
            e.max_cap_bytes >= 6_000_000_000,
            "cap {} should use most of the 8 GB budget",
            e.max_cap_bytes
        );
        assert!(e.typical_bytes < e.max_cap_bytes);
    }

    #[test]
    fn zero_duration_is_finite() {
        let e = estimate_size(&vbv(), 0.0, 192_000);
        assert_eq!(e.typical_bytes, 0);
        // No duration → only the one-burst bufsize of video slack remains.
        assert!(e.max_cap_bytes > 0);
        let z = estimate_size(&vbv(), -5.0, 0);
        assert_eq!(z.typical_bytes, 0);
        assert_eq!(z.audio_kbps, 0);
    }

    #[test]
    fn preflight_factor_is_2_2() {
        assert!((DISK_PRE_FLIGHT_FACTOR - 2.2).abs() < f64::EPSILON);
        let cap = 1_000_000u64;
        let dir = std::env::temp_dir();
        let check = check_disk_space(&dir, cap).expect("temp dir is measurable");
        assert_eq!(check.required_bytes, 2_200_000);
        assert_eq!(check.max_cap_bytes, cap);
        assert!(Path::new(&check.path).exists(), "measured path must exist");
        assert_eq!(check.ok, check.free_bytes >= check.required_bytes);
        assert!(check.free_bytes > 0);
    }

    #[test]
    fn nonexistent_output_resolves_to_existing_ancestor() {
        let mut p = std::env::temp_dir();
        p.push("filmsutra-no-such-dir-xyz");
        p.push("sub");
        p.push("output.mp4");
        let check = check_disk_space(&p, 1).expect("ancestor fallback");
        assert!(Path::new(&check.path).exists());
        // The ancestor is at or above the requested path's root — never "".
        assert!(!check.path.is_empty());
    }
}
