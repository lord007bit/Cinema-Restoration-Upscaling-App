import { useEffect, useState } from "react";
import {
  detectEncoders,
  listPresets,
  probeFile,
  scaleTarget,
  type EncoderReport,
  type Preset,
  type ProbeResult,
} from "./api/tauri";

const fmtDuration = (s: number) => {
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const sec = (s % 60).toFixed(1);
  return `${h}h ${String(m).padStart(2, "0")}m ${sec}s`;
};

const fmtSize = (bps: number, durationS: number) =>
  ((bps * durationS) / 8 / 1024 / 1024 / 1024).toFixed(2);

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
  const [busy, setBusy] = useState<"probe" | "encoders" | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    listPresets()
      .then(setPresets)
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
    } catch (e) {
      setError(String(e));
      setProbe(null);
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

  const estimatedGb = probe
    ? fmtSize(probe.total_audio_bps + 8_000_000, probe.duration_s)
    : null;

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
          Phase 2 · Core Pipeline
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
            {estimatedGb && (
              <Stat label="Est. 8 Mbps output" value={`${estimatedGb} GB`} />
            )}
          </div>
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
        <span>PLAN §4 · Phase 2 gate pending</span>
      </footer>
    </div>
  );
}
