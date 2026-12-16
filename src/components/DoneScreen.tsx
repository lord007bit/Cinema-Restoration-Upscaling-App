// SPDX-FileCopyrightText: 2026 lord007bit
// SPDX-License-Identifier: GPL-3.0-or-later

/* Done screen — verification summary, open output folder, start next movie
 * (Phase 5 scope: Done).
 */
import type { JobSummary } from "../api/tauri";

interface Props {
  job: JobSummary;
  outputPath: string;
  verifyNote: string | null;
  chunksDone: number;
  chunksTotal: number;
  onOpenFolder: () => void;
  onNext: () => void;
}

export default function DoneScreen({
  job,
  outputPath,
  verifyNote,
  chunksDone,
  chunksTotal,
  onOpenFolder,
  onNext,
}: Props) {
  return (
    <div
      className="mx-auto flex w-full max-w-2xl flex-col items-center gap-5 rounded-lg border p-8 text-center"
      style={{
        background:
          "linear-gradient(158deg, #2b2521 0%, #221d19 45%, #1d1815 100%)",
        borderColor: "rgba(90,140,90,0.55)",
        boxShadow: "inset 0 1px 0 rgba(242,232,213,0.09), 0 4px 16px rgba(0,0,0,0.5)",
      }}
    >
      <div
        className="flex h-14 w-14 items-center justify-center rounded-full border-2 text-2xl"
        style={{ borderColor: "var(--fs-green)", color: "var(--fs-green)" }}
      >
        ✓
      </div>
      <h2 className="fs-display text-2xl font-semibold" style={{ color: "var(--fs-cream)" }}>
        Restoration verified
      </h2>
      <p className="fs-mono text-sm break-all" style={{ color: "var(--fs-amber)" }}>
        {outputPath}
      </p>
      <div className="grid w-full grid-cols-2 gap-4 text-left md:grid-cols-3">
        <Cell label="Chunks" value={`${chunksDone} / ${chunksTotal}`} />
        <Cell label="Source" value={job.source.split(/[\\/]/).pop() ?? job.source} />
        <Cell label="Preset" value={job.preset_id} />
      </div>
      {verifyNote && (
        <p className="text-sm" style={{ color: "var(--fs-muted)" }}>
          {verifyNote}
        </p>
      )}
      <div className="mt-1 flex flex-wrap justify-center gap-3">
        <button
          onClick={onOpenFolder}
          className="rounded px-5 py-2 text-sm font-medium"
          style={{ background: "var(--fs-amber)", color: "#1a1512" }}
        >
          Open output folder
        </button>
        <button
          onClick={onNext}
          className="rounded border px-5 py-2 text-sm"
          style={{ borderColor: "var(--fs-border-strong)", color: "var(--fs-cream)" }}
        >
          Start next movie
        </button>
      </div>
      <p className="text-[11px]" style={{ color: "var(--fs-muted)" }}>
        Temp chunks purge only after final verification (§4.6). Source untouched.
      </p>
    </div>
  );
}

function Cell({ label, value }: { label: string; value: string }) {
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
