# Gate 2 Report — Phase 2: Core Pipeline

**Status: READY FOR REVIEW — stopping here per the phased-gates instruction.**
Branch: `arena/37f3b46b-cinema-restoration-upscaling-a` · PR: see link in the review thread
Scope: Phase 2 ONLY (Tauri v2 scaffold + Rust/FFmpeg core pipeline + CI). Phase 3 (chunked resume) not started.

> Note: PR #2 (Gate 1 content: PLAN fixes + Phase 1 mockups) was merged to `main` as `55f9724`
> during this session. The Phase 2 work in this report is **not** in `main` yet — it rides on the
> PR opened from this branch (44 files, +9 415 lines over `main`).

---

## 1. What was delivered

| Area | Contents |
|---|---|
| Tauri v2 scaffold | `src-tauri/` config, capabilities (`shell:allow-execute` sidecar scope), NSIS-ready bundle, icons (RGBA-forced) |
| Rust core (8 modules + CLI) | `probe.rs` (ffprobe inventory/keyframes/idet), `filtergraph.rs` (§4.4 fit math, preset chains, Director Mode), `encoder.rs` (chain walk + lock, capped-VBR `compute_vbv`), `tools.rs` (resolution + sidecar), `telemetry.rs`, `priority.rs`, `commands.rs`, `bin/smoke.rs` |
| Assets | `presets.json` (3 era presets + custom_director), 5 GLSL shaders + licenses (FSRCNNX-16/8, ArtCNN, RAVU-Lite…), `fetch-ffmpeg.ps1` (pinned BtbN `autobuild-2026-12-13-12-49`) |
| Frontend shell | React 19 + TS + Vite Concept A tokens/layout; `npm run build` clean |
| CI | `.github/workflows/ci.yml` — Windows + Linux jobs: stub sidecars → npm build → cargo check → cargo test → live smoke; compact error/notice annotations (sandbox cannot read run logs) |
| Smokes | Rust `cargo run --bin smoke` (CI, both OSes) + JS `npm run smoke` (16 checks, local) |

---

## 2. Evidence — CI fully green

