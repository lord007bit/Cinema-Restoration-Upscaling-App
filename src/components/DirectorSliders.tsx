// SPDX-FileCopyrightText: 2026 lord007bit
// SPDX-License-Identifier: GPL-3.0-or-later

/* Custom Director Mode sliders (PLAN §1.4) — Phase 5.
 *
 * Six range inputs feed the backend's DirectorSliders struct; the Preview
 * Studio re-renders with the identical chain the encode will use.
 * Ranges: deblock/denoise/sharpness/grain 0–100, contrast 80–130,
 * saturation 80–150 (backend clamps to filter-safe values).
 */
import type { DirectorSliders } from "../api/tauri";

interface Props {
  value: DirectorSliders;
  onChange: (v: DirectorSliders) => void;
}

/** Filmic starting point — matches the backend's chain defaults. */
export const DEFAULT_SLIDERS: DirectorSliders = {
  deblock: 40,
  denoise: 20,
  sharpness: 50,
  contrast: 105,
  saturation: 105,
  grain: 30,
};

const SLIDERS: {
  key: keyof DirectorSliders;
  label: string;
  min: number;
  max: number;
  hint: string;
}[] = [
  { key: "deblock", label: "Deblock", min: 0, max: 100, hint: "mosquito/ringing cleanup" },
  { key: "denoise", label: "Denoise", min: 0, max: 100, hint: "grain & noise reduction" },
  { key: "sharpness", label: "Sharpness", min: 0, max: 100, hint: "post-upscale detail" },
  { key: "contrast", label: "Contrast", min: 80, max: 130, hint: "filmic density" },
  { key: "saturation", label: "Saturation", min: 80, max: 150, hint: "colour era weight" },
  { key: "grain", label: "Film grain", min: 0, max: 100, hint: "≤ 1% opacity, never blocks" },
];

export default function DirectorSliders({ value, onChange }: Props) {
  return (
    <div
      className="rounded-lg border p-4"
      style={{ background: "var(--fs-surface)", borderColor: "var(--fs-border)" }}
    >
      <header className="mb-3 flex items-center justify-between">
        <h2 className="fs-display text-sm tracking-widest uppercase" style={{ color: "var(--fs-amber)" }}>
          Custom Director Mode
        </h2>
        <span className="text-[11px]" style={{ color: "var(--fs-muted)" }}>
          preset shader · identical chain at encode
        </span>
      </header>
      <div className="grid grid-cols-2 gap-x-6 gap-y-3 md:grid-cols-3">
        {SLIDERS.map(({ key, label, min, max, hint }) => (
          <label key={key} className="flex flex-col gap-1">
            <span className="flex items-baseline justify-between text-[11px] tracking-wide uppercase" style={{ color: "var(--fs-muted)" }}>
              {label}
              <span className="fs-mono" style={{ color: "var(--fs-amber)" }}>
                {value[key]}
              </span>
            </span>
            <input
              type="range"
              min={min}
              max={max}
              value={value[key]}
              onChange={(e) => onChange({ ...value, [key]: Number(e.target.value) })}
              className="w-full accent-[var(--fs-amber)]"
              title={hint}
            />
          </label>
        ))}
      </div>
      <p className="mt-2 text-[11px]" style={{ color: "var(--fs-muted)" }}>
        The exact slider chain is what the encode runs — preview and final share one builder.
      </p>
    </div>
  );
}
