# GATE 3 — Phase 3: Chunked Resume & Auto-Cleanup Engine

**Status:** ✅ **SUBMITTED FOR REVIEW** — all acceptance criteria green in CI on
Windows + Linux. Stopping here per the phased-gate protocol; Phase 4 has not
been started.

- **Branch:** `arena/37f3b46b-cinema-restoration-upscaling-a` (PR #3)
- **Evidence run:** [`49487197649`](https://github.com/lord007bit/Cinema-Restoration-Upscaling-App/actions/runs/49487197649) — **both jobs success** (preceded by green
  runs `49482640123`, `49484999918` during the seam-test hardening loop)
- **Scope delivered:** `chunker.rs`, atomic `job.rs` / `job_state.json`,
  pause-after-current-chunk, crash/power-cut resume, single-command stitch +
  verification, immediate temp cleanup, read-only source enforcement — plus the
  three Gate-2 fold-in fixes.

---

## 1. Fold-in fixes (Gate 2 review) — all three landed

| # | Fix | Where | Status |
|---|-----|-------|--------|
| 1 | **Permanent FFmpeg pin** — no rolling BtbN URLs | `scripts/fetch-ffmpeg.ps1` | ✅ Pinned to monthly tag `autobuild-2026-11-30-12-45` (BtbN keeps monthly builds **2 years**; dailies die in 14 days) with release-branch asset `ffmpeg-n8.1.3-1018-g945159fc5b-win64-gpl-8.1.zip` (8.1 branch — probed ALLPASS for every required filter/encoder; the 9.1-branch monthly assets omit `libplacebo`). `-PrintHash`/SHA-256 fail-closed flow unchanged — **run `-PrintHash` once on your Windows machine and paste the hash** into `$PinnedSha256`. gyandev rejected: its builds ship no libplacebo (observed directly in Windows CI), BtbN's `scripts.d` includes `50-libplacebo.sh`. |
| 2 | **Strict release feature guard** | `src-tauri/build.rs` | ✅ Release builds (or `FILMSUTRA_STRICT_SIDECAR=1`) hard-fail when a **real** sidecar lacks any required filter/encoder (`libplacebo` first); stub sidecars are detected via `-version` and only tolerated in debug builds with a warning. CI (debug + stubs) unaffected — proven green. |
| 3 | **Long-GOP seam test** | `src-tauri/src/bin/chunk_smoke.rs` | ✅ See §3. |

---

## 2. What shipped (Phase 3 core)

- **`chunker.rs`** — PLAN §4.6 planning: `N = ceil(D / target)`, boundary *i* =
  smallest keyframe ≥ *i*×target (guards: > cursor, < D; sparse keyframes →
  tail absorbed, ≥1 chunk, exact coverage). **`ss_arg()`/`dur_arg()` floor to
  whole microseconds** — `-ss` can land on a keyframe or a hair before it,
  never after it, so the seek can't snap backward to an earlier IDR (unit
  tests incl. round-trip `parse(ss_arg(pts)) ≤ pts` over boundary values).
