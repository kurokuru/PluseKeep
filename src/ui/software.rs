use egui::{
    ClippedPrimitive, Color32, ImageData, TextureId, TextureWrapMode, TexturesDelta,
    epaint::{Primitive, Vertex},
};
use std::{collections::HashMap, sync::Arc};

const SUBPIXEL_BITS: i64 = 8;
const SUBPIXEL_SCALE: f32 = (1_i64 << SUBPIXEL_BITS) as f32;
const SUBPIXEL_HALF: i64 = 1_i64 << (SUBPIXEL_BITS - 1);

struct Texture {
    width: usize,
    height: usize,
    pixels: Vec<Color32>,
    linear: bool,
    wrap_mode: TextureWrapMode,
}

impl Texture {
    #[inline]
    fn sample(&self, u: f32, v: f32) -> [f32; 4] {
        if self.width == 0 || self.height == 0 {
            return [0.0; 4];
        }
        let u = wrap_coord(u, self.wrap_mode);
        let v = wrap_coord(v, self.wrap_mode);
        if !self.linear {
            let x = ((u * self.width as f32).floor() as isize).clamp(0, self.width as isize - 1)
                as usize;
            let y = ((v * self.height as f32).floor() as isize)
                .clamp(0, self.height as isize - 1) as usize;
            let c = self.pixels[y * self.width + x];
            return [
                f32::from(c.r()),
                f32::from(c.g()),
                f32::from(c.b()),
                f32::from(c.a()),
            ];
        }

        let fx = u * self.width as f32 - 0.5;
        let fy = v * self.height as f32 - 0.5;
        let x0 = fx.floor() as isize;
        let y0 = fy.floor() as isize;
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;
        let x1 = x0 + 1;
        let y1 = y0 + 1;

        let max_x = self.width as isize - 1;
        let max_y = self.height as isize - 1;
        let ix0 = x0.clamp(0, max_x) as usize;
        let ix1 = x1.clamp(0, max_x) as usize;
        let iy0 = y0.clamp(0, max_y) as usize;
        let iy1 = y1.clamp(0, max_y) as usize;

        let c00 = self.pixels[iy0 * self.width + ix0];
        let c10 = self.pixels[iy0 * self.width + ix1];
        let c01 = self.pixels[iy1 * self.width + ix0];
        let c11 = self.pixels[iy1 * self.width + ix1];

        let w00 = (1.0 - tx) * (1.0 - ty);
        let w10 = tx * (1.0 - ty);
        let w01 = (1.0 - tx) * ty;
        let w11 = tx * ty;

        [
            f32::from(c00.r()) * w00
                + f32::from(c10.r()) * w10
                + f32::from(c01.r()) * w01
                + f32::from(c11.r()) * w11,
            f32::from(c00.g()) * w00
                + f32::from(c10.g()) * w10
                + f32::from(c01.g()) * w01
                + f32::from(c11.g()) * w11,
            f32::from(c00.b()) * w00
                + f32::from(c10.b()) * w10
                + f32::from(c01.b()) * w01
                + f32::from(c11.b()) * w11,
            f32::from(c00.a()) * w00
                + f32::from(c10.a()) * w10
                + f32::from(c01.a()) * w01
                + f32::from(c11.a()) * w11,
        ]
    }

