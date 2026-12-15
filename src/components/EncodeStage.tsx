// SPDX-FileCopyrightText: 2026 lord007bit
// SPDX-License-Identifier: GPL-3.0-or-later

/* Encode & Telemetry stage (Phase 5 · Concept C).
 *
 * - Chunk grid `01..36`: Done / Active / Pending / Failed — fed by push-only
 *   `chunks` events (zero polling, §3.2).
 * - Live FPS / ETA / temp-disk bar from `progress` events (one ≈ 0.5 s).
 * - Pause After Current Chunk, Cancel, and a collapsible FFmpeg log drawer
 *   fed by `log` events (progress keys are stripped backend-side).
 */
import { useEffect, useRef } from "react";
import type { ChunkInfo, JobSummary } from "../api/tauri";

export interface LiveProgress {
  chunk_index: number;
  chunk_total: number;
  frame: number;
  fps: number;
  out_time_s: number;
  chunk_duration_s: number;
  temp_bytes: number;
  free_bytes: number;
}

interface Props {
  job: JobSummary;
  chunks: ChunkInfo[];
  phase: string;
  progress: LiveProgress | null;
  logs: string[];
  sourceFps: number;
  jobError: string | null;
  onPause: () => void;
  onCancel: () => void;
  onResume: () => void;
  onBack: () => void;
  notice?: string | null;
}

const fmtEta = (s: number) => {
  if (!Number.isFinite(s) || s < 0) return "—";
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const sec = Math.floor(s % 60);
  return h > 0 ? `${h}h ${m}m` : m > 0 ? `${m}m ${sec}s` : `${sec}s`;
};

const fmtBytes = (b: number) =>
  b >= 1e9 ? `${(b / 1e9).toFixed(2)} GB` : `${(b / 1e6).toFixed(0)} MB`;

function ChunkGrid({ chunks, activeIndex }: { chunks: ChunkInfo[]; activeIndex: number }) {
  return (
    <div className="grid gap-1.5" style={{ gridTemplateColumns: "repeat(auto-fill, minmax(46px, 1fr))" }}>
      {chunks.map((c, i) => {
        const active = c.status === "encoding" || c.status === "verifying" || i === activeIndex && c.status !== "done";
        const bg =
          c.status === "done"
            ? "rgba(90,140,90,0.35)"
            : c.status === "failed"
              ? "var(--fs-red)"
              : active
                ? "rgba(232,163,61,0.30)"
                : "rgba(242,232,213,0.05)";
        const border =
          c.status === "done"
            ? "rgba(120,180,120,0.6)"
            : active
              ? "var(--fs-amber)"
              : "var(--fs-border)";
        return (
          <div
            key={c.index}
            title={`Chunk ${String(c.index + 1).padStart(2, "0")} · ${c.start_s.toFixed(0)}–${c.end_s.toFixed(0)}s · ${c.status}`}
            className="fs-mono flex h-8 items-center justify-center rounded-sm border text-[11px] transition"
            style={{
              background: bg,
              borderColor: border,
              color: active ? "var(--fs-amber)" : "var(--fs-cream)",
              animation: active ? "fspulse 1.4s ease-in-out infinite" : undefined,
            }}
          >
            {String(c.index + 1).padStart(2, "0")}
          </div>
        );
      })}
    </div>
  );
}

function LogDrawer({ logs }: { logs: string[] }) {
  const boxRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const el = boxRef.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [logs]);
  return (
    <div
      className="rounded-lg border"
      style={{ background: "var(--fs-bg)", borderColor: "var(--fs-border)" }}
    >
      <details open>
        <summary
          className="cursor-pointer px-4 py-2 text-[11px] tracking-widest uppercase select-none"
          style={{ color: "var(--fs-muted)" }}
        >
          FFmpeg log ({logs.length} lines)
        </summary>
        <div
          ref={boxRef}
          className="fs-mono h-40 overflow-y-auto px-4 pb-3 text-[11px] leading-relaxed whitespace-pre-wrap"
          style={{ color: "var(--fs-cream)", opacity: 0.85 }}
        >
          {logs.length === 0 ? (
            <span style={{ color: "var(--fs-muted)" }}>waiting for encoder output…</span>
          ) : (
            logs.join("\n")
          )}
        </div>
      </details>
    </div>
  );
}

