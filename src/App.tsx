// SPDX-FileCopyrightText: 2026 lord007bit
// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  cancelJob,
  checkDiskSpace,
  clearPreview,
  detectEncoders,
  estimateSize,
  exitApp,
  exitJob,
  findInterruptedJob,
  listPresets,
  pauseJob,
  probeFile,
  quickJumpScan,
  renderPreview,
  revealOutput,
  resumeJob,
  scaleTarget,
  startJob,
  type ChunkInfo,
  type DiskCheck,
  type EncoderReport,
  type JobEvent,
  type JobSummary,
  type Preset,
  type PreviewPair,
  type PriorityMode,
  type ProbeResult,
  type QuickJump,
  type SizeEstimate,
} from "./api/tauri";
import AboutModal from "./components/AboutModal";
import ClosePrompt from "./components/ClosePrompt";
import DirectorSliders, { DEFAULT_SLIDERS } from "./components/DirectorSliders";
import DoneScreen from "./components/DoneScreen";
import EncodeStage, { type LiveProgress } from "./components/EncodeStage";
import ImportScreen from "./components/ImportScreen";
import PresetCards from "./components/PresetCards";
import SplitCompare from "./components/SplitCompare";
import Timeline from "./components/Timeline";

const fmtDuration = (s: number) => {
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const sec = (s % 60).toFixed(1);
  return `${h}h ${String(m).padStart(2, "0")}m ${sec}s`;
};

