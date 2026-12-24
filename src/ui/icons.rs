use egui::{pos2, vec2, Color32, Painter, Pos2, Rect, Rounding, Shape, Stroke};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolIcon {
    Select,
    MoveItem,
    PolygonSelect,
    Pan,
    Junction,
    Reservoir,
    Tank,
    Pipe,
    Pump,
    Valve,
    Customer,
    Text,
    Play,
    Pause,
    Fit,
    Sun,
    Moon,
    Search,
    Cube3D,
    Legend,
    MountainDem,
    Ruler,
    ChevronUp,
    ChevronDown,
    CloseX,
    Branch,
    Check,
    Warning,
    Trace,
    Calculator,
    Fullscreen,
    Undo,
    Redo,
    Table,
    ProfileChart,
    PanelRight,
}

pub fn draw_icon(painter: &Painter, rect: Rect, icon: ToolIcon, color: Color32) {
    let c = rect.center();
    let s = rect.width().min(rect.height()) * 0.5_f32;
    let stroke = Stroke::new(1.75_f32, color);

    match icon {
        ToolIcon::Select => {
            let pts = vec![
                pos2(c.x - s * 0.45_f32, c.y - s * 0.65_f32),
                pos2(c.x - s * 0.45_f32, c.y + s * 0.65_f32),
                pos2(c.x - s * 0.05_f32, c.y + s * 0.28_f32),
                pos2(c.x + s * 0.52_f32, c.y + s * 0.28_f32),
            ];
            painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        ToolIcon::PolygonSelect => {
            let pts = [
                pos2(c.x - s * 0.58_f32, c.y - s * 0.35_f32),
                pos2(c.x + s * 0.15_f32, c.y - s * 0.62_f32),
                pos2(c.x + s * 0.62_f32, c.y + s * 0.02_f32),
                pos2(c.x + s * 0.24_f32, c.y + s * 0.62_f32),
                pos2(c.x - s * 0.48_f32, c.y + s * 0.42_f32),
            ];
            for i in 0..pts.len() {
                painter.line_segment([pts[i], pts[(i + 1) % pts.len()]], stroke);
            }
            for pt in pts {
                painter.circle_filled(pt, s * 0.16_f32, color);
            }
        }
        ToolIcon::MoveItem => {
            // 4-way arrows for Move Item / Move Group
            let d = s * 0.64_f32;
            painter.line_segment([pos2(c.x - d, c.y), pos2(c.x + d, c.y)], stroke);
            painter.line_segment([pos2(c.x, c.y - d), pos2(c.x, c.y + d)], stroke);
            let a = s * 0.25_f32;
            painter.line_segment([pos2(c.x - d, c.y), pos2(c.x - d + a, c.y - a)], stroke);
            painter.line_segment([pos2(c.x - d, c.y), pos2(c.x - d + a, c.y + a)], stroke);
            painter.line_segment([pos2(c.x + d, c.y), pos2(c.x + d - a, c.y - a)], stroke);
            painter.line_segment([pos2(c.x + d, c.y), pos2(c.x + d - a, c.y + a)], stroke);
            painter.line_segment([pos2(c.x, c.y - d), pos2(c.x - a, c.y - d + a)], stroke);
            painter.line_segment([pos2(c.x, c.y - d), pos2(c.x + a, c.y - d + a)], stroke);
            painter.line_segment([pos2(c.x, c.y + d), pos2(c.x - a, c.y + d - a)], stroke);
            painter.line_segment([pos2(c.x, c.y + d), pos2(c.x + a, c.y + d - a)], stroke);
        }
        ToolIcon::Pan => {
            // Open Hand icon for Pan Canvas
            let palm = Rect::from_min_max(
                pos2(c.x - s * 0.36_f32, c.y - s * 0.04_f32),
                pos2(c.x + s * 0.40_f32, c.y + s * 0.58_f32),
            );
            painter.rect_stroke(palm, Rounding::same(3.0_f32), stroke);
            // 4 fingers rising from palm
            for (fx, fh) in [
                (-0.26_f32, -0.44_f32),
                (-0.04_f32, -0.60_f32),
                (0.18_f32, -0.54_f32),
                (0.36_f32, -0.36_f32),
            ] {
                painter.line_segment(
                    [pos2(c.x + s * fx, c.y - s * 0.04_f32), pos2(c.x + s * fx, c.y + s * fh)],
                    stroke,
                );
            }
            // Thumb on left
            painter.line_segment(
                [pos2(c.x - s * 0.36_f32, c.y + s * 0.34_f32), pos2(c.x - s * 0.62_f32, c.y + s * 0.08_f32)],
                stroke,
            );
        }
        ToolIcon::Junction => {
            painter.circle_stroke(c, s * 0.52_f32, stroke);
            painter.circle_filled(c, s * 0.22_f32, color);
        }
        ToolIcon::Reservoir => {
            let r = Rect::from_center_size(c + vec2(0.0_f32, s * 0.08_f32), vec2(s * 1.25_f32, s * 0.85_f32));
            painter.rect_stroke(r, Rounding::same(2.0_f32), stroke);
            let y1 = c.y - s * 0.02_f32;
            let y2 = c.y + s * 0.24_f32;
            painter.line_segment([pos2(r.left() + 2.5_f32, y1), pos2(r.right() - 2.5_f32, y1)], stroke);
            painter.line_segment([pos2(r.left() + 4.0_f32, y2), pos2(r.right() - 4.0_f32, y2)], stroke);
        }
        ToolIcon::Tank => {
            let top = Rect::from_center_size(c - vec2(0.0_f32, s * 0.22_f32), vec2(s * 1.15_f32, s * 0.65_f32));
            painter.rect_stroke(top, Rounding::same(2.5_f32), stroke);
            painter.line_segment(
                [pos2(top.left() + s * 0.22_f32, top.bottom()), pos2(c.x - s * 0.42_f32, c.y + s * 0.62_f32)],
                stroke,
            );
            painter.line_segment(
                [pos2(top.right() - s * 0.22_f32, top.bottom()), pos2(c.x + s * 0.42_f32, c.y + s * 0.62_f32)],
                stroke,
            );
            painter.line_segment(
                [pos2(c.x - s * 0.55_f32, c.y + s * 0.62_f32), pos2(c.x + s * 0.55_f32, c.y + s * 0.62_f32)],
                stroke,
            );
        }
        ToolIcon::Pipe => {
            let p1 = pos2(c.x - s * 0.58_f32, c.y + s * 0.45_f32);
            let p2 = pos2(c.x + s * 0.58_f32, c.y - s * 0.45_f32);
            painter.line_segment([p1, p2], Stroke::new(2.2_f32, color));
            painter.circle_filled(p1, s * 0.22_f32, color);
            painter.circle_filled(p2, s * 0.22_f32, color);
        }
        ToolIcon::Pump => {
            painter.circle_stroke(c, s * 0.56_f32, stroke);
            let tri = vec![
                pos2(c.x - s * 0.20_f32, c.y - s * 0.30_f32),
                pos2(c.x - s * 0.20_f32, c.y + s * 0.30_f32),
                pos2(c.x + s * 0.34_f32, c.y),
            ];
            painter.add(Shape::convex_polygon(tri, color, Stroke::NONE));
        }
        ToolIcon::Valve => {
            let left = vec![
                pos2(c.x - s * 0.60_f32, c.y - s * 0.42_f32),
                pos2(c.x - s * 0.60_f32, c.y + s * 0.42_f32),
                c,
            ];
            let right = vec![
                pos2(c.x + s * 0.60_f32, c.y - s * 0.42_f32),
                pos2(c.x + s * 0.60_f32, c.y + s * 0.42_f32),
                c,
            ];
            painter.add(Shape::convex_polygon(left, color, Stroke::NONE));
            painter.add(Shape::convex_polygon(right, color, Stroke::NONE));
            painter.line_segment([c, pos2(c.x, c.y - s * 0.62_f32)], stroke);
            painter.line_segment(
                [pos2(c.x - s * 0.32_f32, c.y - s * 0.62_f32), pos2(c.x + s * 0.32_f32, c.y - s * 0.62_f32)],
                stroke,
            );
        }
        ToolIcon::Customer => {
            let roof = vec![
                pos2(c.x, c.y - s * 0.62_f32),
                pos2(c.x - s * 0.62_f32, c.y - s * 0.05_f32),
                pos2(c.x + s * 0.62_f32, c.y - s * 0.05_f32),
            ];
            painter.add(Shape::convex_polygon(roof, color, Stroke::NONE));
            let body = Rect::from_min_max(
                pos2(c.x - s * 0.44_f32, c.y - s * 0.08_f32),
                pos2(c.x + s * 0.44_f32, c.y + s * 0.56_f32),
            );
            painter.rect_stroke(body, Rounding::same(1.5_f32), stroke);
        }
        ToolIcon::Text => {
            let heavy = Stroke::new(2.1_f32, color);
            let y_top = c.y - s * 0.52_f32;
            let y_bot = c.y + s * 0.56_f32;
            painter.line_segment([pos2(c.x - s * 0.52_f32, y_top), pos2(c.x + s * 0.52_f32, y_top)], heavy);
            painter.line_segment([pos2(c.x, y_top), pos2(c.x, y_bot)], heavy);
            painter.line_segment([pos2(c.x - s * 0.24_f32, y_bot), pos2(c.x + s * 0.24_f32, y_bot)], stroke);
        }
        ToolIcon::Play => {
            let tri = vec![
                pos2(c.x - s * 0.34_f32, c.y - s * 0.52_f32),
                pos2(c.x - s * 0.34_f32, c.y + s * 0.52_f32),
                pos2(c.x + s * 0.52_f32, c.y),
            ];
            painter.add(Shape::convex_polygon(tri, color, Stroke::NONE));
        }
        ToolIcon::Pause => {
            let r1 = Rect::from_center_size(pos2(c.x - s * 0.26_f32, c.y), vec2(s * 0.28_f32, s * 0.92_f32));
            let r2 = Rect::from_center_size(pos2(c.x + s * 0.26_f32, c.y), vec2(s * 0.28_f32, s * 0.92_f32));
            painter.rect_filled(r1, Rounding::same(1.5_f32), color);
            painter.rect_filled(r2, Rounding::same(1.5_f32), color);
        }
        ToolIcon::Fit => {
            let d = s * 0.58_f32;
            let k = s * 0.28_f32;
            let corners = [
                (pos2(c.x - d, c.y - d), vec2(k, 0.0_f32), vec2(0.0_f32, k)),
                (pos2(c.x + d, c.y - d), vec2(-k, 0.0_f32), vec2(0.0_f32, k)),
                (pos2(c.x - d, c.y + d), vec2(k, 0.0_f32), vec2(0.0_f32, -k)),
                (pos2(c.x + d, c.y + d), vec2(-k, 0.0_f32), vec2(0.0_f32, -k)),
            ];
            for (pt, dx, dy) in corners {
                painter.line_segment([pt, pt + dx], stroke);
                painter.line_segment([pt, pt + dy], stroke);
            }
        }
        ToolIcon::Sun => {
            painter.circle_stroke(c, s * 0.34_f32, stroke);
            for i in 0..8 {
                let ang = (i as f32) * std::f32::consts::FRAC_PI_4;
                let dir = vec2(ang.cos(), ang.sin());
                painter.line_segment([c + dir * (s * 0.52_f32), c + dir * (s * 0.72_f32)], stroke);
            }
        }
        ToolIcon::Moon => {
            painter.circle_stroke(c, s * 0.48_f32, stroke);
            painter.circle_filled(pos2(c.x + s * 0.24_f32, c.y - s * 0.16_f32), s * 0.24_f32, color);
        }
        ToolIcon::Search => {
            let cc = c - vec2(s * 0.14_f32, s * 0.14_f32);
            painter.circle_stroke(cc, s * 0.44_f32, stroke);
            painter.line_segment(
                [cc + vec2(s * 0.32_f32, s * 0.32_f32), c + vec2(s * 0.58_f32, s * 0.58_f32)],
                Stroke::new(2.0_f32, color),
            );
        }
        ToolIcon::Cube3D => {
            let top = pos2(c.x, c.y - s * 0.65_f32);
            let right = pos2(c.x + s * 0.60_f32, c.y - s * 0.30_f32);
            let left = pos2(c.x - s * 0.60_f32, c.y - s * 0.30_f32);
            let mid = pos2(c.x, c.y + s * 0.04_f32);
            let bot = pos2(c.x, c.y + s * 0.66_f32);
            let b_right = pos2(c.x + s * 0.60_f32, c.y + s * 0.32_f32);
            let b_left = pos2(c.x - s * 0.60_f32, c.y + s * 0.32_f32);
            for (a, b) in [
                (top, right), (right, mid), (mid, left), (left, top),
                (left, b_left), (b_left, bot), (bot, b_right), (b_right, right),
                (mid, bot),
            ] {
                painter.line_segment([a, b], stroke);
            }
        }
        ToolIcon::Legend => {
            // 3 color swatches + horizontal label bars
            let y_offs = [-0.42_f32, 0.0_f32, 0.42_f32];
            for yo in y_offs {
                let y = c.y + s * yo;
                painter.circle_filled(pos2(c.x - s * 0.44_f32, y), s * 0.16_f32, color);
                painter.line_segment([pos2(c.x - s * 0.14_f32, y), pos2(c.x + s * 0.58_f32, y)], stroke);
            }
        }
        ToolIcon::MountainDem => {
            let b_l = pos2(c.x - s * 0.68_f32, c.y + s * 0.52_f32);
            let p1 = pos2(c.x - s * 0.16_f32, c.y - s * 0.52_f32);
            let dip = pos2(c.x + s * 0.12_f32, c.y + s * 0.05_f32);
            let p2 = pos2(c.x + s * 0.34_f32, c.y - s * 0.24_f32);
            let b_r = pos2(c.x + s * 0.68_f32, c.y + s * 0.52_f32);
            painter.line_segment([b_l, p1], stroke);
            painter.line_segment([p1, dip], stroke);
            painter.line_segment([dip, p2], stroke);
            painter.line_segment([p2, b_r], stroke);
            painter.line_segment([b_l, b_r], stroke);
        }
        ToolIcon::Ruler => {
            let p1 = pos2(c.x - s * 0.60_f32, c.y + s * 0.45_f32);
            let p2 = pos2(c.x + s * 0.60_f32, c.y - s * 0.45_f32);
            painter.line_segment([p1, p2], Stroke::new(2.0_f32, color));
            painter.line_segment([p1 - vec2(0.0_f32, 4.0_f32), p1 + vec2(0.0_f32, 4.0_f32)], stroke);
            painter.line_segment([p2 - vec2(0.0_f32, 4.0_f32), p2 + vec2(0.0_f32, 4.0_f32)], stroke);
        }
        ToolIcon::ChevronUp => {
            painter.line_segment([pos2(c.x - s * 0.45_f32, c.y + s * 0.20_f32), pos2(c.x, c.y - s * 0.30_f32)], stroke);
            painter.line_segment([pos2(c.x, c.y - s * 0.30_f32), pos2(c.x + s * 0.45_f32, c.y + s * 0.20_f32)], stroke);
        }
        ToolIcon::ChevronDown => {
            painter.line_segment([pos2(c.x - s * 0.45_f32, c.y - s * 0.20_f32), pos2(c.x, c.y + s * 0.30_f32)], stroke);
            painter.line_segment([pos2(c.x, c.y + s * 0.30_f32), pos2(c.x + s * 0.45_f32, c.y - s * 0.20_f32)], stroke);
        }
        ToolIcon::CloseX => {
            let d = s * 0.45_f32;
            painter.line_segment([pos2(c.x - d, c.y - d), pos2(c.x + d, c.y + d)], stroke);
            painter.line_segment([pos2(c.x + d, c.y - d), pos2(c.x - d, c.y + d)], stroke);
        }
        ToolIcon::Branch => {
            let top_l = pos2(c.x - s * 0.32_f32, c.y - s * 0.50_f32);
            let bot_l = pos2(c.x - s * 0.32_f32, c.y + s * 0.50_f32);
            let top_r = pos2(c.x + s * 0.36_f32, c.y - s * 0.16_f32);
            painter.line_segment([top_l, bot_l], stroke);
            painter.line_segment([pos2(c.x - s * 0.32_f32, c.y + s * 0.12_f32), top_r], stroke);
            painter.circle_filled(top_l, s * 0.18_f32, color);
            painter.circle_filled(bot_l, s * 0.18_f32, color);
            painter.circle_filled(top_r, s * 0.18_f32, color);
        }
        ToolIcon::Check => {
            painter.line_segment([pos2(c.x - s * 0.52_f32, c.y + s * 0.04_f32), pos2(c.x - s * 0.12_f32, c.y + s * 0.44_f32)], Stroke::new(2.2_f32, color));
            painter.line_segment([pos2(c.x - s * 0.12_f32, c.y + s * 0.44_f32), pos2(c.x + s * 0.56_f32, c.y - s * 0.42_f32)], Stroke::new(2.2_f32, color));
        }
        ToolIcon::Warning => {
            let pts = [
                pos2(c.x, c.y - s * 0.60_f32),
                pos2(c.x + s * 0.62_f32, c.y + s * 0.52_f32),
                pos2(c.x - s * 0.62_f32, c.y + s * 0.52_f32),
            ];
            for i in 0..3 {
                painter.line_segment([pts[i], pts[(i + 1) % 3]], stroke);
            }
            painter.line_segment([pos2(c.x, c.y - s * 0.16_f32), pos2(c.x, c.y + s * 0.18_f32)], stroke);
            painter.circle_filled(pos2(c.x, c.y + s * 0.36_f32), s * 0.09_f32, color);
        }
        ToolIcon::Trace => {
            // Vertical pipe with flanges + parallel bidirectional up/down flow arrows on left & right
            let pw = s * 0.22_f32;
            let ph = s * 0.68_f32;
            let pipe_r = Rect::from_min_max(pos2(c.x - pw, c.y - ph), pos2(c.x + pw, c.y + ph));
            painter.rect_stroke(pipe_r, Rounding::same(1.5_f32), Stroke::new(1.7_f32, color));
            // Top & bottom pipe flanges
            painter.line_segment([pos2(c.x - pw * 1.45_f32, c.y - ph), pos2(c.x + pw * 1.45_f32, c.y - ph)], Stroke::new(1.8_f32, color));
            painter.line_segment([pos2(c.x - pw * 1.45_f32, c.y + ph), pos2(c.x + pw * 1.45_f32, c.y + ph)], Stroke::new(1.8_f32, color));
            // Left parallel UP arrow (upstream trace)
            let lx = c.x - s * 0.62_f32;
            let ay0 = c.y + s * 0.50_f32;
            let ay1 = c.y - s * 0.50_f32;
            let ah = s * 0.22_f32;
            painter.line_segment([pos2(lx, ay0), pos2(lx, ay1)], Stroke::new(1.6_f32, color));
            painter.line_segment([pos2(lx, ay1), pos2(lx - ah, ay1 + ah)], Stroke::new(1.6_f32, color));
            painter.line_segment([pos2(lx, ay1), pos2(lx + ah, ay1 + ah)], Stroke::new(1.6_f32, color));
            // Right parallel DOWN arrow (downstream trace)
            let rx = c.x + s * 0.62_f32;
            painter.line_segment([pos2(rx, ay1), pos2(rx, ay0)], Stroke::new(1.6_f32, color));
            painter.line_segment([pos2(rx, ay0), pos2(rx - ah, ay0 - ah)], Stroke::new(1.6_f32, color));
            painter.line_segment([pos2(rx, ay0), pos2(rx + ah, ay0 - ah)], Stroke::new(1.6_f32, color));
        }
        ToolIcon::Calculator => {
            let r = Rect::from_center_size(c, vec2(s * 1.18_f32, s * 1.38_f32));
            painter.rect_stroke(r, Rounding::same(2.5_f32), stroke);
            let scr = Rect::from_min_max(
                pos2(r.left() + s * 0.18_f32, r.top() + s * 0.18_f32),
                pos2(r.right() - s * 0.18_f32, r.top() + s * 0.52_f32),
            );
            painter.rect_stroke(scr, Rounding::same(1.0_f32), Stroke::new(1.3_f32, color));
            for ry in 0..2 {
                for rx in 0..3 {
                    let px = r.left() + s * (0.28_f32 + rx as f32 * 0.31_f32);
                    let py = r.top() + s * (0.78_f32 + ry as f32 * 0.32_f32);
                    painter.circle_filled(pos2(px, py), s * 0.09_f32, color);
                }
            }
        }
        ToolIcon::Fullscreen => {
            let d = s * 0.58_f32;
            let k = s * 0.28_f32;
            // 4 corner brackets
            painter.line_segment([pos2(c.x - d, c.y - d + k), pos2(c.x - d, c.y - d)], stroke);
            painter.line_segment([pos2(c.x - d, c.y - d), pos2(c.x - d + k, c.y - d)], stroke);
            painter.line_segment([pos2(c.x + d - k, c.y - d), pos2(c.x + d, c.y - d)], stroke);
            painter.line_segment([pos2(c.x + d, c.y - d), pos2(c.x + d, c.y - d + k)], stroke);
            painter.line_segment([pos2(c.x - d, c.y + d - k), pos2(c.x - d, c.y + d)], stroke);
            painter.line_segment([pos2(c.x - d, c.y + d), pos2(c.x - d + k, c.y + d)], stroke);
            painter.line_segment([pos2(c.x + d - k, c.y + d), pos2(c.x + d, c.y + d)], stroke);
            painter.line_segment([pos2(c.x + d, c.y + d), pos2(c.x + d, c.y + d - k)], stroke);
        }
        ToolIcon::Undo => {
            // Crisp curved undo arrow pointing left
            let tip = pos2(c.x - s * 0.62_f32, c.y - s * 0.20_f32);
            let ah = s * 0.28_f32;
            painter.line_segment([tip, pos2(tip.x + ah, tip.y - ah)], stroke);
            painter.line_segment([tip, pos2(tip.x + ah, tip.y + ah)], stroke);
            let pts = vec![
                tip,
                pos2(c.x + s * 0.18_f32, c.y - s * 0.20_f32),
                pos2(c.x + s * 0.52_f32, c.y - s * 0.04_f32),
                pos2(c.x + s * 0.58_f32, c.y + s * 0.26_f32),
                pos2(c.x + s * 0.36_f32, c.y + s * 0.50_f32),
                pos2(c.x - s * 0.08_f32, c.y + s * 0.50_f32),
            ];
            painter.add(Shape::line(pts, stroke));
        }
        ToolIcon::Redo => {
            // Crisp curved redo arrow pointing right
            let tip = pos2(c.x + s * 0.62_f32, c.y - s * 0.20_f32);
            let ah = s * 0.28_f32;
            painter.line_segment([tip, pos2(tip.x - ah, tip.y - ah)], stroke);
            painter.line_segment([tip, pos2(tip.x - ah, tip.y + ah)], stroke);
            let pts = vec![
                tip,
                pos2(c.x - s * 0.18_f32, c.y - s * 0.20_f32),
                pos2(c.x - s * 0.52_f32, c.y - s * 0.04_f32),
                pos2(c.x - s * 0.58_f32, c.y + s * 0.26_f32),
                pos2(c.x - s * 0.36_f32, c.y + s * 0.50_f32),
                pos2(c.x + s * 0.08_f32, c.y + s * 0.50_f32),
            ];
            painter.add(Shape::line(pts, stroke));
        }
        ToolIcon::Table => {
            let r = Rect::from_center_size(c, vec2(s * 1.32_f32, s * 1.12_f32));
            painter.rect_stroke(r, Rounding::same(2.0_f32), stroke);
            let y1 = r.top() + r.height() * 0.34_f32;
            let y2 = r.top() + r.height() * 0.68_f32;
            let x1 = r.left() + r.width() * 0.36_f32;
            let x2 = r.left() + r.width() * 0.68_f32;
            painter.line_segment([pos2(r.left(), y1), pos2(r.right(), y1)], stroke);
            painter.line_segment([pos2(r.left(), y2), pos2(r.right(), y2)], Stroke::new(1.3_f32, color));
            painter.line_segment([pos2(x1, y1), pos2(x1, r.bottom())], Stroke::new(1.3_f32, color));
            painter.line_segment([pos2(x2, y1), pos2(x2, r.bottom())], Stroke::new(1.3_f32, color));
        }
        ToolIcon::ProfileChart => {
            // Hydraulic EGL/HGL line graph icon with L-axes + two trend curves
            let x0 = c.x - s * 0.60_f32;
            let x1 = c.x + s * 0.64_f32;
            let y0 = c.y - s * 0.56_f32;
            let y1 = c.y + s * 0.54_f32;
            painter.line_segment([pos2(x0, y0), pos2(x0, y1)], stroke);
            painter.line_segment([pos2(x0, y1), pos2(x1, y1)], stroke);
            // Upper HGL line
            let upper = vec![
                pos2(x0 + s * 0.14_f32, c.y - s * 0.36_f32),
                pos2(c.x - s * 0.04_f32, c.y - s * 0.14_f32),
                pos2(c.x + s * 0.28_f32, c.y - s * 0.22_f32),
                pos2(x1 - s * 0.04_f32, c.y + s * 0.04_f32),
            ];
            painter.add(Shape::line(upper, Stroke::new(1.8_f32, color)));
            // Lower terrain elevation line
            let lower = vec![
                pos2(x0 + s * 0.14_f32, c.y + s * 0.30_f32),
                pos2(c.x, c.y + s * 0.12_f32),
                pos2(x1 - s * 0.04_f32, c.y + s * 0.36_f32),
            ];
            painter.add(Shape::line(lower, Stroke::new(1.3_f32, Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 175))));
        }
        ToolIcon::PanelRight => {
            let r = Rect::from_center_size(c, vec2(s * 1.32_f32, s * 1.08_f32));
            painter.rect_stroke(r, Rounding::same(2.0_f32), stroke);
            let split_x = r.right() - r.width() * 0.36_f32;
            painter.line_segment([pos2(split_x, r.top()), pos2(split_x, r.bottom())], stroke);
            // Subtle inner sidebar lines
            let bar_r = Rect::from_min_max(pos2(split_x + 1.5_f32, r.top() + 2.0_f32), pos2(r.right() - 2.0_f32, r.bottom() - 2.0_f32));
            painter.rect_filled(bar_r, Rounding::same(1.0_f32), Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 75));
        }
    }
}

