// SPDX-License-Identifier: Apache-2.0
// Copyright (C) 2026 MOSSLS

//! EffectCraft API 2 manifest and flat-parameter mapping for `mos.linearwipe`.

use crate::engine::{self, Params, WaveShape};
use serde_json::{json, Value};

pub const EFFECT_ID: &str = "mos.linearwipe";

// Flat parameter indices (15 f64 slots total across 12 logical parameters).
pub const I_COMPLETION: usize = 0;
pub const I_ANGLE: usize = 1;
pub const I_FEATHER: usize = 2;
pub const I_EDGE_GLOW_WIDTH: usize = 3;
pub const I_EDGE_GLOW_INTENSITY: usize = 4;
pub const I_EDGE_GLOW_COLOR_R: usize = 5;
pub const I_EDGE_GLOW_COLOR_G: usize = 6;
pub const I_EDGE_GLOW_COLOR_B: usize = 7;
pub const I_EDGE_GLOW_COLOR_A: usize = 8;
pub const I_WAVE_AMP: usize = 9;
pub const I_WAVE_FREQ: usize = 10;
pub const I_WAVE_SPEED: usize = 11;
pub const I_WAVE_SHAPE: usize = 12;
pub const I_INVERT: usize = 13;
pub const I_MIX: usize = 14;

#[cfg(test)]
pub const FLAT_LEN: usize = 15;

pub fn manifest() -> Value {
    json!({
        "api": 2,
        "id": EFFECT_ID,
        "name": "mos_线性擦除",
        "category": "MOS 形变",
        "version": "1.0.0",
        "author": "MOSSLS",
        "description": "高精度定向线性擦除转场：按图层定向投影边界精准计算 0%–100% 完整擦除进度（含波浪幅值与羽化余量），支持柔和羽化、可溢出至擦除区的双层边缘高光、正弦/三角/锯齿噪波动画边缘与翻转。",
        "params": [
            {
                "id": "completion",
                "name": "过渡完成 %",
                "type": "slider",
                "default": 35.0,
                "min": 0.0,
                "max": 100.0,
                "decimals": 1
            },
            {
                "id": "angle",
                "name": "擦除角度",
                "type": "angle",
                "default": 90.0
            },
            {
                "id": "feather",
                "name": "羽化 px",
                "type": "slider",
                "default": 20.0,
                "min": 0.0,
                "max": 400.0,
                "sliderMax": 150.0,
                "decimals": 1
            },
            {
                "id": "edge_glow_width",
                "name": "高光宽度 px",
                "type": "slider",
                "group": "边缘高光",
                "default": 0.0,
                "min": 0.0,
                "max": 200.0,
                "sliderMax": 80.0,
                "decimals": 1
            },
            {
                "id": "edge_glow_intensity",
                "name": "高光强度 %",
                "type": "slider",
                "group": "边缘高光",
                "default": 100.0,
                "min": 0.0,
                "max": 400.0,
                "sliderMax": 200.0,
                "decimals": 1
            },
            {
                "id": "edge_glow_color",
                "name": "高光颜色",
                "type": "color",
                "group": "边缘高光",
                "default": [1.0, 0.72, 0.28, 1.0]
            },
            {
                "id": "wave_amp",
                "name": "波浪幅度 px",
                "type": "slider",
                "group": "波浪边缘",
                "default": 0.0,
                "min": 0.0,
                "max": 200.0,
                "sliderMax": 80.0,
                "decimals": 1
            },
            {
                "id": "wave_freq",
                "name": "波浪频率",
                "type": "slider",
                "group": "波浪边缘",
                "default": 6.0,
                "min": 0.0,
                "max": 40.0,
                "sliderMax": 20.0,
                "decimals": 2
            },
            {
                "id": "wave_speed",
                "name": "波浪速度 (周/秒)",
                "type": "slider",
                "group": "波浪边缘",
                "default": 0.0,
                "min": -20.0,
                "max": 20.0,
                "sliderMin": -5.0,
                "sliderMax": 5.0,
                "decimals": 2
            },
            {
                "id": "wave_shape",
                "name": "波浪形状",
                "type": "popup",
                "group": "波浪边缘",
                "default": 0,
                "options": ["正弦波 (Sine)", "三角波 (Triangle)", "锯齿噪波 (Jagged Noise)"]
            },
            {
                "id": "invert",
                "name": "反转擦除",
                "type": "checkbox",
                "group": "输出",
                "default": false
            },
            {
                "id": "mix",
                "name": "总体混合 %",
                "type": "slider",
                "group": "输出",
                "default": 100.0,
                "min": 0.0,
                "max": 100.0,
                "decimals": 1
            }
        ]
    })
}

