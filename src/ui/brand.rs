use super::theme::{self, Palette};
use egui::{
    Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, epaint::CubicBezierShape, pos2,
    vec2,
};

const HEART_ORIGIN: (f32, f32) = (32.0, 49.5);
const HEART_SEGMENTS: [[(f32, f32); 3]; 6] = [
    [(19.5, 40.0), (12.0, 32.8), (12.0, 24.8)],
    [(12.0, 18.7), (16.8, 14.5), (22.5, 14.5)],
    [(26.7, 14.5), (30.0, 16.9), (32.0, 20.3)],
    [(34.0, 16.9), (37.3, 14.5), (41.5, 14.5)],
    [(47.2, 14.5), (52.0, 18.7), (52.0, 24.8)],
    [(52.0, 32.8), (44.5, 40.0), (32.0, 49.5)],
];
const PLUS_CENTER: (f32, f32) = (32.0, 31.0);
const PLUS_HALF_SPAN: f32 = 6.5;

pub(super) fn draw_logo(painter: &Painter, rect: Rect, palette: &Palette) {
    let compact = rect.width() < 24.0;
    let scale = rect.width() / 64.0;
    let corner_radius = (if compact { 14.0 } else { 18.0 }) * scale;

    painter.rect_filled(rect, corner_radius, palette.pulse.surface);
    if !compact {
        draw_glow(
            painter,
            rect.min + vec2(rect.width() * 0.50, rect.height() * 0.48),
            vec2(rect.width() * 0.44, rect.height() * 0.42),
            palette.pulse.halo.gamma_multiply(0.85),
        );
    }

    let map_point = |(x, y): (f32, f32)| {
        rect.min + vec2(x / 64.0 * rect.width(), y / 64.0 * rect.height())
    };
    let mut outline = vec![map_point(HEART_ORIGIN)];
    for controls in HEART_SEGMENTS {
        let [a, b, end] = controls.map(map_point);
        let curve = CubicBezierShape::from_points_stroke(
            [*outline.last().unwrap(), a, b, end],
            false,
            Color32::TRANSPARENT,
            Stroke::NONE,
        );
        outline.extend(curve.flatten(Some(0.25)).into_iter().skip(1));
    }
    outline.pop();

    let center = map_point(PLUS_CENTER);
    let mut mesh = Mesh::default();
    mesh.colored_vertex(center, palette.accent);
    for &point in &outline {
        mesh.colored_vertex(point, palette.accent);
    }
    let count = outline.len() as u32;
    for index in 0..count {
        let next = (index + 1) % count;
        mesh.add_triangle(0, 1 + index, 1 + next);
    }
    painter.add(Shape::mesh(mesh));
    painter.add(Shape::closed_line(
        outline,
        Stroke::new(0.75_f32, palette.accent),
    ));

    let plus_width = (if compact { 5.2 } else { 4.2 }) * scale;
    let plus_radius = plus_width * 0.5;
    let half_arm = PLUS_HALF_SPAN * scale + plus_radius;
    let half_thick = plus_radius;
    painter.rect_filled(
        Rect::from_min_max(
            pos2(center.x - half_thick, center.y - half_arm),
            pos2(center.x + half_thick, center.y + half_arm),
        ),
        plus_radius,
        palette.on_accent,
    );
    painter.rect_filled(
        Rect::from_min_max(
            pos2(center.x - half_arm, center.y - half_thick),
            pos2(center.x + half_arm, center.y + half_thick),
        ),
        plus_radius,
        palette.on_accent,
    );

    painter.rect_stroke(
        rect,
        corner_radius,
        Stroke::new(1.0_f32, palette.pulse.border),
        StrokeKind::Inside,
    );
}

