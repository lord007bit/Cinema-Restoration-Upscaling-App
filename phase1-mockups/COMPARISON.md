# FilmSutra — Phase 1 UI Concept Comparison Sheet (Gate 1)

> 6 mockups, each 1920×1080, in `phase1-mockups/`. Every concept shows the same app flow — split-screen compare, preset selection, chunk telemetry — expressed in a genuinely different visual language (not palette swaps). Pick **one concept** or a **hybrid** (e.g. "A layout + D palette"). Your pick becomes `tokens.css` + component specs in Phase 5. **No frontend code until you pick.**

## At a glance

| | **A — Projection Booth** | **B — Studio Minimal** | **C — Film Lab** |
|---|---|---|---|
| **File** | `concept-a-projection-booth.png` | `concept-b-studio-minimal.png` | `concept-c-film-lab.png` |
| **Palette** | Deep charcoal `#1A1512`, amber `#E8A33D`, cream `#F2E8D5`, faded red `#8B2E2E` | Near-black `#0A0A0B`, white, electric blue `#3B82F6` | Lab off-white `#F4F1EA`, ink `#1C1C1A`, signal green `#2E7D32`, amber `#B7791F` |
| **Type** | Serif display + clean sans, 3% film grain | Inter/SF Pro only, hairline dividers | JetBrains Mono telemetry + Space Grotesk headings |
| **Layout** | Left film-strip chunk rail · center 2.39:1 stage · right reel-can presets · perforated timeline | Single column, full-bleed preview, floating glass slider bar | Dense instrument grid: waveform, signal stats, chunk-cell map, live log drawer |
| **Mood** | Nostalgic single-screen theatre warmth | Premium calm, "nothing in the way" | Precision engineering, everything quantified |
| **Best for** | The product's identity — restoration as craft | Users who want zero friction | Power users who want every number |

| | **D — Neon Noir** | **E — Analog Warmth** | **F — Swiss Precision** |
|---|---|---|---|
| **File** | `concept-d-neon-noir.png` | `concept-e-analog-warmth.png` | `concept-f-swiss-precision.png` |
| **Palette** | Black `#050508`, neon cyan `#22D3EE`, magenta `#E879F9`, deep purple `#1E1B4B` | Cream `#FAF3E3`, burnt orange `#D35400`, teal `#1ABC9C`, brown `#5D4037` | Pure mono `#000/#FFF/#F5F5F5`, one red `#E30613` |
| **Type** | Bold condensed display + Inter, glow on active states | Rounded sans (Nunito/Quicksand) + scanline texture | Helvetica-style grotesk, 8pt grid, tabular figures |
| **Layout** | Widescreen hero, floating neon telemetry chips, glowing segmented chunk timeline | Rounded cards, big touch targets, VHS-spine presets, tracking-line divider, cassette chunk icons | Asymmetric editorial grid, giant "14 / 32" numerals, typographic preset index |
| **Mood** | Night-time theatrical, highest energy | Friendly, family-friendly nostalgia | Bauhaus, most "designed" |
| **Best for** | Movie-magic showpiece | Non-technical / family users | Design purists, cold precision |

## Recommendation

- **Best fit for the brand:** **A — Projection Booth**. It is the only concept where the *identity* (film reel, projection booth, Indian single-screen heritage) carries the interface, matching FilmSutra's name and the 70s–2010s source material. It also presents the split-screen stage like a cinema screen — the product's core moment.
- **Safest:** **B — Studio Minimal** — easiest to implement cleanly, scales best to Settings/Logs/error states, lowest risk of visual fatigue over a 3-hour encode session.
- **Most distinctive:** **D — Neon Noir** — memorable, but highest gimmick risk; glow effects add UI implementation cost.
- **Hybrid suggestion:** **A's layout** (film-strip rail + reel-can presets + perforated timeline) with **B's restraint** (less texture, cleaner type) if you like A's identity but worry about warmth becoming clutter.

## Known mockup notes

- Mockup copy shows "4K" in a few telemetry labels (image-generation artifact). The shipped product targets **1080p native 24fps** per PLAN.md §4.2 — final UI copy will read 1080p.
- Slider/preset labels are indicative; exact controls are fixed by PLAN.md §4.3 (Deblock, Denoise, Sharpness, Contrast, Saturation, Grain, Codec, Frame Rate).

## Gate 1 checklist

- [ ] User picks **1 concept** or a **hybrid** (e.g. "A layout + D palette")
- [ ] Confirm icon direction + app name **FilmSutra** (already locked)
- [ ] → Unlocks **Phase 2** (Rust/FFmpeg core pipeline)