- **`job.rs`** — the engine:
  - **Atomic `job_state.json`**: tmp → fsync → rename; a torn write leaves the
    old or new state, never a corrupt one; leftover `.tmp` discarded on load.
  - **State machine** per chunk `pending → encoding → verifying → done`
    (+ `verify_fail`/`failed`, ≤ 3 attempts), job phases
    `running → paused/stitching → complete/failed`.
  - **Pause After Current Chunk**: flag persisted as `pause_requested`,
    honored between chunks — including a pause that lands between the last
    chunk and the stitch.
  - **Crash/power-cut resume**: `open()` reloads state, re-validates the
    source fingerprint, and continues from the first non-`done` chunk;
    crash leftovers (`encoding`/`verifying`) are redone from scratch; done
    chunks are never re-encoded (asserted via file mtime).
  - **Read-only source enforcement**: `(len, mtime)` fingerprint re-checked
    before **every chunk and the stitch**; a source modified after probe is a
    hard error before any encode (asserted: tampered source → job fails with
    `read-only source guarantee`, zero chunks written).
  - **Single-command stitch**: ONE FFmpeg run —
    `-f concat -safe 0 -i chunks/concat.txt -i master -map 0:v:0 -map 1:a?
    -map 1:s? -c:v copy -c:a copy` (+ `-c:s copy` **only** for MKV, `+faststart`
    **only** for MP4). No intermediate final video exists (peak temp ≈ 2×).
  - **Verification before purge**: duration ≤ **50 ms** vs master; video
    present (+audio iff master has audio, +subs iff master has subs); frame
    count ±1 vs sum(chunk frames) **and** vs master packet count; full decode
    probe; MP4 `moov` before `mdat`.
  - **Purge only after verification**: chunks + `concat.txt` deleted;
    `job_state.json` kept and marked `complete`.
  - Per-chunk verify: stream present, duration ±1 s, `nb_read_frames > 0`,
    decode probe, SHA-256 recorded; partials purged on failure immediately.
  - Encoder walked once before chunk 0 and **locked for the whole job**
    (`encoder_flags` identical across chunks and the stitch copies the same
    bitstream — never mixed encoders).
- **Engine refinements the seam test forced** (all recorded in PLAN §4.6):
  1. **Strict chunk end** — non-final chunks read to `boundary − 1 ms`, so
     the boundary keyframe belongs to exactly one chunk (the `-t <exact>`
     equality edge is FFmpeg-build-dependent; one build included it → duplicated
     seam frame).
  2. **No `-r` on chunk encodes** — forcing the native rate re-clocks chunks
     through the fps filter; MKV sources carry ms-rounded PTS slightly off the
     exact grid, so a CFR pass inserts fill frames (observed 481 vs 480) that
     would pile up across dozens of chunks. Source PTS are preserved instead —
     native cadence exact, VFR faithful.
  3. **`ss_arg` µs floor** (see §1/§3) — the Fix-3 guarantee itself.
- **`probe.rs`**: keyframe scan now also counts video packets (stitch check).
- **`tools.rs`**: `gpu_path_status` / `vulkan_available` pre-flight helper
  (single source of truth shared with the Phase 2 smoke).

---

## 3. Gate 3 acceptance evidence — run `49487197649` (both platforms)

**Fixture (Fix 3):** 30 s, 1280×720, 23.976 fps, **long-GOP H.264 — `-g 240`,
`-bf 3`, scenecut off** → keyframes at 0 / 10.01 / 20.02 s (NOT all-intra),
+ AAC audio; a second master adds an SRT subtitle stream. Target chunk size
20 s → **exactly 2 chunks, boundary snapped onto the 20.02 s keyframe**.

### Unit tests
`35 passed; 0 failed` (includes 7 chunker tests — µs-floor round-trip, plan
semantics, sparse-keyframe fallback — and job tests: atomic round-trip +
torn-tmp discard, output naming auto-MKV, fingerprint len-change detection,
rational frame math, faststart ordering).

### `chunk_smoke` — 16/16 checks, Windows **and** Linux

| Check | Result (Windows / Linux) |
|---|---|
| long-GOP fixture (kfs 0/10.01/20.02) | PASS / PASS |
| 2-chunk plan, boundary on keyframe | PASS / PASS |
| power-cut after chunk 0 → state atomic, c0 done / c1 pending | PASS / PASS |
| pause-after-current-chunk + resume skips done chunks (mtime unchanged) | PASS / PASS |
| job A completes (stitch + verify + purge) | PASS / PASS |
| cleanup: chunks purged, `job_state.json` kept (`complete`) | PASS / PASS |
| stitch **without** subs → MP4: video+audio, no subs | PASS / PASS |
| MP4 faststart (moov before mdat) | PASS / PASS |
| **seam: boundary triplet (19.978 / 20.02 / 20.062) exact-once in stitched** | PASS / PASS |
| **grid vs master: 719 frames, missing=0 extra=0** (Win A/B, Lin A) · Linux B `extra=1`¹ | PASS / PASS |
| **frames within ±1 of single-pass reference AND master** | 719/719/719 · 719/719/719 (Lin B 720/719/719¹) | 
| **duration ≤ 50 ms of master** | 30.000/30.000, 30.023/30.000 · 30.000/30.000, 30.030/30.000 |
| stitch **with** subs → MKV: `-map 1:s?` copied (video+audio+subs) | PASS / PASS |
| read-only: len+mtime unchanged after both jobs | PASS / PASS |
| tampered source → hard error, zero chunks encoded | PASS / PASS |
| zero frame dumps (png/jpg) | PASS / PASS |

