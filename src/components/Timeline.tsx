// SPDX-FileCopyrightText: 2026 lord007bit
// SPDX-License-Identifier: GPL-3.0-or-later

/* Source timeline with quick-jump landmarks (PLAN §4.7 + Gate 4 fold-in 4).
 *
 * Film-strip styling (perforations top/bottom, amber playhead). Click or
 * drag to pick the PREVIEW timestamp — rendering happens on demand, so a
 * seek here selects where the next 15 s pair is cut from. The three
 * quick-jump chips come from the backend's 24-point scan across the middle
 * 60% (credits skipped): Mid, Dark, Close-up.
 */
import { useCallback, useRef, useState } from "react";
import type { QuickJump } from "../api/tauri";

interface Props {
  duration: number;
  position: number;
  onSeek: (t: number) => void;
  quickJump?: QuickJump | null;
  onJump?: (kind: "mid" | "dark" | "closeup") => void;
}

const fmt = (s: number) => {
  if (!Number.isFinite(s) || s < 0) s = 0;
  const h = Math.floor(s / 3600);
  const m = Math.floor((s - h * 3600) / 60);
  const sec = Math.floor(s - h * 3600 - m * 60);
  return h > 0
    ? `${h}:${String(m).padStart(2, "0")}:${String(sec).padStart(2, "0")}`
    : `${m}:${String(sec).padStart(2, "0")}`;
};

const perfStyle: React.CSSProperties = {
  backgroundImage:
    "repeating-linear-gradient(90deg, transparent 0 10px, rgba(242,232,213,0.22) 10px 18px, transparent 18px 28px)",
};

export default function Timeline({ duration, position, onSeek, quickJump, onJump }: Props) {
  const stripRef = useRef<HTMLDivElement>(null);
  const [scrubbing, setScrubbing] = useState(false);

  const seekFromEvent = useCallback(
    (clientX: number) => {
      const rect = stripRef.current?.getBoundingClientRect();
      if (!rect || duration <= 0) return;
      const frac = Math.max(0, Math.min(1, (clientX - rect.left) / rect.width));
      onSeek(frac * duration);
    },
    [duration, onSeek],
  );

  const pct = duration > 0 ? Math.max(0, Math.min(100, (position / duration) * 100)) : 0;
  const qj = quickJump ?? null;

  const chip = (kind: "mid" | "dark" | "closeup", label: string, t: number | null, note?: string) => (
    <button
      key={kind}
      disabled={!onJump || t === null}
      onClick={() => t !== null && onJump?.(kind)}
      className="flex flex-col items-start gap-0.5 rounded border px-2.5 py-1 text-left disabled:opacity-40"
      style={{
        borderColor: t !== null && Math.abs(position - t) < 0.5 ? "var(--fs-amber)" : "var(--fs-border-strong)",
        background: "var(--fs-bg)",
      }}
    >
      <span className="text-[10px] tracking-widest uppercase" style={{ color: "var(--fs-muted)" }}>
        {label}
      </span>
      <span className="fs-mono text-xs" style={{ color: t !== null ? "var(--fs-amber)" : "var(--fs-muted)" }}>
        {t !== null ? fmt(t) : "—"}
        {note ? ` · ${note}` : ""}
      </span>
    </button>
  );

  return (
    <div className="flex flex-col gap-2">
      {/* Film strip */}
      <div className="overflow-hidden rounded border" style={{ borderColor: "var(--fs-border)", background: "#120f0d" }}>
        <div className="h-2.5" style={perfStyle} />
        <div
          ref={stripRef}
          role="slider"
          aria-label="Source position"
          aria-valuemin={0}
          aria-valuemax={Math.max(duration, 0)}
          aria-valuenow={position}
          tabIndex={0}
          onPointerDown={(e) => {
            (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
            setScrubbing(true);
            seekFromEvent(e.clientX);
          }}
          onPointerMove={(e) => scrubbing && seekFromEvent(e.clientX)}
          onPointerUp={() => setScrubbing(false)}
          onKeyDown={(e) => {
            if (e.key === "ArrowLeft") onSeek(Math.max(0, position - (e.shiftKey ? 30 : 1)));
            if (e.key === "ArrowRight") onSeek(Math.min(duration, position + (e.shiftKey ? 30 : 1)));
          }}
          className="relative h-9 cursor-pointer"
          style={{
            background:
              "linear-gradient(180deg, rgba(232,163,61,0.10), rgba(232,163,61,0.03) 60%, rgba(0,0,0,0.25))",
          }}
        >
          {/* progress */}
          <div className="absolute top-0 bottom-0 left-0" style={{ width: `${pct}%`, background: "rgba(232,163,61,0.18)" }} />
          {/* playhead */}
          <div
            className="absolute top-0 bottom-0 w-0.5"
            style={{ left: `${pct}%`, background: "var(--fs-amber)", boxShadow: "0 0 6px rgba(232,163,61,0.8)" }}
          />
          {/* landmark ticks */}
          {qj &&
            (
              [
                ["mid", qj.mid_s],
                ["dark", qj.dark_s],
                ["closeup", qj.closeup_s],
              ] as const
            ).map(([kind, t]) => (
              <div
                key={kind}
                className="absolute bottom-0 w-px"
                title={`${kind} @ ${fmt(t)}`}
                style={{ left: `${(t / Math.max(duration, 0.01)) * 100}%`, height: "60%", background: "var(--fs-red)" }}
              />
            ))}
          <span
            className="fs-mono absolute top-1/2 left-2 -translate-y-1/2 text-[10px]"
            style={{ color: "var(--fs-cream)" }}
          >
            {fmt(position)} / {fmt(duration)}
          </span>
        </div>
        <div className="h-2.5" style={perfStyle} />
      </div>

      {/* Quick-jump chips (fold-in 4) */}
      <div className="flex flex-wrap items-center gap-2">
        <span className="text-[10px] tracking-widest uppercase" style={{ color: "var(--fs-muted)" }}>
          Quick jump
        </span>
        {chip("mid", "Mid 50%", qj?.mid_s ?? null)}
        {chip("dark", "Dark", qj ? qj.dark_s : null, qj ? (qj.dark_is_dark ? `${qj.dark_luma.toFixed(0)} luma` : "darkest") : undefined)}
        {chip("closeup", "Close-up", qj?.closeup_s ?? null)}
        {!qj && (
          <span className="text-[11px]" style={{ color: "var(--fs-muted)" }}>
            run a scan to find dark / close-up scenes (16 probes · middle 60%, credits skipped)
          </span>
        )}
        {qj && (
          <span className="text-[11px]" style={{ color: "var(--fs-muted)" }}>
            {qj.sampled}/{qj.points} points · {qj.elapsed_ms} ms
          </span>
        )}
      </div>
    </div>
  );
}
