use super::{family, tag, theme::Palette};
use crate::{
    i18n::{Language, Text},
    pulse::{CHART_SECONDS, Point, Source},
    service::Snapshot,
};
use egui::{
    self, Align, Align2, Color32, FontId, Layout, Mesh, Painter, Pos2, Rect, Sense, Shape, Stroke,
    StrokeKind, Ui, UiBuilder, Vec2,
    epaint::{CubicBezierShape, PathStroke},
    pos2, vec2,
};
use std::time::{Duration, Instant};

const HEIGHT: f32 = 348.0;
const MAX_CHART_GAP: Duration = Duration::from_millis(2500);
const ECG_LEFT: f32 = 65.0;
const ECG_RIGHT: f32 = 169.0;
const ECG_BASELINE: f32 = 77.0;
const ECG_FADE_WIDTH: f32 = 16.0;
const ECG_BEAT: [(f32, f32); 8] = [
    (0.0, 0.0),
    (8.0, -11.0),
    (16.0, 0.0),
    (21.0, 0.0),
    (30.0, -23.0),
    (39.0, 11.0),
    (48.0, -4.0),
    (53.0, 0.0),
];

#[derive(Default)]
pub(super) struct EcgAnimation {
    previous: Option<(Instant, u16)>,
    phase: f64,
}

impl EcgAnimation {
    pub(super) fn update(&mut self, now: Instant, bpm: Option<u16>) -> Option<f32> {
        let Some(bpm) = bpm.filter(|&bpm| bpm > 0) else {
            *self = Self::default();
            return None;
        };
        if let Some((at, previous_bpm)) = self.previous.replace((now, bpm)) {
            // Integrate the previous tempo so a new reading changes speed without jumping.
            let elapsed = now.saturating_duration_since(at).as_secs_f64();
            self.phase = (self.phase + elapsed * f64::from(previous_bpm) / 60.0).fract();
        }
        Some(self.phase as f32)
    }
}

pub(super) fn show(
    ui: &mut Ui,
    state: &Snapshot,
    now: Instant,
    phase: Option<f32>,
    palette: &Palette,
    language: Language,
) {
    let (rect, reading_area) =
        ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 28.0, palette.pulse.surface);
    glow(
        &painter,
        rect.center_top() + vec2(0.0, 142.0),
        vec2(rect.width() * 0.49, 140.0),
        palette.pulse.halo,
    );
    draw_chart(ui, &painter, rect, &state.points, now, palette, language);

    let heart = rect.center_top() + vec2(-117.0, 48.0);
    let (status, accent, number_ink) = match state.reading.map(|reading| reading.source) {
        Some(Source::Live) => (Text::Measured, palette.accent, palette.text),
        Some(Source::Estimated) => (Text::Estimating, palette.warning, palette.warning),
        None => (Text::WaitingForReading, palette.muted, palette.muted),
    };
    let status = language.text(status);
    draw_heart(&painter, heart, state.reading.is_some(), phase, palette);
    let number = state
        .reading
        .map_or_else(|| "—".to_owned(), |reading| reading.bpm.to_string());
    let number_size = if number.len() > 3 && state.reading.is_some() {
        47.0
    } else {
        70.0
    };
    painter.text(
        heart + vec2(117.0, 120.0),
        Align2::CENTER_CENTER,
        &number,
        FontId::new(number_size, family("metric")),
        number_ink,
    );
    painter.text(
        heart + vec2(117.0, 167.0),
        Align2::CENTER_CENTER,
        "B P M",
        FontId::new(12.0, family("heading")),
        palette.pulse.axis,
    );
    reading_area.widget_info(|| {
        let label = language.text(Text::HeartRate);
        let value = state.reading.map_or_else(
            || format!("{label} · {status}"),
            |reading| format!("{label} · {} BPM · {status}", reading.bpm),
        );
        egui::WidgetInfo::labeled(egui::WidgetType::Label, true, value)
    });
    painter.rect_stroke(
        rect,
        28.0,
        Stroke::new(1.0_f32, palette.pulse.border),
        StrokeKind::Inside,
    );

    let badge_area = Rect::from_min_max(
        rect.min + vec2(16.0, 16.0),
        pos2(rect.right() - 16.0, rect.top() + 42.0),
    );
    let mut overlay = ui.new_child(
        UiBuilder::new()
            .id_salt("pulse-status")
            .max_rect(badge_area)
            .layout(Layout::right_to_left(Align::Center)),
    );
    tag(&mut overlay, status, accent);
}

