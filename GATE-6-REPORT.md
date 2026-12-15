# GATE-6-REPORT.md — Phase 6: Packaging, Multi-GB Stress & Smart TV QA

> **Status:** ⏳ **SUBMITTED — awaiting user release sign-off. STOP at Gate 6.**
> Gate 6 is the final Windows 11 + Smart TV approval; nothing ships until it passes.
> Branch: `arena/37f3b46b-cinema-restoration-upscaling-a`

---

## 1. The 4 mandatory fold-ins

| # | Fold-in | Delivered | State |
|---|---------|-----------|-------|
| 1 | Verify `a55f6d5` CI + lock the `JobEvent` JSON contract | CI run `49535849962` on `a55f6d5` **success**; new Rust test `job::tests::job_event_json_contract_is_flat` asserts the **flat** serde shape (`kind` tag, no `event` wrapper, exact top-level key sets for Progress/Chunks/Log/Finished, snake_case `JobPhase`/`ChunkStatus`, full `ChunkState` row keys incl. `finished_at`) | ✅ |
| 2a | Prevent Windows sleep during jobs | `src-tauri/src/power.rs` — `SetThreadExecutionState(ES_CONTINUOUS \| ES_SYSTEM_REQUIRED)` called on the **runner thread** around `run()` (display may sleep, standby blocked); reset `ES_CONTINUOUS` on every terminal path (pause / complete / cancel / fail); Windows clears the state automatically if the thread dies | ✅ |
| 2b | Close prompt + zero orphaned FFmpeg | `CloseRequested` hook prevents window close while a job runs → `app-close-requested` → **ClosePrompt** modal: *Pause after chunk & exit* (pause flag honored at the boundary, auto-exit on terminal event), *Cancel & exit* (kill child → wait for runner → purge temp → mark `cancelled by user`), *Keep running*; `exit_app` command kills any live child tree (`taskkill /T /F`) before `app.exit` — belt-and-braces on every exit path | ✅ |
| 3 | Final logo, About/licenses, sidecar readiness | `npx tauri icon` regenerated from your provided `FilmSutra app icon.png`: multi-size **`icon.ico`** (exe/taskbar/NSIS), RGBA **32/64/128/128@2x PNGs**, Windows tile squares (android/ios/mac outputs removed — NSIS-only app). **About modal** in the header: FilmSutra version, GPU/Vulkan status (libplacebo + device index), locked FFmpeg version + full `configuration:` line, bundled **LICENSE** (GPLv3, canonical + packaged copy) and **SHADER-LICENSES.txt** (rewritten for the five shipped shaders: ArtCNN/CAS MIT, FSRCNNX/RAVU LGPL-3.0+ with full text, libplacebo/FFmpeg notices) — texts compiled in, offline-proof. `scripts/fetch-ffmpeg.ps1` untouched and **required** by the installer script (`-PrintHash` pin flow; release build refuses an empty pin) | ✅ |
| 4 | Packaging + QA deliverables | `scripts/build-installer.ps1` → **per-user NSIS installer** (no admin, no PATH) **and** **portable ZIP** (exe + pinned sidecar + `<exe>/shaders` + licenses), with fail-closed pin + libplacebo guards; **`qa_smoke`** CI harness (below); `tests/qa/make-fixtures.ps1` (5 synthetic shapes for your TV runs); `tests/qa/SMART-TV-QA.md` (install / real-movie / TV-matrix / thermals / sign-off); concise `README.md` | ✅ |

**Bonus packaging fix:** `resolve_shaders_dir()` now probes every shipped layout — portable `<exe>/shaders`, NSIS `<install>/resources/shaders`, dev `src-tauri/resources/shaders` — the previous `resource_dir()/shaders`-only lookup never matched the bundle entry `resources/shaders` (GPU chain would have failed in a real install).

---

## 2. QA matrix harness (`qa_smoke`, runs in CI on Linux + Windows)

| Case | Source | Streams | Job toggles | Output contract asserted |
|------|--------|---------|-------------|--------------------------|
| 1 | 4:3 640×480 @ **23.976** | audio | audio on, subs off | MP4 `+faststart` (moov before mdat, atom-walked), 1440×1080 fit, fps 24000/1001, SAR 1:1, audio=1/subs=0 |
| 2 | **2.39:1** 1440×600 @ **24** | audio | audio on, subs off | MP4 faststart, 1920×800 width-fit, fps 24/1, SAR 1:1 |
| 3 | **PAL** 720×576 SAR 16:15 @ **25** | **dual audio + SRT** | all on | **MKV with subs**, 1440×1080 (display-proportional), fps 25/1, audio=2/subs=1 |
| 4 | 1080p 1920×1080 @ 23.976 | **no audio** | audio off | MP4 faststart, passthrough dims, fps 24000/1001, audio=0 |

