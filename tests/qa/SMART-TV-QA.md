# FilmSutra — Smart TV & Real-Movie QA Checklist (Phase 6)

> Companion to the automated matrix (`cargo run --bin qa_smoke` — 4:3 /
> 2.39:1 / 23.976 / 25 fps PAL / dual-audio / subtitled MKV vs faststart
> MP4, green in CI). This checklist covers what only **real 2–3.5 h movies
> and real TVs** can prove.
>
> **Fixtures:** `tests/qa/make-fixtures.ps1` (synthetic clips, all shapes).
> **Build:** `scripts/build-installer.ps1` → NSIS installer + portable ZIP.

## A. Pre-flight (once per release candidate)

- [ ] `scripts/fetch-ffmpeg.ps1 -PrintHash` → SHA-256 pasted into `$PinnedSha256` (no empty pin at release).
- [ ] `scripts/build-installer.ps1` completes **without** `-SkipSidecarCheck` (libplacebo hard-fail guard passed).
- [ ] About dialog shows the pinned FFmpeg version + expected `configuration:` line (libplacebo present).
- [ ] App icon correct everywhere: exe, taskbar, Start menu, installer, uninstaller.
- [ ] Airplane-mode test: install → probe → preview → encode start (zero network).

## B. Install matrix (Windows 11)

| # | Artifact | Check |
|---|----------|-------|
| B1 | NSIS installer | installs per-user (**no admin UAC**), no PATH changes, no services |
| B2 | NSIS uninstall | removes app; leaves ` %LOCALAPPDATA%\com.filmsutra.app\jobs` intact (resumable jobs survive) |
| B3 | Portable ZIP | runs from USB stick; FFmpeg resolved next to exe; shaders found (`<exe>/shaders`) |
| B4 | Both | no console window flash; no writes to the source folder ever |

## C. Real-movie pipeline (each of your 2–3.5 h films)

Shapes to cover across the set (mix and match — 3–4 films is enough):

- [ ] **4:3** SD master (e.g. restored Hindi classic) → output 1440×1080-ish, no bars, no stretch
- [ ] **2.39:1** wide Hollywood → letterbox preserved proportionally (fit ≤1920×1080, `setsar=1`)
- [ ] **23.976 fps** source → output `avg_frame_rate` = 24000/1001 (no 24.000 rounding)
- [ ] **25 fps PAL** source → output 25/1 exactly
- [ ] **Dual audio** (e.g. Hindi + English) → both tracks present, in order, sync intact
- [ ] **Subtitled MKV** (soft subs) → `include_subs` ON → MKV with `-c:s copy`/mov_text path
- [ ] **Subs OFF** → MP4 `+faststart` (moov first — verify in the Done screen folder on the TV)
- [ ] Interlaced source (if available) → `bwdif` path, no combing after upscale

Per film:

- [ ] Quick-jump landmarks sane (Mid / Dark / Close-up land on sensible frames)
- [ ] Split-screen preview frame-aligned at ±1 frame; `F` fullscreen + floating slider usable
- [ ] Budget chip (3/4/6 GB) → Hard Max Size Cap ≤ chip; final file ≤ cap
- [ ] Pause after chunk → quit → relaunch → **Resume banner** → completes from same chunk
- [ ] Kill the app mid-chunk (Task Manager) → relaunch → resume → seam invisible
- [ ] Cancel & Exit → no `ffmpeg.exe` left in Task Manager; temp chunks purged; banner does **not** offer the cancelled job
- [ ] Close-window prompt appears while encoding; all three choices behave (Pause & Exit auto-closes at boundary; Cancel & Exit kills FFmpeg; Keep Running continues)
- [ ] Machine does **not** sleep during encode (system stays awake; display may sleep) and **does** sleep after pause/finish
- [ ] Stitch seam: scrub across every chunk boundary — zero duplicated/missing frames, no audio click
- [ ] A/V sync at start, middle, and end (≤ 40 ms drift by ear + clap test)
- [ ] Source file hash/size unchanged after the whole run
- [ ] Temp purged only after final verification; Done screen "Open output folder" works

## D. Smart TV matrix (4K TVs, native USB/HTML5 player or HDMI stick)

Play the **same output files** (faststart MP4 + subtitled MKV) on:

| TV | MP4 plays | MP4 seek/fwd | MKV plays | subs render | audio sync | notes |
|----|-----------|--------------|-----------|-------------|------------|-------|
| Samsung (Tizen) | [ ] | [ ] | [ ] | [ ] | [ ] | |
| LG (webOS) | [ ] | [ ] | [ ] | [ ] | [ ] | |
| Sony (Google TV) | [ ] | [ ] | [ ] | [ ] | [ ] | |
| Mi / OnePlus | [ ] | [ ] | [ ] | [ ] | [ ] | |

- [ ] Fast-forward across a former chunk boundary on the TV (no stall, no desync)
- [ ] 2.39:1 file: no forced stretching to 16:9 by the TV (SAR honored)
- [ ] Dual-audio file: track switch works from the TV remote
- [ ] Subtitled MKV: soft subs toggle works; if the TV refuses MKV subs, document which TV (fallback = MP4 + `mov_text` or sidecar SRT)

## E. Thermals & performance (iGPU laptop)

- [ ] **Eco** completes a 30-min slice without thermal throttle crashes (fans audible but stable)
- [ ] **Balanced** default: encode FPS within ±20 % of the estimator's implied rate
- [ ] **Full Speed** usable when plugged in; no BSOD/driver reset over a full film
- [ ] Temp-disk bar accurate (staging ≤ ~2× peak, free space honored at 2.2× pre-flight)

## F. Sign-off

- [ ] All section boxes ticked or explicitly waived with notes
- [ ] `GATE-6-REPORT.md` evidence attached (screenshots: About, chunk grid, Done, TV playback)
- [ ] User release approval → ship

*STOP — Gate 6 is the final Windows 11 + Smart TV release sign-off.*