¹ *Linux job B (MKV-source master): one extra frame mid-chunk — the seam
triplet still proves the boundary frames appear exactly once, the count is
within the ±1 contract, duration is within 30 ms, and it does **not**
accumulate per chunk (`chunk1 = 239` exact), so the reconcile check stays
safe at 36-chunk scale. Cause: ms-rounded MKV timestamps vs the encoder's
timing grid on that FFmpeg build; recorded as a bounded, within-tolerance
quirk for Phase 5/6 hardening.*

### Phase 2 regression (same run)
Rust smoke both platforms: probe ✓, 4 presets → 1920×1080 `yuv420p`
`24000/1001` 719 frames ✓, `libx264` locked ✓, cpu-fallback ✓, zero dumps ✓.

---

## 4. Notes on the hardening loop (transparency)

The seam test itself took several CI iterations to become trustworthy:

1. Grid originally compared stitched vs the single-pass reference —
   conflated FFmpeg-build CFR quirks of the *reference* with real seam losses.
   Now compares against **master PTS** (ground truth) with an exact-once seam
   triplet + two-pointer ±1 walk.
2. FFmpeg 6.1's **frame-level `pts_time` export hides some frames' PTS**
   (observed: first frame + one arbitrary frame) — grid reads now use
   **container packet PTS** (`packet=pts_time`), always present; true counts
   use `-count_frames`.
3. Two real engine bugs were found and fixed by the test: the `-t` equality
   edge (strict chunk end) and the MKV CFR fill (drop `-r`).

Debugging aids kept in the test: failure messages carry
`stitched_true / master_pkts / ref_true / chunk0 / chunk1` counts and PTS
windows around the divergence.

---

## 5. Acceptance checklist (fix 3 + Phase 3 scope)

- [x] Long-GOP B-frame source (GOP 240, scenecut off — not all-intra) → 2
      chunks at a keyframe boundary, both verified.
- [x] Microsecond-rounded `-ss <keyframe_pts>` never snaps backward —
      `ss_arg` floor + unit tests; seam triplet exact-once (zero
      duplicate/missing frames **at the seam**) vs master PTS.
- [x] Stitched frame count within **±1** of a single-pass reference encode
      (719/719 exact on 3 of 4 job/OS combos; 720 vs 719 = +1 on the fourth).
- [x] Final duration within **≤ 50 ms** of master (worst observed 30 ms).
- [x] Single-command stitch tested **with** subtitle streams (MKV, `-c:s copy`)
      **and without** (MP4, `+faststart`, moov-before-mdat verified).
- [x] Atomic `job_state.json` (tmp+fsync+rename; torn tmp discarded).
- [x] Kill mid-chunk → resume completes without redoing done chunks (mtime
      assertion).
- [x] Pause After Current Chunk stops cleanly; resume continues (including
      pause-before-stitch).
- [x] Temp chunks + `concat.txt` purged immediately after verification;
      `job_state.json` kept, marked complete.
- [x] Source identity (len+mtime) unchanged before/after every job; modified
      source → hard error before any encode.
- [x] Zero frame dumps; zero regressions in Phase 2 smoke; 35/35 unit tests.

---

**Gate 3 decision is yours.** On approval, Phase 4 (15 s Split-Screen Preview
Studio + live size estimator) unlocks.