fn glow(painter: &Painter, center: Pos2, radius: Vec2, color: Color32) {
    const SIDES: u32 = 40;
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

fn draw_heart(
    painter: &Painter,
    origin: Pos2,
    active: bool,
    phase: Option<f32>,
    palette: &Palette,
) {
    let mut outline = vec![origin + vec2(117.0, 200.0)];
    for controls in [
        [(110.0, 195.0), (20.0, 137.0), (10.0, 78.0)],
        [(2.0, 32.0), (28.0, 9.0), (60.0, 8.0)],
        [(86.0, 7.0), (106.0, 23.0), (117.0, 43.0)],
        [(128.0, 23.0), (148.0, 7.0), (174.0, 8.0)],
        [(206.0, 9.0), (232.0, 32.0), (224.0, 78.0)],
        [(214.0, 137.0), (124.0, 195.0), (117.0, 200.0)],
    ] {
        let [a, b, end] = controls.map(|(x, y)| origin + vec2(x, y));
        let curve = CubicBezierShape::from_points_stroke(
            [*outline.last().unwrap(), a, b, end],
            false,
            Color32::TRANSPARENT,
            Stroke::NONE,
        );
        outline.extend(curve.flatten(Some(0.3)).into_iter().skip(1));
    }
    let opacity = if active { 1.0 } else { 0.62 };
    for (width, intensity) in [(11.0_f32, 0.035), (6.0, 0.10), (1.8, 1.0)] {
        painter.add(Shape::line(
            outline.clone(),
            Stroke::new(width, palette.accent.gamma_multiply(intensity * opacity)),
        ));
    }

    let wave: Vec<_> = ecg_trace(phase)
        .into_iter()
        .map(|point| origin + point)
        .collect();
    let faded_stroke = |width, color: Color32, intensity| {
        PathStroke::new_uv(width, move |_, point| {
            color.gamma_multiply(intensity * opacity * ecg_edge_opacity(point.x - origin.x))
        })
    };
    painter.add(Shape::line(
        wave.clone(),
        faded_stroke(4.5_f32, palette.accent, 0.16),
    ));
    painter.add(Shape::line(
        wave,
        faded_stroke(2.1_f32, palette.pulse.ecg, 1.0),
    ));
}

fn ecg_edge_opacity(x: f32) -> f32 {
    let distance = (x - ECG_LEFT).min(ECG_RIGHT - x);
    let t = (distance / ECG_FADE_WIDTH).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn ecg_trace(phase: Option<f32>) -> Vec<Vec2> {
    let beat_width = ECG_BEAT[ECG_BEAT.len() - 1].0;
    // The next beat enters on the right after the previous one has left the display.
    let start = egui::lerp(ECG_RIGHT..=ECG_LEFT - beat_width, phase.unwrap_or(0.5));
    let y_at = |x| {
        let local_x = x - start;
        let offset = ECG_BEAT
            .windows(2)
            .find_map(|segment| {
                let (from_x, from_y) = segment[0];
                let (to_x, to_y) = segment[1];
                (from_x..=to_x)
                    .contains(&local_x)
                    .then(|| egui::lerp(from_y..=to_y, (local_x - from_x) / (to_x - from_x)))
            })
            .unwrap_or(0.0);
        ECG_BASELINE + offset
    };
    let mut trace = Vec::with_capacity(ECG_BEAT.len() + 10);
    trace.push(vec2(ECG_LEFT, y_at(ECG_LEFT)));
    trace.extend(ECG_BEAT.iter().filter_map(|&(x, y)| {
        let x = start + x;
        (ECG_LEFT < x && x < ECG_RIGHT).then_some(vec2(x, ECG_BASELINE + y))
    }));
    trace.push(vec2(ECG_RIGHT, y_at(ECG_RIGHT)));
    // The renderer interpolates opacity between vertices, even on the flat parts.
    for step in 1..=4 {
        let inset = ECG_FADE_WIDTH * step as f32 / 4.0;
        for x in [ECG_LEFT + inset, ECG_RIGHT - inset] {
            trace.push(vec2(x, y_at(x)));
        }
    }
    trace.sort_unstable_by(|a, b| a.x.total_cmp(&b.x));
    trace.dedup_by(|a, b| a.x == b.x);
    trace
}

fn draw_chart(
    ui: &Ui,
    painter: &Painter,
    card: Rect,
    history: &[Point],
    now: Instant,
    palette: &Palette,
    language: Language,
) {
    let plot = Rect::from_min_max(
        card.left_top() + vec2(1.0, 238.0),
        card.right_bottom() - vec2(17.0, 62.0),
    );
    let data: Vec<_> = history
        .iter()
        .filter_map(|point| {
            let age = now.saturating_duration_since(point.time).as_secs_f32();
            (age <= CHART_SECONDS).then_some((point, age))
        })
        .collect();
    if data.is_empty() {
        return;
    }
    let (low, high) = data.iter().fold((u16::MAX, 0), |(lo, hi), (point, _)| {
        (lo.min(point.reading.bpm), hi.max(point.reading.bpm))
    });
    let center = (f32::from(low) + f32::from(high)) * 0.5;
    let range = (f32::from(high - low) + 12.0).max(24.0);
    let mut points: Vec<_> = data
        .into_iter()
        .map(|(point, age)| {
            let x = plot.right() - plot.width() * age / CHART_SECONDS;
            let y =
                plot.center().y - (f32::from(point.reading.bpm) - center) / range * plot.height();
            (point, pos2(x, y))
        })
        .collect();
    // Soften one-BPM steps in each continuous run while keeping the original readings for tooltips.
    for run in points.chunk_by_mut(|(a, _), (b, _)| b.time.duration_since(a.time) <= MAX_CHART_GAP)
    {
        let heights: Vec<_> = run.iter().map(|(_, pos)| pos.y).collect();
        for (values, (_, pos)) in heights.windows(3).zip(run.iter_mut().skip(1)) {
            pos.y = (values[0] + 2.0 * values[1] + values[2]) * 0.25;
        }
    }
    let axis_y = card.bottom() - 38.0;
    let axis_x = (card.left() + 17.0)..=plot.right();
    painter.hline(
        axis_x.clone(),
        axis_y,
        Stroke::new(1.0_f32, palette.pulse.axis.gamma_multiply(0.23)),
    );
    for (x, align, label) in [
        (
            *axis_x.start(),
            Align2::LEFT_CENTER,
            language.text(Text::ChartStart),
        ),
        (
            *axis_x.end(),
            Align2::RIGHT_CENTER,
            language.text(Text::ChartNow),
        ),
    ] {
        painter.text(
            pos2(x, axis_y + 17.0),
            align,
            label,
            FontId::proportional(12.0),
            palette.pulse.axis,
        );
    }

    let line_color = |point: &Point| match point.reading.source {
        Source::Live => palette.accent,
        Source::Estimated => palette.warning,
    };
    let mut fill = Mesh::default();
    let mut lines = Vec::new();
    for pair in points.windows(2) {
        let (previous, from) = pair[0];
        let (current, to) = pair[1];
        if current.time.duration_since(previous.time) > MAX_CHART_GAP {
            continue;
        }
        let color = line_color(current);
        let curve: Vec<_> = (0..=5)
            .map(|step| {
                let t = step as f32 / 5.0;
                pos2(
                    egui::lerp(from.x..=to.x, t),
                    egui::lerp(from.y..=to.y, t * t * (3.0 - 2.0 * t)),
                )
            })
            .collect();
        for edge in curve.windows(2) {
            let index = fill.vertices.len() as u32;
            for &position in edge {
                fill.colored_vertex(position, color.gamma_multiply(0.23));
                fill.colored_vertex(pos2(position.x, axis_y), Color32::TRANSPARENT);
            }
            fill.add_triangle(index, index + 1, index + 2);
            fill.add_triangle(index + 2, index + 1, index + 3);
        }
        for (offset, alpha) in [(11.0, 0.20), (21.0, 0.10)] {
            lines.push(Shape::line(
                curve.iter().map(|&pos| pos + vec2(0.0, offset)).collect(),
                Stroke::new(1.0_f32, color.gamma_multiply(alpha)),
            ));
        }
        lines.push(Shape::line(curve, Stroke::new(1.8_f32, color)));
    }
    if !fill.is_empty() {
        painter.add(Shape::mesh(fill));
    }
    painter.extend(lines);
    if let Some(&(point, latest)) = points.last() {
        let color = line_color(point);
        glow(
            painter,
            latest,
            vec2(14.0, 14.0),
            color.gamma_multiply(0.50),
        );
        painter.circle_filled(latest, 4.0, color.lerp_to_gamma(palette.text, 0.43));
    }

    let response = ui.interact(plot, ui.id().with("pulse-chart"), Sense::hover());
    if let Some(cursor) = response.hover_pos()
        && let Some(&(point, position)) = points
            .iter()
            .min_by(|(_, a), (_, b)| (a.x - cursor.x).abs().total_cmp(&(b.x - cursor.x).abs()))
        && (position.x - cursor.x).abs() < 15.0
    {
        painter.vline(
            position.x,
            plot.y_range(),
            Stroke::new(1.0_f32, palette.pulse.axis.gamma_multiply(0.5)),
        );
        painter.circle_stroke(position, 4.5, Stroke::new(1.5_f32, palette.text));
        let source = language.text(match point.reading.source {
            Source::Live => Text::Measured,
            Source::Estimated => Text::Estimated,
        });
        response.on_hover_text(format!("{} BPM  ·  {source}", point.reading.bpm));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ecg_phase_tracks_bpm_and_restarts_after_readings_stop() {
        let mut ecg = EcgAnimation::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);

        assert_eq!(ecg.update(at(0), Some(60)), Some(0.0));
        assert_eq!(ecg.update(at(250), Some(120)), Some(0.25));
        assert_eq!(ecg.update(at(500), Some(120)), Some(0.75));
        assert_eq!(ecg.update(at(625), Some(120)), Some(0.0));
        assert_eq!(ecg.update(at(750), None), None);
        assert_eq!(ecg.update(at(1_000), Some(300)), Some(0.0));
        assert_eq!(ecg.update(at(1_100), Some(300)), Some(0.5));
        assert_eq!(ecg.update(at(1_200), Some(0)), None);
    }

    #[test]
    fn ecg_beat_moves_left_without_changing_shape() {
        for (phase, start) in [(0.4, 106.2), (0.6, 74.8)] {
            let trace = ecg_trace(Some(phase));
            for (x, y) in ECG_BEAT {
                let expected = vec2(start + x, ECG_BASELINE + y);
                assert!(
                    trace
                        .iter()
                        .any(|&point| (point - expected).length() < 0.001)
                );
            }
        }

        assert_eq!(ecg_trace(Some(0.0)), ecg_trace(Some(1.0)));
        assert_eq!(ecg_trace(None), ecg_trace(Some(0.5)));
    }

    #[test]
    fn ecg_fades_symmetrically_and_keeps_the_center_visible_between_beats() {
        let flat = ecg_trace(Some(0.0));
        let opacities: Vec<_> = flat.iter().map(|point| ecg_edge_opacity(point.x)).collect();

        assert!(flat.iter().all(|point| point.y == ECG_BASELINE));
        assert!(opacities.iter().eq(opacities.iter().rev()));
        assert_eq!(opacities.first(), Some(&0.0));
        assert_eq!(opacities.last(), Some(&0.0));
        assert!(opacities[..5].windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(opacities[4..6], [1.0, 1.0]);
    }
}
