use egui::{pos2, vec2, Align2, Color32, FontId, Pos2, Rect, Rounding, Sense, Shape, Stroke, Ui};

use crate::model::analysis::HglProfileData;
use crate::model::network::{FlowUnits, LinkKind, SimulationResults};
use crate::ui::theme::{fmt_num_sep, Palette};

#[derive(Clone, Copy, Debug)]
pub struct SeriesPoint {
    pub time_sec: i64,
    pub value: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileScaleMode {
    Auto,
    Manual,
}

#[derive(Clone, Debug)]
pub struct ProfileDisplayOptions {
    pub show_hgl: bool,
    pub show_egl: bool,
    pub show_ground: bool,
    pub show_eps_band: bool,
    pub show_pressure_bars: bool,
    pub scale_mode: ProfileScaleMode,
    pub manual_y_min: f64,
    pub manual_y_max: f64,
}

impl Default for ProfileDisplayOptions {
    fn default() -> Self {
        Self {
            show_hgl: true,
            show_egl: true,
            show_ground: true,
            show_eps_band: true,
            show_pressure_bars: false,
            scale_mode: ProfileScaleMode::Auto,
            manual_y_min: 0.0_f64,
            manual_y_max: 50.0_f64,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ProfileChartEvent {
    pub hovered_node_id: Option<String>,
    pub clicked_node_id: Option<String>,
}

pub fn draw_time_series_chart(
    ui: &mut Ui,
    palette: &Palette,
    title: &str,
    unit: &str,
    accent: Color32,
    points: &[SeriesPoint],
    current_step: usize,
) -> Option<usize> {
    draw_time_series_chart_sized(ui, palette, title, unit, accent, points, current_step, 140.0_f32)
}

#[allow(clippy::too_many_arguments)]
pub fn draw_time_series_chart_sized(
    ui: &mut Ui,
    palette: &Palette,
    title: &str,
    unit: &str,
    accent: Color32,
    points: &[SeriesPoint],
    current_step: usize,
    height: f32,
) -> Option<usize> {
    let desired = vec2(ui.available_width().max(200.0_f32), height.max(120.0_f32));
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click_and_drag());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, Rounding::same(8.0_f32), palette.surface_bg);
    painter.rect_stroke(rect, Rounding::same(8.0_f32), Stroke::new(1.0_f32, palette.border));

    painter.text(
        pos2(rect.left() + 10.0_f32, rect.top() + 8.0_f32),
        Align2::LEFT_TOP,
        format!("{title} ({unit})"),
        FontId::proportional(11.5_f32),
        palette.text_secondary,
    );

    if points.is_empty() {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "Jalankan simulasi (Shift+Enter) untuk melihat grafik",
            FontId::proportional(11.0_f32),
            palette.text_muted,
        );
        return None;
    }

    let plot = Rect::from_min_max(
        pos2(rect.left() + 42.0_f32, rect.top() + 26.0_f32),
        pos2(rect.right() - 12.0_f32, rect.bottom() - 22.0_f32),
    );

    let mut min_v = points.iter().map(|p| p.value).fold(f64::INFINITY, f64::min);
    let mut max_v = points.iter().map(|p| p.value).fold(f64::NEG_INFINITY, f64::max);
    if (max_v - min_v).abs() < 1e-6 {
        min_v -= 1.0;
        max_v += 1.0;
    } else {
        let pad = (max_v - min_v) * 0.12;
        min_v -= pad;
        max_v += pad;
    }

    for k in 0..=2 {
        let frac = k as f32 / 2.0_f32;
        let y = plot.bottom() - frac * plot.height();
        painter.line_segment(
            [pos2(plot.left(), y), pos2(plot.right(), y)],
            Stroke::new(1.0_f32, palette.grid_minor),
        );
        let val = min_v + (max_v - min_v) * (frac as f64);
        painter.text(
            pos2(plot.left() - 6.0_f32, y),
            Align2::RIGHT_CENTER,
            format!("{val:.1}"),
            FontId::monospace(9.5_f32),
            palette.text_muted,
        );
    }

    let n = points.len();
    let x_for = |i: usize| -> f32 {
        if n <= 1 {
            plot.center().x
        } else {
            plot.left() + (i as f32 / (n - 1) as f32) * plot.width()
        }
    };
    let y_for = |v: f64| -> f32 {
        let norm = ((v - min_v) / (max_v - min_v)).clamp(0.0, 1.0) as f32;
        plot.bottom() - norm * plot.height()
    };

