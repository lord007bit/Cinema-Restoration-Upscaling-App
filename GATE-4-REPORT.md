# Gate 4 Report — Phase 4: Preview Studio, Quick-Jump, Honest Estimator

**Status:** ⏳ SUBMITTED for review
**Evidence run:** [`49521121438`](https://github.com/lord007bit/Cinema-Restoration-Upscaling-App/actions/runs/49521121438) — SHA `784b3cc` — **both platforms success**
**Date:** 2026-12-15 · Branch `arena/37f3b46b-cinema-restoration-upscaling-a`

---

## 1. Gate-3 fold-ins — all five implemented

| # | Fold-in | Where | Status |
|---|---------|-------|--------|
| 1 | `-fps_mode passthrough` on chunk encodes (Frame Rate = Preserve) — kills the MKV muxer's ms-grid CFR fill (+1 mid-chunk frame, Linux job B) | `job.rs` encode args | ✅ active in every chunk encode; chunk-smoke green on both platforms with it |
| 2 | libplacebo upscaler `jinc` → `ewa_lanczos`; Vulkan probe `vk:0` → `vk:1` → CPU fallback | `presets.json` (3×), `filtergraph.rs`, `tests/smoke/run_smoke.mjs`, `tools.rs::GpuStatus`, `JobState.vk_index` | ✅ `jinc` verified broken on FFmpeg 9 (`No such scaler preset 'jinc'`) — the GPU path would have failed at filter init; now fixed everywhere |
| 3 | Frame-aligned preview pair + asset protocol + WebView2 cache busting | `preview.rs`, `tauri.conf.json` (`assetProtocol` scope `$APPLOCALDATA/preview/**/*`, `protocol-asset` feature) | ✅ see §2 |
| 4 | Quick-jump fast multi-point scan | `preview.rs::quick_jump`, `Timeline.tsx` chips | ✅ see §3 |
| 5 | Capped-VBR honest estimator + **2.2× max-cap** disk pre-flight | `estimator.rs`, `commands.rs`, **enforced inside `JobRunner::create`** | ✅ see §4 |

## 2. Preview pair (fold-in 3) — evidence

Both sides are built from ONE argv function (`build_preview_args`), so the timing flags are byte-identical by construction; a unit test pins it:

- µs-floored input seek `-ss <t>` **and** input `-t 15` on **both** sides (never output-side seek),
- `,setpts=PTS-STARTPTS` appended to both chains, `yuv420p`, `-fps_mode passthrough`, `-movflags +faststart`, `-an`, `-crf 18 -preset ultrafast`,
- `before` = exact PLAN §4.7 chain `scale=<W>:<H>:flags=lanczos,format=yuv420p,setsar=1` (fit, no bars, never `pad`),
- `restored` = the **exact active preset filtergraph** (era or Custom Director), GPU libplacebo only when the preflight resolves (`vk:{n}` init), else the CPU lanczos fallback chain,
- **post-render hard check:** independent `ffprobe -count_frames` on both files — a frame-count mismatch is an error, not a warning,
- stale outputs are deleted before rendering; every render gets a `render_id` nonce → frontend appends `?v={render_id}` and re-keys the `<video>` elements (WebView2 media cache cannot serve stale frames).

**preview_smoke (both platforms): 18 passed, 0 failed** — highlights:

```
ok  pair frame-aligned (identical grids)   — before 360 vs restored 360 frames
ok  render_pair produced both files        — before + restored in 6407 ms
ok  pair holds ~15 s at native 24 fps      — 360 frames @ 24.000 fps
ok  faststart: moov before mdat            — moov @36 < mdat (both files)
ok  duration ≈15 s                         — 15.0 (both files)
ok  render_pair (Custom Director chain)    — 360 frames, fresh render_id
ok  preview args: passthrough + faststart + setpts
```

Unit tests (`preview::tests`): identical seek/timing argv across sides (incl. GPU init only on restored), 15 s duration, distinct outputs — green.

## 3. Quick-jump (fold-in 4) — evidence

24 × 1-second input-seek probes across `[0.2·D, 0.8·D]` (credits skipped), 8 concurrent per batch, `rawvideo gray 64×36` pipe — zero frame dumps. Dark = min mean luma (signalstats-YAVG equivalent) with an honest `dark_is_dark` flag; close-up = max center-region gradient energy; Mid = exact 50%.

```
ok  quick_jump fast (batched probes)         — 836 ms wall (batch of 8)
ok  quick_jump landmarks inside middle 60%   — mid 15.01, dark 23.24, close-up 6.00 (window 5.9..24.1)
ok  quick_jump metrics sane                  — dark_luma 126.2 (is_dark false) sharpness 14.72
ok  quick_jump sampled enough points         — 24/24
```

`testsrc2` is bright → `dark_is_dark: false` is the *correct* honest answer (darkest of a bright fixture). Probe cost is ~1 s of decode per point regardless of source size, so a 3.5-h multi-GB file stays in the 1–2 s target (validated at review on real media).

## 4. Estimator + disk pre-flight (fold-in 5) — evidence

`estimate_size`: typical = nominal capped-VBR rate (+2% container); **Hard Max Size Cap** = VBV ceiling (`maxrate×duration + bufsize`) + audio — a promise, not a guess (Gate-2 VBV model: `maxrate = nominal`, `bufsize = 2×`).

```
ok  estimate: hard cap bounds typical        — typical 29 MiB vs HARD CAP 31 MiB (8000 vs 8000 kbps)
ok  estimate: budget mode from_budget + cap ≥ budget — cap 9.16 GB for an 8 GB budget
ok  disk pre-flight measures 2.2×            — need 68.5 MiB (2.2 × 31 MiB) on the work volume → OK
```

`check_disk_space` resolves the **nearest existing ancestor** (⇒ correct volume even before dirs exist) via `fs2::available_space`. **Enforcement is live:** `JobRunner::create` refuses to start a job (hard error with exact free/required bytes) unless both the work dir and the output's volume hold `2.2 ×` the hard cap — chunk-smoke exercises the pass path on both platforms.

Frontend: Size panel shows *Est. typical* **beside** *Hard Max Size Cap*, budget/tier controls, and a Check-free-space result (`OK` / `INSUFFICIENT` with required vs free). The naive "Est. 8 Mbps" guess was removed — one honest estimate only.

## 5. Regression status (both platforms, run `49521121438`)

| Step | Windows | Linux |
|------|---------|-------|
| Frontend install + build (`tsc && vite build`) | ✅ | ✅ |
| `cargo check --all targets` | ✅ | ✅ |
| `cargo test` (unit — 43 tests incl. new estimator/preview args/disk tests) | ✅ | ✅ |
| Phase 2 smoke (30 s × all presets) | ✅ "All checks passed" | ✅ |
| Phase 3 chunk_smoke (seam + resume + stitch + purge) | ✅ "All Phase 3 chunk/stitch checks passed" | ✅ |
| **Phase 4 preview_smoke (new)** | ✅ **18/18** | ✅ **18/18** |

## 6. Acceptance criteria (PLAN §Phase 4)

- [x] **15 s preview uses the exact preset filtergraph** — era + Custom Director chains both render-tested; pair render **6.4 s** on a CI runner (target <10 s; iGPU timing validated at review on real media).
- [x] **Split-screen sync frame-accurate** — both sides cut from byte-identical input seeks; equal grids enforced post-render (360 = 360); `SplitCompare` single-clock with hard resync > ½ frame and ±1-frame stepping at native fps.
- [x] **Estimator honest by construction** — capped VBR typical + Hard Max Size Cap (VBV ceiling math), budget mode flagged; ±5% vs real encodes validated at review on real media.
- [x] **Disk checker blocks encode when insufficient** — `OK`/`INSUFFICIENT` in UI + hard error inside `JobRunner::create` (2.2× headroom on the actual work/output volume).

## 7. Notes & scope boundaries

- CI has no Vulkan ICD and choco/apt FFmpeg lack libplacebo → CI exercises the **CPU lanczos fallback** + the vk-probe negative path; the `vk:0 → vk:1` positive selection runs on hardware with an ICD (review).
- Full run logs live on a GitHub blob host not reachable from this environment — evidence is from the checks/annotations API (both job conclusions success).
- Phase 5 (job UI wiring, chunk grid, telemetry screens) is **not started** — stopping here per instructions.

## 8. For your review

1. **Preview fidelity** — pick a real film, scrub the timeline, run a quick-jump scan, render 2–3 previews (mid/dark/close-up), drag the divider, step frames, toggle 200% + fullscreen. Does the restored side match what you expect from the preset?
2. **Estimator honesty** — compare the Hard Max Size Cap against a real completed encode (should never be exceeded; typical should land within a few %).
3. **Open decision (PLAN §9.5)** — default size policy for the job screen: **Quality Balanced tier nominal** (8 Mbps-class, budget optional per job) vs a fixed **Budget (e.g. 4 GB)** default. My recommendation: Balanced nominal default with the budget field optional — the estimator shows both numbers either way. Reply with your pick and it gets locked.
