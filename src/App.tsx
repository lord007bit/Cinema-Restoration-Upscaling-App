import { useEffect, useState } from "react";
import {
  checkDiskSpace,
  clearPreview,
  detectEncoders,
  estimateSize,
  listPresets,
  probeFile,
  quickJumpScan,
  renderPreview,
  scaleTarget,
  type DiskCheck,
  type EncoderReport,
  type Preset,
  type PreviewPair,
  type ProbeResult,
  type QuickJump,
  type SizeEstimate,
} from "./api/tauri";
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

export default function App() {
  const [path, setPath] = useState("");
  const [probe, setProbe] = useState<ProbeResult | null>(null);
  const [target, setTarget] = useState<{ width: number; height: number } | null>(null);
  const [presets, setPresets] = useState<Preset[]>([]);
  const [encoders, setEncoders] = useState<EncoderReport | null>(null);
  const [busy, setBusy] = useState<
    "probe" | "encoders" | "jump" | "render" | "estimate" | "disk" | null
  >(null);
  const [error, setError] = useState<string | null>(null);

  // Phase 4: Preview Studio + honest estimator (Gate 4).
  const [previewTs, setPreviewTs] = useState(0);
  const [presetSel, setPresetSel] = useState<string>("");
  const [pair, setPair] = useState<PreviewPair | null>(null);
  const [qj, setQj] = useState<QuickJump | null>(null);
  const [est, setEst] = useState<SizeEstimate | null>(null);
  const [disk, setDisk] = useState<DiskCheck | null>(null);
  const [budgetGb, setBudgetGb] = useState<string>("");
  const [tier, setTier] = useState<"high" | "balanced" | "compact">("balanced");

  useEffect(() => {
    listPresets()
      .then((ps) => {
        setPresets(ps);
        const first = ps.find((p) => !p.custom);
        if (first) setPresetSel(first.id);
      })
      .catch((e) => setError(String(e)));
  }, []);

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
      // Honest capped-VBR estimate from the moment a source is known.
      const e = await estimateSize(p.duration_s, p.total_audio_bps, null, "balanced");
      setEst(e);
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
          presetSel || null,
          null,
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
      // Work + output live next to the source → its directory's volume.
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
        <span
          className="ml-auto rounded border px-2 py-1 text-[11px] tracking-widest uppercase"
          style={{ borderColor: "var(--fs-border)", color: "var(--fs-muted)" }}
        >
          Phase 4 · Preview Studio
        </span>
      </header>

      {error && (
        <div
          className="rounded border px-3 py-2 text-sm"
          style={{ borderColor: "var(--fs-red)", color: "#f0b7b7" }}
        >
          {error}
        </div>
      )}

      <Panel
        title="Import Source"
        right={
          <button
            onClick={onProbe}
            disabled={busy !== null || !path.trim()}
            className="rounded px-4 py-1.5 text-sm font-medium disabled:opacity-40"
            style={{ background: "var(--fs-amber)", color: "#1a1512" }}
          >
            {busy === "probe" ? "Probing…" : "Probe"}
          </button>
        }
      >
        <input
          value={path}
          onChange={(e) => setPath(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && onProbe()}
          placeholder="C:\Movies\master.mkv  (read-only — never modified)"
          className="fs-mono w-full rounded border px-3 py-2 text-sm outline-none"
          style={{
            background: "var(--fs-bg)",
            borderColor: "var(--fs-border)",
            color: "var(--fs-cream)",
          }}
        />
        {probe && (
          <div className="mt-4 grid grid-cols-2 gap-4 md:grid-cols-4">
            <Stat label="Duration" value={fmtDuration(probe.duration_s)} />
            <Stat
              label="Source"
              value={`${probe.width}×${probe.height} · SAR ${probe.sar}`}
            />
            <Stat
              label="Target (fit, no bars)"
              value={target ? `${target.width}×${target.height}` : "—"}
            />
            <Stat
              label="Frame rate"
              value={`${probe.r_frame_rate}${probe.vfr ? " · VFR!" : ""}`}
            />
            <Stat label="Codec" value={probe.codec_name} />
            <Stat
              label="Scan"
              value={`${probe.interlaced ? "interlaced" : "progressive"} · ${probe.field_order}`}
            />
            <Stat label="Audio streams" value={String(probe.audio.length)} />
            <Stat
              label="Keyframes"
              value={`${probe.keyframes_s.length} (chunk boundaries)`}
            />
            {probe.audio.length > 0 && (
              <Stat
                label="Audio"
                value={probe.audio
                  .map(
                    (a) =>
                      `${a.codec_name}${a.language ? ` (${a.language})` : ""}`,
                  )
                  .join(", ")}
              />
            )}
            {probe.subtitles.length > 0 && (
              <Stat
                label="Subtitles → MKV"
                value={probe.subtitles
                  .map(
                    (s) =>
                      `${s.codec_name}${s.language ? ` (${s.language})` : ""}`,
                  )
                  .join(", ")}
              />
            )}
          </div>
        )}
      </Panel>

      <Panel
        title="Preview Studio · 15 s split-screen"
        right={
          <div className="flex items-center gap-2">
            <button
              onClick={onQuickJump}
              disabled={busy !== null || !path.trim()}
              className="rounded border px-3 py-1 text-xs disabled:opacity-40"
              style={{ borderColor: "var(--fs-border-strong)", color: "var(--fs-cream)" }}
            >
              {busy === "jump" ? "Scanning…" : "Quick-jump scan"}
            </button>
            <button
              onClick={() => onRender()}
              disabled={busy !== null || !path.trim() || !probe}
              className="rounded px-3 py-1 text-xs font-medium disabled:opacity-40"
              style={{ background: "var(--fs-amber)", color: "#1a1512" }}
            >
              {busy === "render" ? "Rendering…" : "Render preview"}
            </button>
          </div>
        }
      >
        {probe ? (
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
              <label
                className="flex flex-col gap-1 text-[11px] tracking-wide uppercase"
                style={{ color: "var(--fs-muted)" }}
              >
                Era preset
                <select
                  value={presetSel}
                  onChange={(e) => setPresetSel(e.target.value)}
                  className="rounded border px-2 py-1.5 text-sm outline-none"
                  style={{
                    background: "var(--fs-bg)",
                    borderColor: "var(--fs-border)",
                    color: "var(--fs-cream)",
                  }}
                >
                  {presets.map((p) => (
                    <option key={p.id} value={p.id}>
                      {p.name}
                      {p.custom ? " (sliders)" : ""}
                    </option>
                  ))}
                </select>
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
        ) : (
          <p className="text-sm" style={{ color: "var(--fs-muted)" }}>
            Probe a source first — previews are cut read-only, the master file is never
            touched.
          </p>
        )}
      </Panel>

      <Panel
        title="Size · capped VBR + disk pre-flight"
        right={
          <button
            onClick={onDiskCheck}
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
            <div className="flex flex-wrap items-end gap-4">
              <label
                className="flex flex-col gap-1 text-[11px] tracking-wide uppercase"
                style={{ color: "var(--fs-muted)" }}
              >
                Size budget (GB, optional)
                <input
                  inputMode="decimal"
                  placeholder="tier nominal"
                  value={budgetGb}
                  onChange={(e) => setBudgetGb(e.target.value)}
                  onBlur={() => void onEstimate(budgetGb, tier)}
                  className="fs-mono w-36 rounded border px-2 py-1 text-sm outline-none"
                  style={{
                    background: "var(--fs-bg)",
                    borderColor: "var(--fs-border)",
                    color: "var(--fs-cream)",
                  }}
                />
              </label>
              <label
                className="flex flex-col gap-1 text-[11px] tracking-wide uppercase"
                style={{ color: "var(--fs-muted)" }}
              >
                Quality tier
                <select
                  value={tier}
                  onChange={(e) => {
                    const tr = e.target.value as "high" | "balanced" | "compact";
                    setTier(tr);
                    void onEstimate(budgetGb, tr);
                  }}
                  className="rounded border px-2 py-1.5 text-sm outline-none"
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
              <span className="text-[11px]" style={{ color: "var(--fs-muted)" }}>
                {est.from_budget
                  ? "bitrate pinned by your budget — the cap below is the promise"
                  : "capped CRF/VBR: typical ≈ nominal, ceiling never exceeded"}
              </span>
            </div>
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

      <div className="grid gap-5 md:grid-cols-2">
        <Panel title="Era Presets">
          <ul className="flex flex-col gap-2">
            {presets.map((p) => (
              <li
                key={p.id}
                className="flex items-center justify-between rounded border px-3 py-2"
                style={{ borderColor: "var(--fs-border)" }}
              >
                <div>
                  <div className="text-sm" style={{ color: "var(--fs-cream)" }}>
                    {p.name}
                  </div>
                  <div className="text-[11px]" style={{ color: "var(--fs-muted)" }}>
                    {p.era} · {p.custom ? "sliders → chain" : p.default_shader}
                  </div>
                </div>
                <span
                  className="fs-mono text-[11px]"
                  style={{ color: "var(--fs-amber)" }}
                >
                  {p.custom ? "CUSTOM" : `${p.steps.length} steps`}
                </span>
              </li>
            ))}
            {presets.length === 0 && (
              <li className="text-sm" style={{ color: "var(--fs-muted)" }}>
                loading presets.json…
              </li>
            )}
          </ul>
        </Panel>

        <Panel
          title="Encoder (locked per job)"
          right={
            <button
              onClick={onDetect}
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
              <div className="grid grid-cols-2 gap-1">
                {encoders.probes.map((p) => (
                  <div
                    key={p.encoder}
                    className="fs-mono flex justify-between rounded px-2 py-1 text-xs"
                    style={{ background: "var(--fs-bg)" }}
                  >
                    <span style={{ color: "var(--fs-cream)" }}>{p.encoder}</span>
                    <span style={{ color: p.ok ? "var(--fs-green)" : "var(--fs-red)" }}>
                      {p.ok ? "OK" : "FAIL"}
                    </span>
                  </div>
                ))}
              </div>
              <p className="text-[11px]" style={{ color: "var(--fs-muted)" }}>
                Chain walked once before chunk 0 — selection is locked for the
                entire job (PLAN §4.5).
              </p>
            </div>
          ) : (
            <p className="text-sm" style={{ color: "var(--fs-muted)" }}>
              Not probed yet. Runs a one-frame trial per encoder and caches the
              result against the FFmpeg fingerprint.
            </p>
          )}
        </Panel>
      </div>

      <footer
        className="mt-auto flex justify-between border-t pt-3 text-[11px]"
        style={{ borderColor: "var(--fs-border)", color: "var(--fs-muted)" }}
      >
        <span>FilmSutra v0.1.0 · com.filmsutra.app · 100% offline</span>
        <span>PLAN §4 · Phase 4 · Gate 4 review pending</span>
      </footer>
    </div>
  );
}