    #[inline(always)]
    fn sample_fast_u8(&self, u: f32, v: f32) -> [i32; 4] {
        if !self.linear || self.wrap_mode != TextureWrapMode::ClampToEdge {
            let s = self.sample(u, v);
            return [
                s[0].round() as i32,
                s[1].round() as i32,
                s[2].round() as i32,
                s[3].round() as i32,
            ];
        }
        let fx = u.clamp(0.0, 1.0) * self.width as f32 - 0.5;
        let fy = v.clamp(0.0, 1.0) * self.height as f32 - 0.5;
        let x0 = fx.floor() as isize;
        let y0 = fy.floor() as isize;
        let tx = ((fx - x0 as f32) * 256.0 + 0.5) as i32;
        let ty = ((fy - y0 as f32) * 256.0 + 0.5) as i32;
        let itx = 256 - tx;
        let ity = 256 - ty;

        let max_x = self.width as isize - 1;
        let max_y = self.height as isize - 1;
        let ix0 = x0.clamp(0, max_x) as usize;
        let ix1 = (x0 + 1).clamp(0, max_x) as usize;
        let iy0 = y0.clamp(0, max_y) as usize;
        let iy1 = (y0 + 1).clamp(0, max_y) as usize;

        let row0 = iy0 * self.width;
        let row1 = iy1 * self.width;
        let c00 = self.pixels[row0 + ix0];
        let c10 = self.pixels[row0 + ix1];
        let c01 = self.pixels[row1 + ix0];
        let c11 = self.pixels[row1 + ix1];

        let w00 = itx * ity;
        let w10 = tx * ity;
        let w01 = itx * ty;
        let w11 = tx * ty;

        [
            (i32::from(c00.r()) * w00
                + i32::from(c10.r()) * w10
                + i32::from(c01.r()) * w01
                + i32::from(c11.r()) * w11
                + 32768)
                >> 16,
            (i32::from(c00.g()) * w00
                + i32::from(c10.g()) * w10
                + i32::from(c01.g()) * w01
                + i32::from(c11.g()) * w11
                + 32768)
                >> 16,
            (i32::from(c00.b()) * w00
                + i32::from(c10.b()) * w10
                + i32::from(c01.b()) * w01
                + i32::from(c11.b()) * w11
                + 32768)
                >> 16,
            (i32::from(c00.a()) * w00
                + i32::from(c10.a()) * w10
                + i32::from(c01.a()) * w01
                + i32::from(c11.a()) * w11
                + 32768)
                >> 16,
        ]
    }
}

fn wrap_coord(t: f32, mode: TextureWrapMode) -> f32 {
    match mode {
        TextureWrapMode::ClampToEdge => t.clamp(0.0, 1.0),
        TextureWrapMode::Repeat => t.rem_euclid(1.0),
        TextureWrapMode::MirroredRepeat => {
            let m = t.rem_euclid(2.0);
            if m > 1.0 { 2.0 - m } else { m }
        }
    }
}

#[derive(Default)]
pub(super) struct SoftwareRenderer {
    textures: HashMap<TextureId, Texture>,
}

impl SoftwareRenderer {
    pub(super) fn apply_textures_delta(&mut self, delta: TexturesDelta) {
        for (id, image_delta) in delta.set {
            let linear = image_delta.options.magnification == egui::TextureFilter::Linear;
            let wrap_mode = image_delta.options.wrap_mode;
            let ImageData::Color(image) = image_delta.image;
            if let Some([dst_x, dst_y]) = image_delta.pos {
                if let Some(tex) = self.textures.get_mut(&id) {
                    let [patch_w, patch_h] = image.size;
                    for row in 0..patch_h {
                        let y = dst_y + row;
                        if y >= tex.height || dst_x >= tex.width {
                            break;
                        }
                        let copy_w = patch_w.min(tex.width - dst_x);
                        let src_start = row * patch_w;
                        let dst_start = y * tex.width + dst_x;
                        tex.pixels[dst_start..dst_start + copy_w]
                            .copy_from_slice(&image.pixels[src_start..src_start + copy_w]);
                    }
                    tex.linear = linear;
                    tex.wrap_mode = wrap_mode;
                }
            } else {
                let image = Arc::unwrap_or_clone(image);
                self.textures.insert(
                    id,
                    Texture {
                        width: image.size[0],
                        height: image.size[1],
                        pixels: image.pixels,
                        linear,
                        wrap_mode,
                    },
                );
            }
        }
        for id in delta.free {
            self.textures.remove(&id);
        }
    }

    pub(super) fn render_to_bgra(
        &self,
        pixels: &mut [u32],
        width: usize,
        height: usize,
        pixels_per_point: f32,
        clear: Color32,
        primitives: &[ClippedPrimitive],
    ) {
        if width == 0 || height == 0 || pixels.len() < width * height {
            return;
        }
        pixels[..width * height].fill(color_to_bgra(clear));

        for ClippedPrimitive {
            clip_rect,
            primitive,
        } in primitives
        {
            let Primitive::Mesh(mesh) = primitive else {
                continue;
            };
            let clip_min_x = (clip_rect.min.x * pixels_per_point).floor().max(0.0) as i32;
            let clip_min_y = (clip_rect.min.y * pixels_per_point).floor().max(0.0) as i32;
            let clip_max_x = (clip_rect.max.x * pixels_per_point)
                .ceil()
                .min(width as f32) as i32;
            let clip_max_y = (clip_rect.max.y * pixels_per_point)
                .ceil()
                .min(height as f32) as i32;
            if clip_min_x >= clip_max_x || clip_min_y >= clip_max_y {
                continue;
            }

            let tex = self.textures.get(&mesh.texture_id);
            let vertices = &mesh.vertices;
            for tri in mesh.indices.chunks_exact(3) {
                let (Some(v0), Some(v1), Some(v2)) = (
                    vertices.get(tri[0] as usize),
                    vertices.get(tri[1] as usize),
                    vertices.get(tri[2] as usize),
                ) else {
                    continue;
                };
                rasterize_triangle(
                    pixels,
                    width,
                    pixels_per_point,
                    [clip_min_x, clip_min_y, clip_max_x, clip_max_y],
                    tex,
                    *v0,
                    *v1,
                    *v2,
                );
            }
        }
    }
}