function Panel({
  title,
  children,
  right,
}: {
  title: string;
  children: React.ReactNode;
  right?: React.ReactNode;
}) {
  return (
    <section
      className="rounded-lg border p-4"
      style={{
        background: "var(--fs-surface)",
        borderColor: "var(--fs-border)",
      }}
    >
      <header className="mb-3 flex items-center justify-between">
        <h2
          className="fs-display text-sm tracking-widest uppercase"
          style={{ color: "var(--fs-amber)" }}
        >
          {title}
        </h2>
        {right}
      </header>
      {children}
    </section>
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

type Stage = "import" | "edit" | "encode" | "done";

const BUDGET_CHIPS: { id: string; label: string; gb: string | null }[] = [
  { id: "auto", label: "Auto Balanced", gb: null },
  { id: "3", label: "3 GB", gb: "3" },
  { id: "4", label: "4 GB", gb: "4" },
  { id: "6", label: "6 GB", gb: "6" },
];

export default function App() {
  const [path, setPath] = useState("");
  const [probe, setProbe] = useState<ProbeResult | null>(null);
  const [target, setTarget] = useState<{ width: number; height: number } | null>(null);
  const [presets, setPresets] = useState<Preset[]>([]);
  const [encoders, setEncoders] = useState<EncoderReport | null>(null);
  const [busy, setBusy] = useState<
    "probe" | "encoders" | "jump" | "render" | "estimate" | "disk" | "start" | "resume" | null
  >(null);
  const [error, setError] = useState<string | null>(null);

  // Preview Studio (Phase 4).
  const [previewTs, setPreviewTs] = useState(0);
  const [presetSel, setPresetSel] = useState<string>("");
  const [pair, setPair] = useState<PreviewPair | null>(null);
  const [qj, setQj] = useState<QuickJump | null>(null);
  const [est, setEst] = useState<SizeEstimate | null>(null);
  const [disk, setDisk] = useState<DiskCheck | null>(null);
  const [budgetGb, setBudgetGb] = useState<string>("");
  const [tier, setTier] = useState<"high" | "balanced" | "compact">("balanced");

  // Phase 5: stages, track toggles, encode policy, live job state.
  const [stage, setStage] = useState<Stage>("import");
  const [includeAudio, setIncludeAudio] = useState(true);
  const [includeSubs, setIncludeSubs] = useState(true);
  const [priority, setPriority] = useState<PriorityMode>("balanced");
  const [codec, setCodec] = useState<"h264" | "h265">("h264");
  const [sliders, setSliders] = useState(DEFAULT_SLIDERS);
  const [resume, setResume] = useState<JobSummary | null>(null);
  const [job, setJob] = useState<JobSummary | null>(null);
  const [chunks, setChunks] = useState<ChunkInfo[]>([]);
  const [phase, setPhase] = useState("running");
  const [progress, setProgress] = useState<LiveProgress | null>(null);
  const [logs, setLogs] = useState<string[]>([]);
  const [jobError, setJobError] = useState<string | null>(null);
  const [doneVerify, setDoneVerify] = useState<string | null>(null);
  const [finishedOutput, setFinishedOutput] = useState("");
  const [notice, setNotice] = useState<string | null>(null);
  // Phase 6 fold-in 2: close-while-encoding prompt.
  const [aboutOpen, setAboutOpen] = useState(false);
  const [closeAsk, setCloseAsk] = useState(false);
  const [closeWaiting, setCloseWaiting] = useState(false);
  const [closeBusy, setCloseBusy] = useState(false);
  const closeWaitingRef = useRef(false);

  const customSelected = presets.find((p) => p.id === presetSel)?.custom ?? false;

  useEffect(() => {
    listPresets()
      .then((ps) => {
        setPresets(ps);
        const first = ps.find((p) => !p.custom);
        if (first) setPresetSel(first.id);
      })
      .catch((e) => setError(String(e)));
    findInterruptedJob()
      .then((j) => setResume(j))
      .catch(() => setResume(null));
  }, []);

  // Push-only job event stream (§3.2) — mounted once for the app lifetime.
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let alive = true;
    listen<JobEvent>("job-event", (e) => {
      if (!alive) return;
      const ev = e.payload;
      if (ev.kind === "chunks") {
        const { phase: ph, chunks: cs, output_path, last_error } = ev;
        setPhase(ph);
        setChunks(cs);
        setJob((j) =>
          j
            ? {
                ...j,
                phase: ph,
                chunks_done: cs.filter((c) => c.status === "done").length,
                chunks_total: cs.length,
                output_path,
                last_error: last_error ?? j.last_error,
              }
            : j,
        );
        if (ph === "failed" && last_error) setJobError(last_error);
        if (ph === "complete" && last_error) setDoneVerify(last_error);
      } else if (ev.kind === "progress") {
        setProgress(ev);
      } else if (ev.kind === "log") {
        setLogs((L) => (L.length > 900 ? [...L.slice(-800), ev.line] : [...L, ev.line]));
      } else if (ev.kind === "finished") {
        const { outcome, output_path, error: err } = ev;
        if (closeWaitingRef.current) {
          // "Pause & Exit": the boundary was reached — leave now.
          closeWaitingRef.current = false;
          void exitApp().catch(() => undefined);
          return;
        }
        if (outcome === "complete") {
          setFinishedOutput(output_path);
          setStage("done");
        } else if (outcome === "failed") {
          setJobError(err ?? "encode failed");
        }
        // paused → the terminal `chunks` event already shows phase=paused.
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
  }, []);

  // Close-while-encoding: backend prevents the close and asks the user.
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let alive = true;
    listen<void>("app-close-requested", () => {
      if (alive) setCloseAsk(true);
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
  }, []);

  const closeKeepRunning = () => {
    closeWaitingRef.current = false;
    setCloseWaiting(false);
    setCloseAsk(false);
  };

  const closePauseExit = async () => {
    setCloseBusy(true);
    try {
      await exitJob("pause");
      closeWaitingRef.current = true;
      setCloseWaiting(true);
    } catch (e) {
      setError(String(e));
      setCloseAsk(false);
    } finally {
      setCloseBusy(false);
    }
  };

  const closeCancelExit = async () => {
    setCloseBusy(true);
    try {
      await exitJob("cancel");
    } catch {
      // best effort — exit_app below still kills any live child.
    }
    void exitApp().catch(() => undefined);
  };

  const resetLive = () => {
    setChunks([]);
    setProgress(null);
    setLogs([]);
    setJobError(null);
    setDoneVerify(null);
    setNotice(null);
    setPhase("running");
  };

  const onProbe = async () => {
    if (!path.trim()) return;
    setBusy("probe");
    setError(null);
    try {
      const p = await probeFile(path.trim());
      setProbe(p);
      const t = await scaleTarget(p.width, p.height, p.sar);
      setTarget(t);
      setPair(null);
      setQj(null);
      setDisk(null);
      // Fold-in 2: switching movies purges stale preview renders.
      void clearPreview().catch(() => undefined);
      setPreviewTs(p.duration_s / 2);
      setIncludeAudio(p.audio.length > 0);
      setIncludeSubs(p.subtitles.length > 0);
      const e = await estimateSize(p.duration_s, p.total_audio_bps, null, "balanced");
      setEst(e);
      setStage("edit");
    } catch (e) {
      setError(String(e));
      setProbe(null);
    } finally {
      setBusy(null);
    }
  };

  const onEstimate = async (budget: string, tr: "high" | "balanced" | "compact") => {
    if (!probe) return;
    setBusy("estimate");
    setError(null);
    try {
      const b = budget.trim() === "" ? null : Number(budget);
      setEst(await estimateSize(probe.duration_s, probe.total_audio_bps, b, tr));
      setDisk(null);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  };

  const onQuickJump = async () => {
    if (!path.trim()) return;
    setBusy("jump");
    setError(null);
    try {
      const r = await quickJumpScan(path.trim());
      setQj(r);
      setPreviewTs(r.mid_s);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  };

  const onRender = async (ts?: number) => {
    if (!path.trim()) return;
    setBusy("render");
    setError(null);
    try {
      const at = ts ?? previewTs;
      setPreviewTs(at);
      setPair(
        await renderPreview(
          path.trim(),
          at,
          customSelected ? null : presetSel || null,
          customSelected ? sliders : null,
        ),
      );
    } catch (e) {
      setError(String(e));
      setPair(null);
    } finally {
      setBusy(null);
    }
  };

  const onDiskCheck = async () => {
    if (!probe || !est) return;
    setBusy("disk");
    setError(null);
    try {
      const dir = path.trim().replace(/[\\/][^\\/]*$/, "") || path.trim();
      setDisk(await checkDiskSpace(dir, est.max_cap_bytes));
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  };

  const onDetect = async () => {
    setBusy("encoders");
    setError(null);
    try {
      setEncoders(await detectEncoders());
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  };

  const enterEncode = (summary: JobSummary) => {
    resetLive();
    setJob(summary);
    setResume(null);
    setStage("encode");
    window.scrollTo({ top: 0 });
  };

  const onStartEncode = async () => {
    if (!probe || !path.trim()) return;
    setBusy("start");
    setError(null);
    try {
      const summary = await startJob({
        source: path.trim(),
        presetId: customSelected ? null : presetSel || null,
        custom: customSelected ? sliders : null,
        shader: null,
        tier,
        budgetGb: budgetGb.trim() === "" ? null : Number(budgetGb),
        priority,
        codec,
        includeAudio: probe.audio.length > 0 ? includeAudio : false,
        includeSubs: probe.subtitles.length > 0 ? includeSubs : false,
      });
      enterEncode(summary);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  };

  const onResumeJob = async (summary: JobSummary) => {
    setBusy("resume");
    setError(null);
    try {
      enterEncode(await resumeJob(summary.work_dir));
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  };

  const onPause = () => {
    void pauseJob()
      .then((msg) => setNotice(msg))
      .catch((e) => setError(String(e)));
  };

  const onCancel = () => {
    void cancelJob()
      .then((msg) => setNotice(msg))
      .catch((e) => setError(String(e)));
  };

  const onOpenFolder = () => {
    const p = finishedOutput || job?.output_path || "";
    if (p) void revealOutput(p).catch((e) => setError(String(e)));
  };

  const onNextMovie = () => {
    setStage("import");
    setPath("");
    setProbe(null);
    setTarget(null);
    setPair(null);
    setQj(null);
    setDisk(null);
    setJob(null);
    setFinishedOutput("");
    resetLive();
    findInterruptedJob()
      .then((j) => setResume(j))
      .catch(() => setResume(null));
  };

  const applyChip = (gb: string | null) => {
    const next = gb ?? "";
    setBudgetGb(next);
    setTier("balanced");
    void onEstimate(next, "balanced");
  };

  return (
    <div className="mx-auto flex min-h-full w-full max-w-6xl flex-col gap-5 p-6">
      <header className="flex items-center gap-3">
        <img src="/icon.png" alt="" className="h-10 w-10 rounded" />
        <div>
          <h1
            className="fs-display text-2xl leading-none font-semibold"
            style={{ color: "var(--fs-amber)" }}
          >
            FilmSutra
          </h1>
          <p className="text-xs" style={{ color: "var(--fs-muted)" }}>
            Threading classics into the future — 1080p native-fps restoration
          </p>
        </div>
        <button
          onClick={() => setAboutOpen(true)}
          className="ml-auto rounded border px-3 py-1.5 text-[11px] tracking-widest uppercase"
          style={{ borderColor: "var(--fs-border-strong)", color: "var(--fs-cream)" }}
        >
          ⓘ About
        </button>
        <nav className="flex items-center gap-1 text-[10px] tracking-widest uppercase">
          {(
            [
              ["import", "Import"],
              ["edit", "Preview"],
              ["encode", "Encode"],
              ["done", "Done"],
            ] as [Stage, string][]
          ).map(([id, label]) => (
            <span
              key={id}
              className="rounded border px-2 py-1"
              style={{
                borderColor: stage === id ? "var(--fs-amber)" : "var(--fs-border)",
                color: stage === id ? "var(--fs-amber)" : "var(--fs-muted)",
              }}
            >
              {label}
            </span>
          ))}
        </nav>
      </header>

      {error && (
        <div
          className="rounded border px-3 py-2 text-sm"
          style={{ borderColor: "var(--fs-red)", color: "#f0b7b7" }}
        >
          {error}
        </div>
      )}

      {stage === "import" && (
        <ImportScreen
          path={path}
          onPath={setPath}
          probe={probe}
          target={target}
          busy={busy === "probe"}
          onProbe={() => void onProbe()}
          resume={resume}
          onResume={(j) => void onResumeJob(j)}
          onDismissResume={() => setResume(null)}
          fmtDuration={fmtDuration}
        />
      )}

      {stage === "edit" && probe && (
        <>
          {/* Source bar + track toggles + encode policy (Phase 5 scope). */}
          <Panel
            title="Ready to encode"
            right={
              <button
                onClick={() => setStage("import")}
                className="rounded border px-3 py-1 text-xs"
                style={{ borderColor: "var(--fs-border-strong)", color: "var(--fs-cream)" }}
              >
                ← Change source
              </button>
            }
          >
            <div className="flex flex-wrap items-center gap-x-6 gap-y-3">
              <div className="min-w-0 flex-1">
                <p className="fs-mono truncate text-sm" style={{ color: "var(--fs-cream)" }}>
                  {path}
                </p>
                <p className="text-[11px]" style={{ color: "var(--fs-muted)" }}>
                  {fmtDuration(probe.duration_s)} · {probe.width}×{probe.height} →{" "}
                  {target ? `${target.width}×${target.height}` : "—"} · {probe.r_frame_rate} ·{" "}
                  {probe.codec_name}
                </p>
              </div>

              <label className="flex cursor-pointer items-center gap-2 text-sm" style={{ color: "var(--fs-cream)" }}>
                <input
                  type="checkbox"
                  checked={includeAudio}
                  disabled={probe.audio.length === 0}
                  onChange={(e) => setIncludeAudio(e.target.checked)}
                  className="h-4 w-4 accent-[var(--fs-amber)]"
                />
                Audio ({probe.audio.length})
              </label>
              <label className="flex cursor-pointer items-center gap-2 text-sm" style={{ color: "var(--fs-cream)" }}>
                <input
                  type="checkbox"
                  checked={includeSubs}
                  disabled={probe.subtitles.length === 0}
                  onChange={(e) => setIncludeSubs(e.target.checked)}
                  className="h-4 w-4 accent-[var(--fs-amber)]"
                />
                Subtitles ({probe.subtitles.length})
                {includeSubs && probe.subtitles.length > 0 && (
                  <span className="rounded border px-1.5 py-px text-[9px] tracking-widest uppercase" style={{ borderColor: "var(--fs-amber)", color: "var(--fs-amber)" }}>
                    MKV
                  </span>
                )}
              </label>

              <label className="flex flex-col gap-1 text-[11px] tracking-wide uppercase" style={{ color: "var(--fs-muted)" }}>
                Speed
                <select
                  value={priority}
                  onChange={(e) => setPriority(e.target.value as PriorityMode)}
                  className="rounded border px-2 py-1.5 text-sm outline-none"
                  style={{ background: "var(--fs-bg)", borderColor: "var(--fs-border)", color: "var(--fs-cream)" }}
                >
                  <option value="eco">Eco</option>
                  <option value="balanced">Balanced</option>
                  <option value="full_speed">Full Speed</option>
                </select>
              </label>
              <label className="flex flex-col gap-1 text-[11px] tracking-wide uppercase" style={{ color: "var(--fs-muted)" }}>
                Codec
                <select
                  value={codec}
                  onChange={(e) => setCodec(e.target.value as "h264" | "h265")}
                  className="rounded border px-2 py-1.5 text-sm outline-none"
                  style={{ background: "var(--fs-bg)", borderColor: "var(--fs-border)", color: "var(--fs-cream)" }}
                >
                  <option value="h264">H.264 (TV-safe)</option>
                  <option value="h265">H.265 (smaller)</option>
                </select>
              </label>
              <button
                onClick={() => void onStartEncode()}
                disabled={busy !== null}
                className="ml-auto rounded px-6 py-2.5 text-sm font-semibold disabled:opacity-40"
                style={{ background: "var(--fs-amber)", color: "#1a1512" }}
              >
                {busy === "start" ? "Starting…" : "▶ Start Encode"}
              </button>
            </div>
          </Panel>

          <Panel
            title="Preview Studio · 15 s split-screen"
            right={
              <div className="flex items-center gap-2">
                <button
                  onClick={() => void onQuickJump()}
                  disabled={busy !== null}
                  className="rounded border px-3 py-1 text-xs disabled:opacity-40"
                  style={{ borderColor: "var(--fs-border-strong)", color: "var(--fs-cream)" }}
                >
                  {busy === "jump" ? "Scanning…" : "Quick-jump scan"}
                </button>
                <button
                  onClick={() => void onRender()}
                  disabled={busy !== null}
                  className="rounded px-3 py-1 text-xs font-medium disabled:opacity-40"
                  style={{ background: "var(--fs-amber)", color: "#1a1512" }}
                >
                  {busy === "render" ? "Rendering…" : "Render preview"}
                </button>
              </div>
            }
          >
            <div className="flex flex-col gap-4">
              <div className="flex flex-wrap items-end gap-4">
                <label
                  className="flex flex-col gap-1 text-[11px] tracking-wide uppercase"
                  style={{ color: "var(--fs-muted)" }}
                >
                  Timestamp (s)
                  <input
                    type="number"
                    min={0}
                    max={probe.duration_s}
                    step={0.1}
                    value={Number(previewTs.toFixed(1))}
                    onChange={(e) =>
                      setPreviewTs(
                        Math.max(0, Math.min(probe.duration_s, Number(e.target.value) || 0)),
                      )
                    }
                    className="fs-mono w-28 rounded border px-2 py-1 text-sm outline-none"
                    style={{
                      background: "var(--fs-bg)",
                      borderColor: "var(--fs-border)",
                      color: "var(--fs-cream)",
                    }}
                  />
                </label>
                {pair && (
                  <span className="fs-mono text-[11px]" style={{ color: "var(--fs-muted)" }}>
                    render {pair.render_id} · {pair.target_width}×{pair.target_height} ·{" "}
                    {pair.use_gpu ? "GPU" : "CPU fallback"}
                  </span>
                )}
              </div>

              <Timeline
                duration={probe.duration_s}
                position={previewTs}
                onSeek={(t) => {
                  setPreviewTs(t);
                  setPair(null);
                }}
                quickJump={qj}
                onJump={(kind) => {
                  const t =
                    kind === "mid" ? qj?.mid_s : kind === "dark" ? qj?.dark_s : qj?.closeup_s;
                  if (t != null) void onRender(t);
                }}
              />

              {busy === "render" && (
                <p className="text-sm" style={{ color: "var(--fs-muted)" }}>
                  Rendering both sides with identical input seeks — frame-aligned, no cache
                  reuse…
                </p>
              )}
              {pair && <SplitCompare pair={pair} onClose={() => setPair(null)} />}
            </div>
          </Panel>

          <Panel title="Era presets · metallic cards">
            <PresetCards
              presets={presets}
              selected={presetSel}
              onSelect={(id) => {
                setPresetSel(id);
                setPair(null);
              }}
            />
          </Panel>

          {customSelected && (
            <DirectorSliders value={sliders} onChange={(v) => { setSliders(v); setPair(null); }} />
          )}

          <Panel
            title="Size · capped VBR + disk pre-flight"
            right={
              <button
                onClick={() => void onDiskCheck()}
                disabled={busy !== null || !est}
                className="rounded border px-3 py-1 text-xs disabled:opacity-40"
                style={{ borderColor: "var(--fs-border-strong)", color: "var(--fs-cream)" }}
              >
                {busy === "disk" ? "Checking…" : "Check free space (2.2×)"}
              </button>
            }
          >
            {est ? (
              <div className="flex flex-col gap-4">
                <div className="flex flex-wrap items-center gap-2">
                  {BUDGET_CHIPS.map((c) => {
                    const active =
                      c.id === "auto" ? budgetGb.trim() === "" : budgetGb.trim() === c.gb;
                    return (
                      <button
                        key={c.id}
                        onClick={() => applyChip(c.gb)}
                        className="rounded-full border px-3 py-1 text-xs transition"
                        style={{
                          borderColor: active ? "var(--fs-amber)" : "var(--fs-border-strong)",
                          color: active ? "var(--fs-amber)" : "var(--fs-cream)",
                          background: active ? "rgba(232,163,61,0.12)" : "transparent",
                        }}
                      >
                        {c.label}
                      </button>
                    );
                  })}
                  <label className="ml-2 flex items-center gap-2 text-[11px]" style={{ color: "var(--fs-muted)" }}>
                    Custom
                    <input
                      inputMode="decimal"
                      placeholder="GB"
                      value={budgetGb}
                      onChange={(e) => setBudgetGb(e.target.value)}
                      onBlur={() => void onEstimate(budgetGb, tier)}
                      className="fs-mono w-24 rounded border px-2 py-1 text-sm outline-none"
                      style={{
                        background: "var(--fs-bg)",
                        borderColor: "var(--fs-border)",
                        color: "var(--fs-cream)",
                      }}
                    />
                  </label>
                  <label className="flex items-center gap-2 text-[11px]" style={{ color: "var(--fs-muted)" }}>
                    Tier
                    <select
                      value={tier}
                      onChange={(e) => {
                        const tr = e.target.value as "high" | "balanced" | "compact";
                        setTier(tr);
                        void onEstimate(budgetGb, tr);
                      }}
                      className="rounded border px-2 py-1 text-sm outline-none"
                      style={{
                        background: "var(--fs-bg)",
                        borderColor: "var(--fs-border)",
                        color: "var(--fs-cream)",
                      }}
                    >
                      <option value="high">High</option>
                      <option value="balanced">Balanced</option>
                      <option value="compact">Compact</option>
                    </select>
                  </label>
                </div>
                <div className="grid grid-cols-2 gap-4 md:grid-cols-4">
                  <Stat
                    label="Est. typical size"
                    value={`${(est.typical_bytes / 1e9).toFixed(2)} GB`}
                  />
                  <Stat
                    label="Hard Max Size Cap"
                    value={`${(est.max_cap_bytes / 1e9).toFixed(2)} GB`}
                  />
                  <Stat
                    label="Video nominal → ceiling"
                    value={`${est.typical_video_kbps} → ${est.max_video_kbps} kbps`}
                  />
                  <Stat label="Audio" value={`${est.audio_kbps} kbps`} />
                </div>
                <p className="text-[11px]" style={{ color: "var(--fs-muted)" }}>
                  {est.from_budget
                    ? "bitrate pinned by your budget — the cap below is the promise (never exceeds the chip)"
                    : "capped CRF/VBR: typical ≈ nominal, ceiling never exceeded"}
                </p>
                {disk ? (
                  <div
                    className="rounded border px-3 py-2 text-sm"
                    style={{
                      borderColor: disk.ok ? "var(--fs-green)" : "var(--fs-red)",
                      color: disk.ok ? "var(--fs-green)" : "#f0b7b7",
                    }}
                  >
                    {disk.ok ? "OK" : "INSUFFICIENT"} — free {(disk.free_bytes / 1e9).toFixed(1)} GB
                    on {disk.path} · need {(disk.required_bytes / 1e9).toFixed(1)} GB (2.2 ×{" "}
                    {(disk.max_cap_bytes / 1e9).toFixed(2)} GB hard cap)
                  </div>
                ) : (
                  <p className="text-[11px]" style={{ color: "var(--fs-muted)" }}>
                    Pre-flight: the work + output volume must hold at least 2.2 × the Hard Max
                    Size Cap (chunk staging peaks at ~2×) before a job may start.
                  </p>
                )}
              </div>
            ) : (
              <p className="text-sm" style={{ color: "var(--fs-muted)" }}>
                Probe a source to estimate — never a guess: capped VBR means the hard cap is
                enforced by the encoder.
              </p>
            )}
          </Panel>

          <Panel
            title="Encoder (locked per job)"
            right={
              <button
                onClick={() => void onDetect()}
                disabled={busy !== null}
                className="rounded border px-3 py-1 text-xs disabled:opacity-40"
                style={{ borderColor: "var(--fs-border-strong)", color: "var(--fs-cream)" }}
              >
                {busy === "encoders" ? "Probing…" : "Detect"}
              </button>
            }
          >
            {encoders ? (
              <div className="flex flex-col gap-2">
                <div className="flex gap-4 text-sm">
                  <span style={{ color: "var(--fs-muted)" }}>H.264 →</span>
                  <span className="fs-mono" style={{ color: "var(--fs-amber)" }}>
                    {encoders.selected_h264 ?? "NONE"}
                  </span>
                  <span style={{ color: "var(--fs-muted)" }}>H.265 →</span>
                  <span className="fs-mono" style={{ color: "var(--fs-amber)" }}>
                    {encoders.selected_h265 ?? "NONE"}
                  </span>
                </div>
                <p className="text-[11px]" style={{ color: "var(--fs-muted)" }}>
                  Chain walked once before chunk 0 — selection is locked for the entire job
                  (PLAN §4.5).
                </p>
              </div>
            ) : (
              <p className="text-sm" style={{ color: "var(--fs-muted)" }}>
                Runs automatically when the encode starts (one trial per encoder, cached against
                the FFmpeg fingerprint).
              </p>
            )}
          </Panel>
        </>
      )}

      {stage === "encode" && job && (
        <EncodeStage
          job={job}
          chunks={chunks}
          phase={phase}
          progress={progress}
          logs={logs}
          sourceFps={probe?.fps ?? 24}
          jobError={jobError}
          onPause={onPause}
          onCancel={onCancel}
          onResume={() => void onResumeJob(job)}
          onBack={() => setStage(probe ? "edit" : "import")}
          notice={notice}
        />
      )}

      {stage === "done" && job && (
        <DoneScreen
          job={job}
          outputPath={finishedOutput || job.output_path}
          verifyNote={doneVerify ?? job.last_error ?? null}
          chunksDone={job.chunks_done}
          chunksTotal={job.chunks_total}
          onOpenFolder={onOpenFolder}
          onNext={onNextMovie}
        />
      )}

      <AboutModal open={aboutOpen} onClose={() => setAboutOpen(false)} />

      {closeAsk && (
        <ClosePrompt
          waiting={closeWaiting}
          busy={closeBusy}
          onKeepRunning={closeKeepRunning}
          onPauseExit={() => void closePauseExit()}
          onCancelExit={() => void closeCancelExit()}
        />
      )}

      <footer
        className="mt-auto flex justify-between border-t pt-3 text-[11px]"
        style={{ borderColor: "var(--fs-border)", color: "var(--fs-muted)" }}
      >
        <span>FilmSutra v1.0.0 · com.filmsutra.app · 100% offline</span>
        <span>PLAN §4 · Phase 5 · Gate 5 review pending</span>
      </footer>
    </div>
  );
}
