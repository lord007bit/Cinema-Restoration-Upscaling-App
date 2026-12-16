// SPDX-FileCopyrightText: 2026 lord007bit
// SPDX-License-Identifier: GPL-3.0-or-later

/* Split-screen preview compare (PLAN §4.7) — Phase 4.
 *
 * Two <video> elements share ONE clock: the `before` clip is the master,
 * the `restored` clip slaved to it (hard resync when drift exceeds half a
 * frame). Both were rendered with byte-identical input seeks, so frame N of
 * one side IS frame N of the other — stepping is frame-exact at ±1/fps.
 *
 * Cache discipline (Gate 4 fold-in 3): every render gets a fresh
 * `render_id`; the element `key` forces a remount and the asset URL carries
 * `?v=<render_id>`, so WebView2's media cache can never serve stale frames.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import type { PreviewPair } from "../api/tauri";

interface Props {
  pair: PreviewPair;
  onClose?: () => void;
}

const fmt = (s: number) => {
  if (!Number.isFinite(s) || s < 0) s = 0;
  const m = Math.floor(s / 60);
  const sec = (s - m * 60).toFixed(2).padStart(5, "0");
  return `${m}:${sec}`;
};

export default function SplitCompare({ pair, onClose }: Props) {
  const beforeRef = useRef<HTMLVideoElement>(null);
  const restoredRef = useRef<HTMLVideoElement>(null);
  const stageRef = useRef<HTMLDivElement>(null);
  const [divider, setDivider] = useState(50);
  const [playing, setPlaying] = useState(false);
  const [zoom, setZoom] = useState<1 | 2>(1);
  const [time, setTime] = useState(0);
  const [drag, setDrag] = useState(false);
  const [isFs, setIsFs] = useState(false);
  const frame = 1 / (pair.fps > 0 ? pair.fps : 24);

  const asset = (p: string) => `${convertFileSrc(p)}?v=${pair.render_id}`;

  const syncFromMaster = useCallback(() => {
    const b = beforeRef.current;
    const r = restoredRef.current;
    if (!b || !r) return;
    setTime(b.currentTime);
    // Hard resync: > half a frame of drift is unacceptable for compare.
    if (Math.abs(r.currentTime - b.currentTime) > frame / 2) {
      r.currentTime = b.currentTime;
    }
  }, [frame]);

  const play = useCallback(() => {
    const b = beforeRef.current;
    const r = restoredRef.current;
    if (!b || !r) return;
    // If either side ended, restart both together.
    if (b.ended || r.ended) {
      b.currentTime = 0;
      r.currentTime = 0;
    }
    void Promise.all([b.play(), r.play()])
      .then(() => setPlaying(true))
      .catch(() => setPlaying(false));
  }, []);

  const pause = useCallback(() => {
    beforeRef.current?.pause();
    restoredRef.current?.pause();
    setPlaying(false);
  }, []);

  const toggle = useCallback(() => (playing ? pause() : play()), [playing, pause, play]);

  const seekTo = useCallback(
    (t: number) => {
      const clamped = Math.max(0, Math.min(pair.duration_s - frame, t));
      if (beforeRef.current) beforeRef.current.currentTime = clamped;
      if (restoredRef.current) restoredRef.current.currentTime = clamped;
      setTime(clamped);
    },
    [frame, pair.duration_s],
  );

  const step = useCallback(
    (frames: number) => {
      pause();
      seekTo(time + frames * frame);
    },
    [pause, seekTo, time, frame],
  );

  // Divider drag (pointer capture — works with mouse and touch).
  const onDividerDown = (e: React.PointerEvent) => {
    (e.target as HTMLElement).setPointerCapture(e.pointerId);
    setDrag(true);
  };
  const onDividerMove = (e: React.PointerEvent) => {
    if (!drag) return;
    const rect = stageRef.current?.getBoundingClientRect();
    if (!rect) return;
    const pct = ((e.clientX - rect.left) / rect.width) * 100;
    setDivider(Math.max(2, Math.min(98, pct)));
  };
  const onDividerUp = () => setDrag(false);

  // Stage click seeks within the clip (single clock).
  const onStageClick = (e: React.MouseEvent) => {
    if (drag) return;
    const rect = stageRef.current?.getBoundingClientRect();
    if (!rect) return;
    const frac = (e.clientX - rect.left) / rect.width;
    seekTo(frac * pair.duration_s);
  };


  const toggleFs = useCallback(() => {
    if (document.fullscreenElement === stageRef.current) {
      void document.exitFullscreen?.();
    } else {
      void stageRef.current?.requestFullscreen?.();
    }
  }, []);

  // Keyboard shortcuts (Phase 5 scope): Space play/pause, ←/→ ±1 frame
  // (Shift = ±1 s), F fullscreen. Document-level so they work without
  // focusing the stage; skipped when a form control owns the key.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement | null;
      if (
        t &&
        (t.tagName === "INPUT" ||
          t.tagName === "SELECT" ||
          t.tagName === "TEXTAREA" ||
          t.tagName === "BUTTON")
      ) {
        return;
      }
      if (e.key === " ") {
        e.preventDefault();
        toggle();
      } else if (e.key === "ArrowLeft") {
        e.preventDefault();
        step(e.shiftKey ? -24 : -1);
      } else if (e.key === "ArrowRight") {
        e.preventDefault();
        step(e.shiftKey ? 24 : 1);
      } else if (e.key === "f" || e.key === "F") {
        e.preventDefault();
        toggleFs();
      }
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [toggle, step, toggleFs]);

  // Fullscreen tracking for the floating slider bar (Concept B).
  useEffect(() => {
    const onChange = () => setIsFs(document.fullscreenElement === stageRef.current);
    document.addEventListener("fullscreenchange", onChange);
    return () => document.removeEventListener("fullscreenchange", onChange);
  }, []);

  // Pause both when the tab hides — one clock never left running blind.
  useEffect(() => {
    const onVis = () => document.hidden && pause();
    document.addEventListener("visibilitychange", onVis);
    return () => document.removeEventListener("visibilitychange", onVis);
  }, [pause]);

  const frameNo = Math.floor(time / frame);

  return (
    <div className="flex flex-col gap-3">
      {/* key + ?v= together: fresh element AND fresh URL per render. */}
      <div
        key={pair.render_id}
        ref={stageRef}
        tabIndex={0}
        onClick={onStageClick}
        onPointerDown={(e) => e.currentTarget === e.target && undefined}
        className="relative w-full cursor-crosshair overflow-hidden rounded border outline-none select-none"
        style={{
          background: "#000",
          borderColor: "var(--fs-border)",
          aspectRatio: "2.39 / 1",
        }}
        onPointerMove={onDividerMove}
        onPointerUp={onDividerUp}
      >
        <video
          ref={beforeRef}
          src={asset(pair.before_path)}
          onTimeUpdate={syncFromMaster}
          onPlay={() => setPlaying(true)}
          onPause={() => setPlaying(false)}
          muted
          playsInline
          preload="auto"
          className="absolute inset-0 h-full w-full object-contain"
        />
        <video
          ref={restoredRef}
          src={asset(pair.restored_path)}
          muted
          playsInline
          preload="auto"
          className="absolute inset-0 h-full w-full object-contain"
          style={{
            clipPath: `inset(0 0 0 ${divider}%)`,
            transform: `scale(${zoom})`,
            transformOrigin: `${divider}% 50%`,
          }}
        />

        {/* Labels */}
        <span
          className="pointer-events-none absolute top-2 left-3 rounded px-2 py-0.5 text-[10px] font-semibold tracking-widest uppercase"
          style={{ background: "rgba(26,21,18,0.72)", color: "var(--fs-cream)" }}
        >
          Before
        </span>
        <span
          className="pointer-events-none absolute top-2 right-3 rounded px-2 py-0.5 text-[10px] font-semibold tracking-widest uppercase"
          style={{ background: "rgba(26,21,18,0.72)", color: "var(--fs-amber)" }}
        >
          Restored
        </span>

        {/* Divider handle */}
        <div
          role="separator"
          aria-label="Compare divider"
          onPointerDown={onDividerDown}
          onClick={(e) => e.stopPropagation()}
          className="absolute top-0 bottom-0 w-6 -translate-x-1/2 cursor-ew-resize"
          style={{ left: `${divider}%` }}
        >
          <div className="absolute top-0 bottom-0 left-1/2 w-px -translate-x-1/2" style={{ background: "var(--fs-amber)" }} />
          <div
            className="absolute top-1/2 left-1/2 h-7 w-7 -translate-x-1/2 -translate-y-1/2 rounded-full border-2"
            style={{ borderColor: "var(--fs-amber)", background: "rgba(26,21,18,0.9)" }}
          >
            <span className="absolute inset-0 flex items-center justify-center text-[9px]" style={{ color: "var(--fs-amber)" }}>
              ◀▶
            </span>
          </div>
        </div>

        {/* Floating translucent slider bar (Concept B, fullscreen) —
            divider scrub + transport that never hides behind the OS chrome. */}
        {isFs && (
          <div
            className="absolute bottom-8 left-1/2 flex -translate-x-1/2 items-center gap-3 rounded-full border px-4 py-2"
            style={{
              background: "rgba(26,21,18,0.62)",
              borderColor: "rgba(242,232,213,0.25)",
              backdropFilter: "blur(8px)",
              boxShadow: "0 4px 18px rgba(0,0,0,0.55)",
            }}
            onClick={(e) => e.stopPropagation()}
            onPointerDown={(e) => e.stopPropagation()}
          >
            <button
              onClick={toggle}
              className="rounded px-3 py-1 text-xs font-medium"
              style={{ background: "var(--fs-amber)", color: "#1a1512" }}
            >
              {playing ? "❚❚" : "▶"}
            </button>
            <span className="fs-mono text-xs" style={{ color: "var(--fs-cream)" }}>
              {fmt(time)}
            </span>
            <input
              type="range"
              min={2}
              max={98}
              step={0.1}
              value={divider}
              onChange={(e) => setDivider(Number(e.target.value))}
              aria-label="Compare split"
              className="w-48 accent-[var(--fs-amber)]"
              style={{ background: "transparent" }}
            />
            <span className="fs-mono text-[10px]" style={{ color: "var(--fs-muted)" }}>
              split {divider.toFixed(0)}%
            </span>
          </div>
        )}

        {/* Clip scrub strip */}
        <div className="absolute right-0 bottom-0 left-0 h-1.5" style={{ background: "rgba(242,232,213,0.15)" }}>
          <div
            className="h-full"
            style={{ width: `${(time / Math.max(pair.duration_s, 0.01)) * 100}%`, background: "var(--fs-amber)" }}
          />
        </div>
      </div>

      {/* Transport */}
      <div className="flex flex-wrap items-center gap-2 text-xs" style={{ color: "var(--fs-cream)" }}>
        <button
          onClick={toggle}
          className="rounded px-3 py-1 font-medium"
          style={{ background: "var(--fs-amber)", color: "#1a1512" }}
        >
          {playing ? "Pause" : "Play"}
        </button>
        <button onClick={() => step(-1)} className="rounded border px-2 py-1" style={{ borderColor: "var(--fs-border-strong)" }}>
          ◀ frame
        </button>
        <button onClick={() => step(1)} className="rounded border px-2 py-1" style={{ borderColor: "var(--fs-border-strong)" }}>
          frame ▶
        </button>
        <span className="fs-mono" style={{ color: "var(--fs-amber)" }}>
          {fmt(time)} · f{frameNo}
        </span>
        <span className="fs-mono" style={{ color: "var(--fs-muted)" }}>
          {pair.frames} frames aligned · {pair.fps.toFixed(3)} fps
        </span>
        <span className="ml-auto flex items-center gap-1">
          <span style={{ color: "var(--fs-muted)" }}>Zoom</span>
          {([1, 2] as const).map((z) => (
            <button
              key={z}
              onClick={() => setZoom(z)}
              className="rounded border px-2 py-1"
              style={{
                borderColor: zoom === z ? "var(--fs-amber)" : "var(--fs-border-strong)",
                color: zoom === z ? "var(--fs-amber)" : "var(--fs-cream)",
              }}
            >
              {z * 100}%
            </button>
          ))}
          <button
            onClick={toggleFs}
            className="rounded border px-2 py-1"
            style={{
              borderColor: isFs ? "var(--fs-amber)" : "var(--fs-border-strong)",
              color: isFs ? "var(--fs-amber)" : "var(--fs-cream)",
            }}
          >
            {isFs ? "✕ Exit ⛶" : "⛶ Fullscreen (F)"}
          </button>
          {onClose && (
            <button onClick={onClose} className="rounded border px-2 py-1" style={{ borderColor: "var(--fs-border-strong)" }}>
              ✕
            </button>
          )}
        </span>
      </div>
      <p className="text-[11px]" style={{ color: "var(--fs-muted)" }}>
        One clock, frame-exact: drag the amber divider, space plays/pauses, ←/→ steps ±1 frame
        (Shift = 1 s). Zoom follows the split. Render {pair.render_id} ·{" "}
        {pair.use_gpu ? "GPU (libplacebo)" : "CPU lanczos fallback"} · {pair.elapsed_ms} ms
      </p>
    </div>
  );
}
