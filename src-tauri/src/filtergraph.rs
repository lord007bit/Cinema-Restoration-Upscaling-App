// SPDX-FileCopyrightText: 2026 lord007bit
// SPDX-License-Identifier: GPL-3.0-or-later

//! Preset → filtergraph builder (PLAN §4.3) + aspect-preserving scaling math
//! (PLAN §4.4). `resources/presets.json` is the single source of truth for
//! era-preset chains; this module adds the device handoff wrapping (Vulkan
//! hwupload/hwdownload) and the CPU fallback when `libplacebo` is absent.

use serde::{Deserialize, Serialize};

use crate::probe::parse_fraction;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PresetStep {
    pub filter: String,
    /// Optional condition: `"interlaced"` → only include when source is interlaced.
    #[serde(default)]
    pub when: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Preset {
    pub id: String,
    pub name: String,
    pub era: String,
    pub default_shader: String,
    pub steps: Vec<PresetStep>,
    #[serde(default)]
    pub custom: bool,
}

#[derive(Debug, Deserialize)]
struct PresetFile {
    presets: Vec<Preset>,
}

/// Embedded copy of `resources/presets.json` — offline, no asset lookup needed.
const PRESETS_JSON: &str = include_str!("../resources/presets.json");

pub fn load_presets() -> Result<Vec<Preset>, String> {
    serde_json::from_str::<PresetFile>(PRESETS_JSON)
        .map(|f| f.presets)
        .map_err(|e| format!("presets.json invalid: {e}"))
}

/// Context for one filtergraph build.
#[derive(Debug, Clone)]
pub struct BuildCtx {
    /// Target width (§4.4 output of [`scale_to_target`]).
    pub width: u32,
    pub target_height: u32,
    /// Shader reference: bare filename (spawned with `current_dir` = shaders
    /// dir) or an [`escape_filter_path`]-ed absolute path.
    pub shader: String,
    /// True when the Vulkan `libplacebo` path is available (else CPU fallback).
    pub use_gpu: bool,
    pub interlaced: bool,
}

/// PLAN §4.4 — fit proportionally inside 1920×1080, mod-2, NO `pad`,
/// NO `scale=1920:1080`. The Smart TV handles letterbox/pillarbox bars.
pub fn scale_to_target(src_w: u32, src_h: u32, sar: &str) -> (u32, u32) {
    if src_w == 0 || src_h == 0 {
        return (1920, 1080);
    }
    let (num, den) = parse_fraction(sar).unwrap_or((1, 1));
    let display_w = src_w as f64 * num as f64 / den as f64;

    // Fit by height first.
    let mut tw = ((display_w * 1080.0 / src_h as f64) / 2.0).round() as u32 * 2;
    let mut th = 1080u32;

    // Too wide → fit by width instead.
    if tw > 1920 {
        tw = 1920;
        th = ((src_h as f64 * 1920.0 / display_w) / 2.0).round() as u32 * 2;
    }
    (tw.max(2), th.max(2))
}

/// Windows filtergraph-safe path: forward slashes + escaped drive colon so
/// `:` and `\` never break filter parsing (PLAN §4.3).
pub fn escape_filter_path(path: &str) -> String {
    path.replace('\\', "/").replace(':', "\\:")
}

/// Build the full `-vf` chain for a preset.
///
/// Device handoff (PLAN §4.3, Gate-1 patch 3):
///   CPU filters → `format=yuv420p,hwupload` → `libplacebo` →
///   `hwdownload,format=yuv420p` → CPU post-filters (`cas`, `noise`) → `setsar=1`
///
/// CPU fallback (no Vulkan): the `libplacebo` step becomes
///   `scale=<W>:<H>:flags=lanczos`.
pub fn build_filtergraph(preset: &Preset, ctx: &BuildCtx) -> String {
    let mut out: Vec<String> = Vec::new();
    for step in &preset.steps {
        if let Some(when) = &step.when {
            if when == "interlaced" && !ctx.interlaced {
                continue;
            }
        }
        let f = substitute(&step.filter, ctx);
        if step.filter.starts_with("libplacebo=") {
            if ctx.use_gpu {
                out.push("format=yuv420p".into());
                out.push("hwupload".into());
                out.push(f);
                out.push("hwdownload,format=yuv420p".into());
            } else {
                out.push(format!(
                    "scale={}:{}:flags=lanczos",
                    ctx.width, ctx.target_height
                ));
            }
        } else {
            out.push(f);
        }
    }
    out.join(",")
}

fn substitute(s: &str, ctx: &BuildCtx) -> String {
    s.replace("<W>", &ctx.width.to_string())
        .replace("<H>", &ctx.target_height.to_string())
        .replace("<SHADER>", &ctx.shader)
}

/// Custom Director Mode slider values (PLAN §4.3 Preset 4). Ranges mirror the
/// UI sliders: 0–100 for most, contrast 80–130, saturation 80–150.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirectorSliders {
    pub deblock: u8,
    pub denoise: u8,
    pub sharpness: u8,
    pub contrast: u8,
    pub saturation: u8,
    pub grain: u8,
}

