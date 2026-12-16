// SPDX-FileCopyrightText: 2026 lord007bit
// SPDX-License-Identifier: GPL-3.0-or-later

/* About / System Info modal (Phase 6 fold-in 3).
 *
 * Shows FilmSutra version, GPU/Vulkan status, the locked FFmpeg version +
 * full build configuration of the sidecar, and the bundled LICENSE +
 * SHADER-LICENSES.txt attributions (fetched once, rendered in scrollable
 * <pre> panels — everything works offline).
 */
import { useEffect, useState } from "react";
import { systemInfo, type SystemInfo } from "../api/tauri";

interface Props {
  open: boolean;
  onClose: () => void;
}

function Row({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex flex-col gap-0.5">
      <span className="text-[11px] tracking-wide uppercase" style={{ color: "var(--fs-muted)" }}>
        {label}
      </span>
      <span className="fs-mono text-sm break-all" style={{ color: "var(--fs-cream)" }}>
        {value}
      </span>
    </div>
  );
}

function LicenseDetails({ title, text }: { title: string; text: string }) {
  return (
    <details className="rounded border" style={{ borderColor: "var(--fs-border)" }}>
      <summary
        className="cursor-pointer px-3 py-2 text-[11px] tracking-widest uppercase select-none"
        style={{ color: "var(--fs-amber)" }}
      >
        {title}
      </summary>
      <pre
        className="fs-mono max-h-56 overflow-auto px-3 pb-3 text-[10px] leading-relaxed whitespace-pre-wrap"
        style={{ color: "var(--fs-cream)", opacity: 0.85 }}
      >
        {text}
      </pre>
    </details>
  );
}

export default function AboutModal({ open, onClose }: Props) {
  const [info, setInfo] = useState<SystemInfo | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!open || info) return;
    systemInfo()
      .then(setInfo)
      .catch((e) => setError(String(e)));
  }, [open, info]);

  if (!open) return null;

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center p-6"
      style={{ background: "rgba(10,8,7,0.72)" }}
      role="dialog"
      aria-modal="true"
      aria-label="About FilmSutra"
      onClick={onClose}
    >
      <div
        className="flex max-h-[86vh] w-full max-w-xl flex-col gap-4 overflow-y-auto rounded-lg border p-5"
        style={{
          background: "var(--fs-surface)",
          borderColor: "var(--fs-border)",
          boxShadow: "0 8px 32px rgba(0,0,0,0.6)",
        }}
        onClick={(e) => e.stopPropagation()}
      >
        {/* GPLv3 Section 7(b) author attribution — must stay user-visible. */}
        <div
          className="rounded border px-3 py-2.5 text-sm leading-relaxed"
          style={{
            borderColor: "var(--fs-amber)",
            background: "rgba(232,163,61,0.08)",
          }}
        >
          <span style={{ color: "var(--fs-cream)" }}>
            Created by lord007bit — Copyright © 2026 lord007bit. Licensed
            under <span style={{ color: "var(--fs-amber)" }}>GPL-3.0-or-later</span>.
          </span>{" "}
          <a
            href="https://github.com/lord007bit/Cinema-Restoration-Upscaling-App"
            target="_blank"
            rel="noreferrer"
            className="underline underline-offset-2"
            style={{ color: "var(--fs-amber)" }}
          >
            github.com/lord007bit/Cinema-Restoration-Upscaling-App
          </a>
        </div>

        <header className="flex items-center gap-3">
          <img src="/icon.png" alt="" className="h-12 w-12 rounded" />
          <div>
            <h2 className="fs-display text-xl leading-none font-semibold" style={{ color: "var(--fs-amber)" }}>
              FilmSutra
            </h2>
            <p className="text-xs" style={{ color: "var(--fs-muted)" }}>
              Threading classics into the future — v{info?.app_version ?? "…"}
            </p>
          </div>
          <button
            onClick={onClose}
            className="ml-auto rounded border px-3 py-1 text-xs"
            style={{ borderColor: "var(--fs-border-strong)", color: "var(--fs-cream)" }}
          >
            ✕ Close
          </button>
        </header>

        {error && (
          <div className="rounded border px-3 py-2 text-sm" style={{ borderColor: "var(--fs-red)", color: "#f0b7b7" }}>
            {error}
          </div>
        )}

        {!info && !error && (
          <p className="text-sm" style={{ color: "var(--fs-muted)" }}>
            Probing FFmpeg sidecar…
          </p>
        )}

        {info && (
          <>
            <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
              <Row
                label="GPU / Vulkan"
                value={
                  info.gpu_libplacebo
                    ? `libplacebo ready · Vulkan device ${info.gpu_device ?? "?"}`
                    : "CPU fallback (no libplacebo device)"
                }
              />
              <Row label="FFmpeg sidecar" value={info.ffmpeg_path} />
              <Row label="FFmpeg version" value={info.ffmpeg_version} />
              <Row label="License" value="GPL-3.0-or-later (+ LGPL-3.0 shaders)" />
            </div>

            <details className="rounded border" style={{ borderColor: "var(--fs-border)" }}>
              <summary
                className="cursor-pointer px-3 py-2 text-[11px] tracking-widest uppercase select-none"
                style={{ color: "var(--fs-amber)" }}
              >
                FFmpeg build configuration
              </summary>
              <pre
                className="fs-mono max-h-40 overflow-auto px-3 pb-3 text-[10px] leading-relaxed break-all whitespace-pre-wrap"
                style={{ color: "var(--fs-cream)", opacity: 0.85 }}
              >
                {info.ffmpeg_buildconf}
              </pre>
            </details>

            <LicenseDetails title="LICENSE (GPLv3 + notices)" text={info.license_text} />
            <LicenseDetails title="SHADER-LICENSES.txt" text={info.shader_license_text} />

            <p className="text-[11px]" style={{ color: "var(--fs-muted)" }}>
              100% offline · no telemetry · source is never modified. FFmpeg pinned via
              scripts/fetch-ffmpeg.ps1 (BtbN monthly build + SHA-256).
            </p>
          </>
        )}
      </div>
    </div>
  );
}