pub const APP_ICON_PNG: &[u8] = include_bytes!("../../icon.png");

/// Decode embedded `icon.png` into `egui::IconData` for native OS window & taskbar icons.
pub fn load_window_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(APP_ICON_PNG).ok()?.into_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

/// Render the embedded `icon.png` brand logo inside any `egui::Ui` (cached once per `Context`).
pub fn draw_app_logo(ui: &mut egui::Ui, size: f32) {
    let id = egui::Id::new("waterust_embedded_app_logo_tex");
    let mut tex: Option<egui::TextureHandle> = ui.ctx().data(|d| d.get_temp::<egui::TextureHandle>(id));
    if tex.is_none() {
        if let Ok(img) = image::load_from_memory(APP_ICON_PNG) {
            let rgba = img.into_rgba8();
            let (w, h) = rgba.dimensions();
            let color_img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba.as_raw());
            let handle = ui.ctx().load_texture("waterust_app_logo", color_img, egui::TextureOptions::LINEAR);
            ui.ctx().data_mut(|d| d.insert_temp(id, handle.clone()));
            tex = Some(handle);
        }
    }
    if let Some(handle) = tex {
        ui.add(egui::Image::new(&handle).fit_to_exact_size(vec2(size, size)));
    } else {
        let (r, _) = ui.allocate_exact_size(vec2(size, size), egui::Sense::hover());
        draw_brand_emblem(ui.painter(), r.center(), size * 0.46_f32, Color32::from_rgb(37, 99, 235));
    }
}

pub fn draw_brand_emblem(painter: &Painter, center: Pos2, radius: f32, accent: Color32) {
    painter.circle_filled(center, radius, accent);
    let white = Color32::WHITE;
    let p1 = pos2(center.x - radius * 0.42_f32, center.y + radius * 0.22_f32);
    let p2 = pos2(center.x, center.y - radius * 0.36_f32);
    let p3 = pos2(center.x + radius * 0.42_f32, center.y + radius * 0.22_f32);
    let st = Stroke::new(1.8_f32, white);
    painter.line_segment([p1, p2], st);
    painter.line_segment([p2, p3], st);
    painter.line_segment([p1, p3], st);
    painter.circle_filled(p1, 2.2_f32, white);
    painter.circle_filled(p2, 2.2_f32, white);
    painter.circle_filled(p3, 2.2_f32, white);
}
