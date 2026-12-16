// SPDX-FileCopyrightText: 2026 lord007bit
// SPDX-License-Identifier: GPL-3.0-or-later

/* Import screen — drag-drop + file picker + probe inventory + resume banner
 * (Phase 5 scope: Import).
 *
 * Drag-drop uses the Tauri v2 webview event (no HTML5 DnD games with native
 * files); the picker is tauri-plugin-dialog's open(). The master stays
 * read-only — probing only reads.
 */
import { useEffect, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import type { JobSummary, ProbeResult } from "../api/tauri";

interface Props {
  path: string;
  onPath: (p: string) => void;
  probe: ProbeResult | null;
  target: { width: number; height: number } | null;
  busy: boolean;
  onProbe: () => void;
  resume: JobSummary | null;
  onResume: (j: JobSummary) => void;
  onDismissResume: () => void;
  fmtDuration: (s: number) => string;
}

const VIDEO_EXT = [
  "mkv", "mp4", "avi", "mov", "m2ts", "ts", "webm", "wmv", "flv", "mpg", "mpeg", "ogv",
];

function ResumeBanner({
  job,
  onResume,
  onDismiss,
}: {
  job: JobSummary;
  onResume: () => void;
  onDismiss: () => void;
}) {
  return (
    <div
      className="flex flex-wrap items-center gap-3 rounded-lg border px-4 py-3"
      style={{
        borderColor: "var(--fs-amber)",
        background: "linear-gradient(180deg, rgba(232,163,61,0.12), rgba(232,163,61,0.05))",
      }}
    >
      <span
        className="rounded border px-2 py-1 text-[10px] font-semibold tracking-widest uppercase"
        style={{ borderColor: "var(--fs-amber)", color: "var(--fs-amber)" }}
      >
        {job.phase === "failed" ? "Retry job" : "Paused"}
      </span>
      <div className="min-w-0 flex-1">
        <p className="text-sm" style={{ color: "var(--fs-cream)" }}>
          Resume Interrupted Job (Chunk {job.chunks_done} / {job.chunks_total})
        </p>
        <p className="fs-mono truncate text-[11px]" style={{ color: "var(--fs-muted)" }}>
          {job.source} · {job.preset_id}
          {job.last_error ? ` · ${job.last_error}` : ""}
        </p>
      </div>
      <button
        onClick={onResume}
        className="rounded px-4 py-1.5 text-sm font-medium"
        style={{ background: "var(--fs-amber)", color: "#1a1512" }}
      >
        Resume
      </button>
      <button
        onClick={onDismiss}
        className="rounded border px-3 py-1.5 text-xs"
        style={{ borderColor: "var(--fs-border-strong)", color: "var(--fs-muted)" }}
      >
        Discard banner
      </button>
    </div>
  );
}

export default function ImportScreen({
  path,
  onPath,
  probe,
  target,
  busy,
  onProbe,
  resume,
  onResume,
  onDismissResume,
  fmtDuration,
}: Props) {
  const [hover, setHover] = useState(false);

  // Native drag-drop straight from the OS file manager (Phase 5).
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let alive = true;
    getCurrentWebview()
      .onDragDropEvent((event) => {
        if (!alive) return;
        if (event.payload.type === "over") setHover(true);
        else if (event.payload.type === "leave") setHover(false);
        else if (event.payload.type === "drop") {
          setHover(false);
          const p = event.payload.paths[0];
          if (p) onPath(p);
        }
      })
      .then((fn) => {
        if (alive) unlisten = fn;
        else fn();
      })
      .catch(() => undefined);
    return () => {
      alive = false;
      unlisten?.();
    };
  }, [onPath]);

  const browse = async () => {
    const picked = await openDialog({
      multiple: false,
      directory: false,
      filters: [{ name: "Video", extensions: VIDEO_EXT }],
    });
    if (typeof picked === "string") onPath(picked);
  };

  return (
    <div className="flex flex-col gap-5">
      {resume && <ResumeBanner job={resume} onResume={() => onResume(resume)} onDismiss={onDismissResume} />}

      <section
        className="rounded-lg border p-6 transition"
        style={{
          background: hover ? "rgba(232,163,61,0.07)" : "var(--fs-surface)",
          borderColor: hover ? "var(--fs-amber)" : "var(--fs-border)",
          borderStyle: "dashed",
        }}
      >
        <h2 className="fs-display mb-1 text-sm tracking-widest uppercase" style={{ color: "var(--fs-amber)" }}>
          Import Source
        </h2>
        <p className="mb-4 text-sm" style={{ color: "var(--fs-muted)" }}>
          Drop a movie file here, or browse. The master is opened read-only — FilmSutra never
          writes to it.
        </p>
        <div className="flex flex-wrap items-center gap-3">
          <input
            value={path}
            onChange={(e) => onPath(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && onProbe()}
            placeholder="C:\Movies\master.mkv"
            className="fs-mono min-w-0 flex-1 rounded border px-3 py-2 text-sm outline-none"
            style={{
              background: "var(--fs-bg)",
              borderColor: "var(--fs-border)",
              color: "var(--fs-cream)",
            }}
          />
          <button
            onClick={() => void browse()}
            className="rounded border px-4 py-2 text-sm"
            style={{ borderColor: "var(--fs-border-strong)", color: "var(--fs-cream)" }}
          >
            Browse…
          </button>
          <button
            onClick={onProbe}
            disabled={busy || !path.trim()}
            className="rounded px-5 py-2 text-sm font-medium disabled:opacity-40"
            style={{ background: "var(--fs-amber)", color: "#1a1512" }}
          >
            {busy ? "Probing…" : "Import"}
          </button>
        </div>
        {hover && (
          <p className="mt-3 text-xs" style={{ color: "var(--fs-amber)" }}>
            Release to select this file
          </p>
        )}
      </section>

      {probe && (
        <section
          className="rounded-lg border p-4"
          style={{ background: "var(--fs-surface)", borderColor: "var(--fs-border)" }}
        >
          <h3 className="fs-display mb-3 text-sm tracking-widest uppercase" style={{ color: "var(--fs-amber)" }}>
            Stream inventory
          </h3>
          <div className="grid grid-cols-2 gap-4 md:grid-cols-4">
            <Stat label="Duration" value={fmtDuration(probe.duration_s)} />
            <Stat label="Source" value={`${probe.width}×${probe.height} · SAR ${probe.sar}`} />
            <Stat label="Target (fit, no bars)" value={target ? `${target.width}×${target.height}` : "—"} />
            <Stat label="Frame rate" value={`${probe.r_frame_rate}${probe.vfr ? " · VFR!" : ""}`} />
            <Stat label="Codec" value={probe.codec_name} />
            <Stat
              label="Scan"
              value={`${probe.interlaced ? "interlaced" : "progressive"} · ${probe.field_order}`}
            />
            <Stat label="Audio streams" value={String(probe.audio.length)} />
            <Stat label="Keyframes" value={`${probe.keyframes_s.length} (chunk boundaries)`} />
            {probe.audio.length > 0 && (
              <Stat
                label="Audio"
                value={probe.audio
                  .map((a) => `${a.codec_name}${a.language ? ` (${a.language})` : ""}`)
                  .join(", ")}
              />
            )}
            {probe.subtitles.length > 0 && (
              <Stat
                label="Subtitles"
                value={probe.subtitles
                  .map((s) => `${s.codec_name}${s.language ? ` (${s.language})` : ""}`)
                  .join(", ")}
              />
            )}
          </div>
          <p className="mt-3 text-[11px]" style={{ color: "var(--fs-muted)" }}>
            Continue to the Preview Studio — pick an era, compare a 15 s split, then start the
            encode.
          </p>
        </section>
      )}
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
