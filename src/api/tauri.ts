// SPDX-FileCopyrightText: 2026 lord007bit
// SPDX-License-Identifier: GPL-3.0-or-later

/* Typed Tauri invoke wrappers (PLAN §3.3) — the frontend's only backend API. */
import { invoke } from "@tauri-apps/api/core";

export interface AudioStream {
  index: number;
  codec_name: string;
  channels?: number | null;
  sample_rate?: string | null;
  bit_rate?: number | null;
  language?: string | null;
}

export interface SubtitleStream {
  index: number;
  codec_name: string;
  language?: string | null;
}

export interface ProbeResult {
  path: string;
  duration_s: number;
  width: number;
  height: number;
  sar: string;
  display_width: number;
  r_frame_rate: string;
  avg_frame_rate: string;
  fps: number;
  vfr: boolean;
  field_order: string;
  interlaced: boolean;
  codec_name: string;
  pix_fmt?: string | null;
  color_transfer?: string | null;
  audio: AudioStream[];
  subtitles: SubtitleStream[];
  keyframes_s: number[];
  total_audio_bps: number;
}

export interface EncoderProbe {
  encoder: string;
  ok: boolean;
  error?: string | null;
}

export interface EncoderReport {
  fingerprint: string;
  selected_h264?: string | null;
  selected_h265?: string | null;
  probes: EncoderProbe[];
}

export interface PresetStep {
  filter: string;
  when?: string | null;
}

export interface Preset {
  id: string;
  name: string;
  era: string;
  default_shader: string;
  steps: PresetStep[];
  custom: boolean;
}

export interface ScaleTarget {
  width: number;
  height: number;
}

export const probeFile = (path: string) =>
  invoke<ProbeResult>("probe_file", { path });

export const detectEncoders = (ffmpeg?: string) =>
  invoke<EncoderReport>("detect_encoders", { ffmpeg });

export const listPresets = () => invoke<Preset[]>("list_presets");

export const scaleTarget = (width: number, height: number, sar: string) =>
  invoke<ScaleTarget>("scale_target", { width, height, sar });

// ------------------------------------------------------------ Phase 4 ----

/** Frame-aligned before/after 15 s pair (PLAN §4.7). */
export interface PreviewPair {
  before_path: string;
  restored_path: string;
  /** Unique per render — append `?v=${render_id}` to bust the WebView2 media cache. */
  render_id: string;
  timestamp_s: number;
  duration_s: number;
  fps: number;
  frames: number;
  target_width: number;
  target_height: number;
  use_gpu: boolean;
  elapsed_ms: number;
}

/** Timeline landmarks from the quick-jump scan (fold-in 4). */
export interface QuickJump {
  mid_s: number;
  dark_s: number;
  closeup_s: number;
  dark_is_dark: boolean;
  points: number;
  sampled: number;
  dark_luma: number;
  closeup_sharpness: number;
  elapsed_ms: number;
}

/** Capped-VBR estimate with the Hard Max Size Cap (fold-in 5). */
export interface SizeEstimate {
  duration_s: number;
  audio_kbps: number;
  typical_video_kbps: number;
  max_video_kbps: number;
  typical_bytes: number;
  max_cap_bytes: number;
  from_budget: boolean;
}

/** `free ≥ 2.2 × max_cap_bytes` pre-flight on the work/output volume. */
export interface DiskCheck {
  path: string;
  required_bytes: number;
  free_bytes: number;
  max_cap_bytes: number;
  ok: boolean;
}

/** Custom Director Mode slider values (0–100; contrast 80–130, sat 80–150). */
export interface DirectorSliders {
  deblock: number;
  denoise: number;
  sharpness: number;
  contrast: number;
  saturation: number;
  grain: number;
}

export const renderPreview = (
  source: string,
  timestamp_s: number,
  preset_id?: string | null,
  custom?: DirectorSliders | null,
) =>
  invoke<PreviewPair>("render_preview", {
    source,
    timestampS: timestamp_s,
    presetId: preset_id ?? null,
    custom: custom ?? null,
  });

export const quickJumpScan = (source: string) =>
  invoke<QuickJump>("quick_jump_scan", { source });