pub(super) fn window_icon() -> egui::IconData {
    const SIZE: usize = 48;
    const SS: usize = 4;
    let heart_poly = heart_polygon_64(24);
    let palette = &theme::WHITE;
    let mut rgba = Vec::with_capacity(SIZE * SIZE * 4);

    for y in 0..SIZE {
        for x in 0..SIZE {
            let mut sum_r = 0.0_f32;
            let mut sum_g = 0.0_f32;
            let mut sum_b = 0.0_f32;
            let mut sum_a = 0.0_f32;

            for sy in 0..SS {
                for sx in 0..SS {
                    let px = (x as f32 + (sx as f32 + 0.5) / SS as f32) * (64.0 / SIZE as f32);
                    let py = (y as f32 + (sy as f32 + 0.5) / SS as f32) * (64.0 / SIZE as f32);
                    if let Some([r, g, b]) = sample_icon_64(px, py, &heart_poly, palette) {
                        sum_r += r;
                        sum_g += g;
                        sum_b += b;
                        sum_a += 1.0;
                    }
                }
            }

            let samples = (SS * SS) as f32;
            let alpha = sum_a / samples;
            let (r, g, b) = if sum_a > 0.0 {
                (
                    (sum_r / sum_a).round() as u8,
                    (sum_g / sum_a).round() as u8,
                    (sum_b / sum_a).round() as u8,
                )
            } else {
                (0, 0, 0)
            };
            rgba.extend_from_slice(&[r, g, b, (alpha * 255.0).round() as u8]);
        }
    }

    egui::IconData {
        rgba,
        width: SIZE as u32,
        height: SIZE as u32,
    }
}

fn sample_icon_64(
    px: f32,
    py: f32,
    heart_poly: &[(f32, f32)],
    palette: &Palette,
) -> Option<[f32; 3]> {
    let dx = (px - 32.0).abs() - (30.0 - 18.0);
    let dy = (py - 32.0).abs() - (30.0 - 18.0);
    let sdf = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - 18.0;
    if sdf > 0.0 {
        return None;
    }
    if sdf >= -2.0 {
        return Some([
            f32::from(palette.pulse.border.r()),
            f32::from(palette.pulse.border.g()),
            f32::from(palette.pulse.border.b()),
        ]);
    }

    let mut rgb = [
        f32::from(palette.pulse.surface.r()),
        f32::from(palette.pulse.surface.g()),
        f32::from(palette.pulse.surface.b()),
    ];
    let glow_dist = (px - 32.0).hypot(py - 28.8);
    let glow_t = (1.0 - glow_dist / 35.2).clamp(0.0, 1.0);
    let glow_alpha = (f32::from(palette.pulse.halo.a()) / 255.0) * glow_t;
    if glow_alpha > 0.0 {
        let halo = [
            f32::from(palette.pulse.halo.r()),
            f32::from(palette.pulse.halo.g()),
            f32::from(palette.pulse.halo.b()),
        ];
        for i in 0..3 {
            rgb[i] = rgb[i] * (1.0 - glow_alpha) + halo[i] * glow_alpha;
        }
    }

    if (12.0..=52.0).contains(&px)
        && (14.5..=49.5).contains(&py)
        && point_in_polygon(px, py, heart_poly)
    {
        rgb = [
            f32::from(palette.accent.r()),
            f32::from(palette.accent.g()),
            f32::from(palette.accent.b()),
        ];
        let v_dist = distance_to_segment(px, py, 32.0, 24.5, 32.0, 37.5);
        let h_dist = distance_to_segment(px, py, 25.5, 31.0, 38.5, 31.0);
        if v_dist.min(h_dist) <= 2.1 {
            rgb = [
                f32::from(palette.on_accent.r()),
                f32::from(palette.on_accent.g()),
                f32::from(palette.on_accent.b()),
            ];
        }
    }

    Some(rgb)
}

fn draw_glow(painter: &Painter, center: Pos2, radius: egui::Vec2, color: Color32) {
    const SIDES: u32 = 32;
    let mut mesh = Mesh::default();
    for (ring, (scale, alpha)) in [(0.0, 1.0), (0.48, 0.67), (1.0, 0.0)]
        .into_iter()
        .enumerate()
    {
        let offset = ring as u32 * SIDES;
        for side in 0..SIDES {
            let angle = side as f32 / SIDES as f32 * std::f32::consts::TAU;
            let position = center + vec2(radius.x * angle.cos(), radius.y * angle.sin()) * scale;
            mesh.colored_vertex(position, color.gamma_multiply(alpha));
            if ring > 0 {
                let current = offset + side;
                let next = offset + (side + 1) % SIDES;
                mesh.add_triangle(current - SIDES, current, next);
                mesh.add_triangle(current - SIDES, next, next - SIDES);
            }
        }
    }
    painter.add(Shape::mesh(mesh));
}