    let tick_indices = if n >= 3 {
        vec![0, n / 2, n - 1]
    } else if n == 2 {
        vec![0, 1]
    } else {
        vec![0]
    };
    for &idx in &tick_indices {
        painter.text(
            pos2(x_for(idx), plot.bottom() + 4.0_f32),
            Align2::CENTER_TOP,
            SimulationResults::format_time(points[idx].time_sec),
            FontId::monospace(9.5_f32),
            palette.text_muted,
        );
    }

    let screen_pts: Vec<Pos2> = points
        .iter()
        .enumerate()
        .map(|(i, p)| pos2(x_for(i), y_for(p.value)))
        .collect();

    let fill_color = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 34);
    for w in screen_pts.windows(2) {
        painter.add(Shape::convex_polygon(
            vec![w[0], w[1], pos2(w[1].x, plot.bottom()), pos2(w[0].x, plot.bottom())],
            fill_color,
            Stroke::NONE,
        ));
    }

    if screen_pts.len() >= 2 {
        painter.add(Shape::line(screen_pts.clone(), Stroke::new(2.0_f32, accent)));
    } else if let Some(&pt) = screen_pts.first() {
        painter.circle_filled(pt, 3.5_f32, accent);
    }

    let cur_pt = screen_pts[current_step.min(n - 1)];
    painter.line_segment(
        [pos2(cur_pt.x, plot.top()), pos2(cur_pt.x, plot.bottom())],
        Stroke::new(
            1.2_f32,
            Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 140),
        ),
    );
    painter.circle(cur_pt, 4.0_f32, accent, Stroke::new(1.5_f32, palette.panel_bg));

    let mut clicked_step = None;
    if let Some(pointer) = response.hover_pos() {
        if plot.expand(6.0_f32).contains(pointer) && n > 1 {
            let frac = ((pointer.x - plot.left()) / plot.width()).clamp(0.0_f32, 1.0_f32);
            let hover_idx = (frac * (n - 1) as f32).round() as usize;
            let hp = &points[hover_idx];
            painter.text(
                pos2(rect.right() - 10.0_f32, rect.top() + 8.0_f32),
                Align2::RIGHT_TOP,
                format!(
                    "{}  {:.2} {}",
                    SimulationResults::format_time(hp.time_sec),
                    hp.value,
                    unit
                ),
                FontId::monospace(10.5_f32),
                accent,
            );
            if response.clicked() || response.dragged() {
                clicked_step = Some(hover_idx);
            }
        }
    }

    clicked_step
}