#[inline]
fn color_to_bgra(c: Color32) -> u32 {
    0xFF00_0000 | (u32::from(c.r()) << 16) | (u32::from(c.g()) << 8) | u32::from(c.b())
}

#[inline(always)]
fn div255(x: i32) -> i32 {
    (x + 1 + (x >> 8)) >> 8
}

#[inline(always)]
fn blend_premul_bgra(dst: u32, sr: i32, sg: i32, sb: i32, sa: i32) -> u32 {
    let dr = ((dst >> 16) & 0xFF) as i32;
    let dg = ((dst >> 8) & 0xFF) as i32;
    let db = (dst & 0xFF) as i32;
    let inv_a = 255 - sa;
    let r = (sr + div255(dr * inv_a)).min(255) as u32;
    let g = (sg + div255(dg * inv_a)).min(255) as u32;
    let b = (sb + div255(db * inv_a)).min(255) as u32;
    0xFF00_0000 | (r << 16) | (g << 8) | b
}

#[inline]
fn to_subpixel(v: f32) -> i64 {
    (v * SUBPIXEL_SCALE).round() as i64
}

#[inline]
fn is_top_left(ax: i64, ay: i64, bx: i64, by: i64) -> bool {
    by < ay || (by == ay && bx > ax)
}

#[inline]
fn div_ceil(a: i64, b: i64) -> i64 {
    debug_assert!(b > 0);
    let q = a.div_euclid(b);
    if a.rem_euclid(b) == 0 { q } else { q + 1 }
}

#[inline]
fn div_floor(a: i64, b: i64) -> i64 {
    debug_assert!(b > 0);
    a.div_euclid(b)
}

const BAYER4: [[f32; 4]; 4] = [
    [-0.44, 0.06, -0.31, 0.19],
    [0.31, -0.19, 0.44, -0.06],
    [-0.25, 0.25, -0.38, 0.12],
    [0.38, -0.12, 0.25, -0.25],
];

struct Edge {
    e_y0: i64,
    step_x: i64,
    step_y: i64,
    bias: i64,
}

impl Edge {
    #[inline]
    fn new(ax: i64, ay: i64, bx: i64, by: i64, min_y: i64) -> Self {
        let dx = bx - ax;
        let dy = by - ay;
        let py0 = (min_y << SUBPIXEL_BITS) + SUBPIXEL_HALF;
        let px0 = SUBPIXEL_HALF;
        let e_y0 = dx * (py0 - ay) - dy * (px0 - ax);
        let step_x = -dy << SUBPIXEL_BITS;
        let step_y = dx << SUBPIXEL_BITS;
        let bias = i64::from(!is_top_left(ax, ay, bx, by));
        Self {
            e_y0,
            step_x,
            step_y,
            bias,
        }
    }

    #[inline]
    fn constrain_x(&self, e_row: i64, x_lo: &mut i32, x_hi: &mut i32) -> bool {
        if self.step_x > 0 {
            let rhs = self.bias - e_row;
            if rhs > 0 {
                let min_x = div_ceil(rhs, self.step_x);
                if min_x >= i64::from(*x_hi) {
                    return false;
                }
                if min_x > i64::from(*x_lo) {
                    *x_lo = min_x as i32;
                }
            }
        } else if self.step_x < 0 {
            let rhs = e_row - self.bias;
            if rhs < 0 {
                return false;
            }
            let max_x_excl = div_floor(rhs, -self.step_x) + 1;
            if max_x_excl <= i64::from(*x_lo) {
                return false;
            }
            if max_x_excl < i64::from(*x_hi) {
                *x_hi = max_x_excl as i32;
            }
        } else if e_row < self.bias {
            return false;
        }
        *x_lo < *x_hi
    }
}