fn heart_polygon_64(steps_per_segment: usize) -> Vec<(f32, f32)> {
    let mut points = Vec::with_capacity(HEART_SEGMENTS.len() * steps_per_segment);
    let mut prev = HEART_ORIGIN;
    for [c1, c2, end] in HEART_SEGMENTS {
        for step in 0..steps_per_segment {
            let t = step as f32 / steps_per_segment as f32;
            let u = 1.0 - t;
            let x = u * u * u * prev.0
                + 3.0 * u * u * t * c1.0
                + 3.0 * u * t * t * c2.0
                + t * t * t * end.0;
            let y = u * u * u * prev.1
                + 3.0 * u * u * t * c1.1
                + 3.0 * u * t * t * c2.1
                + t * t * t * end.1;
            points.push((x, y));
        }
        prev = end;
    }
    points
}

fn point_in_polygon(px: f32, py: f32, poly: &[(f32, f32)]) -> bool {
    let mut inside = false;
    let mut j = poly.len() - 1;
    for (i, &(xi, yi)) in poly.iter().enumerate() {
        let (xj, yj) = poly[j];
        if (yi > py) != (yj > py) {
            let x_intersect = (xj - xi) * (py - yi) / (yj - yi) + xi;
            if px < x_intersect {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

fn distance_to_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let dx = bx - ax;
    let dy = by - ay;
    let len_sq = dx * dx + dy * dy;
    let t = if len_sq > 0.0 {
        (((px - ax) * dx + (py - ay) * dy) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (px - (ax + dx * t)).hypot(py - (ay + dy * t))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::software::SoftwareRenderer;
    use egui::{Context, Sense};

    fn pixel(icon: &egui::IconData, x64: f32, y64: f32) -> [u8; 4] {
        let px = ((x64 / 64.0) * icon.width as f32).floor() as usize;
        let py = ((y64 / 64.0) * icon.height as f32).floor() as usize;
        let offset = (py * icon.width as usize + px) * 4;
        icon.rgba[offset..offset + 4].try_into().unwrap()
    }

    #[test]
    fn window_icon_renders_heart_plus_brand_colors() {
        let icon = window_icon();
        assert_eq!((icon.width, icon.height), (48, 48));
        assert_eq!(icon.rgba.len(), 48 * 48 * 4);

        // Outer corner is transparent.
        assert_eq!(pixel(&icon, 0.5, 0.5)[3], 0);

        // Tile background outside the heart uses the light pulse surface / halo blend.
        let tile = pixel(&icon, 10.0, 10.0);
        assert_eq!(tile[3], 255);
        assert!(tile[0] > 230 && tile[1] > 200 && tile[2] > 210);

        // Upper heart lobe uses the accent color.
        let lobe = pixel(&icon, 22.0, 24.0);
        assert_eq!(
            lobe,
            [
                theme::WHITE.accent.r(),
                theme::WHITE.accent.g(),
                theme::WHITE.accent.b(),
                255,
            ]
        );

        // Center of the heart holds the plus symbol in on_accent.
        let center = pixel(&icon, 32.0, 31.0);
        assert_eq!(
            center,
            [
                theme::WHITE.on_accent.r(),
                theme::WHITE.on_accent.g(),
                theme::WHITE.on_accent.b(),
                255,
            ]
        );
    }

    #[test]
    fn logo_renders_across_all_themes_and_sizes() {
        for choice in theme::CHOICES.into_iter().skip(1) {
            let palette = theme::palette(choice);
            for side in [44.0_f32, 16.0_f32] {
                let ctx = Context::default();
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(64.0, 64.0))),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default()
                            .frame(egui::Frame::new().fill(palette.background))
                            .show(ctx, |ui| {
                                let (rect, _) =
                                    ui.allocate_exact_size(vec2(side, side), Sense::hover());
                                draw_logo(ui.painter(), rect, palette);
                            });
                    },
                );
                let mut renderer = SoftwareRenderer::default();
                renderer.apply_textures_delta(output.textures_delta);
                let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
                let mut buf = vec![0_u32; 64 * 64];
                renderer.render_to_bgra(
                    &mut buf,
                    64,
                    64,
                    output.pixels_per_point,
                    palette.background,
                    &primitives,
                );
                let bg = 0xFF00_0000
                    | (u32::from(palette.background.r()) << 16)
                    | (u32::from(palette.background.g()) << 8)
                    | u32::from(palette.background.b());
                assert!(
                    buf.iter().any(|&px| px != bg),
                    "{choice:?} at {side}px produced no visible pixels"
                );
            }
        }
    }
}
