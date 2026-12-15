# GATE-5-REPORT.md — Phase 5: Custom Frontend Implementation

> **Status:** ⏳ **SUBMITTED — awaiting user review. STOP at Gate 5.**
> Phase 6 (packaging / TV QA) stays locked until this gate is approved.
> Branch: `arena/37f3b46b-cinema-restoration-upscaling-a`

---

## 1. What shipped (Commits A–D)

| Commit | Content |
|---|---|
| `38ed7b4` — Commit A | Gate-4 fold-ins: budget cap ≤ budget (decimal GB, backend+UI), preview path = `app_local_data_dir()` + CSP `media-src` + purge on switch/encode, quick-jump **16 points / batch 4** |
| `b52b3a0` — Commit B | Job layer: track toggles, priority mode, push-only job events, resume/pause/cancel, dialog plugin *(initial push failed CI on one `E0308` — fixed in `c675dcf`)* |
| `c675dcf` — Commit C | Full React stage flow + Concept C telemetry UI + metallic preset cards + shortcuts/fullscreen |
| `b950712` — Commit D | PLAN status + this report |
| `a55f6d5` — fixup | Flat serde `JobEvent` shape in TS listener; cancelled jobs excluded from the Resume scan |

---

## 2. Scope delivery checklist (Phase 5 = Concept A Hybrid)

### Import
- [x] **Drag-drop** — native `getCurrentWebview().onDragDropEvent` (OS file manager, hover highlight).
- [x] **File picker** — `tauri-plugin-dialog` (`dialog:default` capability) with video filters; manual path entry kept.
- [x] **Probe stream inventory** — duration, res/SAR, target fit, fps (VFR flag), codec, scan, audio/subtitle codecs+languages, keyframe count.
- [x] **Audio & Subtitle track toggles** — persisted into `job_state.json`; subs ON → MKV (`-c:s copy`), subs OFF → MP4 `+faststart` (no SRT-into-MP4, Fix 1 preserved); verify step asserts the toggle contract both ways.
- [x] **Resume banner** — `find_interrupted_job` scans `app_local_data_dir()/jobs/*/job_state.json` for Running/Paused/Failed jobs with a live source → *"Resume Interrupted Job (Chunk N / M)"* with Resume / Discard. Cancelled jobs are never offered.

### Preview Studio
- [x] **Era preset metallic cards** — brushed-metal plates, amber selected edge + reel rivet (UI LOCK Concept A + hybrid).
- [x] **Custom Director sliders** — Deblock/Denoise/Sharpness/Contrast(80–130)/Saturation(80–150)/Grain, `DEFAULT_SLIDERS` start; the *same* chain builder feeds preview and encode (no drift).
- [x] **15 s SplitCompare** — one clock, frame-exact ±1 frame; **Concept B fullscreen toggle (button + `F`)** and **floating translucent slider bar** (blurred pill with play/pause, time, split scrub) while fullscreen.
- [x] **Quick-Jump** — 16 points, batch 4 (fold-in 3), Mid/Dark/Close-up landmarks on the timeline.
- [x] **Estimator + budget chips** — `Auto Balanced · 3 GB · 4 GB · 6 GB · Custom` beside live *Est. typical* **and** *Hard Max Size Cap* (locked decision). Chip ≤ budget enforced by fold-in 1 math.
- [x] **Shortcuts** — `Space` play/pause, `←/→` ±1 frame (Shift ±1 s), `F` fullscreen — document-level, skipped when a form control has focus.

### Encode & Telemetry
- [x] **Concept C chunk grid `01..36`** — Done (green) / Active (amber pulse) / Pending / Failed, numbered squares, legend.
- [x] **Live FPS / ETA / temp-disk bar** — from `-progress pipe:2` blocks (≈0.5 s) via Tauri `job-event` — **zero polling**; overall % from verified chunk durations + current `out_time`.
- [x] **Push-only events** — `JobEvent{progress, chunks, log, finished}`; `chunks` snapshot on every transition; `Finished` always emitted (even on `?`-propagated errors).
- [x] **Pause After Current Chunk** — shared `Arc<AtomicBool>`, honored between chunks (never mid-frame); state persists; Resume continues from the exact chunk.
- [x] **Cancel** — pause flag + kill current ffmpeg PID (`taskkill /T /F` / `kill -TERM`) + watcher purges temp chunks and marks `failed/cancelled by user`.
- [x] **Eco / Balanced / Full Speed** — policy chosen before start, persisted, applied per child via `priority::apply_to_pid`.
- [x] **Collapsible FFmpeg log drawer** — bottom `<details>` drawer; real stderr lines only (progress keys stripped by `telemetry::is_progress_line`), capped at ~900 lines.