#[allow(clippy::too_many_arguments)]
fn rasterize_triangle(
    pixels: &mut [u32],
    stride: usize,
    pixels_per_point: f32,
    [clip_min_x, clip_min_y, clip_max_x, clip_max_y]: [i32; 4],
    tex: Option<&Texture>,
    v0: Vertex,
    mut v1: Vertex,
    mut v2: Vertex,
) {
    let x0 = to_subpixel(v0.pos.x * pixels_per_point);
    let y0 = to_subpixel(v0.pos.y * pixels_per_point);
    let mut x1 = to_subpixel(v1.pos.x * pixels_per_point);
    let mut y1 = to_subpixel(v1.pos.y * pixels_per_point);
    let mut x2 = to_subpixel(v2.pos.x * pixels_per_point);
    let mut y2 = to_subpixel(v2.pos.y * pixels_per_point);

    let mut area = (x1 - x0) * (y2 - y0) - (y1 - y0) * (x2 - x0);
    if area == 0 {
        return;
    }
    if area < 0 {
        std::mem::swap(&mut x1, &mut x2);
        std::mem::swap(&mut y1, &mut y2);
        std::mem::swap(&mut v1, &mut v2);
        area = -area;
    }

    let min_px = (div_floor(x0.min(x1).min(x2) - SUBPIXEL_HALF, 1 << SUBPIXEL_BITS) as i32)
        .max(clip_min_x);
    let max_px = (div_ceil(x0.max(x1).max(x2) - SUBPIXEL_HALF, 1 << SUBPIXEL_BITS) as i32 + 1)
        .min(clip_max_x);
    let min_py = (div_floor(y0.min(y1).min(y2) - SUBPIXEL_HALF, 1 << SUBPIXEL_BITS) as i32)
        .max(clip_min_y);
    let max_py = (div_ceil(y0.max(y1).max(y2) - SUBPIXEL_HALF, 1 << SUBPIXEL_BITS) as i32 + 1)
        .min(clip_max_y);
    if min_px >= max_px || min_py >= max_py {
        return;
    }

    let mut edge0 = Edge::new(x1, y1, x2, y2, i64::from(min_py));
    let mut edge1 = Edge::new(x2, y2, x0, y0, i64::from(min_py));
    let mut edge2 = Edge::new(x0, y0, x1, y1, i64::from(min_py));

    let same_uv = v0.uv == v1.uv && v1.uv == v2.uv;
    let untextured = if same_uv {
        match tex {
            None => true,
            Some(tex) => {
                let s = tex.sample(v0.uv.x, v0.uv.y);
                s[0] >= 254.5 && s[1] >= 254.5 && s[2] >= 254.5 && s[3] >= 254.5
            }
        }
    } else {
        false
    };

    if untextured && v0.color == v1.color && v1.color == v2.color {
        let c = v0.color;
        if c == Color32::TRANSPARENT {
            return;
        }
        let opaque = c.a() == 255;
        let bgra = color_to_bgra(c);
        let sr = i32::from(c.r());
        let sg = i32::from(c.g());
        let sb = i32::from(c.b());
        let sa = i32::from(c.a());

        for y in min_py..max_py {
            let mut x_lo = min_px;
            let mut x_hi = max_px;
            if edge0.constrain_x(edge0.e_y0, &mut x_lo, &mut x_hi)
                && edge1.constrain_x(edge1.e_y0, &mut x_lo, &mut x_hi)
                && edge2.constrain_x(edge2.e_y0, &mut x_lo, &mut x_hi)
            {
                let row_offset = y as usize * stride;
                let slice = &mut pixels[row_offset + x_lo as usize..row_offset + x_hi as usize];
                if opaque {
                    slice.fill(bgra);
                } else {
                    for dst in slice {
                        *dst = blend_premul_bgra(*dst, sr, sg, sb, sa);
                    }
                }
            }
            edge0.e_y0 += edge0.step_y;
            edge1.e_y0 += edge1.step_y;
            edge2.e_y0 += edge2.step_y;
        }
        return;
    }

    let inv_area = 1.0 / area as f32;
    let dw0_dx = edge0.step_x as f32 * inv_area;
    let dw1_dx = edge1.step_x as f32 * inv_area;
    let c0 = v0.color;
    let c1 = v1.color;
    let c2 = v2.color;
    let same_color = c0 == c1 && c1 == c2;

    if untextured {
        let r0 = f32::from(c0.r());
        let g0 = f32::from(c0.g());
        let b0 = f32::from(c0.b());
        let a0 = f32::from(c0.a());
        let r1 = f32::from(c1.r());
        let g1 = f32::from(c1.g());
        let b1 = f32::from(c1.b());
        let a1 = f32::from(c1.a());
        let r2 = f32::from(c2.r());
        let g2 = f32::from(c2.g());
        let b2 = f32::from(c2.b());
        let a2 = f32::from(c2.a());
        let dr_dx = (r0 - r2) * dw0_dx + (r1 - r2) * dw1_dx;
        let dg_dx = (g0 - g2) * dw0_dx + (g1 - g2) * dw1_dx;
        let db_dx = (b0 - b2) * dw0_dx + (b1 - b2) * dw1_dx;
        let da_dx = (a0 - a2) * dw0_dx + (a1 - a2) * dw1_dx;

        for y in min_py..max_py {
            let mut x_lo = min_px;
            let mut x_hi = max_px;
            if edge0.constrain_x(edge0.e_y0, &mut x_lo, &mut x_hi)
                && edge1.constrain_x(edge1.e_y0, &mut x_lo, &mut x_hi)
                && edge2.constrain_x(edge2.e_y0, &mut x_lo, &mut x_hi)
            {
                let e0 = edge0.e_y0 + edge0.step_x * i64::from(x_lo);
                let e1 = edge1.e_y0 + edge1.step_x * i64::from(x_lo);
                let w0 = e0 as f32 * inv_area;
                let w1 = e1 as f32 * inv_area;
                let w2 = 1.0 - w0 - w1;
                let mut sr_f = r0 * w0 + r1 * w1 + r2 * w2 + 0.5;
                let mut sg_f = g0 * w0 + g1 * w1 + g2 * w2 + 0.5;
                let mut sb_f = b0 * w0 + b1 * w1 + b2 * w2 + 0.5;
                let mut sa_f = a0 * w0 + a1 * w1 + a2 * w2 + 0.5;
                let row_offset = y as usize * stride;
                let bayer_row = &BAYER4[(y as usize) & 3];
                for x in x_lo..x_hi {
                    let noise = bayer_row[(x as usize) & 3];
                    let sr = (sr_f + noise).max(0.0) as i32;
                    let sg = (sg_f + noise).max(0.0) as i32;
                    let sb = (sb_f + noise).max(0.0) as i32;
                    let sa = sa_f.max(0.0) as i32;
                    if (sr | sg | sb | sa) != 0 {
                        let dst = &mut pixels[row_offset + x as usize];
                        *dst = blend_premul_bgra(*dst, sr, sg, sb, sa);
                    }
                    sr_f += dr_dx;
                    sg_f += dg_dx;
                    sb_f += db_dx;
                    sa_f += da_dx;
                }
            }
            edge0.e_y0 += edge0.step_y;
            edge1.e_y0 += edge1.step_y;
            edge2.e_y0 += edge2.step_y;
        }
        return;
    }

    let Some(tex) = tex else {
        return;
    };
    let du_dx = (v0.uv.x - v2.uv.x) * dw0_dx + (v1.uv.x - v2.uv.x) * dw1_dx;
    let dv_dx = (v0.uv.y - v2.uv.y) * dw0_dx + (v1.uv.y - v2.uv.y) * dw1_dx;
    if same_color {
        let vr = i32::from(c0.r());
        let vg = i32::from(c0.g());
        let vb = i32::from(c0.b());
        let va = i32::from(c0.a());
        for y in min_py..max_py {
            let mut x_lo = min_px;
            let mut x_hi = max_px;
            if edge0.constrain_x(edge0.e_y0, &mut x_lo, &mut x_hi)
                && edge1.constrain_x(edge1.e_y0, &mut x_lo, &mut x_hi)
                && edge2.constrain_x(edge2.e_y0, &mut x_lo, &mut x_hi)
            {
                let e0 = edge0.e_y0 + edge0.step_x * i64::from(x_lo);
                let e1 = edge1.e_y0 + edge1.step_x * i64::from(x_lo);
                let w0 = e0 as f32 * inv_area;
                let w1 = e1 as f32 * inv_area;
                let w2 = 1.0 - w0 - w1;
                let mut u = v0.uv.x * w0 + v1.uv.x * w1 + v2.uv.x * w2;
                let mut v = v0.uv.y * w0 + v1.uv.y * w1 + v2.uv.y * w2;
                let row_offset = y as usize * stride;
                for x in x_lo..x_hi {
                    let ts = tex.sample_fast_u8(u, v);
                    if (ts[0] | ts[1] | ts[2] | ts[3]) != 0 {
                        let sr = div255(vr * ts[0]);
                        let sg = div255(vg * ts[1]);
                        let sb = div255(vb * ts[2]);
                        let sa = div255(va * ts[3]);
                        if (sr | sg | sb | sa) != 0 {
                            let dst = &mut pixels[row_offset + x as usize];
                            *dst = blend_premul_bgra(*dst, sr, sg, sb, sa);
                        }
                    }
                    u += du_dx;
                    v += dv_dx;
                }
            }
            edge0.e_y0 += edge0.step_y;
            edge1.e_y0 += edge1.step_y;
            edge2.e_y0 += edge2.step_y;
        }
        return;
    }

    let r0 = f32::from(c0.r());
    let g0 = f32::from(c0.g());
    let b0 = f32::from(c0.b());
    let a0 = f32::from(c0.a());
    let r1 = f32::from(c1.r());
    let g1 = f32::from(c1.g());
    let b1 = f32::from(c1.b());
    let a1 = f32::from(c1.a());
    let r2 = f32::from(c2.r());
    let g2 = f32::from(c2.g());
    let b2 = f32::from(c2.b());
    let a2 = f32::from(c2.a());
    let dr_dx = (r0 - r2) * dw0_dx + (r1 - r2) * dw1_dx;
    let dg_dx = (g0 - g2) * dw0_dx + (g1 - g2) * dw1_dx;
    let db_dx = (b0 - b2) * dw0_dx + (b1 - b2) * dw1_dx;
    let da_dx = (a0 - a2) * dw0_dx + (a1 - a2) * dw1_dx;

    for y in min_py..max_py {
        let mut x_lo = min_px;
        let mut x_hi = max_px;
        if edge0.constrain_x(edge0.e_y0, &mut x_lo, &mut x_hi)
            && edge1.constrain_x(edge1.e_y0, &mut x_lo, &mut x_hi)
            && edge2.constrain_x(edge2.e_y0, &mut x_lo, &mut x_hi)
        {
            let e0 = edge0.e_y0 + edge0.step_x * i64::from(x_lo);
            let e1 = edge1.e_y0 + edge1.step_x * i64::from(x_lo);
            let w0 = e0 as f32 * inv_area;
            let w1 = e1 as f32 * inv_area;
            let w2 = 1.0 - w0 - w1;
            let mut u = v0.uv.x * w0 + v1.uv.x * w1 + v2.uv.x * w2;
            let mut v = v0.uv.y * w0 + v1.uv.y * w1 + v2.uv.y * w2;
            let mut vr = r0 * w0 + r1 * w1 + r2 * w2;
            let mut vg = g0 * w0 + g1 * w1 + g2 * w2;
            let mut vb = b0 * w0 + b1 * w1 + b2 * w2;
            let mut va = a0 * w0 + a1 * w1 + a2 * w2;
            let row_offset = y as usize * stride;
            for x in x_lo..x_hi {
                let ts = tex.sample_fast_u8(u, v);
                if (ts[0] | ts[1] | ts[2] | ts[3]) != 0 {
                    let sr = div255(vr.max(0.0) as i32 * ts[0]);
                    let sg = div255(vg.max(0.0) as i32 * ts[1]);
                    let sb = div255(vb.max(0.0) as i32 * ts[2]);
                    let sa = div255(va.max(0.0) as i32 * ts[3]);
                    if (sr | sg | sb | sa) != 0 {
                        let dst = &mut pixels[row_offset + x as usize];
                        *dst = blend_premul_bgra(*dst, sr, sg, sb, sa);
                    }
                }
                u += du_dx;
                v += dv_dx;
                vr += dr_dx;
                vg += dg_dx;
                vb += db_dx;
                va += da_dx;
            }
        }
        edge0.e_y0 += edge0.step_y;
        edge1.e_y0 += edge1.step_y;
        edge2.e_y0 += edge2.step_y;
    }
}