#[inline]
fn get_f32(flat: &[f64], idx: usize, default: f32) -> f32 {
    flat.get(idx)
        .copied()
        .filter(|v| v.is_finite())
        .map(|v| v as f32)
        .unwrap_or(default)
}

pub fn parse_params(
    flat: &[f64],
    _texts: &[String],
    _origin: [f64; 2],
    _layer_size: [f64; 2],
    _scale: f64,
) -> Params {
    let d = Params::default();
    let shape_idx = flat
        .get(I_WAVE_SHAPE)
        .copied()
        .filter(|v| v.is_finite())
        .map(|v| v.round() as i32)
        .unwrap_or(d.wave_shape as i32);
    let invert = flat
        .get(I_INVERT)
        .copied()
        .filter(|v| v.is_finite())
        .map(|v| v >= 0.5)
        .unwrap_or(d.invert);

    Params {
        completion: get_f32(flat, I_COMPLETION, d.completion),
        angle: get_f32(flat, I_ANGLE, d.angle),
        feather: get_f32(flat, I_FEATHER, d.feather),
        edge_glow_width: get_f32(flat, I_EDGE_GLOW_WIDTH, d.edge_glow_width),
        edge_glow_intensity: get_f32(flat, I_EDGE_GLOW_INTENSITY, d.edge_glow_intensity),
        edge_glow_color: [
            get_f32(flat, I_EDGE_GLOW_COLOR_R, d.edge_glow_color[0]),
            get_f32(flat, I_EDGE_GLOW_COLOR_G, d.edge_glow_color[1]),
            get_f32(flat, I_EDGE_GLOW_COLOR_B, d.edge_glow_color[2]),
            get_f32(flat, I_EDGE_GLOW_COLOR_A, d.edge_glow_color[3]),
        ],
        wave_amp: get_f32(flat, I_WAVE_AMP, d.wave_amp),
        wave_freq: get_f32(flat, I_WAVE_FREQ, d.wave_freq),
        wave_speed: get_f32(flat, I_WAVE_SPEED, d.wave_speed),
        wave_shape: WaveShape::from_index(shape_idx),
        invert,
        mix: get_f32(flat, I_MIX, d.mix),
    }
}

pub fn padding_from_flat(flat: &[f64], scale: f64) -> u32 {
    let params = parse_params(flat, &[], [0.0, 0.0], [0.0, 0.0], scale);
    engine::padding(&params, scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_is_valid_and_matches_flat_len() {
        let m = manifest();
        assert_eq!(m["api"], 2);
        assert_eq!(m["id"], EFFECT_ID);
        let params = m["params"].as_array().expect("params array");
        assert_eq!(params.len(), 12);

        let mut slots = 0usize;
        for p in params {
            match p["type"].as_str().unwrap() {
                "slider" => {
                    let min = p["min"].as_f64().unwrap();
                    let max = p["max"].as_f64().unwrap();
                    let def = p["default"].as_f64().unwrap();
                    assert!(min <= def && def <= max, "bad slider range for {}", p["id"]);
                    if let (Some(smin), Some(smax)) = (
                        p.get("sliderMin").and_then(Value::as_f64),
                        p.get("sliderMax").and_then(Value::as_f64),
                    ) {
                        assert!(smin <= smax, "bad sliderMin/Max for {}", p["id"]);
                    }
                    slots += 1;
                }
                "angle" | "checkbox" => slots += 1,
                "popup" => {
                    let opts = p["options"].as_array().unwrap();
                    let def = p["default"].as_i64().unwrap();
                    assert!(def >= 0 && (def as usize) < opts.len());
                    slots += 1;
                }
                "color" => {
                    assert_eq!(p["default"].as_array().unwrap().len(), 4);
                    slots += 4;
                }
                other => panic!("unexpected type {other}"),
            }
        }
        assert_eq!(slots, FLAT_LEN);
    }

    #[test]
    fn parse_params_defaults_match_engine() {
        let flat = vec![
            35.0, 90.0, 20.0, 0.0, 100.0, 1.0, 0.72, 0.28, 1.0, 0.0, 6.0, 0.0, 0.0, 0.0, 100.0,
        ];
        let p = parse_params(&flat, &[], [0.0, 0.0], [100.0, 100.0], 1.0);
        assert_eq!(p.completion, 35.0);
        assert_eq!(p.angle, 90.0);
        assert_eq!(p.feather, 20.0);
        assert_eq!(p.wave_shape, WaveShape::Sine);
        assert!(!p.invert);
        assert_eq!(p.mix, 100.0);
        assert_eq!(padding_from_flat(&flat, 1.0), 0);
    }
}