export const estimateSize = (
  duration_s: number,
  audio_bps: number,
  budget_gb?: number | null,
  tier?: "high" | "balanced" | "compact" | null,
) =>
  invoke<SizeEstimate>("estimate_size", {
    durationS: duration_s,
    audioBps: audio_bps,
    budgetGb: budget_gb ?? null,
    tier: tier ?? null,
  });

export const checkDiskSpace = (path: string, max_cap_bytes: number) =>
  invoke<DiskCheck>("check_disk_space", { path, maxCapBytes: max_cap_bytes });

/** Purge stale preview renders (called on movie switch / before encode). */
export const clearPreview = () => invoke<number>("clear_preview");

// ------------------------------------------------------------ Phase 5 ----

/** One chunk's row in the Concept C grid (`01..36`). */
export interface ChunkInfo {
  index: number;
  start_s: number;
  end_s: number;
  status: "pending" | "encoding" | "verifying" | "done" | "failed";
  sha256?: string | null;
  frame_count: number;
  duration_s?: number | null;
  attempts: number;
}

/** Import → Encode resume banner / done-screen identity. */
export interface JobSummary {
  job_id: string;
  work_dir: string;
  phase: string;
  source: string;
  preset_id: string;
  chunks_done: number;
  chunks_total: number;
  output_path: string;
  last_error?: string | null;
  created_at: number;
}

/**
 * Push-only job events (§3.2) — never polled. serde `tag = "kind"` with
 * struct variants serializes FLAT: `{ kind: "progress", frame, fps, … }`.
 */
export type JobEvent =
  | {
      kind: "progress";
      job_id: string;
      chunk_index: number;
      chunk_total: number;
      frame: number;
      fps: number;
      out_time_s: number;
      chunk_duration_s: number;
      temp_bytes: number;
      free_bytes: number;
    }
  | {
      kind: "chunks";
      job_id: string;
      phase: string;
      chunks: ChunkInfo[];
      output_path: string;
      last_error?: string | null;
    }
  | { kind: "log"; job_id: string; line: string }
  | {
      kind: "finished";
      job_id: string;
      outcome: "complete" | "paused" | "failed";
      output_path: string;
      error?: string | null;
    };

export type PriorityMode = "eco" | "balanced" | "full_speed";

export type StartJobArgs = {
  source: string;
  presetId?: string | null;
  custom?: DirectorSliders | null;
  shader?: string | null;
  tier?: "high" | "balanced" | "compact" | null;
  budgetGb?: number | null;
  priority?: PriorityMode | null;
  codec?: "h264" | "h265" | null;
  includeAudio?: boolean | null;
  includeSubs?: boolean | null;
};

export const startJob = (args: StartJobArgs) =>
  invoke<JobSummary>("start_job", args);

export const resumeJob = (work_dir: string) =>
  invoke<JobSummary>("resume_job", { workDir: work_dir });

export const pauseJob = () => invoke<string>("pause_job");

export const cancelJob = () => invoke<string>("cancel_job");

/** Newest unfinished job (Resume banner) — `null` when everything is clean. */
export const findInterruptedJob = () =>
  invoke<JobSummary | null>("find_interrupted_job");

export const revealOutput = (path: string) =>
  invoke<void>("reveal_output", { path });

export const listShaders = () => invoke<string[]>("list_shaders");

/** Close-request companion (Phase 6): "pause" waits for the chunk boundary;
 *  "cancel" kills the child now and purges temp chunks. */
export const exitJob = (mode: "pause" | "cancel") =>
  invoke<void>("exit_job", { mode });

/** Kill any live ffmpeg child, then exit the app (no orphans). */
export const exitApp = () => invoke<void>("exit_app");

/** About / System Info (Phase 6 fold-in 3). */
export interface SystemInfo {
  app_version: string;
  ffmpeg_path: string;
  ffmpeg_version: string;
  ffmpeg_buildconf: string;
  gpu_libplacebo: boolean;
  gpu_device?: number | null;
  license_text: string;
  shader_license_text: string;
}

export const systemInfo = () => invoke<SystemInfo>("system_info");
