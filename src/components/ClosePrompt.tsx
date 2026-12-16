// SPDX-FileCopyrightText: 2026 lord007bit
// SPDX-License-Identifier: GPL-3.0-or-later

/* Close-while-encoding prompt (Phase 6 fold-in 2).
 *
 * The backend prevents window close while a job runs and emits
 * `app-close-requested`; this modal offers the three mandated choices:
 *   · Pause & Exit  — pause is honored at the next chunk boundary; the
 *                     window closes automatically on the terminal event.
 *   · Cancel & Exit — kill ffmpeg now, purge temp chunks, then exit.
 *   · Keep Running  — dismiss.
 * While waiting for the chunk boundary the modal flips to a "finishing…"
 * state with a forced Cancel & Exit escape hatch.
 */
interface Props {
  waiting: boolean;
  busy: boolean;
  onKeepRunning: () => void;
  onPauseExit: () => void;
  onCancelExit: () => void;
}

export default function ClosePrompt({
  waiting,
  busy,
  onKeepRunning,
  onPauseExit,
  onCancelExit,
}: Props) {
  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center p-6"
      style={{ background: "rgba(10,8,7,0.72)" }}
      role="dialog"
      aria-modal="true"
      aria-label="Encode in progress"
    >
      <div
        className="w-full max-w-md rounded-lg border p-5"
        style={{
          background: "var(--fs-surface)",
          borderColor: "var(--fs-amber)",
          boxShadow: "0 8px 32px rgba(0,0,0,0.6)",
        }}
      >
        <h2 className="fs-display mb-2 text-base font-semibold" style={{ color: "var(--fs-amber)" }}>
          {waiting ? "Finishing current chunk…" : "Encode in progress"}
        </h2>

        {waiting ? (
          <p className="mb-4 text-sm" style={{ color: "var(--fs-cream)" }}>
            The job is pausing after the current chunk. FilmSutra will close
            automatically — the job stays resumable from the Import screen next launch.
          </p>
        ) : (
          <p className="mb-4 text-sm" style={{ color: "var(--fs-cream)" }}>
            A job is still running. An FFmpeg child process is attached — choose
            how to exit so nothing is left running in the background.
          </p>
        )}

        <div className="flex flex-col gap-2">
          {!waiting && (
            <button
              onClick={onPauseExit}
              disabled={busy}
              className="rounded px-4 py-2 text-left text-sm font-medium disabled:opacity-50"
              style={{ background: "var(--fs-amber)", color: "#1a1512" }}
            >
              Pause after chunk &amp; exit
              <span className="block text-[11px] font-normal" style={{ opacity: 0.8 }}>
                safe — resume from the banner next time
              </span>
            </button>
          )}
          <button
            onClick={onCancelExit}
            disabled={busy}
            className="rounded border px-4 py-2 text-left text-sm disabled:opacity-50"
            style={{ borderColor: "var(--fs-red)", color: "#f0b7b7" }}
          >
            Cancel &amp; exit
            <span className="block text-[11px]" style={{ opacity: 0.75 }}>
              kills FFmpeg now, discards unfinished chunks
            </span>
          </button>
          <button
            onClick={onKeepRunning}
            disabled={busy}
            className="rounded border px-4 py-2 text-sm disabled:opacity-50"
            style={{ borderColor: "var(--fs-border-strong)", color: "var(--fs-cream)" }}
          >
            {waiting ? "Keep app open" : "Keep running"}
          </button>
        </div>
      </div>
    </div>
  );
}
