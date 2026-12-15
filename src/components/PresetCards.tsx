// SPDX-FileCopyrightText: 2026 lord007bit
// SPDX-License-Identifier: GPL-3.0-or-later

/* Era preset cards — metallic film-reel aesthetic (UI LOCK, Gate 1 hybrid).
 *
 * Each card is a brushed-metal plate with an inset highlight and an amber
 * edge when selected. The Custom Director card switches the panel below to
 * sliders (Phase 5 scope: preset cards + Custom Director sliders).
 */
import type { Preset } from "../api/tauri";

interface Props {
  presets: Preset[];
  selected: string;
  onSelect: (id: string) => void;
}

const metalPlate: React.CSSProperties = {
  background:
    "linear-gradient(158deg, #2b2521 0%, #221d19 42%, #1d1815 78%, #241f1b 100%)",
  boxShadow:
    "inset 0 1px 0 rgba(242,232,213,0.09), inset 0 -1px 0 rgba(0,0,0,0.55), 0 2px 6px rgba(0,0,0,0.45)",
};

export default function PresetCards({ presets, selected, onSelect }: Props) {
  return (
    <div className="grid grid-cols-2 gap-3 md:grid-cols-4">
      {presets.map((p) => {
        const active = p.id === selected;
        return (
          <button
            key={p.id}
            type="button"
            onClick={() => onSelect(p.id)}
            className="group relative flex flex-col gap-1.5 rounded-md border p-3 text-left transition"
            style={{
              ...metalPlate,
              borderColor: active ? "var(--fs-amber)" : "var(--fs-border)",
              outline: active ? "1px solid rgba(232,163,61,0.45)" : "none",
              outlineOffset: "1px",
            }}
          >
            {/* reel rivet */}
            <span
              className="absolute top-2 right-2 h-2 w-2 rounded-full"
              style={{
                background: active ? "var(--fs-amber)" : "rgba(242,232,213,0.22)",
                boxShadow: active
                  ? "0 0 6px rgba(232,163,61,0.9)"
                  : "inset 0 1px 1px rgba(0,0,0,0.6)",
              }}
            />
            <span
              className="text-[10px] tracking-[0.18em] uppercase"
              style={{ color: active ? "var(--fs-amber)" : "var(--fs-muted)" }}
            >
              {p.era}
            </span>
            <span
              className="fs-display text-sm leading-tight font-semibold"
              style={{ color: "var(--fs-cream)" }}
            >
              {p.name}
            </span>
            <span
              className="fs-mono truncate text-[10px]"
              style={{ color: "var(--fs-muted)" }}
              title={p.custom ? "Custom Director Mode — sliders" : p.default_shader}
            >
              {p.custom ? "sliders → live chain" : p.default_shader}
            </span>
            <span
              className="mt-1 self-start rounded border px-1.5 py-px text-[9px] tracking-widest uppercase"
              style={{
                borderColor: active ? "var(--fs-amber)" : "var(--fs-border)",
                color: active ? "var(--fs-amber)" : "var(--fs-muted)",
              }}
            >
              {p.custom ? "Custom" : `${p.steps.length} steps`}
            </span>
          </button>
        );
      })}
      {presets.length === 0 && (
        <p className="text-sm" style={{ color: "var(--fs-muted)" }}>
          loading presets.json…
        </p>
      )}
    </div>
  );
}
