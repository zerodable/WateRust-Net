use egui::{Color32, Rounding, Stroke, Style, Visuals};

/// Standardized typography scale for WateRust Net UI.
pub const TEXT_CAPTION: f32 = 10.0_f32;
pub const TEXT_BODY: f32 = 11.5_f32;
pub const TEXT_SECTION: f32 = 12.5_f32;
pub const TEXT_TITLE: f32 = 15.0_f32;

/// Standardized corner radii (Buttons, Cards, Floating Surfaces).
pub const RADIUS_SM: f32 = 5.0_f32;
pub const RADIUS_MD: f32 = 7.0_f32;
pub const RADIUS_LG: f32 = 10.0_f32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeMode {
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub canvas_bg: Color32,
    pub grid_minor: Color32,
    pub grid_major: Color32,
    pub panel_bg: Color32,
    pub surface_bg: Color32,
    pub surface_hover: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub accent_text: Color32,
    pub success: Color32,
    pub success_soft: Color32,
    pub warning: Color32,
    pub warning_soft: Color32,
    pub danger: Color32,
    pub danger_soft: Color32,
    pub pipe_default: Color32,
    pub node_default: Color32,
    pub node_halo: Color32,
    pub reservoir: Color32,
    pub tank: Color32,
    pub pump: Color32,
    pub valve: Color32,
    pub customer: Color32,
    pub hgl_path: Color32,
    pub tooltip_bg: Color32,
    pub tooltip_fg: Color32,
}

impl Palette {
    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Light => Self {
                canvas_bg: Color32::from_rgb(232, 238, 247),
                grid_minor: Color32::from_rgba_unmultiplied(100, 116, 139, 44),
                grid_major: Color32::from_rgba_unmultiplied(71, 85, 105, 76),
                panel_bg: Color32::from_rgb(255, 255, 255),
                surface_bg: Color32::from_rgb(236, 241, 248),
                surface_hover: Color32::from_rgb(220, 228, 240),
                border: Color32::from_rgb(192, 204, 220),
                border_strong: Color32::from_rgb(138, 155, 178),
                text_primary: Color32::from_rgb(15, 23, 42),
                text_secondary: Color32::from_rgb(60, 74, 94),
                text_muted: Color32::from_rgb(108, 122, 142),
                accent: Color32::from_rgb(67, 56, 202),
                accent_soft: Color32::from_rgb(224, 231, 255),
                accent_text: Color32::from_rgb(55, 48, 163),
                success: Color32::from_rgb(16, 185, 129),
                success_soft: Color32::from_rgb(220, 252, 238),
                warning: Color32::from_rgb(217, 119, 6),
                warning_soft: Color32::from_rgb(254, 243, 199),
                danger: Color32::from_rgb(220, 38, 38),
                danger_soft: Color32::from_rgb(254, 226, 226),
                pipe_default: Color32::from_rgb(51, 65, 85),
                node_default: Color32::from_rgb(79, 70, 229),
                node_halo: Color32::from_rgb(255, 255, 255),
                reservoir: Color32::from_rgb(2, 132, 199),
                tank: Color32::from_rgb(13, 148, 136),
                pump: Color32::from_rgb(217, 119, 6),
                valve: Color32::from_rgb(147, 51, 234),
                customer: Color32::from_rgb(219, 39, 119),
                hgl_path: Color32::from_rgb(37, 99, 235),
                tooltip_bg: Color32::from_rgba_unmultiplied(15, 23, 42, 242),
                tooltip_fg: Color32::from_rgb(248, 250, 252),
            },
            ThemeMode::Dark => Self {
                canvas_bg: Color32::from_rgb(8, 12, 22),
                grid_minor: Color32::from_rgba_unmultiplied(51, 65, 85, 76),
                grid_major: Color32::from_rgba_unmultiplied(71, 85, 105, 120),
                panel_bg: Color32::from_rgb(17, 24, 39),
                surface_bg: Color32::from_rgb(31, 42, 61),
                surface_hover: Color32::from_rgb(45, 59, 84),
                border: Color32::from_rgb(66, 84, 112),
                border_strong: Color32::from_rgb(104, 124, 156),
                text_primary: Color32::from_rgb(244, 247, 252),
                text_secondary: Color32::from_rgb(168, 182, 202),
                text_muted: Color32::from_rgb(116, 132, 156),
                accent: Color32::from_rgb(99, 102, 241),
                accent_soft: Color32::from_rgba_unmultiplied(99, 102, 241, 56),
                accent_text: Color32::from_rgb(180, 194, 255),
                success: Color32::from_rgb(52, 211, 153),
                success_soft: Color32::from_rgba_unmultiplied(16, 185, 129, 44),
                warning: Color32::from_rgb(251, 191, 36),
                warning_soft: Color32::from_rgba_unmultiplied(245, 158, 11, 44),
                danger: Color32::from_rgb(248, 113, 113),
                danger_soft: Color32::from_rgba_unmultiplied(239, 68, 68, 46),
                pipe_default: Color32::from_rgb(160, 174, 196),
                node_default: Color32::from_rgb(129, 140, 248),
                node_halo: Color32::from_rgb(17, 24, 39),
                reservoir: Color32::from_rgb(56, 189, 248),
                tank: Color32::from_rgb(45, 212, 191),
                pump: Color32::from_rgb(251, 191, 36),
                valve: Color32::from_rgb(192, 132, 252),
                customer: Color32::from_rgb(244, 114, 182),
                hgl_path: Color32::from_rgb(96, 165, 250),
                tooltip_bg: Color32::from_rgba_unmultiplied(2, 6, 23, 246),
                tooltip_fg: Color32::from_rgb(248, 250, 252),
            },
        }
    }
}

