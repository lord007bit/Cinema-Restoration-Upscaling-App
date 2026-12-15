# FilmSutra

**Threading classics into the future.** — a 100 % local, offline Windows 11
desktop app that restores and upscales classic 1970s–2010s Indian and
Hollywood films (multi-GB, 2–3.5 h) to crisp, filmic **1080p at native
23.976 / 24 / 25 fps** so they look clean on modern 4K Smart TVs.

- **UI:** Concept A “Projection Booth” (charcoal / amber / cream) — Import →
  Preview Studio (15 s split-screen compare, era presets, Custom Director
  sliders, budget chips) → Encode (live chunk grid `01..36`, push-only
  telemetry, pause/cancel, FFmpeg log drawer) → Done.
- **Pipeline:** portable FFmpeg (libplacebo/Vulkan + open GLSL shaders),
  keyframe-aligned ~5-minute chunks, atomic `job_state.json` resume,
  lossless concat, capped VBR with a hard size cap, read-only source,
  temp purge only after final verification.
- **Quality:** QSV/AMF/NVENC → libx264/265 fallback, native fps,
  `yuv420p`, H.264 High 4.1/4.2 or H.265 Main, MP4 `+faststart` or MKV
  with subtitles. Zero Python / PyTorch / cloud / AI — everything runs on
  this machine.

## Development

```bash
npm install
npm run build            # tsc + vite
cargo test --manifest-path src-tauri/Cargo.toml
cargo run --manifest-path src-tauri/Cargo.toml --bin smoke
```

CI (GitHub Actions) compiles the backend, builds the frontend, and runs
`smoke`, `chunk_smoke`, `preview_smoke` and `qa_smoke` (multi-aspect /
multi-fps QA matrix) on Linux + Windows.

## Release (Windows)

```powershell
# 1) one-time: pin the BtbN FFmpeg sidecar (never a rolling URL)
powershell -File scripts/fetch-ffmpeg.ps1 -PrintHash   # paste hash into $PinnedSha256
powershell -File scripts/fetch-ffmpeg.ps1              # verifies the pin, stages sidecars

# 2) NSIS installer (per-user, no admin) + portable ZIP
powershell -ExecutionPolicy Bypass -File scripts/build-installer.ps1
```

Release builds hard-fail if the sidecar lacks libplacebo or the SHA-256
pin is missing. The app itself never downloads anything at runtime.

## QA

- Automated: `cargo run --manifest-path src-tauri/Cargo.toml --bin qa_smoke`
  (4:3, 2.39:1, 23.976, 25 fps PAL, dual-audio, subtitled MKV vs faststart MP4).
- Manual / TV: [`tests/qa/SMART-TV-QA.md`](tests/qa/SMART-TV-QA.md) — real
  2–3.5 h movies + Samsung / LG / Sony / Mi TV matrix.
- Synthetic fixtures: `tests/qa/make-fixtures.ps1`.

## Licensing

GPL-3.0-or-later (see [`LICENSE`](LICENSE)). Bundled shaders are MIT /
LGPL-3.0+ — attributions in
[`src-tauri/resources/shaders/SHADER-LICENSES.txt`](src-tauri/resources/shaders/SHADER-LICENSES.txt)
(also shown in the app's **About** dialog, together with the FFmpeg
version and build configuration).

**GPLv3 Section 7(b) UI attribution:** every redistribution or derivative
that includes the FilmSutra User Interface must preserve the author
attribution *Created by lord007bit — Copyright © 2026 lord007bit* and the
repository link in its About dialog or equivalent legal-notices screen —
see *Additional Attribution Terms* at the bottom of [`LICENSE`](LICENSE).

---

Plan & architecture: [`PLAN.md`](PLAN.md). Gate reports: `GATE-*-REPORT.md`.
