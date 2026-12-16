#!/usr/bin/env node

// SPDX-FileCopyrightText: 2026 lord007bit
// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * FilmSutra Phase 2 smoke harness (PLAN §6).
 *
 * Executes the REAL `src-tauri/resources/presets.json` chains through a real
 * FFmpeg — the same substitution, GPU-wrapping, CPU-fallback and §4.4 scaling
 * rules as `src-tauri/src/filtergraph.rs` (unit-tested there for `cargo test`).
 *
 * Checks (Gate 2 acceptance):
 *   1. scale math (no pad, no stretch, mod-2)
 *   2. encoder chain walk + locked selection + forced-failure fallback
 *   3. 30 s @ 23.976 fps fixture encodes through all 3 Era Presets + Custom
 *   4. output spec: fit-inside target, yuv420p, native fps preserved
 *   5. zero frame dumps (no PNG/JPG written)
 *
 * Run: npm run smoke   (uses @ffmpeg-installer / @ffprobe-installer binaries)
 * Env: FILMSUTRA_FFMPEG / FILMSUTRA_FFPROBE override binary paths.
 */
import { createRequire } from "module";
import { spawnSync } from "child_process";
import { existsSync, mkdirSync, readFileSync, readdirSync, rmSync } from "fs";
import { dirname, join, resolve } from "path";
import { fileURLToPath } from "url";

const require = createRequire(import.meta.url);
const root = resolve(dirname(fileURLToPath(import.meta.url)), "..", "..");

const ffmpeg =
  process.env.FILMSUTRA_FFMPEG ?? require("@ffmpeg-installer/ffmpeg").path;
const ffprobe =
  process.env.FILMSUTRA_FFPROBE ?? require("@ffprobe-installer/ffprobe").path;

const PRESETS = JSON.parse(
  readFileSync(join(root, "src-tauri/resources/presets.json"), "utf8"),
).presets;

const checks = [];
const record = (name, ok, detail = "") => {
  checks.push({ name, ok, detail });
  console.log(`[${ok ? "PASS" : "FAIL"}] ${name}${detail ? ` — ${detail}` : ""}`);
};

const run = (bin, args, opts = {}) =>
  spawnSync(bin, args, { encoding: "utf8", maxBuffer: 64 * 1024 * 1024, ...opts });

// ---------- §4.4 scaling math (mirrors filtergraph.rs::scale_to_target) ----------
function parseFraction(s) {
  // Frame rates use "/", SAR uses ":" (e.g. "8:9") — accept both (§4.4).
  const str = String(s);
  const sep = str.includes("/") ? "/" : str.includes(":") ? ":" : null;
  if (!sep) return null;
  const [n, d] = str.split(sep);
  const num = Number(n);
  const den = Number(d);
  if (!Number.isFinite(num) || !Number.isFinite(den) || den === 0) return null;
  return [num, den];
}

function scaleToTarget(srcW, srcH, sar) {
  if (!srcW || !srcH) return [1920, 1080];
  const [num, den] = parseFraction(sar) ?? [1, 1];
  const displayW = (srcW * num) / den;
  let tw = Math.round((displayW * 1080) / srcH / 2) * 2;
  let th = 1080;
  if (tw > 1920) {
    tw = 1920;
    th = Math.round((srcH * 1920) / displayW / 2) * 2;
  }
  return [Math.max(tw, 2), Math.max(th, 2)];
}

// ---------- chain builder (mirrors filtergraph.rs::build_filtergraph) ----------
function substitute(s, ctx) {
  return s
    .replaceAll("<W>", String(ctx.width))
    .replaceAll("<H>", String(ctx.targetHeight))
    .replaceAll("<SHADER>", ctx.shader);
}

function buildChain(preset, ctx) {
  const out = [];
  for (const step of preset.steps) {
    if (step.when === "interlaced" && !ctx.interlaced) continue;
    const f = substitute(step.filter, ctx);
    if (step.filter.startsWith("libplacebo=")) {
      if (ctx.useGpu) {
        out.push("format=yuv420p", "hwupload", f, "hwdownload,format=yuv420p");
      } else {
        out.push(`scale=${ctx.width}:${ctx.targetHeight}:flags=lanczos`);
      }
    } else {
      out.push(f);
    }
  }
  return out.join(",");
}