pub fn apply_theme(ctx: &egui::Context, mode: ThemeMode) {
    let p = Palette::for_mode(mode);
    let mut style = Style::default();
    let mut visuals = match mode {
        ThemeMode::Light => Visuals::light(),
        ThemeMode::Dark => Visuals::dark(),
    };

    visuals.panel_fill = p.panel_bg;
    visuals.window_fill = p.panel_bg;
    // High-contrast slider rail trough & text input background so rails stand out on cards
    let rail_bg = match mode {
        ThemeMode::Light => Color32::from_rgb(196, 208, 224),
        ThemeMode::Dark => Color32::from_rgb(56, 72, 99),
    };
    let input_bg = match mode {
        ThemeMode::Light => Color32::from_rgb(255, 255, 255),
        ThemeMode::Dark => Color32::from_rgb(14, 20, 33),
    };
    visuals.extreme_bg_color = input_bg;
    visuals.faint_bg_color = p.surface_bg;
    visuals.slider_trailing_fill = true;
    visuals.handle_shape = egui::style::HandleShape::Circle;
    visuals.window_rounding = Rounding::same(10.0_f32);
    visuals.menu_rounding = Rounding::same(8.0_f32);
    visuals.window_stroke = Stroke::new(1.0_f32, p.border_strong);
    visuals.selection.bg_fill = p.accent;
    visuals.selection.stroke = Stroke::new(1.2_f32, Color32::WHITE);

    visuals.widgets.noninteractive.bg_fill = p.panel_bg;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.noninteractive.rounding = Rounding::same(7.0_f32);

    // `bg_fill` paints slider rails & checkboxes; `weak_bg_fill` paints standard buttons
    visuals.widgets.inactive.bg_fill = rail_bg;
    visuals.widgets.inactive.weak_bg_fill = p.panel_bg;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.border_strong);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.2_f32, p.text_primary);
    visuals.widgets.inactive.rounding = Rounding::same(7.0_f32);

    visuals.widgets.hovered.bg_fill = p.surface_hover;
    visuals.widgets.hovered.weak_bg_fill = p.surface_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.2_f32, p.accent);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.2_f32, p.text_primary);
    visuals.widgets.hovered.rounding = Rounding::same(7.0_f32);

    visuals.widgets.active.bg_fill = p.accent_soft;
    visuals.widgets.active.weak_bg_fill = p.accent_soft;
    visuals.widgets.active.bg_stroke = Stroke::new(1.5_f32, p.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.2_f32, p.accent_text);
    visuals.widgets.active.rounding = Rounding::same(7.0_f32);

    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(7.0_f32, 6.0_f32);
    style.spacing.button_padding = egui::vec2(9.0_f32, 4.5_f32);
    style.spacing.interact_size = egui::vec2(32.0_f32, 18.0_f32);
    style.spacing.slider_width = 136.0_f32;
    style.spacing.slider_rail_height = 7.0_f32;
    style.spacing.combo_width = 132.0_f32;
    style.animation_time = 0.14_f32;

    #[cfg(target_os = "android")]
    {
        style.spacing.item_spacing = egui::vec2(8.0_f32, 7.0_f32);
        style.spacing.button_padding = egui::vec2(10.0_f32, 6.0_f32);
        style.spacing.interact_size = egui::vec2(38.0_f32, 26.0_f32);
        style.spacing.slider_rail_height = 9.0_f32;
        style.spacing.icon_width = 18.0_f32;
        style.spacing.icon_width_inner = 10.0_f32;
    }

    ctx.set_style(style);
}