#[cfg(windows)]
pub(super) struct GdiSurface {
    width: u32,
    height: u32,
    mem_dc: windows::Win32::Graphics::Gdi::HDC,
    bitmap: windows::Win32::Graphics::Gdi::HBITMAP,
    old_bitmap: windows::Win32::Graphics::Gdi::HGDIOBJ,
    bits: *mut u32,
}

#[cfg(windows)]
impl GdiSurface {
    pub(super) fn new() -> Self {
        Self {
            width: 0,
            height: 0,
            mem_dc: Default::default(),
            bitmap: Default::default(),
            old_bitmap: Default::default(),
            bits: std::ptr::null_mut(),
        }
    }

    pub(super) fn ensure_size(
        &mut self,
        hwnd: windows::Win32::Foundation::HWND,
        width: u32,
        height: u32,
    ) -> std::io::Result<()> {
        use windows::Win32::Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection,
            DIB_RGB_COLORS, GetDC, ReleaseDC, SelectObject,
        };

        if width == 0 || height == 0 {
            return Ok(());
        }
        if self.width == width && self.height == height && !self.bits.is_null() {
            return Ok(());
        }
        self.release();

        let screen_dc = unsafe { GetDC(Some(hwnd)) };
        let mem_dc = unsafe { CreateCompatibleDC(Some(screen_dc)) };
        if !screen_dc.is_invalid() {
            unsafe { ReleaseDC(Some(hwnd), screen_dc) };
        }
        if mem_dc.is_invalid() {
            return Err(std::io::Error::last_os_error());
        }

        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut raw_bits = std::ptr::null_mut();
        let bitmap =
            unsafe { CreateDIBSection(Some(mem_dc), &info, DIB_RGB_COLORS, &mut raw_bits, None, 0) }
                .map_err(|error| {
                    unsafe {
                        let _ = windows::Win32::Graphics::Gdi::DeleteDC(mem_dc);
                    }
                    std::io::Error::other(error)
                })?;
        if raw_bits.is_null() {
            unsafe {
                let _ = windows::Win32::Graphics::Gdi::DeleteObject(bitmap.into());
                let _ = windows::Win32::Graphics::Gdi::DeleteDC(mem_dc);
            }
            return Err(std::io::Error::other("CreateDIBSection returned null bits"));
        }