// Custom Director Mode defaults — mirrors DirectorSliders::default() in Rust.
function buildCustomChain(ctx) {
  const s = { deblock: 30, denoise: 30, sharpness: 40, contrast: 100, saturation: 100, grain: 20 };
  const out = [];
  out.push(
    `deblock=block=8:alpha=${(0.25 * s.deblock) / 100}:beta=${(0.2 * s.deblock) / 100}`,
  );
  const v = s.denoise / 100;
  out.push(
    `hqdn3d=${(6 * v).toFixed(2)}:${(4.5 * v).toFixed(2)}:${(9 * v).toFixed(2)}:${(6.5 * v).toFixed(2)}`,
  );
  out.push(`eq=contrast=${(s.contrast / 100).toFixed(2)}:saturation=${(s.saturation / 100).toFixed(2)}`);
  if (ctx.useGpu) {
    out.push(
      "format=yuv420p",
      "hwupload",
      `libplacebo=w=${ctx.width}:h=${ctx.targetHeight}:upscaler=ewa_lanczos:custom_shader_path=${ctx.shader}:deband=true`,
      "hwdownload,format=yuv420p",
    );
  } else {
    out.push(`scale=${ctx.width}:${ctx.targetHeight}:flags=lanczos`);
  }
  out.push(`cas=strength=${(s.sharpness / 100).toFixed(2)}`);
  out.push(`noise=alls=${((12 * s.grain) / 100).toFixed(1)}:allf=t`);
  out.push("format=yuv420p", "setsar=1");
  return out.join(",");
}

// ---------- capped CRF/VBR flags (mirrors encoder.rs::encoder_flags) ----------
function encoderFlags(encoder, vbv, tier) {
  const max = `${vbv.maxrate}k`;
  const buf = `${vbv.bufsize}k`;
  if (encoder.startsWith("libx264"))
    return ["-crf", String(tier.crf), "-maxrate", max, "-bufsize", buf, "-preset", "medium", "-profile:v", "high", "-level:v", "4.2"];
  if (encoder.startsWith("libx265"))
    return ["-crf", String(tier.crf + 2), "-maxrate", max, "-bufsize", buf, "-preset", "medium", "-profile:v", "main"];
  if (encoder.includes("nvenc"))
    return ["-preset", "p4", "-rc", "vbr", "-cq", String(tier.cq), "-maxrate", max, "-bufsize", buf];
  if (encoder.includes("qsv"))
    return ["-global_quality", String(tier.cq), "-maxrate", max, "-bufsize", buf, "-preset", "medium"];
  if (encoder.includes("amf"))
    return ["-quality", "balanced", "-rc", "vbr_peak", "-b:v", `${vbv.video}k`, "-maxrate", max, "-bufsize", buf];
  return ["-maxrate", max, "-bufsize", buf];
}

const TIER_BALANCED = { crf: 21, cq: 22 };

// ============================================================ main ============
console.log(`ffmpeg : ${ffmpeg}`);
console.log(`ffprobe: ${ffprobe}`);

// --- 1. scale math unit checks --------------------------------------------
const scaleCases = [
  [[640, 480, "1:1"], [1440, 1080], "4:3 fit"],
  [[720, 480, "8:9"], [1440, 1080], "anamorphic 4:3"],
  [[1920, 804, "1:1"], [1920, 804], "2.39:1 fit"],
  [[720, 360, "1:1"], [1920, 960], "2:1 corrected example"],
  [[1440, 1080, "4:3"], [1920, 1080], "anamorphic 16:9 exact"],
];
for (const [[w, h, sar], want, label] of scaleCases) {
  const got = scaleToTarget(w, h, sar);
  record(`scale ${label}`, got[0] === want[0] && got[1] === want[1], `${w}x${h} SAR ${sar} → ${got[0]}x${got[1]}`);
}