pub fn draw_hgl_profile_chart(
    ui: &mut Ui,
    palette: &Palette,
    profile: &HglProfileData,
    units: FlowUnits,
    opts: &ProfileDisplayOptions,
    external_hover_node: Option<&str>,
) -> ProfileChartEvent {
    let mut ev = ProfileChartEvent::default();

    let desired = vec2(
        ui.available_width().max(320.0_f32),
        (ui.available_height() - 2.0_f32).max(90.0_f32),
    );
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click_and_drag());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, Rounding::same(8.0_f32), palette.surface_bg);
    painter.rect_stroke(rect, Rounding::same(8.0_f32), Stroke::new(1.0_f32, palette.border));

    if profile.stations.len() < 2 {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "Klik node awal di peta, lalu Double-Click node tujuan untuk membangun Profil EGL / HGL.",
            FontId::proportional(12.5_f32),
            palette.text_secondary,
        );
        return ev;
    }

    if !opts.show_hgl && !opts.show_egl && !opts.show_ground {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "Centang minimal satu seri (EGL, HGL, atau Ground/Elev) pada toolbar di atas.",
            FontId::proportional(12.0_f32),
            palette.text_muted,
        );
        return ev;
    }

    let plot = Rect::from_min_max(
        pos2(rect.left() + 58.0_f32, rect.top() + 28.0_f32),
        pos2(rect.right() - 20.0_f32, rect.bottom() - 32.0_f32),
    );

    let max_dist = profile.total_length.max(1.0_f64);
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;

    for st in &profile.stations {
        if opts.show_ground {
            min_y = min_y.min(st.elevation);
            max_y = max_y.max(st.elevation);
        }
        if opts.show_hgl {
            if let Some(h) = st.hgl {
                min_y = min_y.min(h);
                max_y = max_y.max(h);
            }
            if opts.show_eps_band {
                if let Some(mn) = st.hgl_min {
                    min_y = min_y.min(mn);
                }
                if let Some(mx) = st.hgl_max {
                    max_y = max_y.max(mx);
                }
            }
        }
        if opts.show_egl {
            if let Some(e) = st.egl {
                min_y = min_y.min(e);
                max_y = max_y.max(e);
            }
            if opts.show_eps_band {
                if let Some(mn) = st.egl_min {
                    min_y = min_y.min(mn);
                }
                if let Some(mx) = st.egl_max {
                    max_y = max_y.max(mx);
                }
            }
        }
    }

    if !min_y.is_finite() || !max_y.is_finite() {
        for st in &profile.stations {
            min_y = min_y.min(st.elevation);
            max_y = max_y.max(st.elevation);
        }
    }
    if (max_y - min_y).abs() < 1e-4 {
        min_y -= 2.0;
        max_y += 2.0;
    } else {
        let pad = (max_y - min_y) * 0.14;
        min_y -= pad;
        max_y += pad;
    }
    if opts.scale_mode == ProfileScaleMode::Manual && opts.manual_y_max > opts.manual_y_min + 1e-4 {
        min_y = opts.manual_y_min;
        max_y = opts.manual_y_max;
    }

    let x_for = |d: f64| -> f32 {
        plot.left() + ((d / max_dist).clamp(0.0, 1.0) as f32) * plot.width()
    };
    let y_span = (max_y - min_y).max(1e-4_f64);
    let y_for = |e: f64| -> f32 {
        plot.bottom() - (((e - min_y) / y_span) as f32) * plot.height()
    };
    let plot_painter = painter.with_clip_rect(plot);

    let egl_color = Color32::from_rgb(234, 88, 12);
    let hgl_color = palette.hgl_path;

    for k in 0..=4 {
        let frac = k as f32 / 4.0_f32;
        let y = plot.bottom() - frac * plot.height();
        painter.line_segment(
            [pos2(plot.left(), y), pos2(plot.right(), y)],
            Stroke::new(1.0_f32, palette.grid_minor),
        );
        let val = min_y + (max_y - min_y) * (frac as f64);
        painter.text(
            pos2(plot.left() - 8.0_f32, y),
            Align2::RIGHT_CENTER,
            format!("{} {}", fmt_num_sep(val, 2), units.head_unit()),
            FontId::monospace(9.5_f32),
            palette.text_muted,
        );
    }

    if opts.show_ground {
        let elev_pts: Vec<Pos2> = profile
            .stations
            .iter()
            .map(|st| pos2(x_for(st.distance), y_for(st.elevation)))
            .collect();
        let ground_fill = Color32::from_rgba_unmultiplied(100, 116, 139, 44);
        for w in elev_pts.windows(2) {
            plot_painter.add(Shape::convex_polygon(
                vec![w[0], w[1], pos2(w[1].x, plot.bottom()), pos2(w[0].x, plot.bottom())],
                ground_fill,
                Stroke::NONE,
            ));
        }
        plot_painter.add(Shape::line(elev_pts, Stroke::new(2.0_f32, palette.text_secondary)));
    }

    if opts.show_eps_band {
        if opts.show_hgl {
            let hgl_band = Color32::from_rgba_unmultiplied(hgl_color.r(), hgl_color.g(), hgl_color.b(), 36);
            for pair in profile.stations.windows(2) {
                if let (Some(mn0), Some(mx0), Some(mn1), Some(mx1)) =
                    (pair[0].hgl_min, pair[0].hgl_max, pair[1].hgl_min, pair[1].hgl_max)
                {
                    let x0 = x_for(pair[0].distance);
                    let x1 = x_for(pair[1].distance);
                    plot_painter.add(Shape::convex_polygon(
                        vec![pos2(x0, y_for(mx0)), pos2(x1, y_for(mx1)), pos2(x1, y_for(mn1)), pos2(x0, y_for(mn0))],
                        hgl_band,
                        Stroke::NONE,
                    ));
                }
            }
        }
        if opts.show_egl {
            let egl_band = Color32::from_rgba_unmultiplied(egl_color.r(), egl_color.g(), egl_color.b(), 28);
            for pair in profile.stations.windows(2) {
                if let (Some(mn0), Some(mx0), Some(mn1), Some(mx1)) =
                    (pair[0].egl_min, pair[0].egl_max, pair[1].egl_min, pair[1].egl_max)
                {
                    let x0 = x_for(pair[0].distance);
                    let x1 = x_for(pair[1].distance);
                    plot_painter.add(Shape::convex_polygon(
                        vec![pos2(x0, y_for(mx0)), pos2(x1, y_for(mx1)), pos2(x1, y_for(mn1)), pos2(x0, y_for(mn0))],
                        egl_band,
                        Stroke::NONE,
                    ));
                }
            }
        }
    }

    if opts.show_hgl && opts.show_egl {
        let vh_fill = Color32::from_rgba_unmultiplied(egl_color.r(), egl_color.g(), egl_color.b(), 52);
        for pair in profile.stations.windows(2) {
            if let (Some(h0), Some(e0), Some(h1), Some(e1)) =
                (pair[0].hgl, pair[0].egl, pair[1].hgl, pair[1].egl)
            {
                let x0 = x_for(pair[0].distance);
                let x1 = x_for(pair[1].distance);
                plot_painter.add(Shape::convex_polygon(
                    vec![pos2(x0, y_for(e0)), pos2(x1, y_for(e1)), pos2(x1, y_for(h1)), pos2(x0, y_for(h0))],
                    vh_fill,
                    Stroke::NONE,
                ));
            }
        }
    }

    if opts.show_pressure_bars && opts.show_ground && opts.show_hgl {
        for st in &profile.stations {
            if let Some(h) = st.hgl {
                let sx = x_for(st.distance);
                let col = if st.pressure.unwrap_or(0.0) < 0.0 {
                    palette.danger
                } else {
                    Color32::from_rgba_unmultiplied(palette.success.r(), palette.success.g(), palette.success.b(), 150)
                };
                painter.line_segment([pos2(sx, y_for(st.elevation)), pos2(sx, y_for(h))], Stroke::new(2.0_f32, col));
            }
        }
    }

    if opts.show_hgl {
        let hgl_pts: Vec<Pos2> = profile
            .stations
            .iter()
            .filter_map(|st| st.hgl.map(|h| pos2(x_for(st.distance), y_for(h))))
            .collect();
        if hgl_pts.len() >= 2 {
            plot_painter.add(Shape::line(hgl_pts, Stroke::new(2.6_f32, hgl_color)));
        }
    }

    if opts.show_egl {
        let egl_pts: Vec<Pos2> = profile
            .stations
            .iter()
            .filter_map(|st| st.egl.map(|e| pos2(x_for(st.distance), y_for(e))))
            .collect();
        if egl_pts.len() >= 2 {
            draw_dashed_line_strip(&painter, &egl_pts, Stroke::new(2.3_f32, egl_color), 7.0_f32, 4.0_f32);
        }
    }

    let mut last_label_x = f32::NEG_INFINITY;
    for st in &profile.stations {
        let sx = x_for(st.distance);
        painter.line_segment([pos2(sx, plot.top()), pos2(sx, plot.bottom())], Stroke::new(0.8_f32, palette.grid_minor));

        if let Some(lk) = st.incoming_link_kind {
            if lk == LinkKind::Pump || lk == LinkKind::Valve {
                let col = if lk == LinkKind::Pump { palette.pump } else { palette.valve };
                painter.line_segment([pos2(sx, plot.top() + 2.0_f32), pos2(sx, plot.bottom())], Stroke::new(1.8_f32, col));
            }
        }

        if opts.show_ground {
            painter.circle_filled(pos2(sx, y_for(st.elevation)), 3.0_f32, palette.text_secondary);
        }
        if opts.show_hgl {
            if let Some(h) = st.hgl {
                let dot_col = if st.pressure.unwrap_or(0.0) < 0.0 { palette.danger } else { hgl_color };
                painter.circle(pos2(sx, y_for(h)), 3.8_f32, dot_col, Stroke::new(1.4_f32, palette.panel_bg));
            }
        }
        if opts.show_egl {
            if let Some(e) = st.egl {
                painter.circle(pos2(sx, y_for(e)), 3.3_f32, egl_color, Stroke::new(1.2_f32, palette.panel_bg));
            }
        }

        if sx - last_label_x > 46.0_f32 {
            painter.text(pos2(sx, plot.bottom() + 5.0_f32), Align2::CENTER_TOP, &st.node_id, FontId::proportional(10.0_f32), palette.text_primary);
            painter.text(pos2(sx, plot.bottom() + 17.0_f32), Align2::CENTER_TOP, format!("{} {}", fmt_num_sep(st.distance, 0), units.length_unit()), FontId::monospace(8.5_f32), palette.text_muted);
            last_label_x = sx;
        }
    }

    // Painted vector legend swatches (zero tofu boxes!)
    let mut lx = plot.left();
    let ly = rect.top() + 13.0_f32;
    let leg_font = FontId::proportional(10.5_f32);
    if opts.show_egl {
        painter.line_segment([pos2(lx, ly), pos2(lx + 6.0_f32, ly)], Stroke::new(2.2_f32, egl_color));
        painter.line_segment([pos2(lx + 9.0_f32, ly), pos2(lx + 15.0_f32, ly)], Stroke::new(2.2_f32, egl_color));
        let g = painter.layout_no_wrap("EGL (H+v^2/2g)".into(), leg_font.clone(), palette.text_secondary);
        let w = g.size().x;
        painter.galley(pos2(lx + 19.0_f32, ly - g.size().y * 0.5_f32), g, palette.text_secondary);
        lx += w + 30.0_f32;
    }
    if opts.show_hgl {
        painter.line_segment([pos2(lx, ly), pos2(lx + 15.0_f32, ly)], Stroke::new(2.5_f32, hgl_color));
        let g = painter.layout_no_wrap("HGL (Head)".into(), leg_font.clone(), palette.text_secondary);
        let w = g.size().x;
        painter.galley(pos2(lx + 19.0_f32, ly - g.size().y * 0.5_f32), g, palette.text_secondary);
        lx += w + 30.0_f32;
    }
    if opts.show_eps_band && (opts.show_hgl || opts.show_egl) {
        let sw = Rect::from_center_size(pos2(lx + 7.0_f32, ly), vec2(14.0_f32, 8.0_f32));
        painter.rect_filled(sw, Rounding::same(2.0_f32), Color32::from_rgba_unmultiplied(hgl_color.r(), hgl_color.g(), hgl_color.b(), 65));
        let g = painter.layout_no_wrap("EPS Min-Max".into(), leg_font.clone(), palette.text_secondary);
        let w = g.size().x;
        painter.galley(pos2(lx + 18.0_f32, ly - g.size().y * 0.5_f32), g, palette.text_secondary);
        lx += w + 28.0_f32;
    }
    if opts.show_ground {
        painter.line_segment([pos2(lx, ly), pos2(lx + 15.0_f32, ly)], Stroke::new(2.0_f32, palette.text_secondary));
        let g = painter.layout_no_wrap("Elevasi".into(), leg_font, palette.text_secondary);
        painter.galley(pos2(lx + 19.0_f32, ly - g.size().y * 0.5_f32), g, palette.text_secondary);
    }

    let mut active_station_idx: Option<(usize, bool)> = None;
    if let Some(ptr) = response.hover_pos() {
        if plot.expand(10.0_f32).contains(ptr) {
            let mut best_i = 0usize;
            let mut best_dx = f32::INFINITY;
            for (i, st) in profile.stations.iter().enumerate() {
                let dx = (x_for(st.distance) - ptr.x).abs();
                if dx < best_dx {
                    best_dx = dx;
                    best_i = i;
                }
            }
            active_station_idx = Some((best_i, true));
            ev.hovered_node_id = Some(profile.stations[best_i].node_id.clone());
            if response.clicked() {
                ev.clicked_node_id = Some(profile.stations[best_i].node_id.clone());
            }
        }
    }

    if active_station_idx.is_none() {
        if let Some(ext_id) = external_hover_node {
            if let Some(pos) = profile.stations.iter().position(|s| s.node_id == ext_id) {
                active_station_idx = Some((pos, false));
            }
        }
    }

    if let Some((idx, from_chart)) = active_station_idx {
        let st = &profile.stations[idx];
        let sx = x_for(st.distance);
        let sync_col = if from_chart { palette.accent } else { palette.success };

        painter.line_segment(
            [pos2(sx, plot.top()), pos2(sx, plot.bottom())],
            Stroke::new(2.0_f32, Color32::from_rgba_unmultiplied(sync_col.r(), sync_col.g(), sync_col.b(), 170)),
        );

        if opts.show_ground && opts.show_hgl {
            if let Some(h) = st.hgl {
                painter.line_segment([pos2(sx, y_for(st.elevation)), pos2(sx, y_for(h))], Stroke::new(3.0_f32, palette.success));
            }
        }

        if opts.show_ground {
            painter.circle(pos2(sx, y_for(st.elevation)), 5.0_f32, palette.text_secondary, Stroke::new(2.0_f32, Color32::WHITE));
        }
        if opts.show_hgl {
            if let Some(h) = st.hgl {
                let sy = y_for(h);
                painter.circle_filled(pos2(sx, sy), 10.0_f32, Color32::from_rgba_unmultiplied(hgl_color.r(), hgl_color.g(), hgl_color.b(), 55));
                painter.circle(pos2(sx, sy), 5.8_f32, hgl_color, Stroke::new(2.0_f32, Color32::WHITE));
            }
        }
        if opts.show_egl {
            if let Some(e) = st.egl {
                let sy = y_for(e);
                painter.circle_filled(pos2(sx, sy), 9.5_f32, Color32::from_rgba_unmultiplied(egl_color.r(), egl_color.g(), egl_color.b(), 55));
                painter.circle(pos2(sx, sy), 5.2_f32, egl_color, Stroke::new(2.0_f32, Color32::WHITE));
            }
        }

        let id_font = FontId::proportional(10.5_f32);
        let id_galley = painter.layout_no_wrap(st.node_id.clone(), id_font, Color32::WHITE);
        let id_pill = Rect::from_center_size(pos2(sx, plot.bottom() + 11.0_f32), id_galley.size() + vec2(10.0_f32, 4.0_f32));
        painter.rect_filled(id_pill, Rounding::same(4.0_f32), sync_col);
        painter.galley(id_pill.min + vec2(5.0_f32, 2.0_f32), id_galley, Color32::WHITE);

        // Floating Pop-up Card anchored near the hovered station (auto-flips left/right)
        // Rows strictly reflect the ticked checkboxes (Ground/Elev, HGL, EGL, Pressure Bars)
        let mut rows: Vec<(&str, String, Color32)> = Vec::new();
        if opts.show_ground {
            rows.push(("Ground Elev", format!("{} {}", fmt_num_sep(st.elevation, 2), units.head_unit()), palette.text_primary));
        }
        if opts.show_hgl {
            if let Some(h) = st.hgl {
                rows.push(("HGL (Head)", format!("{} {}", fmt_num_sep(h, 2), units.head_unit()), hgl_color));
            }
        }
        if opts.show_egl {
            if let Some(e) = st.egl {
                rows.push(("EGL", format!("{} {}", fmt_num_sep(e, 3), units.head_unit()), egl_color));
            }
            if let Some(vh) = st.velocity_head {
                rows.push(("v^2 / 2g", format!("{} {}", fmt_num_sep(vh, 4), units.head_unit()), egl_color));
            }
        }
        if opts.show_pressure_bars {
            if let Some(p) = st.pressure {
                let pcol = if p < 0.0_f64 { palette.danger } else { palette.success };
                rows.push(("Pressure", format!("{} {}", fmt_num_sep(p, 2), units.pressure_unit()), pcol));
            }
        }

        let header_text = format!(
            "{} ({}) | {} {}",
            st.node_id,
            st.node_kind.label(),
            fmt_num_sep(st.distance, 0),
            units.length_unit()
        );
        let hdr_galley = painter.layout_no_wrap(header_text.clone(), FontId::proportional(11.0_f32), sync_col);
        let card_w = (hdr_galley.size().x + 22.0_f32).max(216.0_f32);
        let row_h = 15.5_f32;
        let card_h = 28.0_f32 + rows.len() as f32 * row_h + 6.0_f32;
        let place_left = sx + 16.0_f32 + card_w > plot.right();
        let card_x = if place_left {
            (sx - 16.0_f32 - card_w).max(plot.left() + 4.0_f32)
        } else {
            (sx + 16.0_f32).min(plot.right() - card_w - 4.0_f32)
        };
        let anchor_y = st
            .hgl
            .filter(|_| opts.show_hgl)
            .or_else(|| st.egl.filter(|_| opts.show_egl))
            .map(|h| y_for(h))
            .unwrap_or_else(|| y_for(st.elevation));
        let card_y = (anchor_y - card_h * 0.5_f32)
            .clamp(plot.top() + 4.0_f32, (plot.bottom() - card_h - 4.0_f32).max(plot.top() + 4.0_f32));

        let card = Rect::from_min_size(pos2(card_x, card_y), vec2(card_w, card_h));
        painter.rect_filled(
            card.translate(vec2(2.0_f32, 3.0_f32)),
            Rounding::same(8.0_f32),
            Color32::from_rgba_unmultiplied(15, 23, 42, 42),
        );
        painter.rect_filled(
            card,
            Rounding::same(8.0_f32),
            Color32::from_rgba_unmultiplied(palette.panel_bg.r(), palette.panel_bg.g(), palette.panel_bg.b(), 248),
        );
        painter.rect_stroke(card, Rounding::same(8.0_f32), Stroke::new(1.3_f32, sync_col));

        let hdr = Rect::from_min_size(card.min, vec2(card_w, 22.0_f32));
        painter.rect_filled(
            hdr,
            Rounding { nw: 8.0_f32, ne: 8.0_f32, sw: 0.0_f32, se: 0.0_f32 },
            Color32::from_rgba_unmultiplied(sync_col.r(), sync_col.g(), sync_col.b(), 28),
        );
        painter.galley(
            pos2(card.left() + 9.0_f32, card.top() + 11.0_f32 - hdr_galley.size().y * 0.5_f32),
            hdr_galley,
            sync_col,
        );

        let mut ry = card.top() + 27.0_f32;
        for (lbl, val, col) in rows {
            painter.text(
                pos2(card.left() + 9.0_f32, ry),
                Align2::LEFT_TOP,
                lbl,
                FontId::proportional(10.0_f32),
                palette.text_secondary,
            );
            painter.text(
                pos2(card.right() - 9.0_f32, ry),
                Align2::RIGHT_TOP,
                val,
                FontId::monospace(10.2_f32),
                col,
            );
            ry += row_h;
        }
    }

    ev
}