**Run [`49382466186`](https://github.com/lord007bit/Cinema-Restoration-Upscaling-App/actions/runs/49382466186): `conclusion=success`**

| Job | Steps |
|---|---|
| Windows (compile + unit + smoke) | ✓ cargo check · ✓ cargo test · ✓ FFmpeg · ✓ smoke |
| Linux (compile + unit + smoke) | ✓ cargo check · ✓ cargo test · ✓ FFmpeg · ✓ smoke |

### Rust smoke summary — verbatim (both platforms, run `49382466186`)

```
fixture: …/tests/fixtures/smoke_source_23976.mp4
probe   : 1280x720 sar=1:1 fps=23.976 interlaced=false keyframes=15
libplacebo: present | vulkan pre-flight: FAIL → CPU lanczos fallback (PLAN §7 row 13)   [Linux]
libplacebo: absent  | vulkan pre-flight: FAIL → CPU lanczos fallback (PLAN §7 row 13)   [Windows/choco]
encode classic_70s_80s   ... PASS 1920x1080 "yuv420p" fps=24000/1001 frames=719
encode vcd_90s_early_dvd ... PASS 1920x1080 "yuv420p" fps=24000/1001 frames=719
encode dvd_2000s_early_hd ... PASS 1920x1080 "yuv420p" fps=24000/1001 frames=719
encode custom_director   ... PASS 1920x1080 "yuv420p" fps=24000/1001 frames=719
[PASS] encoder selection (locked) — libx264
[PASS] probe reads fixture — 30.0s 1280x720
[PASS] libplacebo present OR cpu fallback — cpu-fallback
[PASS] output spec ×4 — 1920x1080 yuv420p 719 frames
[PASS] zero frame dumps (no png/jpg) — clean
```

### Local JS smoke (`FILMSUTRA_FFMPEG=<FFmpeg 9.0.2> npm run smoke`) — **16/16 PASS**

- Scale suite: 640×480→1440×1080, anamorphic 720×480 SAR 8:9→1440×1080, 1920×804→1920×804,
  **720×360→1920×960**, 1440×1080 SAR 4:3→1920×1080 (no `pad=1920:1080` anywhere)
- Encoder chain walk: `h264_nvenc/qsv/amf FAIL → libx264 locked` + forced-failure walk lands on libx264
- Probe: 30.0 s, 1280×720, 24000/1001, 15 keyframes; Vulkan pre-flight FAIL → documented CPU fallback
- All 4 presets → 1920×1080 yuv420p 24000/1001 frames=720; zero frame dumps

---

## 3. Gate 2 acceptance checklist

| # | Criterion | Result |
|---|---|---|
| 1 | App launches + probes file + shows stream inventory | ⚠️ **Needs your Windows machine.** Probe/stream-inventory logic is proven end-to-end by both smokes (`probe reads fixture`, `ProbeResult` with streams/audio/subtitles/keyframes), but the Tauri GUI itself cannot be launched headlessly here. |
| 2 | 30 s clip encodes through all 3 Era Presets + Custom → 1920×1080 yuv420p, native fps preserved | ✅ **Proven on Windows AND Linux CI** (table above: 4/4 presets, `fps=24000/1001` = source native cadence, frames 719/720, `yuv420p`). |
| 3 | HW fallback chain verified (forced-failure → libx264) | ✅ Encoder forced-failure walk → locked `libx264` (local JS smoke). ✅ Vulkan fallback: pre-flight FAIL → CPU lanczos on both runners. ⚠️ The **success** path of NVENC/QSV/AMF and Vulkan/libplacebo needs a real GPU — verify on your Windows machine with the pinned BtbN sidecar (it ships libplacebo; choco's build does not). |
| 4 | Zero frame dumps | ✅ `zero frame dumps — clean` on both runners + local. |

---

## 4. Bugs found & fixed during CI bring-up (all committed)

`eddf28e` build.rs missing `;` · `ba2850b` tauri-build externalBin existence (CI stubs) ·
`1a1eee5` icon PNG must be RGBA (Unix tauri-codegen) · `117b4bd` `Check.detail` String ·
`5bb9c2a` VBV worked example corrected **2796/2552 → 2863.31/2618** (PLAN §4.5 + unit test) ·
`7a44d3b` panic-payload annotations + Windows extensionless-shim `.exe` fallback ·
`c9298ed` **Linux runner had no ffmpeg** (stub was silently used → fixture never created) ·
`97152e6`/`de0450e` ffprobe ≤8.x writes integers as JSON *strings* → lenient deserializer ·
`0ea2584` **Vulkan pre-flight before GPU path** (headless runners died at `hwupload+libplacebo`
graph init) + `init_hw_device`/`filter_hw_device` added on GPU encodes (was missing vs PLAN fix 3)
+ absolute paths & `cwd=shaders` for bare shader names · `8374898` success-path log notices.

## 5. Known gaps (honest list)

1. **GUI launch + stream-inventory screen** — needs your Windows 11 machine (`npm install && npm run tauri dev`, after `scripts/fetch-ffmpeg.ps1`).
2. **GPU success path** (NVENC/QSV/AMF + Vulkan libplacebo) — runners are headless/GPU-less; fallbacks are proven, success path is not.
3. **`fetch-ffmpeg.ps1` SHA-256 pin is still the empty placeholder** — run `scripts/fetch-ffmpeg.ps1 -PrintHash` on Windows and paste the hash before Gate 3/packaging.
4. `npm run smoke` defaults to the ancient `@ffmpeg-installer` FFmpeg (no `cas`/`deblock`); use `FILMSUTRA_FFMPEG=` (as CI does) for the real check.

## 6. Regression guards (from the 6 mandatory fixes — never regress)

`pad=1920:1080` ✗ · `scale=1920:1080` in Before preview ✗ · `-minrate`/`nal-hrd=cbr` ✗ ·
`spp=quality=5` ✗ · `gradfun` after `noise` ✗ · unguarded `-map 1:s` ✗ · mixed encoders in
concat ✗ · 720×360→1920×960 locked ✓ · PTS=0 + `setpts=PTS-STARTPTS` ✓ ·
`format=yuv420p,hwupload … hwdownload,format=yuv420p` around libplacebo ✓.

---

**→ Gate 2: awaiting your review. On approval, Phase 3 (keyframe-aligned ~5-min chunks,
pause/resume, atomic `job_state.json`, lossless concat) starts.**