export default function EncodeStage({
  job,
  chunks,
  phase,
  progress,
  logs,
  sourceFps,
  jobError,
  onPause,
  onCancel,
  onResume,
  onBack,
  notice,
}: Props) {
  const doneCount = chunks.filter((c) => c.status === "done").length;
  const total = chunks.length || job.chunks_total;
  const activeIndex = progress?.chunk_index ?? chunks.findIndex((c) => c.status === "encoding");

  // Overall progress: finished chunk durations + this chunk's out_time.
  const doneSeconds = chunks
    .filter((c) => c.status === "done")
    .reduce((s, c) => s + (c.duration_s ?? c.end_s - c.start_s), 0);
  const processed = doneSeconds + (progress?.out_time_s ?? 0);
  const totalS = chunks.length
    ? chunks[chunks.length - 1].end_s
    : 0;
  const pct = totalS > 0 ? Math.min(100, (processed / totalS) * 100) : (doneCount / Math.max(total, 1)) * 100;

  // ETA ≈ remaining input seconds at the current encode rate.
  const fps = progress && progress.fps > 0 ? progress.fps : 0;
  const remaining = Math.max(0, totalS - processed);
  const eta = fps > 0 && sourceFps > 0 ? (remaining * sourceFps) / fps : NaN;

  const tempPct =
    progress && progress.free_bytes > 0
      ? Math.min(100, (progress.temp_bytes / (progress.temp_bytes + progress.free_bytes)) * 100)
      : 0;

  const running = phase === "running" || phase === "stitching";
  const paused = phase === "paused";
  const failed = phase === "failed" || !!jobError;

  return (
    <div className="flex flex-col gap-4">
      {/* Header: identity + phase badge + controls */}
      <section
        className="rounded-lg border p-4"
        style={{ background: "var(--fs-surface)", borderColor: "var(--fs-border)" }}
      >
        <div className="flex flex-wrap items-center gap-3">
          <h2 className="fs-display text-sm tracking-widest uppercase" style={{ color: "var(--fs-amber)" }}>
            Encode
          </h2>
          <span
            className="rounded border px-2 py-0.5 text-[10px] font-semibold tracking-widest uppercase"
            style={{
              borderColor: failed ? "var(--fs-red)" : paused ? "var(--fs-cream)" : "var(--fs-amber)",
              color: failed ? "#f0b7b7" : paused ? "var(--fs-cream)" : "var(--fs-amber)",
            }}
          >
            {failed ? "failed" : phase}
          </span>
          <span className="fs-mono truncate text-[11px]" style={{ color: "var(--fs-muted)" }}>
            {job.source}
          </span>
          <div className="ml-auto flex items-center gap-2">
            {running && (
              <>
                <button
                  onClick={onPause}
                  className="rounded border px-3 py-1.5 text-xs"
                  style={{ borderColor: "var(--fs-border-strong)", color: "var(--fs-cream)" }}
                >
                  Pause after chunk
                </button>
                <button
                  onClick={onCancel}
                  className="rounded border px-3 py-1.5 text-xs"
                  style={{ borderColor: "var(--fs-red)", color: "#f0b7b7" }}
                >
                  Cancel
                </button>
              </>
            )}
            {paused && (
              <button
                onClick={onResume}
                className="rounded px-4 py-1.5 text-xs font-medium"
                style={{ background: "var(--fs-amber)", color: "#1a1512" }}
              >
                Resume
              </button>
            )}
            {(failed || (!running && !paused)) && (
              <button
                onClick={onBack}
                className="rounded border px-3 py-1.5 text-xs"
                style={{ borderColor: "var(--fs-border-strong)", color: "var(--fs-cream)" }}
              >
                Back
              </button>
            )}
          </div>
        </div>

        {jobError && (
          <div
            className="mt-3 rounded border px-3 py-2 text-sm"
            style={{ borderColor: "var(--fs-red)", color: "#f0b7b7" }}
          >
            {jobError}
            {jobError.includes("cancelled") ? "" : " — you can retry from the banner on Import."}
          </div>
        )}
        {notice && (
          <p className="mt-3 text-xs" style={{ color: "var(--fs-muted)" }}>
            {notice}
          </p>
        )}
      </section>

      <div className="grid gap-4 lg:grid-cols-[1fr_320px]">
        {/* Chunk grid */}
        <section
          className="rounded-lg border p-4"
          style={{ background: "var(--fs-surface)", borderColor: "var(--fs-border)" }}
        >
          <header className="mb-3 flex items-center justify-between">
            <h3 className="fs-display text-xs tracking-widest uppercase" style={{ color: "var(--fs-amber)" }}>
              Chunks {doneCount} / {total}
            </h3>
            <div className="flex items-center gap-3 text-[10px]" style={{ color: "var(--fs-muted)" }}>
              <span><i className="inline-block h-2 w-2 rounded-sm" style={{ background: "rgba(120,180,120,0.8)" }} /> done</span>
              <span><i className="inline-block h-2 w-2 rounded-sm" style={{ background: "var(--fs-amber)" }} /> active</span>
              <span><i className="inline-block h-2 w-2 rounded-sm" style={{ background: "rgba(242,232,213,0.2)" }} /> pending</span>
            </div>
          </header>
          <ChunkGrid chunks={chunks} activeIndex={activeIndex} />
        </section>

        {/* Telemetry */}
        <section
          className="flex flex-col gap-4 rounded-lg border p-4"
          style={{ background: "var(--fs-surface)", borderColor: "var(--fs-border)" }}
        >
          <h3 className="fs-display text-xs tracking-widest uppercase" style={{ color: "var(--fs-amber)" }}>
            Telemetry
          </h3>
          <div className="flex items-baseline justify-between">
            <span className="text-[11px] tracking-wide uppercase" style={{ color: "var(--fs-muted)" }}>
              Overall
            </span>
            <span className="fs-mono text-lg" style={{ color: "var(--fs-cream)" }}>
              {pct.toFixed(1)}%
            </span>
          </div>
          <div className="h-2 w-full overflow-hidden rounded" style={{ background: "rgba(242,232,213,0.1)" }}>
            <div
              className="h-full transition-[width] duration-500"
              style={{ width: `${pct}%`, background: "var(--fs-amber)" }}
            />
          </div>
          <div className="grid grid-cols-2 gap-3">
            <Stat label="Encode FPS" value={fps > 0 ? fps.toFixed(1) : "—"} />
            <Stat label="ETA" value={phase === "stitching" ? "stitching…" : fmtEta(eta)} />
            <Stat label="Chunk" value={progress ? `${progress.chunk_index + 1} / ${progress.chunk_total}` : "—"} />
            <Stat label="Frame" value={progress ? String(progress.frame) : "—"} />
          </div>
          <div>
            <div className="mb-1 flex items-baseline justify-between text-[11px]" style={{ color: "var(--fs-muted)" }}>
              <span className="tracking-wide uppercase">Temp staging</span>
              <span className="fs-mono">
                {progress ? `${fmtBytes(progress.temp_bytes)} used · ${fmtBytes(progress.free_bytes)} free` : "—"}
              </span>
            </div>
            <div className="h-2 w-full overflow-hidden rounded" style={{ background: "rgba(242,232,213,0.1)" }}>
              <div
                className="h-full"
                style={{
                  width: `${tempPct}%`,
                  background: tempPct > 70 ? "var(--fs-red)" : "var(--fs-green)",
                }}
              />
            </div>
          </div>
          <p className="text-[11px]" style={{ color: "var(--fs-muted)" }}>
            Push-only events — the UI never polls the encoder (§3.2).
          </p>
        </section>
      </div>

      <LogDrawer logs={logs} />
    </div>
  );
}

function Stat({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex flex-col gap-0.5">
      <span className="text-[11px] tracking-wide uppercase" style={{ color: "var(--fs-muted)" }}>
        {label}
      </span>
      <span className="fs-mono text-sm" style={{ color: "var(--fs-cream)" }}>
        {value}
      </span>
    </div>
  );
}
