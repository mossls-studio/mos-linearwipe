// SPDX-License-Identifier: Apache-2.0
// Copyright (C) 2026 MOSSLS

//! Pure-Rust rendering engine for `mos_线性擦除` (`mos.linearwipe`).
//!
//! This module has zero dependency on `serde_json`, `std::io`, or localization,
//! making it directly portable to EffectCraft native/WASM plug-in crates.
//!
//! ## Orientation Convention
//! Screen coordinates use `+X` right and `+Y` down. `angle` follows the standard
//! After Effects / BCC+ clockwise-from-up convention:
//! - travel normal `dir = (sin(rad), -cos(rad))` points from the erased side
//!   toward the kept side as `completion` advances from `0%` to `100%`.
//! - `0°`: horizontal edge wiping from **bottom → top** (`dir = (0, -1)`).
//! - `90°`: vertical edge wiping from **left → right** (`dir = (1, 0)`).
//! - `45°`: diagonal edge wiping from **bottom-left → top-right**.
//! - `180°`: horizontal edge wiping from **top → bottom** (`dir = (0, 1)`).
//! - `270° / -90°`: vertical edge wiping from **right → left** (`dir = (-1, 0)`).
//!
//! The sweep range expands by `wave_amp + feather/2 + epsilon` on both ends of
//! the layer's oriented projection `[-half_proj, +half_proj]`, guaranteeing
//! `completion = 0%` reveals 100% of the layer and `completion = 100%` wipes
//! 100% cleanly at any angle, feather width, or wave amplitude.

use std::f64::consts::TAU;
use std::thread;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaveShape {
    Sine = 0,
    Triangle = 1,
    JaggedNoise = 2,
}

impl WaveShape {
    pub fn from_index(idx: i32) -> Self {
        match idx {
            1 => Self::Triangle,
            2 => Self::JaggedNoise,
            _ => Self::Sine,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Params {
    /// Wipe progress in percent (`0.0..=100.0`).
    pub completion: f32,
    /// Wipe travel angle in degrees (clockwise from up; default `90.0` = left→right).
    pub angle: f32,
    /// Transition feather width in layer pixels (`0.0..=400.0`).
    pub feather: f32,
    /// Edge glow half-width in layer pixels (`0.0..=200.0`).
    pub edge_glow_width: f32,
    /// Edge glow intensity in percent (`0.0..=400.0`).
    pub edge_glow_intensity: f32,
    /// Edge glow RGBA color (RGB may exceed `1.0` in HDR; A modulates glow strength).
    pub edge_glow_color: [f32; 4],
    /// Wave/jagged displacement amplitude in layer pixels (`0.0..=200.0`).
    pub wave_amp: f32,
    /// Wave cycles across the layer's oriented wipe-edge extent (`0.0..=40.0`).
    pub wave_freq: f32,
    /// Wave phase animation speed in cycles per second (driven by layer `time`).
    pub wave_speed: f32,
    /// Wave profile shape along the wipe boundary.
    pub wave_shape: WaveShape,
    /// When true, swaps kept and erased regions (`reveal = 1.0 - reveal`).
    pub invert: bool,
    /// Blend with original frame in percent (`0.0..=100.0`; `0.0` is bit-exact identity).
    pub mix: f32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            completion: 35.0,
            angle: 90.0,
            feather: 20.0,
            edge_glow_width: 0.0,
            edge_glow_intensity: 100.0,
            edge_glow_color: [1.0, 0.72, 0.28, 1.0],
            wave_amp: 0.0,
            wave_freq: 6.0,
            wave_speed: 0.0,
            wave_shape: WaveShape::Sine,
            invert: false,
            mix: 100.0,
        }
    }
}

/// Linear wipe never expands outside layer bounds.
pub fn padding(_params: &Params, _scale: f64) -> u32 {
    0
}

#[inline]
fn sanitize_f32(v: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        0.0
    }
}

#[inline]
fn sanitize_f64(v: f64) -> f64 {
    if v.is_finite() {
        v
    } else {
        0.0
    }
}