fn draw_dashed_line_strip(painter: &egui::Painter, pts: &[Pos2], stroke: Stroke, dash: f32, gap: f32) {
    let step = (dash + gap).max(1.0_f32);
    for w in pts.windows(2) {
        let diff = w[1] - w[0];
        let total = diff.length();
        if total < 1e-3 { continue; }
        let dir = diff / total;
        let mut d = 0.0_f32;
        while d < total {
            painter.line_segment([w[0] + dir * d, w[0] + dir * (d + dash).min(total)], stroke);
            d += step;
        }
    }
}


#[allow(clippy::too_many_arguments)]
pub fn draw_dual_time_series_chart(
    ui: &mut Ui,
    palette: &Palette,
    title: &str,
    unit: &str,
    label_a: &str,
    color_a: Color32,
    points_a: &[SeriesPoint],
    label_b: &str,
    color_b: Color32,
    points_b: &[SeriesPoint],
    current_step: usize,
) -> Option<usize> {
    draw_dual_time_series_chart_sized(
        ui,
        palette,
        title,
        unit,
        label_a,
        color_a,
        points_a,
        label_b,
        color_b,
        points_b,
        current_step,
        156.0_f32,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn draw_dual_time_series_chart_sized(
    ui: &mut Ui,
    palette: &Palette,
    title: &str,
    unit: &str,
    label_a: &str,
    color_a: Color32,
    points_a: &[SeriesPoint],
    label_b: &str,
    color_b: Color32,
    points_b: &[SeriesPoint],
    current_step: usize,
    height: f32,
) -> Option<usize> {
    let desired = vec2(ui.available_width().max(200.0_f32), height.max(130.0_f32));
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click_and_drag());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, Rounding::same(8.0_f32), palette.surface_bg);
    painter.rect_stroke(rect, Rounding::same(8.0_f32), Stroke::new(1.0_f32, palette.border));

    painter.text(
        pos2(rect.left() + 10.0_f32, rect.top() + 7.0_f32),
        Align2::LEFT_TOP,
        format!("{title} ({unit})"),
        FontId::proportional(11.0_f32),
        palette.text_secondary,
    );

    // Compact legend on top-right
    let leg_y = rect.top() + 24.0_f32;
    painter.line_segment([pos2(rect.left() + 10.0_f32, leg_y), pos2(rect.left() + 22.0_f32, leg_y)], Stroke::new(2.2_f32, color_a));
    painter.text(pos2(rect.left() + 26.0_f32, leg_y), Align2::LEFT_CENTER, label_a, FontId::proportional(9.5_f32), color_a);
    let mid_x = rect.center().x + 4.0_f32;
    painter.line_segment([pos2(mid_x, leg_y), pos2(mid_x + 12.0_f32, leg_y)], Stroke::new(2.2_f32, color_b));
    painter.text(pos2(mid_x + 16.0_f32, leg_y), Align2::LEFT_CENTER, label_b, FontId::proportional(9.5_f32), color_b);

    let n = points_a.len().min(points_b.len());
    if n == 0 {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "Jalankan simulasi (Shift+Enter) untuk melihat grafik",
            FontId::proportional(11.0_f32),
            palette.text_muted,
        );
        return None;
    }

    let plot = Rect::from_min_max(
        pos2(rect.left() + 42.0_f32, rect.top() + 36.0_f32),
        pos2(rect.right() - 12.0_f32, rect.bottom() - 22.0_f32),
    );

    let mut min_v = f64::INFINITY;
    let mut max_v = f64::NEG_INFINITY;
    for i in 0..n {
        min_v = min_v.min(points_a[i].value).min(points_b[i].value);
        max_v = max_v.max(points_a[i].value).max(points_b[i].value);
    }
    if (max_v - min_v).abs() < 1e-6 {
        min_v -= 1.0;
        max_v += 1.0;
    } else {
        let pad = (max_v - min_v) * 0.14;
        min_v -= pad;
        max_v += pad;
    }

    for k in 0..=2 {
        let frac = k as f32 / 2.0_f32;
        let y = plot.bottom() - frac * plot.height();
        painter.line_segment([pos2(plot.left(), y), pos2(plot.right(), y)], Stroke::new(1.0_f32, palette.grid_minor));
        let val = min_v + (max_v - min_v) * (frac as f64);
        painter.text(pos2(plot.left() - 6.0_f32, y), Align2::RIGHT_CENTER, fmt_num_sep(val, 1), FontId::monospace(9.5_f32), palette.text_muted);
    }

    let x_for = |i: usize| -> f32 {
        if n <= 1 { plot.center().x } else { plot.left() + (i as f32 / (n - 1) as f32) * plot.width() }
    };
    let y_for = |v: f64| -> f32 {
        let norm = ((v - min_v) / (max_v - min_v)).clamp(0.0, 1.0) as f32;
        plot.bottom() - norm * plot.height()
    };

    let tick_indices = if n >= 3 { vec![0, n / 2, n - 1] } else if n == 2 { vec![0, 1] } else { vec![0] };
    for &idx in &tick_indices {
        painter.text(
            pos2(x_for(idx), plot.bottom() + 4.0_f32),
            Align2::CENTER_TOP,
            SimulationResults::format_time(points_a[idx].time_sec),
            FontId::monospace(9.5_f32),
            palette.text_muted,
        );
    }

    let scr_a: Vec<Pos2> = (0..n).map(|i| pos2(x_for(i), y_for(points_a[i].value))).collect();
    let scr_b: Vec<Pos2> = (0..n).map(|i| pos2(x_for(i), y_for(points_b[i].value))).collect();

    if n >= 2 {
        painter.add(Shape::line(scr_a.clone(), Stroke::new(2.0_f32, color_a)));
        painter.add(Shape::line(scr_b.clone(), Stroke::new(2.0_f32, color_b)));
    } else {
        painter.circle_filled(scr_a[0], 3.5_f32, color_a);
        painter.circle_filled(scr_b[0], 3.5_f32, color_b);
    }

    let ci = current_step.min(n - 1);
    let cx = x_for(ci);
    painter.line_segment([pos2(cx, plot.top()), pos2(cx, plot.bottom())], Stroke::new(1.1_f32, palette.border_strong));
    painter.circle(scr_a[ci], 3.8_f32, color_a, Stroke::new(1.4_f32, palette.panel_bg));
    painter.circle(scr_b[ci], 3.8_f32, color_b, Stroke::new(1.4_f32, palette.panel_bg));

    let mut clicked_step = None;
    if let Some(pointer) = response.hover_pos() {
        if plot.expand(6.0_f32).contains(pointer) && n > 1 {
            let frac = ((pointer.x - plot.left()) / plot.width()).clamp(0.0_f32, 1.0_f32);
            let hi = (frac * (n - 1) as f32).round() as usize;
            let txt = format!(
                "{} | {:.1} -> {:.1}",
                SimulationResults::format_time(points_a[hi].time_sec),
                points_a[hi].value,
                points_b[hi].value
            );
            painter.text(pos2(rect.right() - 8.0_f32, rect.top() + 7.0_f32), Align2::RIGHT_TOP, txt, FontId::monospace(9.5_f32), palette.text_primary);
            if response.clicked() || response.dragged() {
                clicked_step = Some(hi);
            }
        }
    }
    clicked_step
}