impl Default for DirectorSliders {
    fn default() -> Self {
        Self {
            deblock: 30,
            denoise: 30,
            sharpness: 40,
            contrast: 100,
            saturation: 100,
            grain: 20,
        }
    }
}

/// Filter order is fixed (PLAN §4.3): deblock → denoise → color →
/// upscale(+GPU deband) → sharpen → grain → format.
pub fn build_custom_filtergraph(s: &DirectorSliders, ctx: &BuildCtx) -> String {
    let mut out: Vec<String> = Vec::new();

    if s.deblock > 0 {
        out.push(format!(
            "deblock=block=8:alpha={:.3}:beta={:.3}",
            0.25 * s.deblock as f64 / 100.0,
            0.20 * s.deblock as f64 / 100.0
        ));
    }
    if s.denoise > 0 {
        let v = s.denoise as f64 / 100.0;
        out.push(format!(
            "hqdn3d={:.2}:{:.2}:{:.2}:{:.2}",
            6.0 * v,
            4.5 * v,
            9.0 * v,
            6.5 * v
        ));
    }
    let contrast = (s.contrast.clamp(80, 130)) as f64 / 100.0;
    let saturation = (s.saturation.clamp(80, 150)) as f64 / 100.0;
    if (contrast - 1.0).abs() > f64::EPSILON || (saturation - 1.0).abs() > f64::EPSILON {
        out.push(format!(
            "eq=contrast={contrast:.2}:saturation={saturation:.2}"
        ));
    }

    // Upscale step (GPU or CPU fallback) with GPU deband on the GPU path.
    if ctx.use_gpu {
        out.push("format=yuv420p".into());
        out.push("hwupload".into());
        out.push(format!(
            "libplacebo=w={}:h={}:upscaler=ewa_lanczos:custom_shader_path={}:deband=true",
            ctx.width, ctx.target_height, ctx.shader
        ));
        out.push("hwdownload,format=yuv420p".into());
    } else {
        out.push(format!(
            "scale={}:{}:flags=lanczos",
            ctx.width, ctx.target_height
        ));
    }

    if s.sharpness > 0 {
        out.push(format!(
            "cas=strength={:.2}",
            s.sharpness as f64 / 100.0
        ));
    }
    if s.grain > 0 {
        out.push(format!(
            "noise=alls={:.1}:allf=t",
            12.0 * s.grain as f64 / 100.0
        ));
    }
    out.push("format=yuv420p".into());
    out.push("setsar=1".into());
    out.join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_4_3() {
        // 640×480 4:3 → 1440×1080 (TV pillarboxes).
        assert_eq!(scale_to_target(640, 480, "1:1"), (1440, 1080));
    }

    #[test]
    fn scale_4_3_anamorphic() {
        // 720×480 SAR 8:9 (true 4:3 display) → 1440×1080.
        assert_eq!(scale_to_target(720, 480, "8:9"), (1440, 1080));
    }

    #[test]
    fn scale_2_39() {
        // 1920×804 2.39:1 → 1920×804 (TV letterboxes).
        assert_eq!(scale_to_target(1920, 804, "1:1"), (1920, 804));
    }

    #[test]
    fn scale_2_1_corrected_example() {
        // 720×360 (2:1) → 1920×960 — the corrected Gate-1 example.
        assert_eq!(scale_to_target(720, 360, "1:1"), (1920, 960));
    }

    #[test]
    fn scale_anamorphic_16_9() {
        // 720×576 PAL anamorphic (SAR 16:15 → 768×576 display = 4:3)…
        // …and 1440×1080 SAR 4:3 → exactly 1920×1080.
        assert_eq!(scale_to_target(1440, 1080, "4:3"), (1920, 1080));
    }

    #[test]
    fn escape_windows_path() {
        assert_eq!(
            escape_filter_path(r"C:\ProgramData\FilmSutra\shaders\FSRCNNX.glsl"),
            "C\\:/ProgramData/FilmSutra/shaders/FSRCNNX.glsl"
        );
    }

    #[test]
    fn presets_load() {
        let presets = load_presets().expect("presets.json must parse");
        assert!(presets.len() >= 4, "3 era presets + custom expected");
        assert!(presets.iter().any(|p| p.id == "classic_70s_80s"));
        assert!(presets.iter().any(|p| p.custom));
    }

    #[test]
    fn gpu_chain_wraps_libplacebo() {
        let presets = load_presets().unwrap();
        let p = presets.iter().find(|p| p.id == "classic_70s_80s").unwrap();
        let ctx = BuildCtx {
            width: 1440,
            target_height: 1080,
            shader: "FSRCNNX_x2_16-0-4-1.glsl".into(),
            use_gpu: true,
            interlaced: false,
        };
        let chain = build_filtergraph(p, &ctx);
        assert!(chain.contains("format=yuv420p,hwupload,libplacebo="));
        assert!(chain.contains("hwdownload,format=yuv420p,noise="));
        assert!(chain.contains("w=1440:h=1080"));
        // bwdif skipped on progressive sources
        assert!(!chain.contains("bwdif"));
        // no pad, no hard stretch
        assert!(!chain.contains("pad="));
        assert!(!chain.contains("scale=1920:1080"));
    }

    #[test]
    fn cpu_fallback_uses_lanczos() {
        let presets = load_presets().unwrap();
        let p = presets.iter().find(|p| p.id == "vcd_90s_early_dvd").unwrap();
        let ctx = BuildCtx {
            width: 1920,
            target_height: 960,
            shader: "ArtCNN_C4F16.glsl".into(),
            use_gpu: false,
            interlaced: false,
        };
        let chain = build_filtergraph(p, &ctx);
        assert!(chain.contains("scale=1920:960:flags=lanczos"));
        assert!(!chain.contains("libplacebo"));
        assert!(!chain.contains("hwupload"));
    }

    #[test]
    fn custom_director_order() {
        // Non-default contrast/saturation so the `eq` step is present
        // (at exactly 100/100 the color step is correctly omitted).
        let s = DirectorSliders {
            contrast: 110,
            saturation: 120,
            ..DirectorSliders::default()
        };
        let ctx = BuildCtx {
            width: 1920,
            target_height: 1080,
            shader: "x.glsl".into(),
            use_gpu: false,
            interlaced: false,
        };
        let chain = build_custom_filtergraph(&s, &ctx);
        let deblock = chain.find("deblock").unwrap();
        let hqdn = chain.find("hqdn3d").unwrap();
        let eq = chain.find("eq=").unwrap();
        let scale = chain.find("scale=").unwrap();
        let cas = chain.find("cas=").unwrap();
        let noise = chain.find("noise=").unwrap();
        assert!(deblock < hqdn && hqdn < eq && eq < scale && scale < cas && cas < noise);
    }

    #[test]
    fn custom_director_defaults_skip_eq() {
        // Defaults keep contrast/saturation at exactly 1.0 → no eq filter.
        let ctx = BuildCtx {
            width: 1920,
            target_height: 1080,
            shader: "x.glsl".into(),
            use_gpu: false,
            interlaced: false,
        };
        let chain = build_custom_filtergraph(&DirectorSliders::default(), &ctx);
        assert!(!chain.contains("eq="));
        assert!(chain.contains("deblock=") && chain.contains("hqdn3d="));
    }
}
