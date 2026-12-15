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
