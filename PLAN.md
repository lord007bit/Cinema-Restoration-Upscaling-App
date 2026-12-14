# PLAN.md — Windows 1080p Cinema Restoration & Upscaling App

> **Status:** PLAN ONLY — Zero application code has been written. This document is the sole deliverable for this turn.
> **Gate:** Phase 1 (UI mockups) will NOT begin until the user explicitly replies authorizing `PLAN.md`.
> **Platform:** Windows 11 desktop, 100% local / offline, zero Python / PyTorch / cloud dependencies.
> **Target:** Classic 1970s–2010s Indian + Hollywood movies (multi-GB, 2–3.5 h) → crisp, filmic 1080p native 24 fps (preserving 23.976 / 24 / 25 fps cadence) for 4K Smart TVs.

---

## Table of Contents

1. [Application Name Shortlist](#1-application-name-shortlist)
2. [Research & Reference Audit](#2-research--reference-audit)
3. [System Architecture & Tech Stack](#3-system-architecture--tech-stack)
4. [Exact Video Pipeline Blueprint](#4-exact-video-pipeline-blueprint)
5. [UI Concept Exploration Plan — Phase 1 (5–6 Mockups)](#5-ui-concept-exploration-plan--phase-1-56-mockups)
6. [Phased Development Roadmap (Phase 1 → Phase 6)](#6-phased-development-roadmap-phase-1--phase-6)
7. [Edge Cases & Risk Mitigation](#7-edge-cases--risk-mitigation)
8. [Non-Functional Requirements & Acceptance Summary](#8-non-functional-requirements--acceptance-summary)
9. [Open Decisions for User Approval](#9-open-decisions-for-user-approval)

---

## 1. Application Name Shortlist

The current repo name (`Cinema-Restoration-Upscaling-App`) is descriptive but not shippable. Recommended shortlist — all trademark-checkable, offline-friendly, and TV-remote friendly (short, pronounceable):

| # | Name | Vibe / Rationale | Tagline |
|---|------|------------------|---------|
| 1 | **ReelRevive** ⭐ *recommended* | "Reel" = film reel + "Revive" = restoration. Instantly communicates purpose. Easy to spell in English + Hindi transliteration. | *Classic cinema, reborn in 1080p.* |
| 2 | **CineForge** | Forge = craft + forge ahead. Strong, masculine, workshop feel. | *Forge old films into new masters.* |
| 3 | **LumiReel** | Lumière (cinema inventors) + Reel. Elegant, premium. | *Light, restored.* |
| 4 | **FilmSutra** | Sutra = thread/lineage; nods to Indian cinema heritage without cliché. Memorable. | *Threading classics into the future.* |
| 5 | **ProjectorRoom** | Evokes the projection booth — warm, nostalgic, Indian single-screen theatre culture. | *Your personal projection booth.* |
| 6 | **RestroReel** | Retro + Restore + Reel. Playful, instantly searchable. | *Old reels. New shine.* |
| 7 | **KinoKraft** | Kino (cinema in German/Russian) + Kraft (craft/power). Minimal, designer-grade. | *Crafted cinema.* |
| 8 | **Anamorphic** | Technical + poetic. Signals aspect-ratio respect. Risk: too jargon-y for mass market. | *Every frame, true to shape.* |
| 9 | **24p Studio** | Technical promise (native 24p). Clear for cinephiles. Risk: limits to 24p identity. | *Native 24. No soap opera.* |
| 10 | **DhoomReel** | Dhoom = Bollywood blockbuster energy. Fun, Indian-first. Risk: too playful for Hollywood positioning. | *Blockbusters, re-mastered.* |

**Recommendation:** Ship as **ReelRevive** (working title `ReelRevive`), with **CineForge** as the premium alternate. Final name + icon + bundle identifier (`com.reelrevive.app`) to be locked at the Phase 1 gate alongside the UI concept pick. All code in this plan uses `ReelRevive` as the placeholder product name; renaming is a single `tauri.conf.json` + `Cargo.toml` change.

---

## 2. Research & Reference Audit

Every subsystem below was researched against live GitHub / upstream sources before drafting this plan. Only patterns that survive the hard constraints (offline, iGPU-friendly, zero frame-dump, Windows-only, GPL-clean) are adopted.

### 2.1 Video Upscaling & Restoration — Video2X 6.x Architecture

**Reference:** [k4yt3x/video2x](https://github.com/k4yt3x/video2x) — v6.0.0 complete C/C++ rewrite (6.4.0 latest), Windows + Linux, Anime4K v4 + Real-ESRGAN / Real-CUGAN / RIFE via ncnn + Vulkan, all custom mpv-compatible GLSL shaders supported, zero extra disk space during processing.

**What we adopt:**
- **Modular Decoder → Processor → Encoder pipeline** (`VideoProcessor` orchestration in `libvideo2x.cpp`): our Rust backend mirrors this as `probe → filtergraph builder → chunk encoder → verifier → stitcher`, with a `ProcessorFactory`-style registry so each Era Preset is a composable filter chain, not a hardcoded string.
- **Vulkan-first GPU processing with adaptive tile/heap budgeting:** Video2X adjusts tile size from available GPU memory. We adopt the same principle for `libplacebo` (Vulkan 1.2+) — probe `vulkaninfo` / `ffmpeg -devices`, pick the discrete GPU over iGPU when both exist, and degrade gracefully to CPU `scale=lanczos` if Vulkan is absent.
- **Zero-extra-disk streaming:** Video2X processes frames in-memory. We enforce the same: no PNG/JPG frame dumps, no intermediate raw video files. The only files ever written are (a) verified 5-minute encoded chunks, (b) `job_state.json`, (c) the final output.
- **What we deliberately do NOT adopt:** Real-ESRGAN / Real-CUGAN / RIFE neural models. They require ncnn + model weights (~100 MB+), are slow on iGPUs, and violate the "lightweight native binaries" + "thermally safe on iGPU" constraint. Our upscaler is **GLSL-only** (FSRCNNX / RavU / ArtCNN / CAS) via `libplacebo`. Neural upscaling can be a future opt-in sidecar, not the default path.

**Hardware floor learned from Video2X:** AVX2 CPU (Haswell+ / Excavator+) + Vulkan GPU (NVIDIA Kepler+, AMD GCN 1.0+, Intel HD 4000+). We set the same floor and surface it in the pre-flight check.

### 2.2 GPU Shaders — libplacebo, FSRCNNX, RavU, ArtCNN, CAS

**References:**
- [haasn/libplacebo](https://github.com/haasn/libplacebo) — mpv's rendering core as a library; high-quality polar (Jinc) scaling, anti-ringing, gamma-correct scaling, debanding, film-grain synthesis, pluggable custom GLSL (RAVU / FSRCNNX / Anime4K). Vulkan 1.2 / OpenGL / D3D11. LGPL-2.1+. Exposed in FFmpeg as the `libplacebo` filter.
- [igv/FSRCNN-TensorFlow](https://github.com/igv/FSRCNN-TensorFlow) — FSRCNNX 8-0-4-1 / 16-0-4-1 GLSL (LGPL-3.0), shipped unchanged by LibreELEC-Hades and Kodi.
- [bjin/mpv-prescalers](https://github.com/bjin/mpv-prescalers) — RAVU-Lite (`ravu-lite-ar-r4.hook`, LGPL-3.0).
- [Drogobo/mavplayer](https://github.com/Drogobo/mavplayer) — Rust + FFmpeg + `libplacebo` (Vulkan) player that bundles Anime4K, FSRCNNX, ArtCNN C4F16, RAVU-Lite, AMD FSR, NVIDIA Image Scaling, KrigBilateral chroma upscale, and AMD CAS. **This is our closest architectural precedent:** Rust shell + FFmpeg `libplacebo` filter + mpv-style `.glsl/.hook` shaders compiled into the binary.
- [AMD FidelityFX CAS](https://gpuopen.com/manuals/fidelityfx_sdk/samples/contrast-adaptive-sharpening/) + FFmpeg [`cas` filter](https://ayosec.github.io/ffmpeg-filters-docs/5.1/Filters/Video/cas.html) (`cas=strength=0..1`) — Contrast Adaptive Sharpening, the "crisp without halo" sharpener for the 2000s–2010s preset and Custom Director Mode.

**What we adopt:**
- Primary upscale path: FFmpeg `libplacebo` filter with `upscaler=jinc` + one bundled custom shader at a time (FSRCNNX-16 for quality, FSRCNNX-8 / ArtCNN for iGPU thermal safety, RAVU-Lite as alternate). Shaders ship as `.glsl` files in `src-tauri/resources/shaders/` and are passed via `custom_shader_path` (exact option name verified at build time against `ffmpeg -h filter=libplacebo` — see §4.3).
- CAS as a post-upscale `cas` filter (CPU) or CAS shader (GPU) — exposed as the **Sharpness** slider (0–1).
- KrigBilateral-style chroma handling is inherited from `libplacebo`'s chroma upscaling; we do not add a separate chroma pass.
- **License hygiene:** FSRCNNX / RAVU are LGPL-3.0-or-later; libplacebo is LGPL-2.1+; FFmpeg full build is GPLv3. All are compatible with shipping a GPL FFmpeg sidecar + LGPL shaders with attribution files (`SHADER-LICENSES.txt` pattern from MavPlayer). No non-free codecs (no `libfdk-aac`).

### 2.3 Desktop Shell — Tauri v2 + Rust + React/TypeScript

**References:**
- [Tauri v2 Sidecar docs](https://v2.tauri.app/develop/sidecar/) — `bundle.externalBin` + `tauri-plugin-shell` `sidecar()` API, `capabilities/default.json` `shell:allow-execute` with `sidecar: true` and arg validators.
- [66HEX/frame](https://github.com/66HEX/frame) — Tauri v2 + Svelte + Rust + FFmpeg sidecar with `tokio::mpsc` bounded queue (concurrency 2) + `Semaphore` backpressure. **Direct precedent for our job queue.**
- [synle/tauri-desktop-shell-sidecar-template](https://github.com/synle/tauri-desktop-shell-sidecar-template) — Tauri v2 + React 19 + Vite + `build.rs` that builds/copies the sidecar to `src-tauri/binaries/<name>-<target-triple>.exe`.
- [tauri-plugin-use-ffmpeg](https://docs.rs/tauri-plugin-use-ffmpeg) — auto-download/manage FFmpeg binaries plugin (evaluated; we prefer explicit pinned sidecar over auto-download for offline determinism — see §3.4).

**What we adopt:**
- **Tauri v2** (Rust backend + React 19 + TypeScript + Vite) — ~10 MB native binary, WebView2 (preinstalled on Win11), no bundled Chromium. This is the only stack that satisfies "zero runtime bloat + native Windows + offline" without Electron's weight.
- **FFmpeg as a Tauri sidecar** via `tauri-plugin-shell`, spawned from Rust with `Stdio::piped()` stderr parsing for live progress (`-progress pipe:2` / `key=value` lines). Never from the frontend.
- **Tokio + bounded `mpsc` + `Semaphore(1)`** — exactly one chunk encodes at a time (thermal + disk-IO safety). A second semaphore slot is reserved for the 15-second preview so previews never queue behind a 5-minute chunk.
- **Tauri events** (`app.emit("job-progress", …)`) for telemetry; frontend never polls.

### 2.4 Chunked Encoding, Resume & Concatenation — Av1an + FFmpeg Segment/Concat

**References:**
- [rust-av/Av1an](https://github.com/rust-av/Av1an) + [Chunk Method wiki](https://github.com/master-of-zen/Av1an/wiki/Chunk-Method) — per-scene chunking, `done.json` + `chunks.json` + `scenes.json` resume state, `--resume` skips scene detection/audio/splitting, frame-count validation, parallel workers with backpressure.
- [FFmpeg segment muxer + ffconcat demuxer](https://www.reddit.com/r/ffmpeg/comments/ih60c7/accurately_and_quickly_cut_a_video_into_segments/) — `-f segment -segment_time 300 -segment_list_type ffconcat` slices at the nearest IDR keyframe; the `.ffconcat` manifest is the inverse of the concat demuxer.
- [Raina-Hardik/smelt PR #15](https://github.com/Raina-Hardik/smelt/pull/15) — **critical cautionary tale:** `-c copy` keyframe splitting silently drops leading B-frames on open-GOP HEVC (1187 vs 1199 frames). Fix: encode chunks **straight from the original with input `-ss/-t`** (decoded, frame-accurate), never via `-c copy` pre-splitting. We adopt this fix as a hard rule.
- [pyrte/av1an-helper](https://github.com/pyrte/av1an-helper) — manifest-based resume/recovery, timestamp-order scanning, publish-only-after-verification.

**What we adopt:**
- **Av1an-style `job_state.json`** (our equivalent of `done.json` + `chunks.json`): atomic write (write `job_state.json.tmp` → `fsync` → `rename`), per-chunk `{index, start_pts, end_pts, status, output_path, sha256, frame_count}`.
- **Frame-accurate chunking:** every chunk is encoded directly from the master with `-ss START -t DURATION` (input seeking, before `-i`) + `-copyts` handling + `setpts` normalization (see §4.6). No `-c copy` pre-split files ever exist.
- **Keyframe-aligned boundaries:** `ffprobe` packet scan finds the nearest keyframe to each 300 s mark; chunk boundaries snap to those keyframes so the encoder starts on an IDR and the concat demuxer joins cleanly.
- **Publish-only-after-verification:** a chunk is marked `done` only after `ffprobe` validation (non-zero video stream, duration within ±1 s, frame count > 0, decode probe passes). The temporary source chunk (if any) is purged immediately after verification.

### 2.5 Hardware Encoding — NVENC / QSV / AMF Detection & Fallback

**References:**
- [macthedonald/american-ledger P1 findings](https://github.com/macthedonald/american-ledger/blob/master/docs/research/findings/P1-Performance-Optimization-Findings.md) — fallback order: GPU zero-copy → `hwdownload` → CPU filter → `hwupload` → per-platform encoder fallback (Windows+NVIDIA: `h264_nvenc → h264_qsv → h264_amf → libx264`; Windows+AMD: `h264_amf → h264_qsv → libx264`).
- [orkunisitmak/nashi-app #927](https://github.com/orkunisitmak/nashi-app/issues/927) — one-frame probe encode (`-f lavfi -i color=s=256x256:d=0.1 -c:v <enc> -f null -`) in NVENC → QSV → AMF order, cached per FFmpeg binary fingerprint; on failure, delete partial output and rerun with `libx264`.
- [popstas/talks-reducer PR #160](https://github.com/popstas/talks-reducer/pull/160) — per-codec trial-encode detection, 30-day cache keyed by binary fingerprint, QSV keyframe caveat (`-force_key_frames` ignored by `hevc_qsv` — use `-g`/`-keyint_min`).

**What we adopt:**
- **Probe-once, cache, never guess:** at first launch (and whenever the FFmpeg binary fingerprint changes), trial-encode 1 frame per candidate encoder per codec (H.264 + H.265). Cache results in `settings.json`. A listed-but-broken driver fails the probe instead of failing the user's movie.
- **Fallback chain (Windows):** `h264_nvenc / hevc_nvenc` → `h264_qsv / hevc_qsv` → `h264_amf / hevc_amf` → `libx264 / libx265`. If a hardware encode exits mid-chunk, delete the partial chunk and retry the same chunk on the next encoder in the chain. Log every fallback.
- **Quality mapping:** NVENC `-cq`, QSV `-global_quality`, AMF `-qp`/`-quality`, x264 `-crf` — each mapped from the user's single **Quality / Size Budget** control via a calibration table (see §4.5). VBV ceilings (`-maxrate`/`-bufsize`) are applied uniformly so the size budget holds on every encoder.

### 2.6 FFmpeg Binary Distribution — BtbN / Gyan

**References:**
- [BtbN/FFmpeg-Builds](https://github.com/btbn/ffmpeg-builds) — daily static Windows x86_64 GPL builds (`ffmpeg-master-latest-win64-gpl.zip`, ~197 MB), includes `libplacebo`, `libx264`, `libx265`, NVENC/QSV/AMF encoders. `scripts.d/50-vulkan/60-libplacebo.sh` is the build recipe.
- [gyan.dev FFmpeg builds](https://www.gyan.dev/ffmpeg/builds/) — `release full` (GPLv3, static, libplacebo in full builds since 2021-11-15), `release essentials` (smaller, subset). Changelog notes libplacebo + Vulkan.

**What we adopt:**
- **Primary:** BtbN `win64-gpl` static build, pinned to an exact dated release (not floating `latest`), SHA-256 verified at build time, shipped as a Tauri sidecar (`ffmpeg.exe` + `ffprobe.exe`). Static = no DLL hell, no VC++ redist dependency.
- **Fallback / dev:** Gyan `release full` build (same feature set, different mirror). The build script supports both via a `FFMPEG_SOURCE` variable; the app itself only ever sees `ffmpeg.exe`/`ffprobe.exe` in the sidecar directory.
- **Version pinning:** `ffmpeg -version` + `ffmpeg -buildconf` output is recorded in the job manifest so a future FFmpeg upgrade never silently changes output. Upgrades are explicit, tested, and gated.

### 2.7 Restoration Filters — FFmpeg Filter Catalogue

**Reference:** [FFmpeg 7.1 Video Filters](https://ayosec.github.io/ffmpeg-filters-docs/7.1/Filters/Video/) — `hqdn3d`, `atadenoise`, `nlmeans`, `bm3d`, `deblock`, `spp`, `bwdif`, `yadif`, `idet`, `eq`, `cas`, `unsharp`, `noise`, `gradfun`, `deband`, `scale`, `fps`, `setpts`, `libplacebo`.

**What we adopt:** `hqdn3d` (fast, iGPU-safe) as the default denoiser; `nlmeans`/`bm3d` as opt-in "Quality" modes (slow, CPU-heavy, off by default); `deblock` + `spp` for VCD macroblock cleanup; `bwdif` (preferred over `yadif` for quality) for deinterlacing; `idet` + `field_order` for interlace detection; `eq` + `colorbalance` for faded-color restoration; `cas` + `unsharp` for sharpening; `noise` for synthetic grain. Full per-preset chains in §4.3.

---

## 3. System Architecture & Tech Stack

### 3.1 Stack Decision (and why)

| Layer | Choice | Justification |
|-------|--------|---------------|
| Desktop shell | **Tauri v2** (Rust) | Native Windows binary (~10 MB), WebView2 (preinstalled Win11), no Chromium bundle. Only stack meeting "zero bloat + offline + native". |
| Backend | **Rust (stable) + Tokio** | Memory-safe process orchestration, async FFmpeg stderr parsing, atomic file writes. No Python, no Node runtime at ship time. |
| Frontend | **React 19 + TypeScript + Vite** | Component model for the split-screen preview studio + telemetry dashboard. Vite for fast dev; production build is static assets served by Tauri. |
| Styling | **Tailwind CSS + CSS variables** (theme tokens) | Theme switching for the 6 UI concepts is a token swap, not a rewrite. No heavy component library — custom cinema-grade components. |
| Video engine | **FFmpeg 8.x / 9.x GPL static (BtbN `win64-gpl`)** as sidecar | `libplacebo` (Vulkan) + `libx264`/`libx265` + NVENC/QSV/AMF in one binary. No runtime install. |
| GPU upscale | **`libplacebo` + GLSL** (FSRCNNX / ArtCNN / RAVU-Lite) + `cas` | iGPU-safe, thermally safe, no neural weights. |
| State | **`job_state.json`** (atomic) + `settings.json` | Crash-safe resume without a database. Human-inspectable, debuggable. |
| Packaging | **Tauri bundler → NSIS installer + portable `.exe`** | Clean installer (per-user, no admin) + portable zip. Both embed the same sidecar. |

**Alternatives considered and rejected:**
- *Electron:* +150 MB Chromium, violates zero-bloat.
- *Python + PyTorch / Real-ESRGAN:* violates no-Python / no-PyTorch / iGPU-thermal constraints.
- *C# WinUI / WPF:* viable, but FFmpeg orchestration + async telemetry is more ergonomic in Rust/Tokio, and Tauri's sidecar story is more mature than WinUI's.
- *Custom C++ FFmpeg linking (like Video2X 6):* best performance, but 10× build complexity. Sidecar process model achieves 95% of the benefit with 10% of the risk. Revisit only if profiling proves the process boundary is the bottleneck.

### 3.2 Process Model

```
┌─────────────────────────────────────────────────────────────┐
│  Tauri App (ReelRevive.exe)                                 │
│                                                             │
│  ┌──────────────────┐   Tauri events   ┌──────────────────┐ │
│  │  React Frontend  │ ◄──────────────► │  Rust Backend    │ │
│  │  (WebView2)      │   (progress,     │  (Tokio)         │ │
│  │                  │    telemetry)    │                  │ │
│  └──────────────────┘                  └────────┬─────────┘ │
│        ▲ invoke (commands)                     │ spawn     │
│        └───────────────────────────────────────┘           │
│                                                  │ sidecar │
│                                        ┌─────────▼─────────┐ │
│                                        │ ffmpeg.exe        │ │
│                                        │ ffprobe.exe       │ │
│                                        │ (BtbN GPL static) │ │
│                                        └───────────────────┘ │
└─────────────────────────────────────────────────────────────┘
        │ reads (read-only)              │ writes (work dir)
        ▼                                ▼
  C:\Movies\master.mkv          %LOCALAPPDATA%\ReelRevive\
  (NEVER modified)              jobs\<job-id>\chunks\*.mkv
                                job_state.json
                                preview\*.mp4
```

- **Frontend never spawns processes.** All FFmpeg interaction goes through Rust Tauri commands (`probe_file`, `start_job`, `pause_job`, `cancel_job`, `render_preview`, `estimate_size`, …).
- **One chunk at a time** (`Semaphore(1)` for encode, `Semaphore(1)` for preview). No parallel encodes — thermal + IO safety.
- **FFmpeg stderr is the telemetry source.** Rust parses `-progress` key=value lines + `frame=`, `fps=`, `time=`, `speed=` and re-emits as Tauri events at ~4 Hz (throttled).

### 3.3 Folder Structure

```
Cinema-Restoration-Upscaling-App/
├── PLAN.md                          # this document
├── README.md
├── LICENSE                          # GPLv3 (FFmpeg sidecar) + LGPL notices
├── .gitignore
├── package.json                     # frontend deps (dev only)
├── vite.config.ts
├── tsconfig.json
├── index.html
├── src/                             # React frontend
│   ├── main.tsx
│   ├── App.tsx                      # router: Import → Preview → Encode → Done
│   ├── api/
│   │   └── tauri.ts                 # typed invoke wrappers
│   ├── components/
│   │   ├── Timeline.tsx             # visual timeline + quick-jump
│   │   ├── SplitCompare.tsx         # before/after draggable divider
│   │   ├── PresetCard.tsx
│   │   ├── SizeEstimator.tsx
│   │   ├── TelemetryBar.tsx
│   │   └── LogDrawer.tsx
│   ├── store/
│   │   └── jobStore.ts              # zustand or context — job state mirror
│   └── styles/
│       ├── tokens.css               # theme tokens (swapped per UI concept)
│       └── globals.css
├── src-tauri/
│   ├── Cargo.toml                   # tauri, tokio, serde, tauri-plugin-shell, windows
│   ├── tauri.conf.json              # bundle.externalBin, window, updater=off (offline)
│   ├── build.rs                     # verify + copy sidecar binaries
│   ├── capabilities/
│   │   └── default.json             # shell:allow-execute (sidecar only)
│   ├── binaries/                    # sidecar binaries (gitignored, fetched at build)
│   │   ├── ffmpeg-x86_64-pc-windows-msvc.exe
│   │   └── ffprobe-x86_64-pc-windows-msvc.exe
│   ├── resources/
│   │   ├── shaders/
│   │   │   ├── FSRCNNX_x2_16-0-4-1.glsl
│   │   │   ├── FSRCNNX_x2_8-0-4-1.glsl
│   │   │   ├── ArtCNN_C4F16.glsl
│   │   │   ├── RAVU-Lite.glsl
│   │   │   └── CAS.glsl
│   │   ├── SHADER-LICENSES.txt
│   │   └── presets.json             # Era Preset definitions (single source of truth)
│   └── src/
│       ├── main.rs
│       ├── lib.rs                   # Tauri builder + plugin registration
│       ├── commands.rs              # Tauri commands (probe, start, pause, preview…)
│       ├── probe.rs                 # ffprobe wrapper + keyframe scan + idet
│       ├── filtergraph.rs           # preset → filtergraph string builder
│       ├── encoder.rs               # hardware probe + fallback chain + VBV calc
│       ├── chunker.rs               # keyframe-aligned slicing + state machine
│       ├── job.rs                   # job_state.json read/write (atomic)
│       ├── preview.rs               # 15 s preview renderer
│       ├── estimator.rs             # size estimator + disk-space checker
│       ├── telemetry.rs             # stderr progress parser + event emitter
│       └── priority.rs              # Windows process priority (Eco/Balanced/Full)
├── scripts/
│   ├── fetch-ffmpeg.ps1             # download + SHA256-verify pinned BtbN build
│   └── build-installer.ps1          # tauri build + NSIS + portable zip
└── tests/
    ├── fixtures/                    # tiny synthetic test clips (generated, not committed)
    └── qa/                          # Smart TV QA checklist + test matrix
```

### 3.4 Binary Bundling / Fetching Strategy

1. **Pinned, verified, offline-deterministic.** `scripts/fetch-ffmpeg.ps1` downloads an exact BtbN release (URL + SHA-256 hardcoded in the script, e.g. `ffmpeg-n8.1.4-18-g22b33bc196-win64-gpl.zip`), verifies the hash, extracts `ffmpeg.exe` + `ffprobe.exe` into `src-tauri/binaries/` with the `-x86_64-pc-windows-msvc` suffix Tauri requires.
2. **Tauri sidecar wiring.** `tauri.conf.json` → `bundle.externalBin: ["binaries/ffmpeg", "binaries/ffprobe"]`. `capabilities/default.json` → `shell:allow-execute` entries with `sidecar: true` and strict arg validators (only `ffmpeg`/`ffprobe` with allowlisted flags; no shell).
3. **Build-time feature check.** `build.rs` runs `ffmpeg -hide_banner -encoders` and `ffmpeg -hide_banner -filters` and fails the build if `libplacebo`, `libx264`, `libx265`, or any required hardware encoder is missing. This prevents shipping a broken sidecar.
4. **Runtime fingerprint.** On first launch, the app records `ffmpeg -version` + binary SHA-256 + `ffmpeg -buildconf` into `settings.json`. Hardware-encoder probe results are cached against this fingerprint (invalidated on FFmpeg upgrade).
5. **No auto-download at runtime.** The app never downloads FFmpeg after install. Updates ship as a new installer. This keeps the offline guarantee absolute and avoids supply-chain risk at runtime.
6. **License bundle.** `LICENSE` + `SHADER-LICENSES.txt` + FFmpeg `LICENSE.txt` ship inside the installer. The About screen shows FFmpeg version, build config, and shader attributions.

### 3.5 Windows Process Priority (Eco / Balanced / Full Speed)

| Mode | Priority class | Threading | Use case |
|------|---------------|-----------|----------|
| **Eco / Background** | `BELOW_NORMAL_PRIORITY_CLASS` (0x4000) | `-threads 2`, `-preset veryfast` (x264) | PC stays usable; encode runs overnight. |
| **Balanced** (default) | `NORMAL_PRIORITY_CLASS` | `-threads auto/2`, `-preset medium` | Normal evening use. |
| **Full Speed** | `HIGH_PRIORITY_CLASS` (0x80) | `-threads auto`, `-preset slow` (opt-in) | Maximum speed; PC is dedicated. |

Implemented in Rust via the `windows` crate (`SetPriorityClass` on the child handle) + FFmpeg `-threads` / `-preset` mapping. The selector is in Settings and per-job (Advanced). Changing it mid-job applies to the *next* chunk, never kills the running chunk.

---

## 4. Exact Video Pipeline Blueprint

### 4.1 Probe Phase (`ffprobe` — read-only, never writes to source)

```powershell
# 1. Stream inventory (duration, codecs, resolution, fps, field order, audio/subs)
ffprobe -v error -show_format -show_streams -of json "C:\Movies\master.mkv"

# 2. Keyframe scan (for chunk boundaries) — packets, not frames (fast)
ffprobe -v error -select_streams v:0 -show_entries packet=pts_time,flags -of csv "C:\Movies\master.mkv"

# 3. Interlace detection (first 60 s, idet → stderr metadata)
ffmpeg -hide_banner -ss 0 -t 60 -i "C:\Movies\master.mkv" -vf "idet" -f null -

# 4. Frame-rate reality check (distinguish 23.976 vs 24 vs 25 vs 29.97, VFR detection)
ffprobe -v error -select_streams v:0 -show_entries stream=r_frame_rate,avg_frame_rate,codec_type -of default "C:\Movies\master.mkv"
```

**Probe outputs consumed by the pipeline:**
- `duration` (s), `width`, `height`, `sample_aspect_ratio`, `field_order` (`progressive` / `tt` / `bb` / `tb` / `bt` / `unknown`), `r_frame_rate` / `avg_frame_rate`, `codec_name`, audio streams (`codec_name`, `bit_rate`, `channels`, `sample_rate`, `language` tag), subtitle streams (`codec_name`, `language`).
- **Keyframe list:** every packet with `flags=K` → `pts_time`. Chunk boundaries snap to the nearest keyframe ≥ each 300 s mark (see §4.6).
- **Interlace verdict:** `field_order` interlaced OR `idet` reports `Repeated Fields: Neither` + `Single frame: TFF/BFF` dominance → interlaced. `idet` is authoritative; `field_order` alone is not trusted (many rips lie).

### 4.2 Output Spec (Smart TV Universal)

| Property | Value |
|----------|-------|
| Resolution | 1920×1080, **aspect preserved** (pillarbox 4:3 / 2.39:1, never stretch). Anamorphic SAR is baked in via `scale` + `setsar=1`. |
| Frame rate | **Native preserved:** 23.976 → 23.976, 24 → 24, 25 → 25, 29.97 → 29.97 (unless user enables 24p conform). **Zero 60 fps interpolation by default.** |
| Pixel format | `yuv420p` (forced, TV-universal). |
| Video codec | H.264 High Profile Level 4.1/4.2 **or** H.265 Main Profile (user choice). |
| Audio | **Untouched copy** from master (`-c:a copy`). No re-encode, no resample. |
| Subtitles | **Untouched copy** (`-c:s copy`) with container-safe handling (see §7). |
| Container | MP4 (`-movflags +faststart`) when subs are MP4-safe (mov_text / srt); **MKV fallback** when subs are PGS / ASS / VobSub. Auto-selected, user-overridable. |
| Color | BT.709, `limited` range, `yuv420p`. No HDR conversion (SDR sources stay SDR). |

### 4.3 Filtergraph Templates (per Era Preset)

**Conventions:**
- `[0:v:0]` = source video. All chains end with `format=yuv420p` + `setsar=1`.
- `<W>` / `<H>` = computed target (1920×1080 pillarboxed to source aspect; see §4.4).
- `<SHADER>` = bundled GLSL path (e.g. `resources/shaders/FSRCNNX_x2_16-0-4-1.glsl`).
- `libplacebo` option names (`custom_shader_path` vs `custom_shader`) are verified at build time via `ffmpeg -h filter=libplacebo` and centralized in `filtergraph.rs` — the templates below use `custom_shader_path` (FFmpeg ≥ 7.1 spelling).
- `bwdif` is preferred over `yadif` (better quality). `mode=send_frame` preserves frame count (no bob-doubling).
- `hqdn3d=luma:chroma:temporal_luma:temporal_chroma` — temporal params do most of the work on film grain.

#### Preset 1 — 70s–80s Classic Film / VHS Transfer

```text
# Deinterlace (conditional — only if idet/field_order says interlaced):
bwdif=mode=send_frame:parity=auto:deint=auto,

# Strong deblock + moderate denoise (temporal-heavy):
deblock=blocksize=8:alpha=0.15:beta=0.10,
hqdn3d=4.0:3.0:6.0:4.5,

# Faded-color / contrast restoration (gentle):
eq=contrast=1.08:saturation=1.12:brightness=0.01:gamma=1.0,
colorbalance=rs=0.02:gs=0.01:bs=-0.02:rm=0.01:gm=0.0:bm=-0.01,

# 1080p shader upscale (FSRCNNX-16, Jinc base):
libplacebo=w=<W>:h=<H>:upscaler=jinc:custom_shader_path=<SHADER>,

# Fine synthetic grain re-injection (masks denoise waxiness):
noise=alls=6:allf=t+u,

format=yuv420p,setsar=1
```

Full chain (interlaced example):
```text
bwdif=mode=send_frame:parity=auto:deint=auto,deblock=blocksize=8:alpha=0.15:beta=0.10,hqdn3d=4.0:3.0:6.0:4.5,eq=contrast=1.08:saturation=1.12:brightness=0.01,libplacebo=w=1920:h=1080:upscaler=jinc:custom_shader_path=FSRCNNX_x2_16-0-4-1.glsl,noise=alls=6:allf=t+u,format=yuv420p,setsar=1
```

#### Preset 2 — 90s VCD / Early DVD Rip

```text
# Auto-interlace check (conditional):
bwdif=mode=send_frame:parity=auto:deint=auto,

# Heavy macroblock/ringing cleanup (spp re-runs DCT at shifted positions):
spp=quality=5,
deblock=blocksize=8:alpha=0.20:beta=0.15,
hqdn3d=3.2:2.4:5.5:4.0,

# Chroma upscale + 1080p shader upscale (ArtCNN — good on VCD chroma bleed):
libplacebo=w=<W>:h=<H>:upscaler=jinc:custom_shader_path=ArtCNN_C4F16.glsl,

# Subtle grain to mask banding:
noise=alls=4:allf=t,
gradfun=radius=16:strength=0.5,

format=yuv420p,setsar=1
```

#### Preset 3 — 2000s–2010s DVD / Early HD

```text
# Light deblock only:
deblock=blocksize=8:alpha=0.08:beta=0.05,

# Chroma upscale + crisp 1080p shader upscale (FSRCNNX-8 — fast, iGPU-safe):
libplacebo=w=<W>:h=<H>:upscaler=jinc:custom_shader_path=FSRCNNX_x2_8-0-4-1.glsl,

# Contrast Adaptive Sharpening (crisp without halos):
cas=strength=0.5,

# Minimal grain:
noise=alls=2:allf=t,

format=yuv420p,setsar=1
```

#### Preset 4 — Custom Director Mode (sliders → filtergraph)

| Slider | Range | Filtergraph mapping |
|--------|-------|---------------------|
| Deblock | 0–100 | `deblock=blocksize=8:alpha=<0..0.25>:beta=<0..0.20>` (0 = filter omitted) |
| Denoise | 0–100 | `hqdn3d=<luma>:<chroma>:<tl>:<tc>` scaled 0→(6:4.5:9:6.5); 0 = omitted. Opt-in `nlmeans`/`bm3d` quality toggle. |
| Sharpness (CAS) | 0–100 | `cas=strength=<0..1>` (0 = omitted) |
| Contrast | 80–130 | `eq=contrast=<0.80..1.30>` |
| Saturation | 80–150 | `eq=saturation=<0.80..1.50>` |
| Film Grain | 0–100 | `noise=alls=<0..12>:allf=t` (0 = omitted) |
| Codec | H.264 / H.265 | Encoder selection (§4.5) |
| Frame Rate | Preserve / 24p Conform | Preserve = no `fps` filter. 24p Conform = `fps=24` + `setpts` (explicit opt-in, warned). |

**Filter order is fixed** (deinterlace → deblock → denoise → color → upscale → sharpen → grain → format). This order matters: deblocking *before* upscaling (an upscaler will sharpen the block grid if you don't), sharpening *after* upscaling, grain *last* (so the encoder sees filmic grain, not denoise wax).

### 4.4 Scaling Math (aspect preserved, no stretch)

```text
Given source W×H, SAR, target height 1080:
  display_width = W * SAR
  scale = 1080 / H
  target_W = round(display_width * scale / 2) * 2     # even, for yuv420p
  target_H = 1080
  If target_W > 1920: target_W = 1920, target_H = round(1920 / display_width * H / 2) * 2  # cap width
  Pillarbox: pad=1920:1080:(ow-iw)/2:(oh-ih)/2  (only if target_W < 1920)
```

Examples: 720×480 (4:3) → 1620×1080 pillarboxed to 1920×1080. 720×360 (2.39:1 anamorphic) → 1920×1080 exact. 640×480 (4:3) → 1440×1080 pillarboxed. All via `scale` + `pad` + `setsar=1` — never `scale=1920:1080` (stretch).

### 4.5 Encoder Fallback Chain + VBV Bitrate Cap

#### Fallback chain (probed once, cached, per-codec)

```text
H.264:  h264_nvenc  →  h264_qsv  →  h264_amf  →  libx264
H.265:  hevc_nvenc  →  hevc_qsv  →  hevc_amf  →  libx265
```

Probe (per encoder, per codec, at first launch):
```powershell
ffmpeg -hide_banner -loglevel error -f lavfi -i color=s=256x256:d=0.1 -c:v <encoder> -f null -
```
Exit 0 = usable. Result cached in `settings.json` keyed by FFmpeg binary fingerprint. Mid-chunk failure → delete partial chunk → retry same chunk on next encoder in chain → log fallback.

#### VBV ceiling formulas

The user picks a **Size Budget** (GB) or **Quality** (CRF/CQ). The app always derives a hard VBV ceiling so output never balloons:

```text
duration_s  = probed duration
audio_kbps  = sum of copied audio bitrates (from ffprobe; 0 if none)
budget_bytes = user_budget_GB * 1024^3
overhead    = 2% (container + subtitles + safety margin)

video_bitrate_kbps = max(800, (budget_bytes * 8 / duration_s / 1000 - audio_kbps) * 0.98)
maxrate_kbps       = video_bitrate_kbps
bufsize_kbps       = 2 * video_bitrate_kbps        # 2 s VBV buffer
```

Encoder flags (uniform across all encoders):

```text
# libx264 / libx265 (software fallback):
-b:v <video_bitrate_kbps>k -maxrate <maxrate_kbps>k -bufsize <bufsize_kbps>k
-minrate <video_bitrate_kbps>k -preset <medium|veryfast per priority>
-x264-params nal-hrd=cbr:force-cfr=1  (or -x265-params nal-hrd=cbr)

# NVENC:
-b:v <v>k -maxrate <v>k -bufsize <2v>k -rc vbr -preset p4 -profile high -level 4.2

# QSV:
-b:v <v>k -maxrate <v>k -bufsize <2v>k -global_quality <mapped> -preset slow

# AMF:
-b:v <v>k -maxrate <v>k -bufsize <2v>k -quality balanced -rc cbr
```

**Quality → bitrate mapping (defaults, user-overridable):**

| Quality | H.264 target | H.265 target | Notes |
|---------|-------------|-------------|-------|
| High | 12 Mbps | 8 Mbps | Best for 1080p film grain. |
| Balanced (default) | 8 Mbps | 5.5 Mbps | Sweet spot for Smart TV. |
| Compact | 5 Mbps | 3.5 Mbps | Small files, still clean. |
| Budget 3 GB / 4 GB / 6 GB | computed | computed | Formula above; VBV enforces the cap. |

**Worked example:** 2.5 h movie (9000 s), 3 GB budget, 192 kbps audio:
`video = (3×1024³×8/9000/1000 − 192) × 0.98 = (2796 − 192) × 0.98 ≈ 2552 kbps` → `-b:v 2552k -maxrate 2552k -bufsize 5104k`. Output ≈ 2.9 GB. Never 30 GB.

**Live estimator** (`estimator.rs`): recomputes on every slider move — shows projected GB, video kbps, audio kbps, duration, and a green/amber/red disk-space verdict. Formula is identical to the encoder flags (single source of truth).

### 4.6 Chunking + Auto-Cleanup + Audio-Remux State Machine

#### Chunk plan generation

```text
1. ffprobe keyframe scan → sorted keyframe pts list K = [k0, k1, …]
2. duration D. Target chunk = 300 s (5 min).
3. For i in 0..N: ideal_start = i*300, ideal_end = (i+1)*300
   start_i = smallest keyframe ≥ ideal_start (first chunk starts at 0)
   end_i   = smallest keyframe ≥ ideal_end   (last chunk ends at D)
4. N = ceil(D / 300)  (e.g. 2.5 h → 30 chunks; 3.5 h → 42 chunks)
5. Persist plan to job_state.json BEFORE encoding chunk 0.
```

#### Per-chunk encode (frame-accurate, from master — never via `-c copy` split)

```powershell
# Chunk i: input-seek (-ss before -i), decode, filter, encode, NO audio (video-only)
ffmpeg -hide_banner -ss <start_i> -t <duration_i> -i "C:\Movies\master.mkv" \
  -map 0:v:0 -vf "<filtergraph>" \
  -c:v <encoder> -b:v <v>k -maxrate <v>k -bufsize <2v>k \
  -pix_fmt yuv420p -r <native_fps> -an -f matroska -y "chunks\chunk_0001.mkv"
```

- `-ss` **before** `-i` (fast input seek) + `-t` duration. Because we decode from the master, there are no dropped B-frames (the smelt PR #15 lesson).
- `-r <native_fps>` preserves cadence (23.976 stays 23.976). No `fps` filter unless 24p Conform is explicitly enabled.
- Intermediate chunks are **MKV** (no moov atom issues, concat-safe). Only the final output is MP4/MKV per §4.2.
- `-progress pipe:2` streams `frame/fps/time/speed` for telemetry.

#### State machine (per chunk)

```text
pending ──► encoding ──► verifying ──► done ──► (purge temp source chunk immediately)
   ▲            │             │
   │            ▼             ▼
   └──────── failed ◄──── verify-fail (retry same chunk, next encoder in chain)
```

- `encoding`: FFmpeg running. `job_state.json` updated to `encoding` + `started_at` before spawn.
- `verifying`: FFmpeg exited 0. Run `ffprobe` on the chunk: (a) video stream exists, (b) `duration` within ±1 s of expected, (c) `nb_frames` > 0, (d) `ffmpeg -v error -i chunk -f null -` decode probe passes. All must pass.
- `done`: atomic `job_state.json` write (tmp → fsync → rename) with `sha256` + `frame_count`. **Immediately delete the temporary source chunk** (the 5-minute raw/intermediate slice, if one was ever materialized — in our design chunks are encoded directly from master, so the "purge" is the chunk's own temp artifacts + any preview temp; the rule is enforced in code as `purge_chunk_temp()` called on every `done` transition).
- `failed`: log + retry (max 3 attempts, then pause with user-visible error + "Retry chunk" button).

#### Pause / Resume / Power-cut recovery

- **Pause After Current Chunk:** sets `pause_requested=true` in `job_state.json` (atomic). The loop checks the flag after every chunk completes and stops cleanly. No partial chunk is ever left in `done`.
- **Power-cut:** on launch, if `job_state.json` exists with `status=running`/`paused`, the app offers **Resume from Chunk N** (e.g. "Chunk 18 of 36 — 17 chunks already done, 0 rework"). Resume skips probe/split (plan is already persisted) and continues from the first `pending` chunk.
- **Crash-safe writes:** every state transition is tmp+fsync+rename. A torn write leaves either the old or new state, never a corrupt file. On startup, a leftover `job_state.json.tmp` is discarded.

#### Final stitch (glitch-free, lossless)

```powershell
# 1. Concat all verified video chunks losslessly (concat demuxer, -c:v copy)
#    list.txt contains bare filenames (relative to list file — smelt PR #15 lesson)
ffmpeg -f concat -safe 0 -i "chunks\concat.txt" -c:v copy -f matroska -y "final_video.mkv"

# 2. Mux untouched audio + subtitles from master (no re-encode, no clicks/drift)
ffmpeg -i "final_video.mkv" -i "C:\Movies\master.mkv" \
  -map 0:v:0 -map 1:a -map 1:s -map 1:d? \
  -c:v copy -c:a copy -c:s copy -movflags +faststart \
  -y "C:\Movies\master_RESTORED_1080p.mp4"   # or .mkv if subs require it
```

- Audio is **never segmented** — it is muxed once from the master at the end. This eliminates boundary clicks and A/V drift by construction.
- **Purge temporary upscaled chunks only after final output verification passes** (`ffprobe` on final: video+audio present, duration ≈ master duration ±2 s, playable). Then delete `chunks\*.mkv` + `concat.txt`, keep `job_state.json` (marked `complete`) for audit.
- Output filename: `<source-stem>_RESTORED_1080p.<ext>` next to the source (never overwrites the source). Read-only source guarantee: the app opens the source with read-only access only; any write attempt to the source path is a hard error.

### 4.7 15-Second Preview Studio Pipeline

```powershell
# Restored preview (exact active preset + filtergraph, fast preset for speed)
ffmpeg -hide_banner -ss <timestamp> -t 15 -i "C:\Movies\master.mkv" \
  -map 0:v:0 -vf "<filtergraph>" \
  -c:v libx264 -preset ultrafast -crf 18 -pix_fmt yuv420p -an \
  -y "%LOCALAPPDATA%\ReelRevive\preview\preview_restored.mp4"

# Before preview (TV-style scaling only — lanczos, no restoration)
ffmpeg -hide_banner -ss <timestamp> -t 15 -i "C:\Movies\master.mkv" \
  -map 0:v:0 -vf "scale=1920:1080:flags=lanczos,format=yuv420p" \
  -c:v libx264 -preset ultrafast -crf 18 -an \
  -y "%LOCALAPPDATA%\ReelRevive\preview\preview_before.mp4"
```

- **Quick-jump buttons:** Mid-movie (50%), Dark scene (auto-detected via `signalstats` YAVG < threshold on a 10 s scan), Close-up dialogue (center-crop sharpness heuristic — or manual timestamp fallback). All three seek to a timestamp and render the 15 s pair.
- **Split-screen compare:** two `<video>` elements, draggable vertical divider (CSS clip-path), synchronized play/pause (single clock drives both), frame stepping (±1 frame via `currentTime` nudge), 100%/200% zoom (CSS transform + pan). No frame dumps — the previews are the only files, and they live in the app-data preview dir (purged on job start).
- Preview uses the **exact** filtergraph as the full encode (same `filtergraph.rs` builder, only `-preset`/`-crf` differ). What you preview is what you encode.

---

## 5. UI Concept Exploration Plan — Phase 1 (5–6 Mockups)

Phase 1 produces **5–6 high-resolution mockup images** (generated, not coded) showing complete visual directions. The user picks one (or combines elements) before any frontend code is written. Each mockup shows the full app: Import → Preview Studio → Encode → Done, with the split-screen compare + telemetry visible.

### Concept A — "Projection Booth" (warm archival cinema)

- **Palette:** Deep charcoal `#1A1512`, warm amber `#E8A33D`, cream `#F2E8D5`, faded red `#8B2E2E`.
- **Type:** Serif display (Playfair / Fraunces) for headings + clean sans (Inter) for UI. Film-grain texture overlay at 3% opacity.
- **Layout:** Left rail (film-strip thumbnails of chunks), center stage (split-screen compare in a 2.39:1 letterbox frame), right panel (preset cards as "reel cans"). Timeline styled as a perforated film strip.
- **Mood:** Nostalgic, Indian single-screen theatre warmth. The "projector room" identity.

### Concept B — "Studio Minimal" (Apple-grade restraint)

- **Palette:** Near-black `#0A0A0B`, white `#FFFFFF`, single accent electric blue `#3B82F6`. Zero decoration.
- **Type:** Inter / SF Pro only. Generous whitespace. Hairline dividers.
- **Layout:** Single column flow. Preview studio is a full-bleed video with a floating glass control bar. Sliders are thin, precise, iOS-like.
- **Mood:** Premium, calm, trustworthy. The "nothing in the way" option.

### Concept C — "Film Lab" (technical archival / lab bench)

- **Palette:** Lab-bench off-white `#F4F1EA`, ink `#1C1C1A`, signal green `#2E7D32`, warning amber `#B7791F`.
- **Type:** Monospace (JetBrains Mono) for telemetry/logs + grotesk (Space Grotesk) for headings.
- **Layout:** Dense, instrument-panel grid. Waveforms, signal stats, chunk map as a strip of labeled cells. Logs always visible in a bottom drawer.
- **Mood:** Precision engineering. Appeals to the "I want to see every number" user.

### Concept D — "Neon Noir" (dark cinematic, high-contrast)

- **Palette:** Black `#050508`, neon cyan `#22D3EE`, magenta `#E879F9`, deep purple `#1E1B4B`.
- **Type:** Bold condensed (Oswald / Archivo Expanded) for display + Inter for UI. Glow effects on active states.
- **Layout:** Cinematic widescreen hero (preview fills the viewport), floating neon telemetry chips, chunk progress as a glowing timeline.
- **Mood:** Night-time, theatrical, "movie magic". Highest energy, highest risk of feeling gimmicky.

### Concept E — "Analog Warmth" (VHS / 90s nostalgia, modernized)

- **Palette:** Warm cream `#FAF3E3`, burnt orange `#D35400`, teal `#1ABC9C`, brown `#5D4037`.
- **Type:** Rounded sans (Nunito / Quicksand) + subtle scanline texture.
- **Layout:** Friendly cards, big touch targets, "VHS tape" chunk indicators. Preview divider styled as a VHS tracking line.
- **Mood:** Approachable, nostalgic, family-friendly. Best for non-technical users.

### Concept F — "Swiss Precision" (monochrome editorial)

- **Palette:** Pure monochrome — `#000000`, `#FFFFFF`, `#F5F5F5`, one red accent `#E30613`.
- **Type:** Helvetica Now / Inter Tight. Strict grid. Numbers set in tabular figures.
- **Layout:** Editorial grid, asymmetric. Huge chunk numerals ("14 / 32"), minimal chrome, everything aligned to an 8 pt grid.
- **Mood:** Bauhaus / Swiss design. The most "designed" option. Polar opposite of Neon Noir.

**Phase 1 deliverable:** 6 mockup images (1920×1080 each) + a one-page comparison sheet (palette, type, layout, mood, best-for). User picks 1 concept (or "A layout + D palette" hybrid). The pick becomes `tokens.css` + component specs for Phase 5. No frontend code before the pick.

---

## 6. Phased Development Roadmap (Phase 1 → Phase 6)

> **Hard rule:** Every phase ends with a review gate. The next phase does not begin until the user explicitly approves the gate. No phase is skipped.

### Phase 1 — UI Mockup Selection (Gate 1)

**Work:**
- Generate 5–6 mockup images per §5 (Concepts A–F), each showing Import → Preview → Encode → Done.
- One-page comparison sheet + recommendation.
- Lock: product name (§1), UI concept (or hybrid), bundle ID, icon direction.

**Acceptance criteria:**
- [ ] 6 mockups delivered at 1920×1080, genuinely distinct (not palette swaps of one layout).
- [ ] Each mockup shows split-screen compare + telemetry + preset selection.
- [ ] User has picked a concept (or hybrid) in writing.

**Gate 1:** User approves concept + name. → Unlocks Phase 2.

### Phase 2 — Core Rust / FFmpeg Pipeline (Gate 2)

**Work:**
- Tauri v2 scaffold (Rust + React + TS + Vite) + `tauri-plugin-shell` sidecar wiring.
- `fetch-ffmpeg.ps1` (pinned BtbN build + SHA-256) + `build.rs` feature check (`libplacebo`, `libx264`, `libx265`, HW encoders).
- `probe.rs`: `ffprobe` wrapper (streams, keyframes, idet, fps/VFR).
- `filtergraph.rs`: preset → filtergraph builder (§4.3) + scaling math (§4.4).
- `encoder.rs`: hardware probe + fallback chain + VBV calc (§4.5).
- `telemetry.rs`: stderr `-progress` parser + Tauri events.
- `priority.rs`: Eco/Balanced/Full Speed.
- CLI smoke test: encode a 30-second synthetic clip through each preset.

**Acceptance criteria:**
- [ ] App launches, probes a file, shows stream inventory.
- [ ] 30 s clip encodes through all 3 Era Presets + Custom, output is 1920×1080 `yuv420p`, native fps preserved.
- [ ] Hardware fallback chain verified (probe log shows detected encoder; forced-failure test falls back to `libx264`).
- [ ] Zero frame dumps (verified: no PNG/JPG written during encode).

**Gate 2:** User approves pipeline output (watches 30 s samples). → Unlocks Phase 3.

### Phase 3 — Chunked Resume & Auto-Cleanup Engine (Gate 3)

**Work:**
- `chunker.rs`: keyframe-aligned 5-minute slicing (§4.6).
- `job.rs`: `job_state.json` atomic read/write + state machine (`pending → encoding → verifying → done → purge`).
- Pause After Current Chunk + power-cut resume (startup detection + "Resume from Chunk N").
- Final stitch (concat demuxer + audio/sub remux) + post-stitch verification + chunk purge.
- Read-only source enforcement (source opened read-only; write attempt = hard error).

**Acceptance criteria:**
- [ ] 10-minute test movie → 2 chunks, both verified, stitched output duration ≈ source ±2 s, frame count matches single-pass encode (no dropped B-frames).
- [ ] Kill the app mid-chunk-2 → relaunch → "Resume from Chunk 2" → completes without redoing Chunk 1.
- [ ] Pause After Current Chunk stops cleanly; Resume continues.
- [ ] Temp source chunks purged immediately after verification (disk usage monitored).
- [ ] Source file hash unchanged before/after (read-only guarantee proven).

**Gate 3:** User approves resume + cleanup behavior. → Unlocks Phase 4.

### Phase 4 — 15s Split-Screen Preview & Size Estimator (Gate 4)

**Work:**
- `preview.rs`: 15 s restored + before pair (§4.7) + quick-jump (mid / dark / close-up).
- `SplitCompare.tsx`: draggable divider, sync play/pause, frame stepping, 100%/200% zoom.
- `estimator.rs`: live size estimator + VBV derivation (§4.5) + pre-flight disk-space checker.
- `Timeline.tsx`: visual timeline with chunk markers + timestamp picker.

**Acceptance criteria:**
- [ ] 15 s preview renders in < 10 s on iGPU hardware, uses exact preset filtergraph.
- [ ] Split-screen sync is frame-accurate (stepping both sides shows the same frame).
- [ ] Estimator matches actual output size within ±5% on test encodes.
- [ ] Disk-space checker blocks encode with a clear message when space is insufficient.

**Gate 4:** User approves preview fidelity + estimator accuracy. → Unlocks Phase 5.

### Phase 5 — Custom Frontend Implementation (Gate 5)

**Work:**
- Full React UI per the Phase 1 concept pick (`tokens.css` + components in §3.3).
- Import → Preview Studio → Encode (telemetry: per-chunk bar, Chunk N/M, FPS, ETA, disk usage, logs) → Done flow.
- Preset cards + Custom Director sliders (Deblock, Denoise, Sharpness, Contrast/Saturation, Grain, Codec, Frame Rate).
- Settings: priority mode, encoder override, output container, shader choice.
- Error states: corrupt file, unsupported codec, insufficient disk, encode failure with retry.

**Acceptance criteria:**
- [ ] Full flow works end-to-end on a 10-minute test movie with the chosen UI concept.
- [ ] All telemetry updates live (no polling, no frozen UI during encode).
- [ ] UI matches the approved mockup (side-by-side review with user).
- [ ] Keyboard + mouse usable; no layout breakage at 1366×768 (minimum window).

**Gate 5:** User approves the UI. → Unlocks Phase 6.

### Phase 6 — Packaging, Multi-GB Stress Testing & Smart TV QA (Gate 6)

**Work:**
- NSIS installer (per-user, no admin) + portable zip. Both embed the pinned FFmpeg sidecar.
- Multi-GB stress: 2–3.5 h real movies (Indian + Hollywood, MKV + MP4, 4:3 + 2.39:1, 23.976 + 25 fps).
- Smart TV QA matrix: Samsung / LG / Sony / Mi / OnePlus TV — playback, faststart, subtitle rendering, audio sync.
- Thermal test: full encode on Intel/AMD iGPU (no throttling crash, Eco mode usable).
- License bundle + About screen + README + user guide.

**Acceptance criteria:**
- [ ] 3 h movie encodes end-to-end without intervention; output plays on all test TVs.
- [ ] No A/V sync drift > 40 ms; no boundary clicks at chunk joins (audio waveform inspection).
- [ ] Installer installs cleanly on Win11 (no admin, no PATH pollution); portable runs from USB.
- [ ] App runs fully offline (airplane-mode test: install → encode → play).

**Gate 6:** User approves release candidate. → Ship.

---

## 7. Edge Cases & Risk Mitigation

| # | Edge case | Risk | Mitigation (in plan) |
|---|-----------|------|----------------------|
| 1 | **VFR rips** (phone captures, screen recordings) | `avg_frame_rate` lies; `-r` forces CFR and drops/duplicates frames. | Probe `r_frame_rate` vs `avg_frame_rate` + packet PTS variance. If VFR: warn user, offer CFR conform (`fps` filter) as explicit opt-in. Default path preserves PTS (`-vsync vfr` + `setpts=N/(FPS*TB)` only when conforming). |
| 2 | **PAL 25 fps Indian DVDs** | Forcing 24p causes 4% speedup + pitch shift. | Native 25 preserved by default. 24p pulldown/conform is opt-in with a clear warning. No `fps` filter in default chains. |
| 3 | **Telecined 29.97 fps DVDs** (3:2 pulldown) | Deinterlacing a telecined source creates combing; wrong handling = judder. | `idet` + `field_order` + `telecine` detection. If telecined: offer `ivtc` (inverse telecine) → 23.976p as opt-in. Default: treat as progressive 29.97, do not deinterlace. |
| 4 | **Corrupted timestamps / non-monotonic PTS** | Concat demuxer fails; A/V drift. | `setpts=PTS-STARTPTS` per chunk + `-copyts` audit. Pre-flight PTS scan (`ffprobe packet=pts_time` monotonic check). If corrupt: warn + offer "repair timestamps" (`-fflags +genpts`) pass. |
| 5 | **Dual audio tracks** (Hindi + English, DTS + AC3) | Dropping a track; wrong default. | Probe all audio streams + language tags. Default: copy **all** audio tracks. UI shows track list with language/codec; user can deselect. `-map 1:a` (all) by default. |
| 6 | **Subtitle compatibility** (PGS / ASS / VobSub / mov_text) | MP4 can't hold PGS/ASS → mux failure or silent drop. | Auto-container: MP4 if subs are MP4-safe, else MKV. `-c:s copy` always (never re-encode subs). UI explains the choice. ASS styling preserved (no burn-in). |
| 7 | **Anamorphic / SAR ≠ 1** | Stretched image. | Scaling math (§4.4) bakes SAR via `scale` + `setsar=1`. Verified with 720×360 SAR 64:45 test clip. |
| 8 | **4:3 / pillarbox** | Stretch or crop. | Pillarbox via `pad` (§4.4). Never `scale=1920:1080`. |
| 9 | **Open-GOP / B-frame chunk boundaries** | Dropped frames at joins (smelt lesson). | Chunks encoded from master with `-ss/-t` (decoded), never `-c copy` split. Frame-count validation per chunk. |
| 10 | **HDR sources** (rare in classics, possible in 2010s HD) | Washed-out SDR conversion. | Detect HDR (`color_transfer` / `color_primaries`). If HDR: warn + offer tone-map (`libplacebo tone_mapping`) or passthrough. Default presets assume SDR. |
| 11 | **Multi-GB / 3.5 h movies** | OOM, disk full, multi-hour encode failure. | Chunked + resume + disk checker + VBV cap. Peak disk = 1 chunk + final output (never 2× source). |
| 12 | **iGPU thermal throttling** | Encode slows to crawl / driver reset. | `Semaphore(1)`, Eco mode, FSRCNNX-8 (fast shader) default on iGPU, HW encoder preferred over CPU. |
| 13 | **Missing Vulkan / old GPU** | `libplacebo` fails. | Fallback: `scale=lanczos` + `unsharp` (CPU). Pre-flight check warns. App never crashes — degrades. |
| 14 | **Source on read-only / network drive** | Write to source dir fails. | Output defaults to source dir but falls back to Documents with a prompt. Source is never written to. |
| 15 | **FFmpeg upgrade breaks filter syntax** | Silent quality change. | Pinned version + `build.rs` feature check + manifest records version. Upgrades are explicit + tested. |

---

## 8. Non-Functional Requirements & Acceptance Summary

| Requirement | Target | Verified in |
|-------------|--------|-------------|
| Offline | 100% (airplane-mode encode) | Phase 6 |
| Runtime bloat | No Python / PyTorch / Node at ship time | Phase 2 |
| Frame dumps | Zero PNG/JPG to disk | Phase 2 |
| Source safety | Read-only, hash unchanged | Phase 3 |
| Resume | Power-cut safe, zero rework | Phase 3 |
| Size cap | VBV-enforced, ±5% estimator accuracy | Phase 4 |
| TV compat | `yuv420p`, H.264 High / H.265 Main, faststart | Phase 6 |
| iGPU safety | Single-chunk concurrency, Eco mode | Phase 6 |
| Native fps | 23.976/24/25 preserved, no 60 fps by default | Phase 2 |

---

## 9. Open Decisions for User Approval

These do not block `PLAN.md` approval, but must be locked at the indicated gates:

1. **Product name** (§1) — lock at **Gate 1**. Default: *ReelRevive*.
2. **UI concept** (§5) — lock at **Gate 1**. Default: no default — user picks.
3. **FFmpeg pin** — exact BtbN release + SHA-256 — lock at **Gate 2** (build time).
4. **Default shader** (FSRCNNX-16 vs FSRCNNX-8 vs ArtCNN) — lock at **Gate 2** after iGPU thermal test.
5. **Default Size Budget** (Quality Balanced 8 Mbps vs Budget 4 GB) — lock at **Gate 4**.
6. **Installer vs Portable priority** — both ship; confirm NSIS per-user (no admin) is acceptable at **Gate 6**.

---

*End of PLAN.md — Awaiting explicit user authorization before Phase 1. No code has been written.*