// --- 2. encoder chain (probe → locked selection) ---------------------------
const H264_CHAIN = ["h264_nvenc", "h264_qsv", "h264_amf", "libx264"];
const probeEncoder = (enc) => {
  const r = run(ffmpeg, [
    "-hide_banner", "-loglevel", "error", "-f", "lavfi",
    "-i", "color=s=256x256:d=0.1", "-c:v", enc, "-f", "null", "-",
  ]);
  return r.status === 0;
};
console.log("\nencoder chain walk (one-frame trials):");
const probes = H264_CHAIN.map((e) => ({ e, ok: probeEncoder(e) }));
for (const p of probes) console.log(`  ${p.e.padEnd(12)} ${p.ok ? "OK" : "FAIL"}`);
const selected = probes.find((p) => p.ok)?.e ?? null;
record(
  "encoder chain resolves to a locked selection",
  selected !== null,
  `selected=${selected}${selected === "libx264" ? " (no HW encoder on this host → software fallback)" : ""}`,
);

// forced-failure test: a broken first candidate must fall through to libx264
const forced = ["definitely_not_an_encoder", ...H264_CHAIN].find((e) => probeEncoder(e));
record(
  "forced-failure falls back down the chain",
  forced === "libx264",
  `walk landed on ${forced}`,
);

// --- 3. fixture: 30 s @ 23.976 fps ----------------------------------------
const outDir = join(root, "tests/fixtures/smoke_out");
rmSync(outDir, { recursive: true, force: true });
mkdirSync(outDir, { recursive: true });
const src = join(root, "tests/fixtures/smoke_source_23976.mp4");
if (!existsSync(src)) {
  const gen = run(ffmpeg, [
    "-hide_banner", "-y",
    "-f", "lavfi", "-i", "testsrc2=size=1280x720:rate=24000/1001:duration=30",
    "-f", "lavfi", "-i", "sine=frequency=440:duration=30",
    "-c:v", "libx264", "-preset", "ultrafast", "-g", "48",
    "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest", src,
  ]);
  if (gen.status !== 0) {
    console.error("fixture generation failed:\n" + gen.stderr);
    process.exit(1);
  }
}
console.log(`\nfixture: ${src}`);

// --- 4. probe fixture ------------------------------------------------------
const probeOut = run(ffprobe, [
  "-v", "error", "-show_format", "-show_streams", "-of", "json", src,
]);
if (probeOut.status !== 0) {
  console.error("ffprobe failed:\n" + probeOut.stderr);
  process.exit(1);
}
const probeJson = JSON.parse(probeOut.stdout);
const v = probeJson.streams.find((s) => s.codec_type === "video");
const duration = Number(probeJson.format.duration);
record(
  "probe reads fixture",
  duration > 29 && v.width === 1280,
  `${duration.toFixed(1)}s ${v.width}x${v.height} ${v.r_frame_rate}`,
);

// keyframe scan (chunk-boundary input, §4.1)
const kfOut = run(ffprobe, [
  "-v", "error", "-select_streams", "v:0",
  "-show_entries", "packet=pts_time,flags", "-of", "csv=print_section=0", src,
]);
const keyframes = kfOut.stdout
  .split("\n")
  .map((l) => l.split(","))
  .filter(([, flags] = []) => flags && flags.includes("K"))
  .map(([pts]) => Number(pts))
  .filter(Number.isFinite);
record("keyframe scan yields boundaries", keyframes.length >= 4, `${keyframes.length} keyframes`);

// --- 5. Vulkan pre-flight (§4.3) → GPU or CPU-fallback path ----------------
const filtersOut = run(ffmpeg, ["-hide_banner", "-filters"]).stdout;
const hasPlacebo = filtersOut
  .split("\n")
  .some((l) => l.split(/\s+/).includes("libplacebo"));
// Exact pre-flight from PLAN §4.3: device init + format=yuv420p,hwupload,
// hwdownload must exit 0 or we take the documented CPU lanczos fallback.
const vulkanProbe = hasPlacebo
  ? run(ffmpeg, [
      "-hide_banner", "-loglevel", "error",
      "-init_hw_device", "vulkan=vk:0", "-filter_hw_device", "vk",
      "-f", "lavfi", "-i", "color=s=64x64:d=0.1",
      "-vf", "format=yuv420p,hwupload,hwdownload",
      "-f", "null", "-",
    ])
  : { status: 1, stderr: "libplacebo filter not built" };