### Done screen
- [x] Open output folder (`reveal_output` → Explorer `/select`), verification summary (frames/duration from the terminal `chunks` event), **Start next movie** (full reset + re-scan for interruptions).

### Cross-cutting
- [x] Window usable at **1366×768** (max-w-6xl = 1152 px, dense grids, no fixed heights).
- [x] **No placeholder "4K" labels**; 1080p + native fps everywhere (header, target stats, done screen).
- [x] Read-only source throughout; temp purge only after final verification (stitch → verify → purge).
- [x] UI LOCK respected: charcoal `#1A1512` / amber `#E8A33D` / cream `#F2E8D5`, serif display + Inter, grain ≤ 1 %, numbered chunk grid, fullscreen preview toggle.

---

## 3. Fold-in verification (Gate 4 → 5)

| # | Fold-in | Where | State |
|---|---|---|---|
| 1 | Hard Max Size Cap ≤ chosen budget, decimal GB everywhere | `encoder.rs::compute_vbv` budget branch + tests (`cap ≤ budget`, worked example 9000 s/192 kbps/3 GB → 2421 kbps), `estimator.rs`, `preview_smoke`, UI chips show both numbers | ✅ `38ed7b4` |
| 2 | Preview path = `app.path().app_local_data_dir()` matching `$APPLOCALDATA/preview/**/*`; CSP `media-src 'self' asset: http://asset.localhost https://asset.localhost`; purge on movie switch + encode start | `tauri.conf.json` CSP + scope, `preview.rs::purge`, `commands.rs::clear_preview`, App calls `clearPreview()` on probe, `start_job`/`resume_job` purge before spawn | ✅ `38ed7b4` + `b52b3a0` |
| 3 | Quick-jump 16 points / batch 4 (HDD-safe) | `preview.rs` consts + tests, `Timeline` copy, PLAN §4.7 records | ✅ `38ed7b4` |

---

## 4. Architecture notes (for review)

- **Zero polling (§3.2):** ffmpeg runs with `-progress pipe:2 -nostats`; a dedicated stderr reader thread parses `progress=` blocks into `JobEvent::Progress` and forwards everything else as `JobEvent::Log` (40-line tail kept for error messages). The runner emits a full `chunks` snapshot on every phase transition. The React side has exactly **one** `listen("job-event")` for the app lifetime.
- **One job at a time:** `ActiveJob(Arc<Mutex<Option<JobHandle>>>)` — the runner thread clears its own slot when it finishes (no self-join); terminal `Finished{complete|paused|failed}` is always emitted after a final `chunks` snapshot.
- **Resume:** work dir = `app_local_data_dir()/jobs/job_<unix>/` holding `job_state.json` + `chunks/`. Resume reopens the plan (no re-probe, no re-split), clears the pause flag, and `run()` continues from the first non-done chunk; a `Failed` job resets to `Running` for retry.
- **Encoder locked per job** (Fix 2): `detect_and_cache` runs once inside `start_job`; the chosen encoder is persisted in `job_state.json` and reused for every chunk and the stitch.
- **Track toggles:** `subs_mapped = include_subs && !probe.subtitles.is_empty()` gates `-map 1:s?`/`-c:s copy`/`mov_text` vs `-movflags +faststart`; output container follows the toggle; verification fails if the output disagrees with the toggle in either direction.
- **Preview/encode parity:** `commands::build_chain` is the single filtergraph builder used by both `render_preview` and `start_job`.

---

## 5. Evidence

- `npm run build` (tsc + vite) green — `dist/assets/index-*.js` ≈ 284.68 kB / 84.64 kB gzip.
- CI: `38ed7b4` run `49529208842` **success**; `b52b3a0` run `49531850530` failed on one `E0308` (`Option<&String>` vs `Option<&str>` in `build_chain` — fixed in `c675dcf`); **`c675dcf` run `49533772864` success on Linux + Windows** (compile + unit + smoke).
- Phase 4 evidence still green: preview_smoke 18/18, chunk_smoke, P2 smoke, cargo test (43).

## 6. Acceptance criteria (user to verify at review)

- [ ] Full flow works end-to-end on a 10-minute test movie with the chosen UI concept.
- [ ] All telemetry updates live (no polling, no frozen UI during encode).
- [ ] UI matches the approved mockup (side-by-side review with user).
- [ ] Keyboard + mouse usable; no layout breakage at 1366×768 (minimum window).

**Gate 5:** User approves the UI → unlocks Phase 6 (packaging, multi-GB stress, Smart TV QA).

---

*STOP — Phase 6 remains locked pending Gate 5 approval.*