        let old_bitmap = unsafe { SelectObject(mem_dc, bitmap.into()) };
        self.width = width;
        self.height = height;
        self.mem_dc = mem_dc;
        self.bitmap = bitmap;
        self.old_bitmap = old_bitmap;
        self.bits = raw_bits.cast();
        Ok(())
    }

    pub(super) fn pixels_mut(&mut self) -> &mut [u32] {
        if self.bits.is_null() || self.width == 0 || self.height == 0 {
            return &mut [];
        }
        let len = self.width as usize * self.height as usize;
        unsafe { std::slice::from_raw_parts_mut(self.bits, len) }
    }

    pub(super) fn present(&self, hwnd: windows::Win32::Foundation::HWND) {
        use windows::Win32::Graphics::Gdi::{BitBlt, GetDC, ReleaseDC, SRCCOPY};
        if self.bits.is_null() || self.width == 0 || self.height == 0 {
            return;
        }
        let hdc = unsafe { GetDC(Some(hwnd)) };
        if !hdc.is_invalid() {
            unsafe {
                let _ = BitBlt(
                    hdc,
                    0,
                    0,
                    self.width as i32,
                    self.height as i32,
                    Some(self.mem_dc),
                    0,
                    0,
                    SRCCOPY,
                );
                let _ = ReleaseDC(Some(hwnd), hdc);
            }
        }
    }

    fn release(&mut self) {
        use windows::Win32::Graphics::Gdi::{DeleteDC, DeleteObject, SelectObject};
        if !self.mem_dc.is_invalid() {
            if !self.old_bitmap.is_invalid() {
                unsafe { SelectObject(self.mem_dc, self.old_bitmap) };
                self.old_bitmap = Default::default();
            }
            if !self.bitmap.is_invalid() {
                unsafe {
                    let _ = DeleteObject(self.bitmap.into());
                }
                self.bitmap = Default::default();
            }
            unsafe {
                let _ = DeleteDC(self.mem_dc);
            }
            self.mem_dc = Default::default();
        }
        self.bits = std::ptr::null_mut();
        self.width = 0;
        self.height = 0;
    }
}