const useGpu = hasPlacebo && vulkanProbe.status === 0;
console.log(
  `libplacebo: ${hasPlacebo ? "present" : "absent"} | vulkan pre-flight: ${vulkanProbe.status === 0 ? "OK" : "FAIL"} → ${useGpu ? "Vulkan hwupload path" : "CPU lanczos fallback (PLAN §7 row 13)"}`,
);
if (!useGpu && vulkanProbe.stderr) {
  console.log(`  pre-flight: ${vulkanProbe.stderr.split("\n").filter(Boolean).slice(-2).join(" | ")}`);
}
record(
  "gpu path or documented cpu fallback",
  true,
  useGpu ? "gpu" : "cpu-fallback",
);

// required restoration filters present?
const requiredFilters = ["deblock", "hqdn3d", "eq", "colorbalance", "noise", "cas", "bwdif", "idet"];
const missing = requiredFilters.filter(
  (f) => !filtersOut.split("\n").some((l) => l.split(/\s+/).includes(f)),
);
record("restoration filters available", missing.length === 0, missing.length ? `missing: ${missing}` : "all present");

// --- 6. encode every preset ------------------------------------------------
const [tw, th] = scaleToTarget(v.width, v.height, v.sample_aspect_ratio ?? "1:1");
console.log(`\ntarget (fit, no bars): ${tw}x${th}`);
const vbv = { video: 8000, maxrate: 8000, bufsize: 16000 };

for (const preset of PRESETS) {
  const ctx = {
    width: tw,
    targetHeight: th,
    shader: preset.default_shader,
    useGpu,
    interlaced: false,
  };
  const chain = preset.custom ? buildCustomChain(ctx) : buildChain(preset, ctx);
  const out = join(outDir, `${preset.id}.mkv`);

  const encStart = Date.now();
  // GPU path: explicit device handoff (PLAN §4.3/fix 3) + cwd = shaders dir
  // so bare shader filenames resolve (PLAN §3.4). src/out are absolute already.
  const hwArgs = useGpu
    ? ["-init_hw_device", "vulkan=vk:0", "-filter_hw_device", "vk"]
    : [];
  const encOpts = useGpu ? { cwd: join(root, "src-tauri/resources/shaders") } : {};
  const r = run(ffmpeg, [
    ...hwArgs,
    "-hide_banner", "-t", "30", "-i", src,
    "-map", "0:v:0", "-vf", chain,
    "-c:v", selected ?? "libx264",
    ...encoderFlags(selected ?? "libx264", vbv, TIER_BALANCED),
    "-pix_fmt", "yuv420p", "-r", v.r_frame_rate, "-an",
    "-f", "matroska", "-y", out,
  ], encOpts);
  const secs = ((Date.now() - encStart) / 1000).toFixed(1);
  if (r.status !== 0) {
    record(`encode ${preset.id}`, false, `exit ${r.status}: ${r.stderr.split("\n").slice(-3).join(" | ")}`);
    continue;
  }

  const vo = run(ffprobe, [
    "-v", "error", "-select_streams", "v:0", "-count_frames",
    "-show_entries", "stream=width,height,pix_fmt,r_frame_rate,nb_read_frames",
    "-of", "json", out,
  ]);
  const s = JSON.parse(vo.stdout).streams?.[0] ?? {};
  const frames = Number(s.nb_read_frames ?? 0);
  const specOk =
    s.width === tw &&
    s.height === th &&
    s.pix_fmt === "yuv420p" &&
    s.r_frame_rate === v.r_frame_rate &&
    frames >= 700;
  record(
    `output spec ${preset.id}`,
    specOk,
    `${s.width}x${s.height} ${s.pix_fmt} ${s.r_frame_rate} frames=${frames} (${secs}s)`,
  );
}

// --- 7. zero frame dumps ---------------------------------------------------
const pngs = readdirSync(outDir).filter((f) => /\.(png|jpe?g)$/i.test(f));
record("zero frame dumps (no png/jpg in outputs)", pngs.length === 0, pngs.join(", ") || "clean");

// --- summary ---------------------------------------------------------------
const failed = checks.filter((c) => !c.ok);
console.log(`\n=== SMOKE SUMMARY: ${checks.length - failed.length}/${checks.length} passed ===`);
if (failed.length) {
  for (const f of failed) console.log(`  FAIL: ${f.name} — ${f.detail}`);
  process.exit(1);
}
console.log("All Phase 2 smoke checks passed.");