All cases run the **real** `JobRunner` (plan → chunk encode → per-chunk verify → stitch → final verify → purge) with `-g 24` fixtures (interior keyframes at 1.001 s — boundaries snap correctly), plus: source stays readable (fingerprint re-verified inside `run()`), **zero frame dumps**, mod-2 fit ≤ 1920×1080 via `scale_to_target`.

*Local dry-run before CI:* all four fixture commands, ffprobe fields (`24000/1001`, `24/1`, `25/1`, `16:15`, stream counts) and the faststart atom-walk were validated against a real FFmpeg 9.0.2 in the sandbox.

---

## 3. Evidence (CI)

| Commit | Content | CI |
|--------|---------|----|
| `8719ccb` | Fold-ins 1+2 (first push) | ❌ E0716 (`State` temporary vs guard) → fixed |
| `92c3adb` | E0716 fix + Fold-in 3 (icons/About/licenses) | ❌ E0433 (`tools::capture` unqualified) → fixed |
| `fdf7e4e` | Fold-in 4 (installer, qa_smoke, docs, shaders resolver) | ❌ same E0433 → fixed |
| `971d116` | E0433 fix | ❌ contract test self-caught missing `finished_at` key → fixed |
| `eddf2e2` | contract-test key fix | ✅ **Linux** (all steps incl. `qa_smoke`) ❌ Windows: `SetThreadExecutionState` not in `Threading` → `System::Power` |
| `222b4f8` | Power module + `Win32_System_Power` feature | ✅ Linux ❌ Windows: type is `EXECUTION_STATE` in windows 0.58 → fixed |
| `7195150` | `EXECUTION_STATE` rename | ✅ compile + all smokes; ❌ `qa_smoke` step only — diagnosed: step lacked `shell: bash` (Windows ran it under pwsh, died at `set +e`) **and** case names contained `:` (illegal in Windows paths) → both fixed |
| `7e1b011` | `shell: bash` + colon-free case names (`4x3_SD_23976`, `cinema239_24fps`) | ✅ **Linux + Windows both green** — full suite incl. `qa_smoke` matrix |

- Frontend: `npm run build` green throughout (final ~291 kB / 86 kB gzip).
- Unit suite: 44 tests (43 + the new contract test) — the contract test caught two of its own expectation typos during the loop, which is exactly the silent-desync protection it exists for.
- **Final green run: `7e1b011` — Linux ✓ + Windows ✓ (compile, 44 unit tests, smoke, chunk_smoke, preview_smoke, qa_smoke).**

---

## 4. Phase 6 acceptance (PLAN §6) — mapping

| Acceptance | Where it's proven |
|------------|-------------------|
| 3 h movie end-to-end without intervention; output plays on TVs | **Your run** → `tests/qa/SMART-TV-QA.md` §C/D (automation covers shapes; hours-long runs need real films) |
| A/V sync ≤ 40 ms; no boundary clicks | QA checklist §C (waveform/ear test at every seam) |
| Installer clean on Win11 (no admin, no PATH); portable from USB | QA checklist §B — `build-installer.ps1` produces both artifacts |
| Fully offline (airplane-mode install → encode → play) | QA checklist §A (no runtime network calls exist in the code) |
| Thermals / Eco mode on iGPU | QA checklist §E |

---

## 5. How to run the sign-off

```powershell
# 1) pin the sidecar (one time, your hash)
powershell -File scripts/fetch-ffmpeg.ps1 -PrintHash    # → paste into $PinnedSha256
# 2) build both artifacts (fails closed if pin/libplacebo missing)
powershell -ExecutionPolicy Bypass -File scripts/build-installer.ps1
# 3) synthetic shapes (optional, quick)
powershell -File tests/qa/make-fixtures.ps1
# 4) work down tests/qa/SMART-TV-QA.md with your real 2–3.5 h films
```

In-app checks worth eyeballing once: **About** dialog (icon, GPU, FFmpeg buildconf, licenses), close-while-encoding prompt (all three choices), machine stays awake during encode / sleeps after, Resume banner after a kill mid-chunk.

---

**Gate 6:** User completes §5 + ticks `SMART-TV-QA.md` → final release sign-off → ship.

*STOP — awaiting Gate 6 approval.*