#[cfg(windows)]
impl Drop for GdiSurface {
    fn drop(&mut self) {
        self.release();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{
        ColorImage, Mesh, Pos2, Rect, TextureOptions,
        epaint::{ImageDelta, WHITE_UV},
        pos2,
    };

    fn solid_mesh(vertices: Vec<Vertex>, indices: Vec<u32>, clip: Rect) -> ClippedPrimitive {
        ClippedPrimitive {
            clip_rect: clip,
            primitive: Primitive::Mesh(Mesh {
                indices,
                vertices,
                texture_id: TextureId::default(),
            }),
        }
    }

    #[test]
    fn opaque_solid_triangle_uses_bgra_order_and_respects_clip_rect() {
        let renderer = SoftwareRenderer::default();
        let clear = Color32::from_rgb(0x10, 0x20, 0x30);
        let fill = Color32::from_rgb(0xAA, 0xBB, 0xCC);
        let v = |x, y| Vertex {
            pos: pos2(x, y),
            uv: WHITE_UV,
            color: fill,
        };
        let primitives = [solid_mesh(
            vec![v(0.0, 0.0), v(8.0, 0.0), v(8.0, 8.0), v(0.0, 8.0)],
            vec![0, 1, 2, 0, 2, 3],
            Rect::from_min_max(pos2(2.0, 2.0), pos2(6.0, 6.0)),
        )];
        let mut buf = vec![0_u32; 8 * 8];
        renderer.render_to_bgra(&mut buf, 8, 8, 1.0, clear, &primitives);
        for y in 0..8 {
            for x in 0..8 {
                let expected = if (2..6).contains(&x) && (2..6).contains(&y) {
                    0xFFAA_BBCC
                } else {
                    0xFF10_2030
                };
                assert_eq!(buf[y * 8 + x], expected, "at ({x}, {y})");
            }
        }
    }

    #[test]
    fn adjacent_translucent_triangles_have_no_seams_or_double_blending() {
        let renderer = SoftwareRenderer::default();
        let clear = Color32::BLACK;
        let half_red = Color32::from_rgba_premultiplied(128, 0, 0, 128);
        let v = |x, y| Vertex {
            pos: pos2(x, y),
            uv: WHITE_UV,
            color: half_red,
        };
        let primitives = [solid_mesh(
            vec![v(1.0, 1.0), v(7.0, 1.0), v(7.0, 7.0), v(1.0, 7.0)],
            vec![0, 1, 2, 0, 2, 3],
            Rect::EVERYTHING,
        )];
        let mut buf = vec![0_u32; 8 * 8];
        renderer.render_to_bgra(&mut buf, 8, 8, 1.0, clear, &primitives);
        for y in 1..7 {
            for x in 1..7 {
                assert_eq!(buf[y * 8 + x], 0xFF80_0000, "at ({x}, {y})");
            }
        }
        assert_eq!(buf[0], 0xFF00_0000);
        assert_eq!(buf[7 * 8 + 7], 0xFF00_0000);
    }

    #[test]
    fn textured_glyph_samples_bilinearly_and_blends_in_gamma_space() {
        let mut renderer = SoftwareRenderer::default();
        let mut image = ColorImage::filled([4, 4], Color32::TRANSPARENT);
        for y in 1..3 {
            for x in 1..3 {
                image[(x, y)] = Color32::WHITE;
            }
        }
        renderer.apply_textures_delta(TexturesDelta {
            set: vec![(
                TextureId::default(),
                ImageDelta::full(image, TextureOptions::LINEAR),
            )],
            free: vec![],
        });

        let tint = Color32::from_rgb(200, 100, 50);
        let v = |x, y, u, v| Vertex {
            pos: Pos2::new(x, y),
            uv: Pos2::new(u, v),
            color: tint,
        };
        let primitives = [solid_mesh(
            vec![
                v(0.0, 0.0, 0.0, 0.0),
                v(4.0, 0.0, 1.0, 0.0),
                v(4.0, 4.0, 1.0, 1.0),
                v(0.0, 4.0, 0.0, 1.0),
            ],
            vec![0, 1, 2, 0, 2, 3],
            Rect::EVERYTHING,
        )];
        let mut buf = vec![0_u32; 4 * 4];
        renderer.render_to_bgra(&mut buf, 4, 4, 1.0, Color32::BLACK, &primitives);
        // Center texels (1,1), (2,1), (1,2), (2,2) match full white -> exact tint.
        assert_eq!(buf[1 * 4 + 1], color_to_bgra(tint));
        assert_eq!(buf[2 * 4 + 2], color_to_bgra(tint));
        // Corner pixel (0,0) samples center at u=0.125,v=0.125 -> outside white block -> black.
        assert_eq!(buf[0], 0xFF00_0000);
    }
}