#[inline]
fn smoothstep_f64(edge0: f64, edge1: f64, x: f64) -> f64 {
    let span = edge1 - edge0;
    if span.abs() <= 1e-12 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / span).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn hash1_signed(n: i64) -> f64 {
    let mut x = (n as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    let u = (x >> 40) as f64 / ((1u32 << 24) - 1) as f64;
    u * 2.0 - 1.0
}

#[inline]
fn vnoise1_linear(t: f64) -> f64 {
    let i = t.floor() as i64;
    let f = t - i as f64;
    let a = hash1_signed(i);
    let b = hash1_signed(i.wrapping_add(1));
    a + (b - a) * f
}

/// Evaluates deterministic wave displacement strictly in `[-1.0, 1.0]`.
#[inline]
fn eval_wave(x: f64, shape: WaveShape) -> f64 {
    match shape {
        WaveShape::Sine => (x * TAU).sin(),
        WaveShape::Triangle => {
            // Phase-aligned with sine: 0 at x=0, +1 at x=0.25, -1 at x=0.75.
            let f = (x + 0.25).rem_euclid(1.0);
            1.0 - 4.0 * (f - 0.5).abs()
        }
        WaveShape::JaggedNoise => {
            // Three-octave linear-interpolated value noise for a crisp torn edge.
            let t = x * 2.0;
            let o1 = vnoise1_linear(t);
            let o2 = vnoise1_linear(t * 2.13 + 17.3);
            let o3 = vnoise1_linear(t * 4.71 + 43.9);
            (o1 * 0.58 + o2 * 0.28 + o3 * 0.14).clamp(-1.0, 1.0)
        }
    }
}

struct RenderPlan {
    width: usize,
    cx: f64,
    cy: f64,
    dx: f64,
    dy: f64,
    tx: f64,
    ty: f64,
    inv_span_tan: f64,
    hf: f64,
    inv_two_hf: f64,
    threshold: f64,
    amp_px: f64,
    freq: f64,
    phase: f64,
    wave_active: bool,
    wave_shape: WaveShape,
    glow_w_px: f64,
    inv_glow_w: f64,
    glow_r: f32,
    glow_g: f32,
    glow_b: f32,
    glow_strength: f32,
    glow_active: bool,
    invert: bool,
    mix: f32,
    fast_reveal_all: bool,
    fast_wipe_all: bool,
}

#[inline]
fn process_pixel(p: &mut [f32], s_base: f64, t_base: f64, plan: &RenderPlan) {
    let sa = sanitize_f32(p[3]).clamp(0.0, 1.0);
    let (sr, sg, sb) = if sa <= 0.0 {
        (0.0, 0.0, 0.0)
    } else {
        (
            sanitize_f32(p[0]),
            sanitize_f32(p[1]),
            sanitize_f32(p[2]),
        )
    };

    if plan.fast_reveal_all {
        p[0] = sr;
        p[1] = sg;
        p[2] = sb;
        p[3] = sa;
        return;
    }

    if plan.fast_wipe_all {
        let m = plan.mix;
        if m >= 1.0 {
            p[0] = 0.0;
            p[1] = 0.0;
            p[2] = 0.0;
            p[3] = 0.0;
        } else {
            let inv_m = 1.0 - m;
            p[0] = sr * inv_m;
            p[1] = sg * inv_m;
            p[2] = sb * inv_m;
            p[3] = sa * inv_m;
        }
        return;
    }

    let wave_offset = if plan.wave_active {
        let u = t_base * plan.inv_span_tan + 0.5;
        eval_wave(u * plan.freq + plan.phase, plan.wave_shape) * plan.amp_px
    } else {
        0.0
    };

    let s = (s_base + wave_offset) - plan.threshold;
    let tt = ((s + plan.hf) * plan.inv_two_hf).clamp(0.0, 1.0);
    let mut reveal = (tt * tt * (3.0 - 2.0 * tt)) as f32;
    if plan.invert {
        reveal = 1.0 - reveal;
    }

    let wr = sr * reveal;
    let wg = sg * reveal;
    let wb = sb * reveal;
    let wa = sa * reveal;

    let (out_r, out_g, out_b, out_a) = if plan.glow_active && sa > 0.0 {
        let dist = s.abs();
        if dist < plan.glow_w_px {
            let n = (1.0 - dist * plan.inv_glow_w) as f32;
            let halo = n * n * (3.0 - 2.0 * n);
            let n2 = n * n;
            let core = n2 * n2;
            let profile = halo * 0.65 + core * 0.55;
            let g = profile * plan.glow_strength * sa;

            let gr = plan.glow_r * g;
            let gg = plan.glow_g * g;
            let gb = plan.glow_b * g;
            // Carry clean non-zero premultiplied alpha so EffectCraft's `over`
            // compositor preserves edge glow overflowing into erased regions.
            let glow_a = gr.max(gg).max(gb).clamp(0.0, 1.0);

            let oa = (wa + glow_a * (1.0 - wa)).clamp(0.0, 1.0);
            (wr + gr, wg + gg, wb + gb, oa)
        } else {
            (wr, wg, wb, wa)
        }
    } else {
        (wr, wg, wb, wa)
    };

    let m = plan.mix;
    if m >= 1.0 {
        p[0] = out_r;
        p[1] = out_g;
        p[2] = out_b;
        p[3] = out_a;
    } else {
        p[0] = sr + (out_r - sr) * m;
        p[1] = sg + (out_g - sg) * m;
        p[2] = sb + (out_b - sb) * m;
        p[3] = sa + (out_a - sa) * m;
    }
}

fn process_band(band: &mut [f32], y_start: usize, plan: &RenderPlan) {
    let w = plan.width;
    let stride = w * 4;
    for (local_y, row) in band.chunks_exact_mut(stride).enumerate() {
        let ry = (y_start + local_y) as f64 + 0.5 - plan.cy;
        let row_proj = ry * plan.dy;
        let row_tan = ry * plan.ty;
        for (ix, px) in row.chunks_exact_mut(4).enumerate() {
            let rx = ix as f64 + 0.5 - plan.cx;
            let s_base = rx * plan.dx + row_proj;
            let t_base = rx * plan.tx + row_tan;
            process_pixel(px, s_base, t_base, plan);
        }
    }
}

/// Renders the linear wipe effect in place on a premultiplied RGBA `f32` buffer.
pub fn render(
    pixels: &mut [f32],
    width: usize,
    height: usize,
    origin: [f64; 2],
    layer_size: [f64; 2],
    scale: f64,
    time: f64,
    params: &Params,
) -> Result<(), String> {
    let expected = width
        .checked_mul(height)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| "frame buffer size overflow".to_string())?;
    if pixels.len() < expected {
        return Err(format!(
            "pixel buffer too small: got {}, expected {}",
            pixels.len(),
            expected
        ));
    }
    if width == 0 || height == 0 {
        return Ok(());
    }

    let mix = if params.mix.is_finite() {
        (params.mix / 100.0).clamp(0.0, 1.0)
    } else {
        1.0
    };
    // Bit-exact identity at mix == 0%.
    if mix <= 0.0 {
        return Ok(());
    }

    let s_scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let t_sec = sanitize_f64(time);

    let (ox, oy, lw, lh) = if layer_size[0].is_finite()
        && layer_size[0] > 0.0
        && layer_size[1].is_finite()
        && layer_size[1] > 0.0
    {
        (
            sanitize_f64(origin[0]),
            sanitize_f64(origin[1]),
            layer_size[0] * s_scale,
            layer_size[1] * s_scale,
        )
    } else {
        (0.0, 0.0, width as f64, height as f64)
    };

    let hx = lw * 0.5;
    let hy = lh * 0.5;
    let cx = ox + hx;
    let cy = oy + hy;

    let rad = sanitize_f64(params.angle as f64).to_radians();
    let dx = rad.sin();
    let dy = -rad.cos();
    let tx = rad.cos();
    let ty = rad.sin();

    let half_proj = hx * dx.abs() + hy * dy.abs();
    let half_tan = (hx * tx.abs() + hy * ty.abs()).max(1e-6);

    let completion = if params.completion.is_finite() {
        (params.completion as f64 / 100.0).clamp(0.0, 1.0)
    } else {
        0.35
    };
    let feather_px = (sanitize_f32(params.feather).clamp(0.0, 400.0) as f64) * s_scale;
    // Keep a 1 px anti-aliased transition even when feather == 0.
    let hf = (feather_px * 0.5).max(0.5);

    let amp_px = (sanitize_f32(params.wave_amp).clamp(0.0, 200.0) as f64) * s_scale;
    let freq = sanitize_f32(params.wave_freq).clamp(0.0, 40.0) as f64;
    let speed = sanitize_f32(params.wave_speed) as f64;
    let wave_active = amp_px > 0.0 && freq > 0.0;

    // Expand sweep bounds by wave_amp + feather/2 + epsilon so 0% and 100% are
    // strictly clean across all angles and wave settings.
    let eps = (half_proj * 1e-6).max(1.0);
    let margin = (if wave_active { amp_px } else { 0.0 }) + hf + eps;
    let sweep_half = half_proj + margin;
    let threshold = -sweep_half + 2.0 * sweep_half * completion;

    let glow_w_px = (sanitize_f32(params.edge_glow_width).clamp(0.0, 200.0) as f64) * s_scale;
    let glow_intensity = sanitize_f32(params.edge_glow_intensity).clamp(0.0, 400.0) / 100.0;
    let glow_r = sanitize_f32(params.edge_glow_color[0]).max(0.0);
    let glow_g = sanitize_f32(params.edge_glow_color[1]).max(0.0);
    let glow_b = sanitize_f32(params.edge_glow_color[2]).max(0.0);
    let glow_color_a = sanitize_f32(params.edge_glow_color[3]).clamp(0.0, 1.0);
    // Smoothly silence glow at exact 0% and 100% completion endpoints.
    let endpoint_fade =
        (smoothstep_f64(0.0, 0.005, completion) * smoothstep_f64(1.0, 0.995, completion)) as f32;
    let glow_strength = glow_intensity * glow_color_a * endpoint_fade;
    let glow_active = glow_w_px > 0.0
        && glow_strength > 0.0
        && (glow_r > 0.0 || glow_g > 0.0 || glow_b > 0.0);

    let fast_reveal_all =
        (completion <= 0.0 && !params.invert) || (completion >= 1.0 && params.invert);
    let fast_wipe_all =
        (completion >= 1.0 && !params.invert) || (completion <= 0.0 && params.invert);

    let plan = RenderPlan {
        width,
        cx,
        cy,
        dx,
        dy,
        tx,
        ty,
        inv_span_tan: 1.0 / (2.0 * half_tan),
        hf,
        inv_two_hf: 1.0 / (2.0 * hf),
        threshold,
        amp_px,
        freq,
        phase: speed * t_sec,
        wave_active,
        wave_shape: params.wave_shape,
        glow_w_px,
        inv_glow_w: if glow_w_px > 0.0 {
            1.0 / glow_w_px
        } else {
            0.0
        },
        glow_r,
        glow_g,
        glow_b,
        glow_strength,
        glow_active,
        invert: params.invert,
        mix,
        fast_reveal_all,
        fast_wipe_all,
    };

    let active_buf = &mut pixels[..expected];
    let total_px = width * height;
    let max_threads = thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(1, 16);

    if total_px < 16_384 || height < 32 || max_threads <= 1 {
        process_band(active_buf, 0, &plan);
        return Ok(());
    }

    let n_threads = max_threads.min(height / 8).max(1);
    let rows_per_band = height.div_ceil(n_threads);
    let stride = width * 4;

    let plan_ref = &plan;
    thread::scope(|scope| {
        for (band_idx, band) in active_buf.chunks_mut(rows_per_band * stride).enumerate() {
            let y_start = band_idx * rows_per_band;
            scope.spawn(move || process_band(band, y_start, plan_ref));
        }
    });

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_solid(w: usize, h: usize, rgba: [f32; 4]) -> Vec<f32> {
        let mut buf = Vec::with_capacity(w * h * 4);
        for _ in 0..(w * h) {
            buf.extend_from_slice(&rgba);
        }
        buf
    }

    fn px(buf: &[f32], w: usize, x: usize, y: usize) -> [f32; 4] {
        let i = (y * w + x) * 4;
        [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
    }

    #[test]
    fn mix_zero_is_bit_exact_identity() {
        let orig = vec![
            0.25, 0.5, 0.75, 1.0,
            f32::NAN, f32::INFINITY, -f32::INFINITY, 0.5,
            1.5, 0.0, -0.1, 0.8,
            0.0, 0.0, 0.0, 0.0,
        ];
        let orig_bits: Vec<u32> = orig.iter().map(|v| v.to_bits()).collect();
        let mut buf = orig;
        let params = Params {
            completion: 60.0,
            edge_glow_width: 30.0,
            wave_amp: 25.0,
            mix: 0.0,
            ..Params::default()
        };
        render(&mut buf, 2, 2, [0.0, 0.0], [2.0, 2.0], 1.0, 1.25, &params).unwrap();
        let got_bits: Vec<u32> = buf.iter().map(|v| v.to_bits()).collect();
        assert_eq!(orig_bits, got_bits);
    }

    #[test]
    fn completion_zero_and_hundred_are_clean_at_all_angles() {
        let w = 80;
        let h = 60;
        let angles = [0.0, 30.0, 45.0, 90.0, 137.0, 180.0, 270.0, -45.0];
        for &angle in &angles {
            for &shape in &[WaveShape::Sine, WaveShape::Triangle, WaveShape::JaggedNoise] {
                let mut p0 = Params {
                    completion: 0.0,
                    angle,
                    feather: 80.0,
                    edge_glow_width: 50.0,
                    edge_glow_intensity: 200.0,
                    wave_amp: 40.0,
                    wave_freq: 7.0,
                    wave_speed: 1.5,
                    wave_shape: shape,
                    ..Params::default()
                };
                let src = make_solid(w, h, [0.2, 0.6, 0.9, 1.0]);
                let mut buf0 = src.clone();
                render(&mut buf0, w, h, [0.0, 0.0], [w as f64, h as f64], 1.0, 0.7, &p0).unwrap();
                assert_eq!(buf0, src, "angle={angle} shape={shape:?} c=0 must reveal 100%");

                p0.completion = 100.0;
                let mut buf100 = src;
                render(&mut buf100, w, h, [0.0, 0.0], [w as f64, h as f64], 1.0, 0.7, &p0).unwrap();
                assert!(
                    buf100.iter().all(|&v| v == 0.0),
                    "angle={angle} shape={shape:?} c=100 must wipe 100%"
                );
            }
        }
    }

    #[test]
    fn orientation_convention_matches_ae_clockwise_from_up() {
        let w = 100;
        let h = 100;
        let src = make_solid(w, h, [1.0, 1.0, 1.0, 1.0]);

        // 90°: left → right (left wiped, right kept)
        let mut b90 = src.clone();
        render(
            &mut b90,
            w,
            h,
            [0.0, 0.0],
            [100.0, 100.0],
            1.0,
            0.0,
            &Params {
                completion: 50.0,
                angle: 90.0,
                feather: 0.0,
                ..Params::default()
            },
        )
        .unwrap();
        assert_eq!(px(&b90, w, 10, 50)[3], 0.0);
        assert_eq!(px(&b90, w, 90, 50)[3], 1.0);

        // 0°: bottom → top (bottom wiped, top kept)
        let mut b0 = src.clone();
        render(
            &mut b0,
            w,
            h,
            [0.0, 0.0],
            [100.0, 100.0],
            1.0,
            0.0,
            &Params {
                completion: 50.0,
                angle: 0.0,
                feather: 0.0,
                ..Params::default()
            },
        )
        .unwrap();
        assert_eq!(px(&b0, w, 50, 90)[3], 0.0);
        assert_eq!(px(&b0, w, 50, 10)[3], 1.0);

        // 45°: bottom-left → top-right
        let mut b45 = src;
        render(
            &mut b45,
            w,
            h,
            [0.0, 0.0],
            [100.0, 100.0],
            1.0,
            0.0,
            &Params {
                completion: 50.0,
                angle: 45.0,
                feather: 0.0,
                ..Params::default()
            },
        )
        .unwrap();
        assert_eq!(px(&b45, w, 10, 90)[3], 0.0);
        assert_eq!(px(&b45, w, 90, 10)[3], 1.0);
    }

    #[test]
    fn feather_is_smooth_and_monotonic() {
        let w = 120;
        let h = 10;
        let mut buf = make_solid(w, h, [1.0, 1.0, 1.0, 1.0]);
        render(
            &mut buf,
            w,
            h,
            [0.0, 0.0],
            [w as f64, h as f64],
            1.0,
            0.0,
            &Params {
                completion: 50.0,
                angle: 90.0,
                feather: 40.0,
                ..Params::default()
            },
        )
        .unwrap();
        let mut prev = 0.0f32;
        let mut partial_count = 0usize;
        for x in 0..w {
            let a = px(&buf, w, x, 5)[3];
            assert!(a + 1e-6 >= prev, "alpha decreased at x={x}: {prev} -> {a}");
            if a > 0.01 && a < 0.99 {
                partial_count += 1;
            }
            prev = a;
        }
        assert!(partial_count >= 25, "expected wide feather ramp, got {partial_count}");
    }

    #[test]
    fn edge_glow_carries_nonzero_alpha_in_erased_region() {
        let w = 120;
        let h = 40;
        let mut buf = make_solid(w, h, [0.2, 0.3, 0.4, 1.0]);
        // Clear top-left block to alpha=0 to confirm glow stays gated by source alpha.
        for y in 0..10 {
            for x in 0..w {
                let i = (y * w + x) * 4;
                buf[i] = 0.0;
                buf[i + 1] = 0.0;
                buf[i + 2] = 0.0;
                buf[i + 3] = 0.0;
            }
        }
        render(
            &mut buf,
            w,
            h,
            [0.0, 0.0],
            [w as f64, h as f64],
            1.0,
            0.0,
            &Params {
                completion: 50.0,
                angle: 90.0,
                feather: 0.0,
                edge_glow_width: 24.0,
                edge_glow_intensity: 120.0,
                edge_glow_color: [1.0, 0.72, 0.28, 1.0],
                ..Params::default()
            },
        )
        .unwrap();

        // Just left of the center wipe edge (x=50, erased side of solid content):
        let erased_glow = px(&buf, w, 50, 25);
        assert!(erased_glow[3] > 0.05, "expected non-zero alpha for glow overflow: {erased_glow:?}");
        assert!(erased_glow[0] > erased_glow[1] && erased_glow[1] > erased_glow[2]);

        // Far left outside glow width: strictly erased.
        assert_eq!(px(&buf, w, 5, 25), [0.0, 0.0, 0.0, 0.0]);

        // Transparent source region near wipe edge: stays transparent.
        assert_eq!(px(&buf, w, 59, 5), [0.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn wave_shapes_differ_and_animate_deterministically() {
        let w = 100;
        let h = 100;
        let src = make_solid(w, h, [1.0, 1.0, 1.0, 1.0]);
        let run = |shape: WaveShape, time: f64| -> Vec<f32> {
            let mut b = src.clone();
            render(
                &mut b,
                w,
                h,
                [0.0, 0.0],
                [w as f64, h as f64],
                1.0,
                time,
                &Params {
                    completion: 50.0,
                    angle: 90.0,
                    feather: 2.0,
                    wave_amp: 24.0,
                    wave_freq: 4.0,
                    wave_speed: 1.0,
                    wave_shape: shape,
                    ..Params::default()
                },
            )
            .unwrap();
            b
        };

        let s0 = run(WaveShape::Sine, 0.0);
        let s0_again = run(WaveShape::Sine, 0.0);
        assert_eq!(s0, s0_again, "render must be deterministic");

        let s_t = run(WaveShape::Sine, 0.25);
        let tri = run(WaveShape::Triangle, 0.0);
        let jag = run(WaveShape::JaggedNoise, 0.0);
        let jag_t = run(WaveShape::JaggedNoise, 0.35);

        assert_ne!(s0, s_t, "sine wave should animate with time");
        assert_ne!(s0, tri, "triangle wave should differ from sine");
        assert_ne!(s0, jag, "jagged noise should differ from sine");
        assert_ne!(tri, jag, "jagged noise should differ from triangle");
        assert_ne!(jag, jag_t, "jagged noise should animate with time");
    }

    #[test]
    fn invert_flips_wipe_matte() {
        let w = 100;
        let h = 40;
        let src = make_solid(w, h, [0.8, 0.4, 0.2, 1.0]);
        let mut normal = src.clone();
        let mut inv = src;
        let mut p = Params {
            completion: 35.0,
            angle: 90.0,
            feather: 0.0,
            ..Params::default()
        };
        render(&mut normal, w, h, [0.0, 0.0], [100.0, 40.0], 1.0, 0.0, &p).unwrap();
        p.invert = true;
        render(&mut inv, w, h, [0.0, 0.0], [100.0, 40.0], 1.0, 0.0, &p).unwrap();

        for x in [10, 20, 80, 90] {
            let a1 = px(&normal, w, x, 20)[3];
            let a2 = px(&inv, w, x, 20)[3];
            assert!((a1 + a2 - 1.0).abs() < 1e-5, "x={x}: {a1} + {a2} != 1");
        }
    }

    #[test]
    fn scale_half_preserves_normalized_geometry() {
        let params = Params {
            completion: 40.0,
            angle: 90.0,
            feather: 20.0,
            edge_glow_width: 16.0,
            edge_glow_intensity: 100.0,
            ..Params::default()
        };
        let mut full = make_solid(200, 100, [0.5, 0.5, 0.5, 1.0]);
        let mut half = make_solid(100, 50, [0.5, 0.5, 0.5, 1.0]);
        render(&mut full, 200, 100, [0.0, 0.0], [200.0, 100.0], 1.0, 0.0, &params).unwrap();
        render(&mut half, 100, 50, [0.0, 0.0], [200.0, 100.0], 0.5, 0.0, &params).unwrap();

        // Compare mean alpha across full vs half.
        let mean_a = |b: &[f32]| -> f32 {
            let s: f32 = b.chunks_exact(4).map(|p| p[3]).sum();
            s / (b.len() / 4) as f32
        };
        let diff = (mean_a(&full) - mean_a(&half)).abs();
        assert!(diff < 0.02, "scale=0.5 mean alpha drifted: {diff}");
    }

    #[test]
    fn sanitizes_nan_inf_and_preserves_hdr() {
        let mut buf = vec![
            f32::NAN, f32::INFINITY, -f32::INFINITY, 1.0,
            2.5, 1.8, 1.2, 1.0,
            1.0, 2.0, 3.0, f32::NAN,
            0.5, 0.5, 0.5, 0.5,
        ];
        let params = Params {
            completion: 35.0,
            angle: 90.0,
            feather: 0.0,
            edge_glow_width: 4.0,
            edge_glow_intensity: 50.0,
            ..Params::default()
        };
        render(&mut buf, 4, 1, [0.0, 0.0], [4.0, 1.0], 1.0, 0.0, &params).unwrap();
        assert!(buf.iter().all(|v| v.is_finite()), "output contains non-finite: {buf:?}");

        // Rightmost pixel in a kept region must retain HDR values > 1.0.
        let mut hdr = make_solid(10, 1, [2.5, 1.5, 3.0, 1.0]);
        let p_hdr = Params {
            completion: 0.0,
            ..Params::default()
        };
        render(&mut hdr, 10, 1, [0.0, 0.0], [10.0, 1.0], 1.0, 0.0, &p_hdr).unwrap();
        assert_eq!(&hdr[0..4], &[2.5, 1.5, 3.0, 1.0]);
    }

    #[test]
    fn respects_nonzero_origin_and_parallel_path() {
        // 256x256 triggers std::thread::scope parallel band rendering.
        let w = 256;
        let h = 256;
        let mut buf = make_solid(w, h, [0.4, 0.7, 0.9, 1.0]);
        render(
            &mut buf,
            w,
            h,
            [32.0, 16.0],
            [192.0, 192.0],
            1.0,
            0.0,
            &Params {
                completion: 50.0,
                angle: 90.0,
                feather: 0.0,
                ..Params::default()
            },
        )
        .unwrap();
        // Layer spans x=[32, 224], so center is x=128.
        assert_eq!(px(&buf, w, 120, 100)[3], 0.0);
        assert_eq!(px(&buf, w, 136, 100)[3], 1.0);
        // Every row in the layer must agree identically at 90°.
        for y in 0..h {
            assert_eq!(px(&buf, w, 100, y), px(&buf, w, 100, 0));
            assert_eq!(px(&buf, w, 180, y), px(&buf, w, 180, 0));
        }
    }
}