/// Smooth hydraulic ramp: Blue -> Cyan -> Emerald -> Amber -> Red
pub fn ramp_color(t: f32) -> Color32 {
    let t = t.clamp(0.0_f32, 1.0_f32);
    let stops: [(f32, [u8; 3]); 5] = [
        (0.00, [37, 99, 235]),
        (0.25, [6, 182, 212]),
        (0.50, [16, 185, 129]),
        (0.75, [245, 158, 11]),
        (1.00, [239, 68, 68]),
    ];

    for w in stops.windows(2) {
        let (t0, c0) = w[0];
        let (t1, c1) = w[1];
        if t <= t1 {
            let f = if (t1 - t0).abs() < 1e-6 {
                0.0_f32
            } else {
                (t - t0) / (t1 - t0)
            };
            let lerp = |a: u8, b: u8| -> u8 {
                (a as f32 + (b as f32 - a as f32) * f).round().clamp(0.0, 255.0) as u8
            };
            return Color32::from_rgb(lerp(c0[0], c1[0]), lerp(c0[1], c1[1]), lerp(c0[2], c1[2]));
        }
    }
    Color32::from_rgb(239, 68, 68)
}

pub fn pressure_ramp_color(val: f64, min_v: f64, max_v: f64) -> Color32 {
    if val < 0.0 {
        return Color32::from_rgb(220, 38, 38);
    }
    let span = (max_v - min_v).max(1e-6);
    ramp_color(((val - min_v) / span) as f32)
}


/// Smooth deceleration curve (Emil Kowalski / crisp CAD motion).
pub fn ease_out_cubic(t: f32) -> f32 {
    let x = t.clamp(0.0_f32, 1.0_f32);
    let inv = 1.0_f32 - x;
    1.0_f32 - inv * inv * inv
}

/// Format a number with thousand separators (e.g. 5400.25 -> "5,400.25", 5400.0 -> "5,400").
pub fn fmt_num_sep(val: f64, decimals: usize) -> String {
    if !val.is_finite() {
        return "-".into();
    }
    let neg = val < 0.0_f64;
    let abs_v = val.abs();
    let formatted = format!("{:.*}", decimals, abs_v);
    let (int_part, frac_part) = match formatted.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (formatted.as_str(), None),
    };
    let mut grouped = String::with_capacity(int_part.len() + int_part.len() / 3 + 2);
    if neg {
        grouped.push('-');
    }
    let bytes = int_part.as_bytes();
    let len = bytes.len();
    for (idx, &b) in bytes.iter().enumerate() {
        if idx > 0 && (len - idx) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(b as char);
    }
    if let Some(f) = frac_part {
        grouped.push('.');
        grouped.push_str(f);
    }
    grouped
}
