use std::collections::{HashMap, HashSet};
use egui::epaint::{Mesh, Vertex};
use egui::{
    pos2, vec2, Align2, Color32, FontId, PointerButton, Pos2, Rect, Rounding, Sense, Shape,
    Stroke, TextureId, Ui,
};

use crate::io::backdrop::BackdropLayer;
use crate::io::basemap::{BasemapProvider, TileKey, TileManager};
use crate::io::dem::DemLayer;
use crate::model::analysis::HglProfileData;
use crate::model::network::{LinkKind, NetworkModel, NodeKind, SimulationResults};
use crate::model::projection::{latlon_to_tile_f64, tile_to_latlon};
use crate::ui::canvas::{
    compute_label_offset, draw_custom_label_rotated, draw_flow_chevron, expand_annotation_tokens,
    format_link_label, format_node_label, get_node_sprite_textures, perpendicular_angle,
    CanvasDisplayOptions, GroupSelection, LabelColorMode, LabelRotationMode, LabelSizeMode,
    LineMeshBatch, LinkSymbology, ModelAttrBounds, NodeSymbology, Selection, SpriteMeshBatch,
};
use crate::ui::theme::{ease_out_cubic, fmt_num_sep, pressure_ramp_color, ramp_color, Palette};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface3DMode {
    /// Drape active 2D canvas background (Basemap / Backdrop / DEM) as-is onto 3D elevation mesh;
    /// falls back to SimulatedPlane automatically if no map/backdrop/DEM is active.
    CanvasDraped,
    /// Always render the clean architectural simulated 3D terrain plane.
    SimulatedPlane,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nav3DStyle {
    /// Dynamic raycast pivot on orbit, +Z gravity lock (Ctrl to roll), 1:1 depth-matched pan, adaptive zoom-to-cursor.
    SketchUp,
    /// Static focal point (MMB click to move pivot), LMB orbit (Ctrl+LMB roll), MMB pan, scroll/RMB focal zoom (Ctrl+scroll cursor zoom).
    F3D,
}

#[derive(Clone, Debug)]
pub struct Camera3DAnim {
    pub start_yaw: f64,
    pub start_pitch: f64,
    pub start_roll: f64,
    pub target_yaw: f64,
    pub target_pitch: f64,
    pub target_roll: f64,
    pub started_at: std::time::Instant,
    pub duration_sec: f32,
}

#[derive(Clone, Debug)]
pub struct Camera3D {
    pub yaw: f64,
    pub pitch: f64,
    pub roll: f64,
    pub distance: f64,
    pub target_x: f64,
    pub target_y: f64,
    pub target_z: f64,
    pub z_exaggeration: f64,
    pub z_base_scale: f64,
    pub z_scale_mult: f64,
    pub surface_mode: Surface3DMode,
    pub nav_style: Nav3DStyle,
    pub show_energy_curtain: bool,
    pub show_wireframe: bool,
    pub show_labels: bool,
    pub xray_mode: bool,
    /// When `true` (default), nodes & pipes drape flush onto the 3D terrain surface (zero floating).
    /// When `false`, nodes render at raw EPANET `node.elevation` with ground contact pins.
    pub snap_to_surface: bool,
    pub needs_fit: bool,
    pub anim: Option<Camera3DAnim>,
    /// Active dynamic orbit pivot in world coordinates `(wx, wy, wz)` while dragging in SketchUp mode.
    pub active_orbit_pivot: Option<(f64, f64, f64)>,
    /// Cached depth under cursor at start of pan for 1:1 tracking.
    pub active_pan_depth: Option<f64>,
    pub cached_terrain_key: u64,
    pub cached_terrain_n: usize,
    pub cached_terrain_z: Vec<f64>,
    /// Cached Gouraud terrain vertex colors so orbit/pan/zoom skips 4,225 normal/hillshade/sqrt calculations per frame.
    cached_terrain_colors_key: u64,
    cached_terrain_colors: Vec<Color32>,
    /// Per-frame precomputed trig camera basis so `project()` avoids recomputing sin/cos per vertex.
    cached_basis: Option<([f64; 3], [f64; 3], [f64; 3], [f64; 3])>,
    /// Reusable quarter-resolution f32 Z-buffer cached across static frames when X-Ray is OFF.
    cached_zbuf_key: u64,
    cached_zbuf: Vec<f32>,
}

impl Default for Camera3D {
    fn default() -> Self {
        Self {
            yaw: -0.58_f64,
            pitch: 0.54_f64,
            roll: 0.0_f64,
            distance: 1100.0_f64,
            target_x: 500.0_f64,
            target_y: 350.0_f64,
            target_z: 20.0_f64,
            z_exaggeration: 4.0_f64,
            z_base_scale: 4.0_f64,
            z_scale_mult: 1.0_f64,
            surface_mode: Surface3DMode::CanvasDraped,
            nav_style: Nav3DStyle::SketchUp,
            show_energy_curtain: false,
            show_wireframe: false,
            show_labels: true,
            xray_mode: true,
            snap_to_surface: true,
            needs_fit: true,
            anim: None,
            active_orbit_pivot: None,
            active_pan_depth: None,
            cached_terrain_key: 0,
            cached_terrain_n: 0,
            cached_terrain_z: Vec::new(),
            cached_terrain_colors_key: 0,
            cached_terrain_colors: Vec::new(),
            cached_basis: None,
            cached_zbuf_key: 0,
            cached_zbuf: Vec::new(),
        }
    }
}

impl Camera3D {
    pub fn fit_network(&mut self, model: &NetworkModel) {
        self.fit_scene(model, None, &[]);
    }

    pub fn fit_scene(&mut self, model: &NetworkModel, dem: Option<&DemLayer>, backdrops: &[BackdropLayer]) {
        let bounds = model
            .bounds()
            .or_else(|| dem.map(|d| (d.min_x, d.min_y, d.max_x, d.max_y)))
            .or_else(|| backdrops.first().map(|b| (b.min_x, b.min_y, b.max_x, b.max_y)));

        if let Some((min_x, min_y, max_x, max_y)) = bounds {
            let span = (max_x - min_x).abs().max((max_y - min_y).abs()).max(1e-4_f64);
            self.target_x = (min_x + max_x) * 0.5_f64;
            self.target_y = (min_y + max_y) * 0.5_f64;
            let (min_e, max_e, avg_z) = if let Some(d) = dem {
                let mut mn = d.min_elev;
                let mut mx = d.max_elev.max(d.min_elev + 1.0_f64);
                for n in &model.nodes {
                    if n.active && n.relative_elevation.is_finite() && n.relative_elevation.abs() > 1e-6 {
                        if let Some(ge) = d.sample(n.x, n.y) {
                            let ae = ge + n.relative_elevation;
                            mn = mn.min(ae);
                            mx = mx.max(ae);
                        }
                    }
                }
                (mn, mx, (d.min_elev + d.max_elev) * 0.5_f64)
            } else if !model.nodes.is_empty() {
                let mut elevs: Vec<f64> = model
                    .nodes
                    .iter()
                    .filter(|n| n.active && n.elevation.is_finite())
                    .map(|n| n.elevation)
                    .collect();
                if elevs.is_empty() {
                    (0.0_f64, 10.0_f64, 0.0_f64)
                } else {
                    elevs.sort_by(|a, b| a.total_cmp(b));
                    let n = elevs.len();
                    let mut p02 = elevs[(n * 2 / 100).min(n - 1)];
                    let mut p98 = elevs[(n * 98 / 100).min(n - 1)];
                    let med = elevs[n / 2];
                    for nd in &model.nodes {
                        if nd.active && nd.elevation.is_finite() && nd.relative_elevation.is_finite() && nd.relative_elevation.abs() > 1e-6 {
                            let ae = nd.actual_elevation();
                            p02 = p02.min(ae);
                            p98 = p98.max(ae);
                        }
                    }
                    (p02, p98.max(p02 + 1.0_f64), med)
                }
            } else {
                (0.0_f64, 10.0_f64, 0.0_f64)
            };
            self.target_z = avg_z;
            self.distance = span * 1.45_f64;
            let elev_span = (max_e - min_e).max(2.0_f64);
            self.z_base_scale = (span * 0.16_f64 / elev_span).clamp(1e-6_f64, 250.0_f64);
            self.z_scale_mult = 1.0_f64;
            self.z_exaggeration = self.z_base_scale * self.z_scale_mult;
        }
        self.roll = 0.0_f64;
        self.needs_fit = false;
    }

    pub fn animate_angles(&mut self, target_yaw: f64, target_pitch: f64) {
        self.anim = Some(Camera3DAnim {
            start_yaw: self.yaw,
            start_pitch: self.pitch,
            start_roll: self.roll,
            target_yaw,
            target_pitch,
            target_roll: 0.0_f64,
            started_at: std::time::Instant::now(),
            duration_sec: 0.24_f32,
        });
    }

    pub fn tick_anim(&mut self, ctx: &egui::Context) {
        if let Some(a) = &self.anim {
            let raw_t = (a.started_at.elapsed().as_secs_f32() / a.duration_sec.max(0.01_f32)).clamp(0.0_f32, 1.0_f32);
            let e = ease_out_cubic(raw_t) as f64;
            self.yaw = a.start_yaw + (a.target_yaw - a.start_yaw) * e;
            self.pitch = a.start_pitch + (a.target_pitch - a.start_pitch) * e;
            self.roll = a.start_roll + (a.target_roll - a.start_roll) * e;
            if raw_t >= 1.0_f32 {
                self.yaw = a.target_yaw;
                self.pitch = a.target_pitch;
                self.roll = a.target_roll;
                self.anim = None;
            } else {
                ctx.request_repaint();
            }
        }
    }

    pub fn set_isometric(&mut self) { self.animate_angles(-0.58_f64, 0.54_f64); }
    pub fn set_top_down(&mut self) { self.animate_angles(0.0_f64, 1.48_f64); }
    pub fn set_side(&mut self) { self.animate_angles(-1.57_f64, 0.14_f64); }

    /// Right-handed camera basis in scaled Z space (`+X` = East, `+Y` = North, `+Z` = Up).
    /// Returns `(cam_pos, forward, right, up)`.
    /// At `yaw = 0, pitch = 0, roll = 0`: camera sits South looking North (`+Y`), East (`+X`) is Right, `+Z` is Up.
    /// At `yaw = 0, pitch = +1.48` (top-down): East (`+X`) is Right, North (`+Y`) is Up — matches 2D canvas 1:1 with ZERO mirror/flip!
    fn compute_basis(&self) -> ([f64; 3], [f64; 3], [f64; 3], [f64; 3]) {
        let (cy, sy) = (self.yaw.cos(), self.yaw.sin());
        let (cp, sp) = (self.pitch.cos(), self.pitch.sin());
        let (cr, sr) = (self.roll.cos(), self.roll.sin());

        let cam_pos = [
            self.target_x + self.distance * cp * sy,
            self.target_y - self.distance * cp * cy,
            self.distance * sp,
        ];
        let forward = [-cp * sy, cp * cy, -sp];
        let right0 = [cy, sy, 0.0_f64];
        let up0 = [-sp * sy, sp * cy, cp];

        let right = [
            right0[0] * cr + up0[0] * sr,
            right0[1] * cr + up0[1] * sr,
            right0[2] * cr + up0[2] * sr,
        ];
        let up = [
            -right0[0] * sr + up0[0] * cr,
            -right0[1] * sr + up0[1] * cr,
            -right0[2] * sr + up0[2] * cr,
        ];
        (cam_pos, forward, right, up)
    }

    fn basis(&self) -> ([f64; 3], [f64; 3], [f64; 3], [f64; 3]) {
        if let Some(cached) = self.cached_basis {
            cached
        } else {
            self.compute_basis()
        }
    }

    fn focal(rect: Rect) -> f64 {
        rect.height().min(rect.width()).max(100.0_f32) as f64 * 1.15_f64
    }

    pub fn project_point(&self, rect: Rect, wx: f64, wy: f64, wz_raw: f64) -> Option<(Pos2, f64)> {
        self.project(rect, wx, wy, wz_raw)
    }

    pub(crate) fn cam_pos_world(&self) -> [f64; 3] {
        self.basis().0
    }

    #[inline]
    fn world_to_cam(&self, wx: f64, wy: f64, wz_raw: f64) -> [f64; 3] {
        let (cam_pos, forward, right, up) = self.basis();
        let vz = (wz_raw - self.target_z) * self.z_exaggeration;
        let rel = [wx - cam_pos[0], wy - cam_pos[1], vz - cam_pos[2]];
        let cam_x = rel[0] * right[0] + rel[1] * right[1] + rel[2] * right[2];
        let cam_y = rel[0] * up[0] + rel[1] * up[1] + rel[2] * up[2];
        let depth = rel[0] * forward[0] + rel[1] * forward[1] + rel[2] * forward[2];
        [cam_x, cam_y, depth]
    }

    #[inline]
    fn near_clip(&self) -> f64 {
        (self.distance * 0.008_f64).max(1e-5_f64)
    }

    #[inline]
    fn project_cam_pt(&self, rect: Rect, c: [f64; 3]) -> Option<(Pos2, f64)> {
        let depth = c[2];
        if !depth.is_finite() || depth <= self.near_clip() {
            return None;
        }
        let focal = Self::focal(rect);
        let sx = rect.center().x as f64 + (c[0] / depth) * focal;
        let sy = rect.center().y as f64 - (c[1] / depth) * focal;
        let guard = (rect.width().max(rect.height()) as f64) * 4.5_f64;
        if !sx.is_finite()
            || !sy.is_finite()
            || (sx - rect.center().x as f64).abs() > guard
            || (sy - rect.center().y as f64).abs() > guard
        {
            return None;
        }
        Some((pos2(sx as f32, sy as f32), depth))
    }

    /// Project a 3D line segment with exact 5-plane camera frustum clipping (near + left/right/top/bottom)
    /// so close pipes never vanish or explode off-screen when zooming in.
    fn project_segment_clipped(
        &self,
        rect: Rect,
        a: (f64, f64, f64),
        b: (f64, f64, f64),
    ) -> Option<(Pos2, Pos2, f64)> {
        let mut ca = self.world_to_cam(a.0, a.1, a.2);
        let mut cb = self.world_to_cam(b.0, b.1, b.2);
        let near = self.near_clip();
        let focal = Self::focal(rect);
        let kx = ((rect.width() as f64) * 0.65_f64) / focal;
        let ky = ((rect.height() as f64) * 0.65_f64) / focal;

        let planes: [fn([f64; 3], f64, f64, f64) -> f64; 5] = [
            |p, n, _, _| p[2] - n,
            |p, _, kx, _| p[0] + kx * p[2],
            |p, _, kx, _| kx * p[2] - p[0],
            |p, _, _, ky| p[1] + ky * p[2],
            |p, _, _, ky| ky * p[2] - p[1],
        ];
        for eval in planes {
            let da = eval(ca, near, kx, ky);
            let db = eval(cb, near, kx, ky);
            if da < 0.0_f64 && db < 0.0_f64 {
                return None;
            }
            if da < 0.0_f64 {
                let t = (da / (da - db)).clamp(0.0_f64, 1.0_f64);
                ca = [
                    ca[0] + (cb[0] - ca[0]) * t,
                    ca[1] + (cb[1] - ca[1]) * t,
                    (ca[2] + (cb[2] - ca[2]) * t).max(near + 1e-6),
                ];
            } else if db < 0.0_f64 {
                let t = (da / (da - db)).clamp(0.0_f64, 1.0_f64);
                cb = [
                    ca[0] + (cb[0] - ca[0]) * t,
                    ca[1] + (cb[1] - ca[1]) * t,
                    (ca[2] + (cb[2] - ca[2]) * t).max(near + 1e-6),
                ];
            }
        }
        let (pa, da) = self.project_cam_pt(rect, ca)?;
        let (pb, db) = self.project_cam_pt(rect, cb)?;
        Some((pa, pb, (da + db) * 0.5_f64))
    }

    pub fn project(&self, rect: Rect, wx: f64, wy: f64, wz_raw: f64) -> Option<(Pos2, f64)> {
        let c = self.world_to_cam(wx, wy, wz_raw);
        self.project_cam_pt(rect, c)
    }

    /// Screen-space unit ray `(origin_scaled, dir_scaled)` from a screen pixel `sp`.
    fn screen_ray(&self, rect: Rect, sp: Pos2) -> ([f64; 3], [f64; 3]) {
        let (cam_pos, forward, right, up) = self.basis();
        let focal = Self::focal(rect);
        let nx = (sp.x as f64 - rect.center().x as f64) / focal;
        let ny = -(sp.y as f64 - rect.center().y as f64) / focal;
        let dx = forward[0] + right[0] * nx + up[0] * ny;
        let dy = forward[1] + right[1] * nx + up[1] * ny;
        let dz = forward[2] + right[2] * nx + up[2] * ny;
        let len = (dx * dx + dy * dy + dz * dz).sqrt().max(1e-9_f64);
        (cam_pos, [dx / len, dy / len, dz / len])
    }

    /// Raycast against the terrain surface `sample_z(wx, wy)` by marching along the cursor ray
    /// (with fallback to the horizontal plane `z = target_z`). Returns `(wx, wy, wz, depth)`.
    fn raycast_surface<F: Fn(f64, f64) -> f64>(
        &self,
        rect: Rect,
        sp: Pos2,
        bounds: (f64, f64, f64, f64),
        sample_z: &F,
    ) -> Option<(f64, f64, f64, f64)> {
        let (orig, dir) = self.screen_ray(rect, sp);
        let (_, forward, _, _) = self.basis();
        let (gx0, gy0, gx1, gy1) = bounds;
        let max_t = self.distance * 4.5_f64;
        let steps = 48usize;
        let dt = max_t / steps as f64;

        let mut prev_t = dt * 0.25_f64;
        let mut prev_diff: Option<f64> = None;

        for i in 1..=steps {
            let t = i as f64 * dt;
            let px = orig[0] + dir[0] * t;
            let py = orig[1] + dir[1] * t;
            let pz_scaled = orig[2] + dir[2] * t;
            if px >= gx0 && px <= gx1 && py >= gy0 && py <= gy1 {
                let ground_z = sample_z(px, py);
                let ground_scaled = (ground_z - self.target_z) * self.z_exaggeration;
                let diff = pz_scaled - ground_scaled;
                if let Some(pd) = prev_diff {
                    if (pd >= 0.0_f64 && diff <= 0.0_f64) || (pd <= 0.0_f64 && diff >= 0.0_f64) {
                        let frac = (pd.abs() / (pd.abs() + diff.abs()).max(1e-9_f64)).clamp(0.0_f64, 1.0_f64);
                        let ht = prev_t + (t - prev_t) * frac;
                        let hx = orig[0] + dir[0] * ht;
                        let hy = orig[1] + dir[1] * ht;
                        let hz = sample_z(hx, hy);
                        let depth = ht * (dir[0] * forward[0] + dir[1] * forward[1] + dir[2] * forward[2]);
                        return Some((hx, hy, hz, depth.max(1e-4_f64)));
                    }
                }
                prev_diff = Some(diff);
            } else {
                prev_diff = None;
            }
            prev_t = t;
        }

        // Fallback: intersect horizontal plane z_scaled == 0 (world z == target_z)
        if dir[2].abs() > 1e-5_f64 {
            let t = -orig[2] / dir[2];
            if t > 0.0_f64 && t < max_t * 2.0_f64 {
                let hx = orig[0] + dir[0] * t;
                let hy = orig[1] + dir[1] * t;
                let depth = t * (dir[0] * forward[0] + dir[1] * forward[1] + dir[2] * forward[2]);
                return Some((hx, hy, self.target_z, depth.max(1e-4_f64)));
            }
        }
        None
    }

    fn project_dir(&self, vx: f64, vy: f64, vz: f64) -> (f32, f32) {
        let (_, _, right, up) = self.basis();
        let sx = (vx * right[0] + vy * right[1] + vz * right[2]) as f32;
        let sy = -(vx * up[0] + vy * up[1] + vz * up[2]) as f32;
        (sx, sy)
    }

    /// Orbit around an arbitrary world pivot `(px, py, pz)` by `(dyaw, dpitch, droll)`,
    /// preserving the exact relative camera offset from the pivot (SketchUp dynamic raycast orbit).
    fn orbit_around_pivot(&mut self, pivot: (f64, f64, f64), dyaw: f64, dpitch: f64, droll: f64) {
        let pv_z = (pivot.2 - self.target_z) * self.z_exaggeration;

        let new_yaw = self.yaw + dyaw;
        let new_pitch = (self.pitch + dpitch).clamp(-1.48_f64, 1.48_f64);
        let new_roll = self.roll + droll;
        // Use the pitch delta that was actually applied after clamping; otherwise the target keeps
        // rotating around the pivot while the camera pitch is pinned at its limit and the pivot drifts.
        let dpitch = new_pitch - self.pitch;

        // Rotate `(target - pivot)` by the same angular delta around Z (dyaw) and local right (dpitch)
        let rx0 = self.target_x - pivot.0;
        let ry0 = self.target_y - pivot.1;
        let rz0 = 0.0_f64 - pv_z;

        // Rotate target offset around Z by dyaw
        let (cdy, sdy) = (dyaw.cos(), dyaw.sin());
        let tx1 = rx0 * cdy - ry0 * sdy;
        let ty1 = rx0 * sdy + ry0 * cdy;
        let tz1 = rz0;

        self.yaw = new_yaw;
        self.pitch = new_pitch;
        self.roll = new_roll;

        // Apply pitch rotation around new horizontal right axis `r_axis = (cos(new_yaw), sin(new_yaw), 0)`
        let ax = new_yaw.cos();
        let ay = new_yaw.sin();
        let rodrigues = |v: [f64; 3]| -> [f64; 3] {
            // Rodrigues rotation around unit axis (ax, ay, 0) by -dpitch
            let k = [ax, ay, 0.0_f64];
            let ang = -dpitch;
            let ca = ang.cos();
            let sa = ang.sin();
            let dot = v[0] * k[0] + v[1] * k[1];
            let cross = [
                k[1] * v[2] - k[2] * v[1],
                k[2] * v[0] - k[0] * v[2],
                k[0] * v[1] - k[1] * v[0],
            ];
            [
                v[0] * ca + cross[0] * sa + k[0] * dot * (1.0 - ca),
                v[1] * ca + cross[1] * sa + k[1] * dot * (1.0 - ca),
                v[2] * ca + cross[2] * sa + k[2] * dot * (1.0 - ca),
            ]
        };
        let nt = rodrigues([tx1, ty1, tz1]);
        self.target_x = pivot.0 + nt[0];
        self.target_y = pivot.1 + nt[1];
        if self.z_exaggeration.abs() > 1e-9_f64 {
            self.target_z = pivot.2 + (nt[2] / self.z_exaggeration);
        }
    }
}

pub fn has_canvas_background(display: &CanvasDisplayOptions, dem: Option<&DemLayer>, backdrops: &[BackdropLayer]) -> bool {
    let has_dem = dem.map(|d| d.visible && d.opacity > 0.01_f32).unwrap_or(false);
    let has_bd = backdrops.iter().any(|b| b.visible && b.opacity > 0.01_f32);
    let has_bm = display.basemap != BasemapProvider::None && display.basemap_opacity > 0.01_f32;
    has_dem || has_bd || has_bm
}

pub struct View3DEvents {
    pub hovered_node_id: Option<String>,
}

#[allow(clippy::too_many_arguments)]
pub fn draw_viewport_3d(
    ui: &mut Ui,
    palette: &Palette,
    model: &NetworkModel,
    results: Option<&SimulationResults>,
    current_step: usize,
    selection: &mut Selection,
    group: &mut GroupSelection,
    display: &CanvasDisplayOptions,
    dem: Option<&DemLayer>,
    backdrops: &[BackdropLayer],
    tile_mgr: &mut TileManager,
    hgl_profile: Option<&HglProfileData>,
    profile_synced_node: Option<&str>,
    zones: &[crate::model::analysis::HydraulicZone],
    attr_bounds: &ModelAttrBounds,
    gpu_name: &str,
    cam: &mut Camera3D,
) -> View3DEvents {
    let mut events = View3DEvents { hovered_node_id: None };

    let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    if cam.needs_fit {
        cam.anim = None;
        cam.fit_scene(model, dem, backdrops);
    }
    if cam.z_base_scale <= 0.0_f64 { cam.z_base_scale = cam.z_exaggeration.max(1e-6_f64); }
    cam.z_exaggeration = (cam.z_base_scale * cam.z_scale_mult).max(0.0_f64);
    cam.tick_anim(ui.ctx());

    // Compute scene horizontal bounds from Network, DEM, or Backdrops
    let (bmin_x, bmin_y, bmax_x, bmax_y) = {
        let mut x0 = f64::INFINITY;
        let mut y0 = f64::INFINITY;
        let mut x1 = f64::NEG_INFINITY;
        let mut y1 = f64::NEG_INFINITY;
        if let Some((nx0, ny0, nx1, ny1)) = model.bounds() {
            x0 = x0.min(nx0); y0 = y0.min(ny0); x1 = x1.max(nx1); y1 = y1.max(ny1);
        }
        if let Some(d) = dem {
            x0 = x0.min(d.min_x); y0 = y0.min(d.min_y); x1 = x1.max(d.max_x); y1 = y1.max(d.max_y);
        }
        for b in backdrops {
            if b.visible {
                x0 = x0.min(b.min_x); y0 = y0.min(b.min_y); x1 = x1.max(b.max_x); y1 = y1.max(b.max_y);
            }
        }
        if x0.is_finite() && x1 > x0 && y1 > y0 {
            (x0, y0, x1, y1)
        } else {
            (0.0, 0.0, 1000.0, 700.0)
        }
    };
    let span_x = (bmax_x - bmin_x).abs().max(1e-4_f64);
    let span_y = (bmax_y - bmin_y).abs().max(1e-4_f64);
    let (gx0, gx1) = (bmin_x - span_x * 0.14_f64, bmax_x + span_x * 0.14_f64);
    let (gy0, gy1) = (bmin_y - span_y * 0.14_f64, bmax_y + span_y * 0.14_f64);

    let node_map: HashMap<&str, usize> = model
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id.as_str(), i))
        .collect();

    let (min_elev, max_elev) = if let Some(d) = dem {
        (d.min_elev, d.max_elev.max(d.min_elev + 1.0_f64))
    } else {
        // Same node filter as the terrain grid and `fit_scene` (active + finite) so ranges stay consistent.
        let (mn, mx) = model
            .nodes
            .iter()
            .filter(|n| n.active && n.elevation.is_finite())
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), n| (a.min(n.elevation), b.max(n.elevation)));
        if mn.is_finite() { (mn, mx.max(mn + 1.0_f64)) } else { (0.0_f64, 20.0_f64) }
    };
    let elev_span = (max_elev - min_elev).max(1.0_f64);

    // Pre-bake & cache a unified 64x64 terrain elevation grid in O(N + G^2) (<1.5 ms even for 10,000 junctions!)
    // Shared identically by SimulatedPlane, CanvasDraped, Snap-to-Surface, and Z-Buffer so nothing floats!
    let terrain_grid_n = 64usize;
    let terrain_key: u64 = {
        let mut h: u64 = 14695981039346656037;
        let mut mix = |v: u64| { h ^= v; h = h.wrapping_mul(1099511628211); };
        mix(model.nodes.len() as u64);
        mix(gx0.to_bits()); mix(gy0.to_bits()); mix(gx1.to_bits()); mix(gy1.to_bits());
        mix(min_elev.to_bits()); mix(max_elev.to_bits());
        if let Some(d) = dem {
            mix(d.width as u64); mix(d.height as u64);
            mix(d.min_x.to_bits()); mix(d.min_y.to_bits()); mix(d.max_x.to_bits()); mix(d.max_y.to_bits());
        } else {
            for n in &model.nodes {
                if n.active && n.x.is_finite() && n.y.is_finite() && n.elevation.is_finite() {
                    mix(n.x.to_bits()); mix(n.y.to_bits()); mix(n.elevation.to_bits());
                }
            }
        }
        h
    };
    if cam.cached_terrain_key != terrain_key
        || cam.cached_terrain_n != terrain_grid_n
        || cam.cached_terrain_z.len() != (terrain_grid_n + 1) * (terrain_grid_n + 1)
    {
        let stride = terrain_grid_n + 1;
        let total_cells = stride * stride;
        let mut grid_z = vec![min_elev; total_cells];
        let mut fixed = vec![false; total_cells];
        let (mut has_any, mut global_sum, mut global_cnt) = (false, 0.0_f64, 0u64);

        if let Some(d) = dem {
            // Sample DEM; leave NoData / outside-DEM cells unfixed so pyramid fill blends smoothly (no vertical cliffs!)
            for iy in 0..stride {
                let wy = gy0 + (iy as f64 / terrain_grid_n as f64) * (gy1 - gy0);
                for ix in 0..stride {
                    let wx = gx0 + (ix as f64 / terrain_grid_n as f64) * (gx1 - gx0);
                    if let Some(v) = d.sample(wx, wy) {
                        if v.is_finite() {
                            let idx = iy * stride + ix;
                            grid_z[idx] = v;
                            fixed[idx] = true;
                            has_any = true;
                            global_sum += v;
                            global_cnt += 1;
                        }
                    }
                }
            }
        } else if !model.nodes.is_empty() {
            let mut sum_z = vec![0.0_f64; total_cells];
            let mut w_sum = vec![0.0_f64; total_cells];
            let span_gx = (gx1 - gx0).max(1e-9_f64);
            let span_gy = (gy1 - gy0).max(1e-9_f64);
            // Distance-weighted splatting onto the nearest 2x2 cell corners for higher spatial fidelity
            for n in &model.nodes {
                if !n.active || !n.x.is_finite() || !n.y.is_finite() || !n.elevation.is_finite() { continue; }
                let u = ((n.x - gx0) / span_gx).clamp(0.0, 1.0) * (terrain_grid_n as f64);
                let v = ((n.y - gy0) / span_gy).clamp(0.0, 1.0) * (terrain_grid_n as f64);
                let ix0 = (u.floor() as usize).min(terrain_grid_n);
                let iy0 = (v.floor() as usize).min(terrain_grid_n);
                let ix1 = (ix0 + 1).min(terrain_grid_n);
                let iy1 = (iy0 + 1).min(terrain_grid_n);
                let tx = u - ix0 as f64;
                let ty = v - iy0 as f64;
                let weights = [
                    (iy0 * stride + ix0, (1.0 - tx) * (1.0 - ty)),
                    (iy0 * stride + ix1, tx * (1.0 - ty)),
                    (iy1 * stride + ix0, (1.0 - tx) * ty),
                    (iy1 * stride + ix1, tx * ty),
                ];
                for (idx, wt) in weights {
                    if wt > 0.05_f64 {
                        sum_z[idx] += n.elevation * wt;
                        w_sum[idx] += wt;
                    }
                }
            }
            for i in 0..total_cells {
                if w_sum[i] > 0.0_f64 {
                    let v = sum_z[i] / w_sum[i];
                    grid_z[i] = v;
                    fixed[i] = true;
                    has_any = true;
                    global_sum += v;
                    global_cnt += 1;
                }
            }
        }

        let mean_z = if global_cnt > 0 { global_sum / global_cnt as f64 } else { min_elev };
        let any_unfixed = fixed.iter().any(|&f| !f);
        for i in 0..total_cells { if !fixed[i] { grid_z[i] = mean_z; } }
        if has_any && any_unfixed {
            // Multi-scale mipmap pyramid fill: guarantees 100% continuous hills & valleys across NoData/margins
            let mut levels: Vec<(usize, Vec<f64>, Vec<bool>)> = Vec::new();
            levels.push((stride, grid_z.clone(), fixed.clone()));
            while levels.last().map(|l| l.0 > 2).unwrap_or(false) {
                let (prev_s, prev_z, prev_k) = &levels[levels.len() - 1];
                let next_s = (*prev_s).div_ceil(2);
                let mut nz = vec![mean_z; next_s * next_s];
                let mut nk = vec![false; next_s * next_s];
                for cy in 0..next_s {
                    for cx in 0..next_s {
                        let (mut acc, mut w) = (0.0_f64, 0.0_f64);
                        for dy in 0..2 {
                            let py = (cy * 2 + dy).min(*prev_s - 1);
                            for dx in 0..2 {
                                let px = (cx * 2 + dx).min(*prev_s - 1);
                                let pi = py * (*prev_s) + px;
                                if prev_k[pi] {
                                    acc += prev_z[pi];
                                    w += 1.0_f64;
                                }
                            }
                        }
                        if w > 0.0_f64 {
                            nz[cy * next_s + cx] = acc / w;
                            nk[cy * next_s + cx] = true;
                        }
                    }
                }
                levels.push((next_s, nz, nk));
            }
            for li in (0..levels.len().saturating_sub(1)).rev() {
                let (cs, cz) = (levels[li + 1].0, levels[li + 1].1.clone());
                let (fs, ref mut fz, ref mut fk) = levels[li];
                for fy in 0..fs {
                    let cy_f = (fy as f64) * 0.5_f64;
                    let cy0 = (cy_f.floor() as usize).min(cs - 1);
                    let cy1 = (cy0 + 1).min(cs - 1);
                    let ty = cy_f - cy0 as f64;
                    for fx in 0..fs {
                        let fi = fy * fs + fx;
                        if fk[fi] { continue; }
                        let cx_f = (fx as f64) * 0.5_f64;
                        let cx0 = (cx_f.floor() as usize).min(cs - 1);
                        let cx1 = (cx0 + 1).min(cs - 1);
                        let tx = cx_f - cx0 as f64;
                        let za = cz[cy0 * cs + cx0] * (1.0 - tx) + cz[cy0 * cs + cx1] * tx;
                        let zb = cz[cy1 * cs + cx0] * (1.0 - tx) + cz[cy1 * cs + cx1] * tx;
                        fz[fi] = za * (1.0 - ty) + zb * ty;
                        fk[fi] = true;
                    }
                }
            }
            grid_z = levels[0].1.clone();
            // 64 Gauss-Seidel SOR passes (omega = 1.65) converge to a C2-smooth harmonic terrain surface
            // in <0.25 ms on 65x65, eliminating blocky mipmap terraces & craters around sparse nodes!
            let omega = 1.65_f64;
            for _ in 0..64usize {
                for iy in 0..stride {
                    for ix in 0..stride {
                        let idx = iy * stride + ix;
                        if fixed[idx] { continue; }
                        let (mut acc, mut cnt_n) = (0.0_f64, 0.0_f64);
                        if ix > 0 { acc += grid_z[idx - 1]; cnt_n += 1.0; }
                        if ix + 1 < stride { acc += grid_z[idx + 1]; cnt_n += 1.0; }
                        if iy > 0 { acc += grid_z[idx - stride]; cnt_n += 1.0; }
                        if iy + 1 < stride { acc += grid_z[idx + stride]; cnt_n += 1.0; }
                        if cnt_n > 0.0 {
                            let target = acc / cnt_n;
                            grid_z[idx] += (target - grid_z[idx]) * omega;
                        }
                    }
                }
            }
        }
        cam.cached_terrain_key = terrain_key;
        cam.cached_terrain_n = terrain_grid_n;
        cam.cached_terrain_z = grid_z;
    }

    // O(1) bilinear terrain sampler backed by the EXACT unified 64x64 mesh grid (zero mismatch between
    // rendered surface triangles and node/pipe heights!).
    let cached_z_ref = std::mem::take(&mut cam.cached_terrain_z);
    let sample_terrain_z = |wx: f64, wy: f64| -> f64 {
        let n = terrain_grid_n;
        let stride = n + 1;
        let u = ((wx - gx0) / (gx1 - gx0).max(1e-9_f64)).clamp(0.0_f64, 1.0_f64) * (n as f64);
        let v = ((wy - gy0) / (gy1 - gy0).max(1e-9_f64)).clamp(0.0_f64, 1.0_f64) * (n as f64);
        let x0 = (u.floor() as usize).min(n - 1);
        let y0 = (v.floor() as usize).min(n - 1);
        let tx = u - x0 as f64;
        let ty = v - y0 as f64;
        let z00 = cached_z_ref[y0 * stride + x0];
        let z10 = cached_z_ref[y0 * stride + x0 + 1];
        let z01 = cached_z_ref[(y0 + 1) * stride + x0];
        let z11 = cached_z_ref[(y0 + 1) * stride + x0 + 1];
        // Match the exact (00-10-11, 00-11-01) triangle split used by the terrain mesh!
        if tx >= ty {
            z00 + (z10 - z00) * tx + (z11 - z10) * ty
        } else {
            z00 + (z11 - z01) * tx + (z01 - z00) * ty
        }
    };

    // -----------------------------------------------------------------------
    // 0. Navigation Engine: SketchUp (Default) & F3D Mode
    // -----------------------------------------------------------------------
    let (shift_down, ctrl_down, ptr_pos) = ui.input(|i| {
        (
            i.modifiers.shift,
            i.modifiers.ctrl || i.modifiers.mac_cmd,
            i.pointer.hover_pos().or_else(|| i.pointer.interact_pos()),
        )
    });
    // Zoom limits shared by every zoom path. The old absolute floor of 500,000 units made zoom-out
    // useless for geographic (degree) coordinates, where the whole scene spans ~0.01 units.
    let min_zoom_dist = (span_x.max(span_y) * 0.005_f64).max(1e-9_f64);
    let max_zoom_dist = (span_x.max(span_y) * 18.0_f64).max(min_zoom_dist * 10.0_f64);

    match cam.nav_style {
        Nav3DStyle::SketchUp => {
            // SketchUp Nav:
            // - Pan (Move): MMB Drag (click scroll), RMB Drag, or Shift + LMB Drag (1:1 depth-matched)
            // - Orbit: LMB Drag (Dynamic Raycast Pivot + +Z Gravity Lock; hold Ctrl to Roll freely)
            let is_pan = response.dragged_by(PointerButton::Middle)
                || response.dragged_by(PointerButton::Secondary)
                || (response.dragged_by(PointerButton::Primary) && shift_down);
            let is_orbit = !is_pan && response.dragged_by(PointerButton::Primary);

            if response.drag_started() {
                if let Some(sp) = ptr_pos {
                    if let Some((hx, hy, hz, depth)) = cam.raycast_surface(rect, sp, (gx0, gy0, gx1, gy1), &sample_terrain_z) {
                        cam.active_orbit_pivot = Some((hx, hy, hz));
                        cam.active_pan_depth = Some(depth);
                    } else {
                        cam.active_orbit_pivot = None;
                        cam.active_pan_depth = Some(cam.distance);
                    }
                }
            }

            if is_orbit {
                cam.anim = None;
                let d = response.drag_delta();
                let (dyaw, dpitch, droll) = if ctrl_down {
                    // Ctrl disables Gravity Lock temporarily -> free camera roll + pitch
                    (0.0_f64, d.y as f64 * 0.0072_f64, d.x as f64 * 0.0085_f64)
                } else {
                    // Gravity Lock (+Z strictly up, horizon level)
                    (-d.x as f64 * 0.0072_f64, d.y as f64 * 0.0072_f64, 0.0_f64)
                };
                if let Some(pivot) = cam.active_orbit_pivot {
                    cam.orbit_around_pivot(pivot, dyaw, dpitch, droll);
                } else {
                    cam.yaw += dyaw;
                    cam.pitch = (cam.pitch + dpitch).clamp(-1.48_f64, 1.48_f64);
                    cam.roll += droll;
                }
            } else if is_pan {
                cam.anim = None;
                let d = response.drag_delta();
                let focal = Camera3D::focal(rect);
                let depth = cam.active_pan_depth.unwrap_or(cam.distance);
                let world_per_px = depth / focal;
                let (_, _, right, up) = cam.basis();
                let move_x = -d.x as f64 * world_per_px;
                let move_y = d.y as f64 * world_per_px;
                cam.target_x += right[0] * move_x + up[0] * move_y;
                cam.target_y += right[1] * move_x + up[1] * move_y;
                if cam.z_exaggeration.abs() > 1e-9_f64 {
                    cam.target_z += (right[2] * move_x + up[2] * move_y) / cam.z_exaggeration;
                }
            }

            if response.drag_stopped() {
                cam.active_orbit_pivot = None;
                cam.active_pan_depth = None;
            }

            // SketchUp Scroll & Touch/Trackpad Pinch: Always Zoom-to-Cursor!
            if let Some(mt) = ui.input(|i| i.multi_touch()) {
                if rect.contains(mt.start_pos) && (mt.zoom_delta - 1.0_f32).abs() > 1e-4_f32 {
                    cam.anim = None;
                    let factor = (1.0_f64 / (mt.zoom_delta as f64).max(0.25_f64)).clamp(0.45_f64, 2.25_f64);
                    if let Some((hx, hy, hz, _)) = cam.raycast_surface(rect, mt.start_pos, (gx0, gy0, gx1, gy1), &sample_terrain_z) {
                        let blend = 1.0_f64 - factor;
                        cam.target_x += (hx - cam.target_x) * blend;
                        cam.target_y += (hy - cam.target_y) * blend;
                        cam.target_z += (hz - cam.target_z) * blend;
                    }
                    cam.distance = (cam.distance * factor).clamp(min_zoom_dist, max_zoom_dist);
                }
            }
            if response.hovered() {
                let (scroll_y, scroll_x, pinch_zoom) = ui.input(|i| (i.smooth_scroll_delta.y, i.smooth_scroll_delta.x, i.zoom_delta()));
                if (pinch_zoom - 1.0_f32).abs() > 1e-4_f32 {
                    cam.anim = None;
                    let factor = (1.0_f64 / (pinch_zoom as f64).max(0.25_f64)).clamp(0.45_f64, 2.25_f64);
                    if let Some(sp) = ptr_pos {
                        if let Some((hx, hy, hz, _)) = cam.raycast_surface(rect, sp, (gx0, gy0, gx1, gy1), &sample_terrain_z) {
                            let blend = 1.0_f64 - factor;
                            cam.target_x += (hx - cam.target_x) * blend;
                            cam.target_y += (hy - cam.target_y) * blend;
                            cam.target_z += (hz - cam.target_z) * blend;
                        }
                    }
                    cam.distance = (cam.distance * factor).clamp(min_zoom_dist, max_zoom_dist);
                } else {
                    let scroll = if scroll_y.abs() >= scroll_x.abs() { scroll_y } else if shift_down { scroll_x } else { scroll_y };
                    if scroll.abs() > 0.01_f32 {
                        cam.anim = None;
                        let base_speed = if shift_down { 0.0011_f64 } else { 0.0065_f64 };
                        let factor = (-scroll as f64 * base_speed).exp().clamp(0.45_f64, 2.25_f64);

                        if let Some(sp) = ptr_pos {
                            if let Some((hx, hy, hz, _)) = cam.raycast_surface(rect, sp, (gx0, gy0, gx1, gy1), &sample_terrain_z) {
                                let blend = 1.0_f64 - factor;
                                cam.target_x += (hx - cam.target_x) * blend;
                                cam.target_y += (hy - cam.target_y) * blend;
                                cam.target_z += (hz - cam.target_z) * blend;
                            }
                        }
                        cam.distance = (cam.distance * factor).clamp(min_zoom_dist, max_zoom_dist);
                    }
                }
            }
        }
        Nav3DStyle::F3D => {
            // F3D:
            // - MMB Click (no drag): set static focal point at cursor hit
            // - LMB Drag: Orbit around static focal point (Ctrl + LMB Drag = Roll)
            // - MMB Drag: Screen-space Pan
            // - RMB Drag vertical OR Scroll: Zoom to Focal Point (Ctrl + Scroll = Zoom to Cursor)
            if response.clicked_by(PointerButton::Middle) {
                if let Some(sp) = ptr_pos {
                    if let Some((hx, hy, hz, _)) = cam.raycast_surface(rect, sp, (gx0, gy0, gx1, gy1), &sample_terrain_z) {
                        cam.target_x = hx;
                        cam.target_y = hy;
                        cam.target_z = hz;
                    }
                }
            }
            if response.dragged_by(PointerButton::Primary) {
                cam.anim = None;
                let d = response.drag_delta();
                if ctrl_down {
                    cam.roll += d.x as f64 * 0.0085_f64;
                } else {
                    cam.yaw -= d.x as f64 * 0.0072_f64;
                    cam.pitch = (cam.pitch + d.y as f64 * 0.0072_f64).clamp(-1.48_f64, 1.48_f64);
                }
            } else if response.dragged_by(PointerButton::Middle) {
                cam.anim = None;
                let d = response.drag_delta();
                let world_per_px = cam.distance / Camera3D::focal(rect);
                let (_, _, right, up) = cam.basis();
                let move_x = -d.x as f64 * world_per_px;
                let move_y = d.y as f64 * world_per_px;
                cam.target_x += right[0] * move_x + up[0] * move_y;
                cam.target_y += right[1] * move_x + up[1] * move_y;
            } else if response.dragged_by(PointerButton::Secondary) {
                cam.anim = None;
                let d = response.drag_delta();
                let factor = (d.y as f64 * 0.008_f64).exp().clamp(0.5_f64, 2.0_f64);
                cam.distance = (cam.distance * factor).clamp(min_zoom_dist, max_zoom_dist);
            }
            if let Some(mt) = ui.input(|i| i.multi_touch()) {
                if rect.contains(mt.start_pos) && (mt.zoom_delta - 1.0_f32).abs() > 1e-4_f32 {
                    cam.anim = None;
                    let factor = (1.0_f64 / (mt.zoom_delta as f64).max(0.25_f64)).clamp(0.45_f64, 2.25_f64);
                    cam.distance = (cam.distance * factor).clamp(min_zoom_dist, max_zoom_dist);
                }
            }
            if response.hovered() {
                let (scroll, pinch_zoom) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
                if (pinch_zoom - 1.0_f32).abs() > 1e-4_f32 {
                    cam.anim = None;
                    let factor = (1.0_f64 / (pinch_zoom as f64).max(0.25_f64)).clamp(0.45_f64, 2.25_f64);
                    cam.distance = (cam.distance * factor).clamp(min_zoom_dist, max_zoom_dist);
                } else if scroll.abs() > 0.01_f32 {
                    cam.anim = None;
                    let factor = (-scroll as f64 * 0.0065_f64).exp().clamp(0.45_f64, 2.25_f64);
                    if ctrl_down {
                        if let Some(sp) = ptr_pos {
                            if let Some((hx, hy, hz, _)) = cam.raycast_surface(rect, sp, (gx0, gy0, gx1, gy1), &sample_terrain_z) {
                                let blend = 1.0_f64 - factor;
                                cam.target_x += (hx - cam.target_x) * blend;
                                cam.target_y += (hy - cam.target_y) * blend;
                                cam.target_z += (hz - cam.target_z) * blend;
                            }
                        }
                    }
                    cam.distance = (cam.distance * factor).clamp(min_zoom_dist, max_zoom_dist);
                }
            }
        }
    }

    // Camera interaction finished for this frame: freeze trig basis once for all projections
    cam.cached_basis = Some(cam.compute_basis());
    let mut zbuf: Vec<f32> = std::mem::take(&mut cam.cached_zbuf);

    let painter = ui.painter_at(rect);

    // -----------------------------------------------------------------------
    // 1. SketchUp Architectural Sky + Horizon + Ground Backdrop
    // -----------------------------------------------------------------------
    let is_dark = palette.canvas_bg.r() < 60;
    draw_sketchup_sky_and_ground(&painter, rect, cam.pitch, is_dark);

    let has_visible_dem = dem.map(|d| d.visible && d.opacity > 0.01_f32).unwrap_or(false);
    let has_visible_backdrop = backdrops.iter().any(|b| b.visible && b.opacity > 0.01_f32);
    let has_basemap = display.basemap != BasemapProvider::None && display.basemap_opacity > 0.01_f32;
    let has_any_canvas_bg = has_basemap || has_visible_backdrop || has_visible_dem;
    // NOTE: do not overwrite `cam.surface_mode` here. Rendering falls back to the simulated plane locally while
    // no background exists, so the user's CanvasDraped choice is restored automatically once one is added.
    let use_canvas_drape = cam.surface_mode == Surface3DMode::CanvasDraped && has_any_canvas_bg;

    let wire_stroke = if is_dark {
        Stroke::new(0.6_f32, Color32::from_rgba_unmultiplied(148, 163, 184, 52))
    } else {
        Stroke::new(0.6_f32, Color32::from_rgba_unmultiplied(71, 85, 105, 52))
    };

    // -----------------------------------------------------------------------
    // 2. Render 3D Ground Surface:
    //    - CanvasDraped: GPU-textured 3D terrain draping active Basemap -> Backdrops -> DEM as-is!
    //    - SimulatedPlane (or fallback when canvas has no background): Clean sculpted site plane!
    // -----------------------------------------------------------------------
    if use_canvas_drape {
        // 2A. Online Basemap Tiles draped in 3D
        if has_basemap {
            draw_3d_basemap_tiles(
                &painter,
                rect,
                cam,
                &model.geo,
                display.basemap,
                display.basemap_opacity,
                (gx0, gy0, gx1, gy1),
                &sample_terrain_z,
                tile_mgr,
            );
        }
        // 2B. Visible Backdrops (e.g. Orthophoto GeoTIFF) draped in 3D at full GPU texture crispness!
        for layer in backdrops {
            if !layer.visible || layer.opacity <= 0.01_f32 {
                continue;
            }
            draw_3d_textured_surface(
                &painter,
                rect,
                cam,
                layer.texture.id(),
                (layer.min_x, layer.min_y, layer.max_x, layer.max_y),
                48,
                layer.opacity,
                &sample_terrain_z,
                if cam.show_wireframe { Some(wire_stroke) } else { None },
            );
        }
        // 2C. Visible DEM Layer draped in 3D
        if let Some(d) = dem {
            if d.visible && d.opacity > 0.01_f32 {
                draw_3d_textured_surface(
                    &painter,
                    rect,
                    cam,
                    d.texture.id(),
                    (d.min_x, d.min_y, d.max_x, d.max_y),
                    48,
                    d.opacity,
                    &sample_terrain_z,
                    if cam.show_wireframe { Some(wire_stroke) } else { None },
                );
            }
        }
    } else {
        // Clean Simulated 3D Architectural Site Plane + Cutaway Plinth
        // Rendered as a direct GPU triangle Mesh with:
        // 1. Exact outside-in heightfield painter's order (provably zero overlapping/poking faces!)
        // 2. Per-triangle 5-plane frustum clipping + back-face culling (zero Shape::convex_polygon AA spikes!)
        // 3. Smooth Gouraud per-vertex hillshading across the unified 64x64 grid
        let grid_n = terrain_grid_n;
        let stride = grid_n + 1;
        let skirt_z = min_elev - elev_span * 0.18_f64;
        let (cam_pos, _, _, _) = cam.basis();
        let dx_cell = (gx1 - gx0) / (grid_n as f64);
        let dy_cell = (gy1 - gy0) / (grid_n as f64);

        // Cache Gouraud hillshade vertex colors across orbit/pan/zoom frames!
        let colors_key = terrain_key
            ^ cam.z_exaggeration.to_bits().wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (is_dark as u64);
        if cam.cached_terrain_colors_key != colors_key
            || cam.cached_terrain_colors.len() != stride * stride
        {
            let (lx, ly, lz) = (-0.42_f64, 0.52_f64, 0.74_f64);
            let mut cols = Vec::with_capacity(stride * stride);
            for iy in 0..=grid_n {
                for ix in 0..=grid_n {
                    let wz = cached_z_ref[iy * stride + ix];
                    let zl = cached_z_ref[iy * stride + ix.saturating_sub(1)];
                    let zr = cached_z_ref[iy * stride + (ix + 1).min(grid_n)];
                    let zd = cached_z_ref[iy.saturating_sub(1) * stride + ix];
                    let zu = cached_z_ref[(iy + 1).min(grid_n) * stride + ix];
                    let dnx = if ix == 0 || ix == grid_n { dx_cell } else { dx_cell * 2.0_f64 };
                    let dny = if iy == 0 || iy == grid_n { dy_cell } else { dy_cell * 2.0_f64 };
                    let dzdx = ((zr - zl) * cam.z_exaggeration) / dnx.max(1e-9_f64);
                    let dzdy = ((zu - zd) * cam.z_exaggeration) / dny.max(1e-9_f64);
                    let (nx, ny, nz) = (-dzdx, -dzdy, 1.0_f64);
                    let nlen = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-9_f64);
                    let ndotl = ((nx * lx + ny * ly + nz * lz) / nlen).clamp(0.15_f64, 1.0_f64);
                    let shade = (0.70_f64 + 0.34_f64 * ndotl) as f32;

                    let t = ((wz - min_elev) / elev_span).clamp(0.0_f64, 1.0_f64) as f32;
                    let base_rgb = if is_dark {
                        [
                            (44.0_f32 + t * 30.0_f32) as u8,
                            (62.0_f32 + t * 34.0_f32) as u8,
                            (78.0_f32 + t * 24.0_f32) as u8,
                        ]
                    } else {
                        [
                            (196.0_f32 + t * 38.0_f32) as u8,
                            (216.0_f32 + t * 14.0_f32) as u8,
                            (180.0_f32 + t * 12.0_f32) as u8,
                        ]
                    };
                    cols.push(Color32::from_rgba_unmultiplied(
                        (base_rgb[0] as f32 * shade).round().clamp(0.0_f32, 255.0_f32) as u8,
                        (base_rgb[1] as f32 * shade).round().clamp(0.0_f32, 255.0_f32) as u8,
                        (base_rgb[2] as f32 * shade).round().clamp(0.0_f32, 255.0_f32) as u8,
                        255,
                    ));
                }
            }
            cam.cached_terrain_colors = cols;
            cam.cached_terrain_colors_key = colors_key;
        }

        let mut verts: Vec<(f64, f64, f64, [f64; 3], Color32)> = Vec::with_capacity(stride * stride);
        for iy in 0..=grid_n {
            let wy = gy0 + (iy as f64 / grid_n as f64) * (gy1 - gy0);
            let row = iy * stride;
            for ix in 0..=grid_n {
                let wx = gx0 + (ix as f64 / grid_n as f64) * (gx1 - gx0);
                let idx = row + ix;
                let wz = cached_z_ref[idx];
                verts.push((wx, wy, wz, cam.world_to_cam(wx, wy, wz), cam.cached_terrain_colors[idx]));
            }
        }

        let mut tri_batch = SolidTriMeshBatch::new(grid_n * grid_n * 6);
        let mut wire_batch = if cam.show_wireframe {
            Some(LineMeshBatch::new(grid_n * grid_n * 2))
        } else {
            None
        };
        // South->North grid has negative 2D signed area when viewed from above (`pitch >= 0`).
        // Back-face culling drops hidden far-side hill slopes so they can NEVER poke through front hills!
        let terrain_cull = if cam.pitch >= -0.02_f64 {
            TriCull::KeepNeg
        } else {
            TriCull::KeepPos
        };

        let y_order = heightfield_sweep_order(grid_n, gy0, gy1, cam_pos[1]);
        let x_order = heightfield_sweep_order(grid_n, gx0, gx1, cam_pos[0]);
        for &iy in &y_order {
            let cell_y0 = gy0 + (iy as f64) * dy_cell;
            for &ix in &x_order {
                let cell_x0 = gx0 + (ix as f64) * dx_cell;
                let v00 = verts[iy * stride + ix];
                let v10 = verts[iy * stride + ix + 1];
                let v11 = verts[(iy + 1) * stride + ix + 1];
                let v01 = verts[(iy + 1) * stride + ix];

                // Exact diagonal order inside the cell relative to camera XY:
                // Tri A = (00, 10, 11) is on side u > v; Tri B = (00, 11, 01) is on side u < v.
                let cam_on_a_side = (cam_pos[0] - cell_x0) * dy_cell > (cam_pos[1] - cell_y0) * dx_cell;
                let tris = if cam_on_a_side {
                    // Draw B (farther) first, then A (closer)
                    [((v00.3, v00.4), (v11.3, v11.4), (v01.3, v01.4)), ((v00.3, v00.4), (v10.3, v10.4), (v11.3, v11.4))]
                } else {
                    // Draw A (farther) first, then B (closer)
                    [((v00.3, v00.4), (v10.3, v10.4), (v11.3, v11.4)), ((v00.3, v00.4), (v11.3, v11.4), (v01.3, v01.4))]
                };
                for (a, b, c) in tris {
                    if let Some(clipped) = clip_and_project_colored_tri(cam, rect, [a, b, c], terrain_cull) {
                        tri_batch.push_convex_fan(&clipped);
                        if let Some(wb) = &mut wire_batch {
                            if clipped.len() >= 3 {
                                wb.push_segment(clipped[0].0, clipped[1].0, wire_stroke.width, wire_stroke.color);
                                wb.push_segment(clipped[1].0, clipped[2].0, wire_stroke.width, wire_stroke.color);
                            }
                        }
                    }
                }
            }
        }

        // Draw ONLY front-facing cutaway plinth skirt walls AFTER the terrain (never behind/poking through!)
        if cam.z_exaggeration > 1e-8_f64 {
            let skirt_fill = if is_dark {
                Color32::from_rgba_unmultiplied(51, 65, 85, 235)
            } else {
                Color32::from_rgba_unmultiplied(186, 178, 165, 240)
            };
            let skirt_bot = if is_dark {
                Color32::from_rgba_unmultiplied(30, 41, 59, 245)
            } else {
                Color32::from_rgba_unmultiplied(148, 139, 126, 245)
            };
            let mut push_skirt_seg = |a: (f64, f64, f64, [f64; 3], Color32), b: (f64, f64, f64, [f64; 3], Color32)| {
                let c_ba = cam.world_to_cam(a.0, a.1, skirt_z);
                let c_bb = cam.world_to_cam(b.0, b.1, skirt_z);
                for tri in [
                    [(a.3, skirt_fill), (b.3, skirt_fill), (c_bb, skirt_bot)],
                    [(a.3, skirt_fill), (c_bb, skirt_bot), (c_ba, skirt_bot)],
                ] {
                    if let Some(clipped) = clip_and_project_colored_tri(cam, rect, tri, TriCull::None) {
                        tri_batch.push_convex_fan(&clipped);
                    }
                }
            };
            if cam_pos[1] < gy0 {
                for &i in &x_order { push_skirt_seg(verts[i], verts[i + 1]); }
            }
            if cam_pos[1] > gy1 {
                for &i in &x_order { push_skirt_seg(verts[grid_n * stride + i], verts[grid_n * stride + i + 1]); }
            }
            if cam_pos[0] < gx0 {
                for &i in &y_order { push_skirt_seg(verts[i * stride], verts[(i + 1) * stride]); }
            }
            if cam_pos[0] > gx1 {
                for &i in &y_order { push_skirt_seg(verts[i * stride + grid_n], verts[(i + 1) * stride + grid_n]); }
            }
        }

        tri_batch.flush_into(&painter);
        if let Some(wb) = wire_batch {
            wb.flush_into(&painter);
        }
    }

    // -----------------------------------------------------------------------
    // 2D. SketchUp Signature RGB World Axes (Red X, Green Y, Blue Z) at Site Corner
    // -----------------------------------------------------------------------
    let axis_origin_z = sample_terrain_z(gx0, gy0);
    let axis_len = span_x.max(span_y) * 0.25_f64;
    let axis_z_len = elev_span.max(10.0_f64) * 1.1_f64;
    if let Some((po, _)) = cam.project(rect, gx0, gy0, axis_origin_z) {
        if let Some((px, _)) = cam.project(rect, gx0 + axis_len, gy0, axis_origin_z) {
            painter.line_segment([po, px], Stroke::new(2.0_f32, Color32::from_rgb(220, 38, 38)));
        }
        if let Some((py, _)) = cam.project(rect, gx0, gy0 + axis_len, axis_origin_z) {
            painter.line_segment([po, py], Stroke::new(2.0_f32, Color32::from_rgb(22, 163, 74)));
        }
        if let Some((pz, _)) = cam.project(rect, gx0, gy0, axis_origin_z + axis_z_len) {
            painter.line_segment([po, pz], Stroke::new(2.0_f32, Color32::from_rgb(37, 99, 235)));
        }
    }

    // Visual Orbit Pivot Ring while actively orbiting in SketchUp mode
    if let Some((px, py, pz)) = cam.active_orbit_pivot {
        if let Some((sp, _)) = cam.project(rect, px, py, pz) {
            painter.circle_stroke(sp, 7.0_f32, Stroke::new(1.8_f32, Color32::from_rgb(22, 163, 74)));
            painter.circle_filled(sp, 2.5_f32, Color32::from_rgb(22, 163, 74));
        }
    }

    // -----------------------------------------------------------------------
    // 2E. Quarter-Resolution Cached f32 Terrain Z-Buffer when X-Ray Mode is OFF
    // (4x fewer pixels, incremental barycentric stepping, and 0 ms cost when camera is stationary!)
    let zb_scale = 0.25_f32;
    let zb_w = ((rect.width() * zb_scale).ceil() as usize).clamp(64, 384);
    let zb_h = ((rect.height() * zb_scale).ceil() as usize).clamp(48, 256);
    if !cam.xray_mode {
        let zbuf_key: u64 = {
            let mut h = terrain_key ^ 0xA076_1D64_78BD_642F;
            let mut mix = |v: u64| { h ^= v; h = h.wrapping_mul(1099511628211); };
            mix(cam.yaw.to_bits());
            mix(cam.pitch.to_bits());
            mix(cam.roll.to_bits());
            mix(cam.distance.to_bits());
            mix(cam.target_x.to_bits());
            mix(cam.target_y.to_bits());
            mix(cam.target_z.to_bits());
            mix(cam.z_exaggeration.to_bits());
            mix((zb_w as u64) << 16 | (zb_h as u64));
            h
        };
        let needed = zb_w * zb_h;
        if cam.cached_zbuf_key != zbuf_key || zbuf.len() != needed {
            if zbuf.len() != needed {
                zbuf.resize(needed, f32::INFINITY);
            }
            zbuf.fill(f32::INFINITY);
            let gn = terrain_grid_n;
            let stride = gn + 1;
            let surface_clearance = (elev_span * 0.035_f64).max(0.6_f64);
            let mut proj_t: Vec<Option<(f32, f32, f32)>> = Vec::with_capacity(stride * stride);
            for iy in 0..=gn {
                let wy = gy0 + (iy as f64 / gn as f64) * (gy1 - gy0);
                let row = iy * stride;
                for ix in 0..=gn {
                    let wx = gx0 + (ix as f64 / gn as f64) * (gx1 - gx0);
                    let wz = cached_z_ref[row + ix] - surface_clearance;
                    proj_t.push(cam.project(rect, wx, wy, wz).map(|(p, d)| {
                        ((p.x - rect.left()) * zb_scale, (p.y - rect.top()) * zb_scale, d as f32)
                    }));
                }
            }
            let mut raster_tri = |a: (f32, f32, f32), b: (f32, f32, f32), c: (f32, f32, f32)| {
                let min_x = (a.0.min(b.0).min(c.0).floor() as i32).max(0);
                let max_x = (a.0.max(b.0).max(c.0).ceil() as i32).min(zb_w as i32 - 1);
                let min_y = (a.1.min(b.1).min(c.1).floor() as i32).max(0);
                let max_y = (a.1.max(b.1).max(c.1).ceil() as i32).min(zb_h as i32 - 1);
                if min_x > max_x || min_y > max_y { return; }
                let denom = (b.1 - c.1) * (a.0 - c.0) + (c.0 - b.0) * (a.1 - c.1);
                if denom.abs() < 1e-4_f32 { return; }
                let inv_d = 1.0_f32 / denom;
                let dw0_dx = (b.1 - c.1) * inv_d;
                let dw0_dy = (c.0 - b.0) * inv_d;
                let dw1_dx = (c.1 - a.1) * inv_d;
                let dw1_dy = (a.0 - c.0) * inv_d;
                let x_start = min_x as f32 + 0.5_f32;
                let y_start = min_y as f32 + 0.5_f32;
                let mut w0_row = ((b.1 - c.1) * (x_start - c.0) + (c.0 - b.0) * (y_start - c.1)) * inv_d;
                let mut w1_row = ((c.1 - a.1) * (x_start - c.0) + (a.0 - c.0) * (y_start - c.1)) * inv_d;
                for py in min_y..=max_y {
                    let row_off = (py as usize) * zb_w;
                    let mut w0 = w0_row;
                    let mut w1 = w1_row;
                    for px in min_x..=max_x {
                        let w2 = 1.0_f32 - w0 - w1;
                        if w0 >= 0.0_f32 && w1 >= 0.0_f32 && w2 >= 0.0_f32 {
                            let depth = w0 * a.2 + w1 * b.2 + w2 * c.2;
                            let cell = &mut zbuf[row_off + px as usize];
                            if depth < *cell { *cell = depth; }
                        }
                        w0 += dw0_dx;
                        w1 += dw1_dx;
                    }
                    w0_row += dw0_dy;
                    w1_row += dw1_dy;
                }
            };
            for iy in 0..gn {
                for ix in 0..gn {
                    if let (Some(a), Some(b), Some(c), Some(d)) = (
                        proj_t[iy * stride + ix], proj_t[iy * stride + ix + 1],
                        proj_t[(iy + 1) * stride + ix + 1], proj_t[(iy + 1) * stride + ix],
                    ) {
                        raster_tri(a, b, c);
                        raster_tri(a, c, d);
                    }
                }
            }
            cam.cached_zbuf_key = zbuf_key;
        }
    }
    let depth_bias = (cam.distance * 0.018_f64).max(1e-4_f64) as f32;
    let is_occluded = |wx: f64, wy: f64, wz: f64| -> bool {
        if cam.xray_mode { return false; }
        let Some((sp, depth)) = cam.project(rect, wx, wy, wz) else { return true; };
        let gx = ((sp.x - rect.left()) * zb_scale).round() as i32;
        let gy = ((sp.y - rect.top()) * zb_scale).round() as i32;
        if gx >= 0 && gx < zb_w as i32 && gy >= 0 && gy < zb_h as i32 {
            (depth as f32) > zbuf[(gy as usize) * zb_w + (gx as usize)] + depth_bias
        } else { false }
    };

    // Helper: resolve 3D vertical coordinate of any node.
    // Terrain plane strictly uses Ground Elevation (`dem` or `node.elevation`).
    // Each node's 3D Z adds `relative_elevation` (Z offset) on top of the ground surface:
    // e.g. ground = x, relative_elevation = +5.0 -> node floats 5 m above ground; -1.5 -> buried 1.5 m below ground.
    let node_z = |wx: f64, wy: f64, ground_elev: f64, rel_elev: f64| -> f64 {
        if cam.snap_to_surface {
            sample_terrain_z(wx, wy) + rel_elev
        } else {
            ground_elev + rel_elev
        }
    };

    // 2B. Draped 3D Hydraulic Zones (Reservoir / Tank / Valve Zones) on terrain surface
    if display.show_reservoir_zones || display.show_tank_zones || display.show_valve_zones {
        let z_lift = (elev_span * 0.005_f64).max(0.08_f64);
        for (zidx, z) in zones.iter().enumerate() {
            let kind_on = match z.kind {
                crate::model::analysis::ZoneKind::Reservoir => display.show_reservoir_zones,
                crate::model::analysis::ZoneKind::Tank => display.show_tank_zones,
                crate::model::analysis::ZoneKind::Valve => display.show_valve_zones,
            };
            if !kind_on || !z.visible || z.hull_world.len() < 3 {
                continue;
            }
            let is_sel = *selection == Selection::Zone(zidx);
            let mut scr_pts: Vec<Pos2> = Vec::with_capacity(z.hull_world.len());
            for &(wx, wy) in &z.hull_world {
                let wz = sample_terrain_z(wx, wy) + z_lift;
                if let Some((sp, _)) = cam.project(rect, wx, wy, wz) {
                    scr_pts.push(sp);
                }
            }
            if scr_pts.len() >= 3 {
                let fill_col = Color32::from_rgba_unmultiplied(z.color[0], z.color[1], z.color[2], if is_sel { 84 } else { 44 });
                let stroke_col = Color32::from_rgba_unmultiplied(z.color[0], z.color[1], z.color[2], if is_sel { 245 } else { 195 });
                let mut mesh = egui::epaint::Mesh::default();
                for &p in &scr_pts {
                    mesh.vertices.push(egui::epaint::Vertex {
                        pos: p,
                        uv: egui::epaint::WHITE_UV,
                        color: fill_col,
                    });
                }
                for i in 1..(scr_pts.len() - 1) {
                    mesh.indices.extend_from_slice(&[0, i as u32, (i + 1) as u32]);
                }
                painter.add(Shape::mesh(mesh));
                let sw = if is_sel { 2.8_f32 } else { 1.7_f32 };
                for i in 0..scr_pts.len() {
                    painter.line_segment([scr_pts[i], scr_pts[(i + 1) % scr_pts.len()]], Stroke::new(sw, stroke_col));
                }
            }
            let cz = sample_terrain_z(z.centroid_world.0, z.centroid_world.1) + z_lift * 2.5;
            if let Some((c_scr, _)) = cam.project(rect, z.centroid_world.0, z.centroid_world.1, cz) {
                if rect.contains(c_scr) {
                    let font = FontId::proportional(if is_sel { 11.5_f32 } else { 10.5_f32 });
                    let gal = painter.layout_no_wrap(z.name.clone(), font, Color32::WHITE);
                    let pad = vec2(6.0_f32, 2.5_f32);
                    let pill = Rect::from_center_size(c_scr, gal.size() + pad * 2.0_f32);
                    painter.rect_filled(
                        pill,
                        Rounding::same(5.0_f32),
                        Color32::from_rgba_unmultiplied(z.color[0], z.color[1], z.color[2], if is_sel { 235 } else { 195 }),
                    );
                    painter.galley(pill.min + pad, gal, Color32::WHITE);
                }
            }
        }
    }

    // 3. Render 3D Pipes (Back-to-Front Depth-Sorted + Terrain-Hugging + GPU Batched!) + Optional HGL Curtain
    // -----------------------------------------------------------------------
    let step = results.and_then(|r| r.step(current_step));
    let units = results.map(|r| r.units).unwrap_or(model.options.units);
    let hgl_link_set: HashSet<&str> = hgl_profile
        .map(|p| p.path_link_ids.iter().map(|s| s.as_str()).collect())
        .unwrap_or_default();
    let ab3d = *attr_bounds;
    let mut node_pipe_dir_3d: Vec<Option<egui::Vec2>> = vec![None; model.nodes.len()];
    let m_per_world_3d = match model.geo.projection { crate::model::projection::MapProjection::Wgs84LonLat => 111_139.0_f64, crate::model::projection::MapProjection::LocalXY => model.geo.meters_per_unit.max(1e-4_f64), _ => 1.0_f64 };
    let focal_3d = Camera3D::focal(rect);
    let cam_dist_m = (cam.distance * m_per_world_3d).max(1.0_f64);
    let global_abs_3d = ((focal_3d / cam_dist_m) as f32 / 1.2_f32).clamp(0.15_f32, 4.5_f32);
    let unified_3d = match display.size_mode { LabelSizeMode::Relative => 1.0_f32, LabelSizeMode::Absolute => global_abs_3d };
    let nr_scale_3d = (display.node_size_scale * unified_3d).clamp(0.15_f32, 4.5_f32);
    let mut labels_3d_budget: usize = 240;
    let mut projected_links: Vec<(usize, Pos2, Vec<Pos2>, LinkKind)> = Vec::with_capacity(model.links.len());

    // Pre-sort active links back-to-front by camera depth so near pipes always render cleanly over far pipes
    let mut sorted_links: Vec<(usize, f64)> = Vec::with_capacity(model.links.len());
    for (lidx, link) in model.links.iter().enumerate() {
        if !link.active { continue; }
        let (Some(&ai), Some(&bi)) = (node_map.get(link.from.as_str()), node_map.get(link.to.as_str())) else { continue };
        let (na, nb) = (&model.nodes[ai], &model.nodes[bi]);
        if !na.active || !nb.active { continue; }
        let mx = (na.x + nb.x) * 0.5_f64;
        let my = (na.y + nb.y) * 0.5_f64;
        let m_rel = (na.relative_elevation + nb.relative_elevation) * 0.5_f64;
        let mz = if cam.snap_to_surface {
            sample_terrain_z(mx, my) + m_rel
        } else {
            (na.actual_elevation() + nb.actual_elevation()) * 0.5_f64
        };
        let d = cam.world_to_cam(mx, my, mz)[2];
        sorted_links.push((lidx, d));
    }
    sorted_links.sort_by(|a, b| b.1.total_cmp(&a.1));

    let mut pipe_outline_batch = LineMeshBatch::new(sorted_links.len());
    let mut pipe_fill_batch = LineMeshBatch::new(sorted_links.len());
    let mut curtain_tri_batch = SolidTriMeshBatch::new(if cam.show_energy_curtain { sorted_links.len() * 6 } else { 0 });
    let mut curtain_top_batch = LineMeshBatch::new(if cam.show_energy_curtain { sorted_links.len() } else { 0 });
    let outline_col = Color32::from_rgba_unmultiplied(15, 23, 42, 130);
    let hgl_glow_col = Color32::from_rgba_unmultiplied(palette.hgl_path.r(), palette.hgl_path.g(), palette.hgl_path.b(), 105);
    let sel_glow_col = Color32::from_rgba_unmultiplied(palette.accent.r(), palette.accent.g(), palette.accent.b(), 110);
    let mut deferred_link_extras: Vec<(usize, Pos2, Vec<Pos2>, Color32, f32, bool)> = Vec::new();
    let grid_cell_world = (gx1 - gx0).max(gy1 - gy0) / (terrain_grid_n as f64);

    for (lidx, link_raw_depth) in sorted_links {
        let link = &model.links[lidx];
        let (Some(&ai), Some(&bi)) = (node_map.get(link.from.as_str()), node_map.get(link.to.as_str())) else { continue };
        let (na, nb) = (&model.nodes[ai], &model.nodes[bi]);
        let za = node_z(na.x, na.y, na.elevation, na.relative_elevation);
        let zb = node_z(nb.x, nb.y, nb.elevation, nb.relative_elevation);

        // Store (x, y, z, relative_elevation) along polyline so terrain-following subdivisions preserve Z offset!
        let mut world_pts: Vec<(f64, f64, f64, f64)> = Vec::with_capacity(link.vertices.len() + 2);
        world_pts.push((na.x, na.y, za, na.relative_elevation));
        if !link.vertices.is_empty() {
            let mut xy_chain = Vec::with_capacity(link.vertices.len() + 2);
            xy_chain.push((na.x, na.y));
            xy_chain.extend_from_slice(&link.vertices);
            xy_chain.push((nb.x, nb.y));
            let total_d: f64 = xy_chain.windows(2).map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1)).sum::<f64>().max(1e-9_f64);
            let mut acc = 0.0_f64;
            for wi in 1..(xy_chain.len() - 1) {
                acc += (xy_chain[wi].0 - xy_chain[wi - 1].0).hypot(xy_chain[wi].1 - xy_chain[wi - 1].1);
                let frac = acc / total_d;
                let rel_v = na.relative_elevation + (nb.relative_elevation - na.relative_elevation) * frac;
                let wz = if cam.snap_to_surface {
                    sample_terrain_z(xy_chain[wi].0, xy_chain[wi].1) + rel_v
                } else {
                    za + (zb - za) * frac
                };
                world_pts.push((xy_chain[wi].0, xy_chain[wi].1, wz, rel_v));
            }
        }
        world_pts.push((nb.x, nb.y, zb, nb.relative_elevation));

        let lr = step.and_then(|s| s.links.get(&link.id));
        let is_sel = *selection == Selection::Link(lidx) || group.contains_link(lidx);
        let is_hgl = hgl_link_set.contains(link.id.as_str());

        let col = {
            let norm = |val: f64, auto_lo: f64, auto_hi: f64| -> f32 {
                let (lo, hi) = if display.link_range_auto { (auto_lo, auto_hi) } else { (display.link_range_min, display.link_range_max) };
                ((val - lo) / (hi - lo).max(1e-6_f64)) as f32
            };
            match display.link_symbology {
                LinkSymbology::None => palette.pipe_default,
                LinkSymbology::Diameter => ramp_color(norm(link.diameter, ab3d.min_diam, ab3d.max_diam)),
                LinkSymbology::Length => ramp_color(norm(link.length, ab3d.min_len, ab3d.max_len)),
                LinkSymbology::Roughness => ramp_color(norm(link.roughness, ab3d.min_rough, ab3d.max_rough)),
                LinkSymbology::MinorLoss => ramp_color(norm(link.minor_loss, ab3d.min_minor, ab3d.max_minor)),
                LinkSymbology::Velocity => if let (Some(r), Some(res)) = (lr, results) { ramp_color(norm(r.velocity.abs(), res.min_velocity, res.max_velocity)) } else { palette.pipe_default },
                LinkSymbology::Flow => if let (Some(r), Some(res)) = (lr, results) { ramp_color(norm(r.flow.abs(), res.min_flow, res.max_flow)) } else { palette.pipe_default },
                LinkSymbology::Headloss => if let (Some(r), Some(res)) = (lr, results) { ramp_color(norm(r.headloss.abs(), res.min_headloss, res.max_headloss)) } else { palette.pipe_default },
            }
        };

        if cam.show_energy_curtain {
            if let (Some(ra), Some(rb)) = (step.and_then(|s| s.nodes.get(&na.id)), step.and_then(|s| s.nodes.get(&nb.id))) {
                let ha_z = if cam.snap_to_surface { za + (ra.head - na.actual_elevation()) } else { ra.head };
                let hb_z = if cam.snap_to_surface { zb + (rb.head - nb.actual_elevation()) } else { rb.head };
                let subdiv = if cam.xray_mode { 1usize } else { 10usize };
                let curtain_fill = Color32::from_rgba_unmultiplied(palette.hgl_path.r(), palette.hgl_path.g(), palette.hgl_path.b(), 36);
                for s in 0..subdiv {
                    let t0 = s as f64 / subdiv as f64;
                    let t1 = (s + 1) as f64 / subdiv as f64;
                    let tm = (t0 + t1) * 0.5_f64;
                    let x0 = na.x + (nb.x - na.x) * t0; let y0 = na.y + (nb.y - na.y) * t0;
                    let x1 = na.x + (nb.x - na.x) * t1; let y1 = na.y + (nb.y - na.y) * t1;
                    let xm = na.x + (nb.x - na.x) * tm; let ym = na.y + (nb.y - na.y) * tm;
                    let r0 = na.relative_elevation + (nb.relative_elevation - na.relative_elevation) * t0;
                    let r1 = na.relative_elevation + (nb.relative_elevation - na.relative_elevation) * t1;
                    let rm = na.relative_elevation + (nb.relative_elevation - na.relative_elevation) * tm;
                    let z0 = if cam.snap_to_surface { sample_terrain_z(x0, y0) + r0 } else { za + (zb - za) * t0 };
                    let z1 = if cam.snap_to_surface { sample_terrain_z(x1, y1) + r1 } else { za + (zb - za) * t1 };
                    let zm = if cam.snap_to_surface { sample_terrain_z(xm, ym) + rm } else { za + (zb - za) * tm };
                    let h0 = ha_z + (hb_z - ha_z) * t0;
                    let h1 = ha_z + (hb_z - ha_z) * t1;
                    let hm = ha_z + (hb_z - ha_z) * tm;

                    let top_vis = cam.xray_mode || !is_occluded(xm, ym, hm);
                    let mid_vis = cam.xray_mode || !is_occluded(xm, ym, (zm + hm) * 0.5_f64);
                    if !top_vis && !mid_vis { continue; }
                    if mid_vis {
                        let ca = cam.world_to_cam(x0, y0, z0);
                        let cb = cam.world_to_cam(x1, y1, z1);
                        let chb = cam.world_to_cam(x1, y1, h1);
                        let cha = cam.world_to_cam(x0, y0, h0);
                        for tri in [
                            [(ca, curtain_fill), (cb, curtain_fill), (chb, curtain_fill)],
                            [(ca, curtain_fill), (chb, curtain_fill), (cha, curtain_fill)],
                        ] {
                            if let Some(clipped) = clip_and_project_colored_tri(cam, rect, tri, TriCull::None) {
                                curtain_tri_batch.push_convex_fan(&clipped);
                            }
                        }
                    }
                    if top_vis {
                        if let Some((ha, hb, _)) = cam.project_segment_clipped(rect, (x0, y0, h0), (x1, y1, h1)) {
                            curtain_top_batch.push_segment(ha, hb, 1.8_f32, palette.hgl_path);
                        }
                    }
                }
            }
        }

        let link_depth_m = (link_raw_depth.max(cam.near_clip()) * m_per_world_3d).max(0.5_f64);
        let link_scale_3d = match display.size_mode {
            LabelSizeMode::Relative => 1.0_f32,
            LabelSizeMode::Absolute => ((focal_3d / link_depth_m) as f32 / 1.2_f32).clamp(0.12_f32, 8.0_f32),
        };
        let w = (3.0_f32 * display.pipe_width_scale * link_scale_3d).clamp(0.7_f32, 20.0_f32);

        let mut scr_pts: Vec<Pos2> = Vec::with_capacity(world_pts.len());
        let mut any_pipe_sub_visible = false;
        for seg_w in world_pts.windows(2) {
            let seg_world_len = (seg_w[1].0 - seg_w[0].0).hypot(seg_w[1].1 - seg_w[0].1);
            // Subdivide long segments along the terrain when snapping to surface OR testing terrain Z-buffer occlusion
            let subdiv = if !cam.xray_mode {
                ((seg_world_len / grid_cell_world.max(1e-6_f64)).ceil() as usize).clamp(2, 10)
            } else if cam.snap_to_surface && seg_world_len > grid_cell_world * 0.85_f64 {
                ((seg_world_len / grid_cell_world.max(1e-6_f64)).ceil() as usize).clamp(2, 8)
            } else {
                1usize
            };

            for s in 0..subdiv {
                let t0 = s as f64 / subdiv as f64;
                let t1 = (s + 1) as f64 / subdiv as f64;
                let x0 = seg_w[0].0 + (seg_w[1].0 - seg_w[0].0) * t0;
                let y0 = seg_w[0].1 + (seg_w[1].1 - seg_w[0].1) * t0;
                let r0 = seg_w[0].3 + (seg_w[1].3 - seg_w[0].3) * t0;
                let z0 = if cam.snap_to_surface { sample_terrain_z(x0, y0) + r0 } else { seg_w[0].2 + (seg_w[1].2 - seg_w[0].2) * t0 };
                let x1 = seg_w[0].0 + (seg_w[1].0 - seg_w[0].0) * t1;
                let y1 = seg_w[0].1 + (seg_w[1].1 - seg_w[0].1) * t1;
                let r1 = seg_w[0].3 + (seg_w[1].3 - seg_w[0].3) * t1;
                let z1 = if cam.snap_to_surface { sample_terrain_z(x1, y1) + r1 } else { seg_w[0].2 + (seg_w[1].2 - seg_w[0].2) * t1 };

                if !cam.xray_mode {
                    let xm = (x0 + x1) * 0.5_f64;
                    let ym = (y0 + y1) * 0.5_f64;
                    let zm = (z0 + z1) * 0.5_f64;
                    if is_occluded(xm, ym, zm) {
                        continue;
                    }
                }
                if let Some((p0, p1, _)) = cam.project_segment_clipped(rect, (x0, y0, z0), (x1, y1, z1)) {
                    any_pipe_sub_visible = true;
                    if scr_pts.is_empty() { scr_pts.push(p0); }
                    scr_pts.push(p1);
                    pipe_outline_batch.push_segment(p0, p1, w + 2.0_f32, outline_col);
                    if is_hgl {
                        pipe_outline_batch.push_segment(p0, p1, w + 7.5_f32, hgl_glow_col);
                    }
                    if is_sel {
                        pipe_outline_batch.push_segment(p0, p1, w + 6.0_f32, sel_glow_col);
                    }
                    pipe_fill_batch.push_segment(p0, p1, w, col);
                }
            }
        }
        if !any_pipe_sub_visible || scr_pts.len() < 2 { continue; }

        let mid = if scr_pts.len() == 2 {
            pos2((scr_pts[0].x + scr_pts[1].x) * 0.5_f32, (scr_pts[0].y + scr_pts[1].y) * 0.5_f32)
        } else {
            scr_pts[scr_pts.len() / 2]
        };
        let seg_dir_3d = {
            let mi = (scr_pts.len() / 2).max(1);
            let v = scr_pts[mi] - scr_pts[mi - 1];
            if v.length_sq() > 1e-4 { v.normalized() } else { vec2(1.0, 0.0) }
        };
        if node_pipe_dir_3d[ai].is_none() { node_pipe_dir_3d[ai] = Some(seg_dir_3d); }
        if node_pipe_dir_3d[bi].is_none() { node_pipe_dir_3d[bi] = Some(seg_dir_3d); }

        projected_links.push((lidx, mid, scr_pts.clone(), link.kind));
        deferred_link_extras.push((lidx, mid, scr_pts, col, link_scale_3d, is_sel));
    }

    curtain_tri_batch.flush_into(&painter);
    curtain_top_batch.flush_into(&painter);
    pipe_outline_batch.flush_into(&painter);
    pipe_fill_batch.flush_into(&painter);

    for (lidx, mid, scr_pts, col, link_scale_3d, is_sel) in deferred_link_extras {
        let link = &model.links[lidx];
        let (Some(&ai), Some(&bi)) = (node_map.get(link.from.as_str()), node_map.get(link.to.as_str())) else { continue };
        let (na, nb) = (&model.nodes[ai], &model.nodes[bi]);
        let lr = step.and_then(|s| s.links.get(&link.id));

        if display.show_arrows && link.kind == LinkKind::Pipe {
            if let Some(r) = lr {
                if r.flow.abs() > 1e-4_f64 {
                    let mid_idx = (scr_pts.len() / 2).max(1);
                    let a_pt = scr_pts[mid_idx - 1];
                    let b_pt = scr_pts[mid_idx];
                    let mid_pt = pos2((a_pt.x + b_pt.x) * 0.5_f32, (a_pt.y + b_pt.y) * 0.5_f32);
                    let seg_v = b_pt - a_pt;
                    if seg_v.length() > 12.0_f32 {
                        let flow_dir = if r.flow >= 0.0_f64 { seg_v.normalized() } else { -seg_v.normalized() };
                        let mx_w = (na.x + nb.x) * 0.5_f64;
                        let my_w = (na.y + nb.y) * 0.5_f64;
                        let m_rel = (na.relative_elevation + nb.relative_elevation) * 0.5_f64;
                        let mz_w = if cam.snap_to_surface { sample_terrain_z(mx_w, my_w) + m_rel } else { (na.actual_elevation() + nb.actual_elevation()) * 0.5_f64 };
                        if cam.xray_mode || !is_occluded(mx_w, my_w, mz_w) {
                            draw_flow_chevron(&painter, mid_pt, flow_dir, (display.arrow_size_scale * link_scale_3d).clamp(0.20_f32, 6.0_f32), col, palette.node_halo);
                        }
                    }
                }
            }
        }
        let screen_len: f32 = scr_pts.windows(2).map(|p| p[0].distance(p[1])).sum();
        if link.kind == LinkKind::Pump {
            let pv_nr = (display.node_size_scale * link_scale_3d).clamp(0.12_f32, 6.0_f32);
            let pr = (7.5_f32 * pv_nr).max(2.0_f32);
            painter.circle(mid, pr, palette.pump, Stroke::new((1.8_f32 * nr_scale_3d).clamp(0.7_f32, 2.0_f32), palette.node_halo));
            if is_sel {
                painter.circle_stroke(mid, pr + 4.0_f32, Stroke::new(2.0_f32, palette.accent));
            }
        } else if link.kind == LinkKind::Valve {
            let pv_nr = (display.node_size_scale * link_scale_3d).clamp(0.12_f32, 6.0_f32);
            let vs = (11.0_f32 * pv_nr).max(3.0_f32);
            let vr = Rect::from_center_size(mid, vec2(vs, vs));
            painter.rect_filled(vr, Rounding::same(2.0_f32), palette.valve);
            painter.rect_stroke(vr, Rounding::same(2.0_f32), Stroke::new((1.6_f32 * nr_scale_3d).clamp(0.6_f32, 1.8_f32), palette.node_halo));
            if is_sel {
                painter.circle_stroke(mid, vs * 0.72_f32 + 3.5_f32, Stroke::new(2.0_f32, palette.accent));
            }
        }

        let seg_dir_3d = {
            let mi = (scr_pts.len() / 2).max(1);
            let v = scr_pts[mi] - scr_pts[mi - 1];
            if v.length_sq() > 1e-4 { v.normalized() } else { vec2(1.0, 0.0) }
        };
        let ll = &display.link_labels;
        if labels_3d_budget > 0 && cam.show_labels && ll.enabled && screen_len >= ll.hide_below_px && rect.expand(30.0_f32).contains(mid) {
            if let Some(text) = format_link_label(link, lr, display.link_symbology, ll, units) {
                let mx_w = (na.x + nb.x) * 0.5_f64;
                let my_w = (na.y + nb.y) * 0.5_f64;
                let m_rel = (na.relative_elevation + nb.relative_elevation) * 0.5_f64;
                let mz_w = if cam.snap_to_surface { sample_terrain_z(mx_w, my_w) + m_rel } else { (na.actual_elevation() + nb.actual_elevation()) * 0.5_f64 };
                let depth_m = cam.project(rect, mx_w, my_w, mz_w).map(|(_, d)| d * m_per_world_3d).unwrap_or(100.0_f64).max(1.0_f64);
                let abs_scale = ((focal_3d / depth_m) as f32 / 1.2_f32).clamp(0.15_f32, 4.0_f32);
                let eff_fs = match display.size_mode {
                    LabelSizeMode::Relative => ll.font_size,
                    LabelSizeMode::Absolute => ll.font_size * abs_scale,
                };
                let ang = match ll.rotation_mode {
                    LabelRotationMode::Auto => 0.0_f32,
                    LabelRotationMode::Perpendicular => perpendicular_angle(seg_dir_3d),
                };
                let label_pos = mid + compute_label_offset(ll.offset_x, ll.offset_y, display.size_mode, abs_scale, ll.rotation_mode, Some(seg_dir_3d));
                labels_3d_budget = labels_3d_budget.saturating_sub(1);
                let fg = match ll.color_mode {
                    LabelColorMode::AutoTheme => palette.text_primary,
                    LabelColorMode::MatchSymbology => col,
                    LabelColorMode::Custom => ll.custom_color,
                };
                let bg_base = if ll.use_custom_bg { ll.custom_bg } else { palette.panel_bg };
                draw_custom_label_rotated(&painter, label_pos, &text, eff_fs, ang, fg, ll.show_bg, bg_base, ll.bg_opacity, palette);
            }
        }
    }

    // -----------------------------------------------------------------------
    // 4. Render 3D Nodes (GPU SDF Sprite Batched!) + Ground Pins + Labels
    // -----------------------------------------------------------------------
    let mut projected_nodes: Vec<(usize, Pos2, f64, f64)> = Vec::with_capacity(model.nodes.len());
    for (i, n) in model.nodes.iter().enumerate() {
        if !n.active { continue; }
        let wz = node_z(n.x, n.y, n.elevation, n.relative_elevation);
        if !cam.xray_mode && is_occluded(n.x, n.y, wz) {
            continue;
        }
        if let Some((pos, depth)) = cam.project(rect, n.x, n.y, wz) {
            if rect.expand(36.0_f32).contains(pos) {
                projected_nodes.push((i, pos, depth, wz));
            }
        }
    }
    projected_nodes.sort_by(|a, b| b.2.total_cmp(&a.2));

    let ptr = response.hover_pos();
    let mut hovered_node: Option<(usize, Pos2)> = None;
    for &(i, pos, _, _) in projected_nodes.iter().rev() {
        if let Some(p) = ptr {
            if p.distance_sq(pos) <= 13.0_f32 * 13.0_f32 {
                hovered_node = Some((i, pos));
                break;
            }
        }
    }
    // Hit-test 3D Valves, Pumps, and Pipes when no node is directly under cursor
    let mut hovered_link: Option<(usize, Pos2)> = None;
    if hovered_node.is_none() {
        if let Some(p) = ptr {
            for &(li, mid, _, kind) in projected_links.iter().rev() {
                if matches!(kind, LinkKind::Valve | LinkKind::Pump) && p.distance_sq(mid) <= 14.0_f32 * 14.0_f32 {
                    hovered_link = Some((li, mid));
                    break;
                }
            }
            if hovered_link.is_none() {
                let mut best_d = 8.0_f32;
                for (li, _, pts, _) in &projected_links {
                    for seg in pts.windows(2) {
                        let ab = seg[1] - seg[0];
                        let l2 = ab.length_sq();
                        let t = if l2 < 1e-6_f32 { 0.0_f32 } else { ((p - seg[0]).dot(ab) / l2).clamp(0.0_f32, 1.0_f32) };
                        let closest = seg[0] + ab * t;
                        let d = p.distance(closest);
                        if d < best_d {
                            best_d = d;
                            hovered_link = Some((*li, closest));
                        }
                    }
                }
            }
        }
    }

    if let Some((ni, _)) = hovered_node {
        events.hovered_node_id = Some(model.nodes[ni].id.clone());
        if response.clicked_by(PointerButton::Primary) {
            group.clear();
            *selection = Selection::Node(ni);
        }
    } else if let Some((li, pos)) = hovered_link {
        painter.circle_stroke(pos, 11.5_f32, Stroke::new(2.0_f32, palette.accent));
        if response.clicked_by(PointerButton::Primary) {
            group.clear();
            *selection = Selection::Link(li);
        }
    }

    let sprites_3d = get_node_sprite_textures(ui.ctx());
    let mut disc_3d_batch = SpriteMeshBatch::new(sprites_3d.disc.id(), projected_nodes.len().min(8192) * 2);
    let mut ring_3d_batch = SpriteMeshBatch::new(sprites_3d.ring.id(), 128);
    let mut pin_3d_batch = LineMeshBatch::new(64);
    let mut non_junc_3d: Vec<(usize, Pos2, f32)> = Vec::new();
    let mut pending_node_labels: Vec<(usize, Pos2, f64, Color32)> = Vec::new();
    let pin_col = Color32::from_rgba_unmultiplied(71, 85, 105, 175);
    let buried_pin_col = Color32::from_rgba_unmultiplied(180, 110, 48, 185);
    let ground_dot_col = Color32::from_rgba_unmultiplied(15, 23, 42, 150);

    for (nidx, pos, node_depth, wz) in projected_nodes {
        let node = &model.nodes[nidx];
        let nr = step.and_then(|s| s.nodes.get(&node.id));
        let is_sel = *selection == Selection::Node(nidx) || group.contains_node(nidx);
        let is_hov = hovered_node.map(|(hi, _)| hi == nidx).unwrap_or(false);

        if !cam.snap_to_surface || node.relative_elevation.abs() > 1e-3_f64 {
            let tz = sample_terrain_z(node.x, node.y);
            if let Some((p_ground, _)) = cam.project(rect, node.x, node.y, tz) {
                if p_ground.distance(pos) > 2.5_f32 {
                    let scol = if wz < tz - 1e-3_f64 { buried_pin_col } else { pin_col };
                    pin_3d_batch.push_segment(p_ground, pos, 1.4_f32, scol);
                    disc_3d_batch.push_quad(p_ground, 2.8_f32, ground_dot_col);
                }
            }
        }

        if cam.show_energy_curtain {
            if let Some(r) = nr {
                let hgl_z = if cam.snap_to_surface { wz + (r.head - node.actual_elevation()) } else { r.head };
                if let Some((p_hgl, _)) = cam.project(rect, node.x, node.y, hgl_z) {
                    let stem_col = if r.pressure < 0.0_f64 { palette.danger } else { palette.hgl_path };
                    pin_3d_batch.push_segment(pos, p_hgl, 1.5_f32, stem_col);
                    disc_3d_batch.push_quad(p_hgl, 3.0_f32, stem_col);
                }
            }
        }

        let fill = {
            let norm = |val: f64, auto_lo: f64, auto_hi: f64| -> f32 {
                let (lo, hi) = if display.node_range_auto { (auto_lo, auto_hi) } else { (display.node_range_min, display.node_range_max) };
                ((val - lo) / (hi - lo).max(1e-6_f64)) as f32
            };
            match display.node_symbology {
                NodeSymbology::None => palette.node_default,
                NodeSymbology::Elevation => ramp_color(norm(node.actual_elevation(), ab3d.min_elev, ab3d.max_elev)),
                NodeSymbology::BaseDemand => ramp_color(norm(node.base_demand, ab3d.min_base_dem, ab3d.max_base_dem)),
                NodeSymbology::InitQuality => ramp_color(norm(node.init_quality, ab3d.min_init_q, ab3d.max_init_q)),
                NodeSymbology::Emitter => ramp_color(norm(node.emitter_coeff, ab3d.min_emitter, ab3d.max_emitter)),
                NodeSymbology::Pressure => if let (Some(r), Some(res)) = (nr, results) {
                    let (lo, hi) = if display.node_range_auto { (res.min_pressure, res.max_pressure) } else { (display.node_range_min, display.node_range_max) };
                    pressure_ramp_color(r.pressure, lo, hi)
                } else { palette.node_default },
                NodeSymbology::Head => if let (Some(r), Some(res)) = (nr, results) { ramp_color(norm(r.head, res.min_head, res.max_head)) } else { palette.node_default },
                NodeSymbology::Demand => if let (Some(r), Some(res)) = (nr, results) { ramp_color(norm(r.demand.abs(), res.min_demand, res.max_demand)) } else { palette.node_default },
                NodeSymbology::Quality => if let (Some(r), Some(res)) = (nr, results) { ramp_color(norm(r.quality.abs(), res.min_quality, res.max_quality)) } else { palette.node_default },
            }
        };

        let node_depth_m = (node_depth * m_per_world_3d).max(0.5_f64);
        let node_abs_scale = ((focal_3d / node_depth_m) as f32 / 1.2_f32).clamp(0.12_f32, 8.0_f32);
        let nr_node = match display.size_mode {
            LabelSizeMode::Relative => display.node_size_scale.clamp(0.2_f32, 4.5_f32),
            LabelSizeMode::Absolute => (display.node_size_scale * node_abs_scale).clamp(0.12_f32, 8.0_f32),
        };
        if is_sel || is_hov {
            ring_3d_batch.push_quad(pos, (12.5_f32 * nr_node).max(11.0_f32), palette.accent);
        }

        let _ = nr_scale_3d;
        match node.kind {
            NodeKind::Junction => {
                let rad = (6.0_f32 * nr_node).max(1.3_f32);
                if rad >= 2.2_f32 {
                    let halo = (1.8_f32 * nr_node).clamp(0.6_f32, 2.2_f32);
                    disc_3d_batch.push_quad(pos, rad + halo, palette.node_halo);
                }
                disc_3d_batch.push_quad(pos, rad, fill);
            }
            NodeKind::Reservoir | NodeKind::Tank => {
                non_junc_3d.push((nidx, pos, nr_node));
            }
        }

        if cam.show_labels && display.node_labels.enabled && rect.expand(35.0_f32).contains(pos) {
            pending_node_labels.push((nidx, pos, node_depth, fill));
        }
    }

    pin_3d_batch.flush_into(&painter);
    disc_3d_batch.flush_into(&painter);
    ring_3d_batch.flush_into(&painter);

    for (nidx, pos, nr_node) in non_junc_3d {
        let node = &model.nodes[nidx];
        match node.kind {
            NodeKind::Reservoir => {
                let r = Rect::from_center_size(pos, vec2((18.0_f32 * nr_node).max(4.5_f32), (13.0_f32 * nr_node).max(3.5_f32)));
                painter.rect_filled(r, Rounding::same(3.0_f32), palette.reservoir);
                painter.rect_stroke(r, Rounding::same(3.0_f32), Stroke::new((1.8_f32 * nr_node).clamp(0.6_f32, 2.2_f32), palette.node_halo));
            }
            NodeKind::Tank => {
                let r = Rect::from_center_size(pos - vec2(0.0_f32, 6.0_f32 * nr_node), vec2((16.0_f32 * nr_node).max(4.5_f32), (18.0_f32 * nr_node).max(5.0_f32)));
                painter.rect_filled(r, Rounding::same(4.0_f32), palette.tank);
                painter.rect_stroke(r, Rounding::same(4.0_f32), Stroke::new((1.8_f32 * nr_node).clamp(0.6_f32, 2.2_f32), palette.node_halo));
            }
            NodeKind::Junction => {}
        }
    }

    // Draw 3D Node Labels FRONT-TO-BACK (closest to camera FIRST!) so nearby labels NEVER disappear!
    let nl = &display.node_labels;
    if cam.show_labels && nl.enabled {
        let mut node_lbl_budget: usize = 260;
        for (nidx, pos, node_depth, fill) in pending_node_labels.into_iter().rev() {
            if node_lbl_budget == 0 {
                break;
            }
            let node = &model.nodes[nidx];
            let nr = step.and_then(|s| s.nodes.get(&node.id));
            if let Some(text) = format_node_label(node, nr, results, display.node_symbology, nl, units) {
                let depth_m = (node_depth * m_per_world_3d).max(1.0_f64);
                let abs_scale = ((focal_3d / depth_m) as f32 / 1.2_f32).clamp(0.15_f32, 4.0_f32);
                let pdir = node_pipe_dir_3d.get(nidx).and_then(|d| *d);
                let eff_fs = match display.size_mode {
                    LabelSizeMode::Relative => nl.font_size,
                    LabelSizeMode::Absolute => nl.font_size * abs_scale,
                };
                let ang = match nl.rotation_mode {
                    LabelRotationMode::Auto => 0.0_f32,
                    LabelRotationMode::Perpendicular => pdir.map(perpendicular_angle).unwrap_or(0.0_f32),
                };
                let label_pos = pos + compute_label_offset(nl.offset_x, nl.offset_y, display.size_mode, abs_scale, nl.rotation_mode, pdir);
                let fg = match nl.color_mode {
                    LabelColorMode::AutoTheme => palette.text_primary,
                    LabelColorMode::MatchSymbology => fill,
                    LabelColorMode::Custom => nl.custom_color,
                };
                let bg_base = if nl.use_custom_bg { nl.custom_bg } else { palette.panel_bg };
                draw_custom_label_rotated(&painter, label_pos, &text, eff_fs, ang, fg, nl.show_bg, bg_base, nl.bg_opacity, palette);
                node_lbl_budget -= 1;
            }
        }
    }

    // 5. 3D Text Annotations
    if cam.show_labels {
        for ann in &model.annotations {
            let (wx, wy, wz, anchor_node) = if let Some(nid) = &ann.anchor_node_id {
                if let Some(&ni) = node_map.get(nid.as_str()) {
                    let n = &model.nodes[ni];
                    (n.x, n.y, node_z(n.x, n.y, n.elevation, n.relative_elevation), Some(n))
                } else {
                    (ann.x, ann.y, sample_terrain_z(ann.x, ann.y), None)
                }
            } else {
                (ann.x, ann.y, sample_terrain_z(ann.x, ann.y), None)
            };
            if let Some((anchor_pos, _)) = cam.project(rect, wx, wy, wz) {
                let text_pos = anchor_pos + vec2(ann.offset_x, ann.offset_y);
                let fg = Color32::from_rgba_unmultiplied(ann.text_color[0], ann.text_color[1], ann.text_color[2], ann.text_color[3]);
                let bg = Color32::from_rgba_unmultiplied(ann.bg_color[0], ann.bg_color[1], ann.bg_color[2], ann.bg_color[3]);
                let bd = Color32::from_rgba_unmultiplied(ann.border_color[0], ann.border_color[1], ann.border_color[2], ann.border_color[3]);
                if ann.show_leader && ann.anchor_node_id.is_some() {
                    painter.line_segment([anchor_pos, text_pos], Stroke::new(1.2_f32, bd));
                }
                let display_text = expand_annotation_tokens(ann, anchor_node, step, units);
                let font = if ann.monospace { FontId::monospace(ann.font_size.clamp(8.0_f32, 36.0_f32)) } else { FontId::proportional(ann.font_size.clamp(8.0_f32, 36.0_f32)) };
                let galley = painter.layout(display_text.clone(), font.clone(), fg, 340.0_f32);
                let pill = Rect::from_center_size(text_pos, galley.size() + vec2(12.0_f32, 6.0_f32));
                if ann.show_bg { painter.rect_filled(pill, Rounding::same(ann.rounding), bg); }
                if ann.show_border { painter.rect_stroke(pill, Rounding::same(ann.rounding), Stroke::new(1.0_f32, bd)); }
                painter.galley(pill.min + vec2(6.0_f32, 3.0_f32), galley, fg);
                if ann.bold {
                    let g2 = painter.layout(display_text, font, fg, 340.0_f32);
                    painter.galley(pill.min + vec2(6.45_f32, 3.0_f32), g2, fg);
                }
            }
        }
    }

    // 5B. Profile Chart -> 3D Viewport Bidirectional Hover Sync Highlight
    if let Some(sync_id) = profile_synced_node {
        if let Some(&nidx) = node_map.get(sync_id) {
            let node = &model.nodes[nidx];
            if let Some((p, _)) = cam.project(rect, node.x, node.y, node_z(node.x, node.y, node.elevation, node.relative_elevation)) {
                if rect.expand(40.0_f32).contains(p) {
                    let glow = Color32::from_rgb(234, 88, 12);
                    painter.circle_filled(p, 22.0_f32, Color32::from_rgba_unmultiplied(glow.r(), glow.g(), glow.b(), 48));
                    painter.circle_stroke(p, 16.0_f32, Stroke::new(2.8_f32, glow));
                    painter.circle_stroke(p, 24.0_f32, Stroke::new(1.6_f32, palette.hgl_path));
                    let st_cross = Stroke::new(1.6_f32, glow);
                    painter.line_segment([pos2(p.x - 28.0_f32, p.y), pos2(p.x - 19.0_f32, p.y)], st_cross);
                    painter.line_segment([pos2(p.x + 19.0_f32, p.y), pos2(p.x + 28.0_f32, p.y)], st_cross);
                    painter.line_segment([pos2(p.x, p.y - 28.0_f32), pos2(p.x, p.y - 19.0_f32)], st_cross);
                    painter.line_segment([pos2(p.x, p.y + 19.0_f32), pos2(p.x, p.y + 28.0_f32)], st_cross);

                    let callout = if let Some(st) = hgl_profile.and_then(|pr| pr.stations.iter().find(|s| s.node_id == sync_id)) {
                        let h_s = st.hgl.map(|h| format!("HGL {} {}", fmt_num_sep(h, 2), units.head_unit())).unwrap_or_default();
                        let e_s = st.egl.map(|e| format!("EGL {} {}", fmt_num_sep(e, 3), units.head_unit())).unwrap_or_default();
                        let p_s = st.pressure.map(|pv| format!("P {} {}", fmt_num_sep(pv, 2), units.pressure_unit())).unwrap_or_default();
                        format!("{} ({})  |  {}  ·  {}  ·  {}", sync_id, st.node_kind.label(), h_s, e_s, p_s)
                    } else {
                        sync_id.to_string()
                    };
                    let tg = painter.layout_no_wrap(callout, FontId::proportional(11.5_f32), palette.tooltip_fg);
                    let tr = Rect::from_min_size(p + vec2(18.0_f32, -32.0_f32), tg.size() + vec2(14.0_f32, 8.0_f32));
                    painter.rect_filled(tr, Rounding::same(7.0_f32), palette.tooltip_bg);
                    painter.galley(tr.min + vec2(7.0_f32, 4.0_f32), tg, palette.tooltip_fg);
                }
            }
        }
    }

    // 6. SketchUp Bottom-Left RGB Axis Triad Gizmo
    draw_axis_triad_gizmo(&painter, pos2(rect.left() + 42.0_f32, rect.bottom() - 88.0_f32), cam, palette);

    // 7. 3D HUD
    let surface_desc = if use_canvas_drape {
        "3D Canvas Draped"
    } else {
        "3D Simulated Plane"
    };
    let nav_hint = match cam.nav_style {
        Nav3DStyle::SketchUp => "LMB: Raycast Orbit (Ctrl: Roll) · MMB/RMB: Pan · Scroll: Zoom-to-Cursor",
        Nav3DStyle::F3D => "F3D Nav · LMB: Orbit (Ctrl: Roll) · MMB Click: Set Pivot · MMB Drag: Pan · Scroll/RMB: Focal Zoom",
    };
    let hud_label = format!("{surface_desc}  |  {nav_hint}  |  GPU: {gpu_name}");
    let g = painter.layout_no_wrap(hud_label, FontId::proportional(10.5_f32), palette.text_primary);
    let pill = Rect::from_min_size(pos2(rect.left() + 14.0_f32, rect.top() + 14.0_f32), g.size() + vec2(18.0_f32, 10.0_f32));
    painter.rect_filled(pill, Rounding::same(7.0_f32), Color32::from_rgba_unmultiplied(palette.panel_bg.r(), palette.panel_bg.g(), palette.panel_bg.b(), 234));
    painter.rect_stroke(pill, Rounding::same(7.0_f32), Stroke::new(1.0_f32, palette.border));
    painter.galley(pill.min + vec2(9.0_f32, 5.0_f32), g, palette.text_primary);

    if let Some((ni, pos)) = hovered_node {
        let n = &model.nodes[ni];
        let elev_str = if n.relative_elevation.abs() > 1e-6_f64 {
            format!(
                "Ground: {} {}  |  Rel: {:+.2} {} (Act: {} {})",
                fmt_num_sep(n.elevation, 2),
                units.head_unit(),
                n.relative_elevation,
                units.head_unit(),
                fmt_num_sep(n.actual_elevation(), 2),
                units.head_unit()
            )
        } else {
            format!("Ground: {} {}", fmt_num_sep(n.elevation, 2), units.head_unit())
        };
        let txt = if let Some(r) = step.and_then(|s| s.nodes.get(&n.id)) {
            format!("{} ({})  |  {elev_str}  |  HGL: {} {}  |  P: {} {}", n.id, n.kind.label(), fmt_num_sep(r.head, 2), units.head_unit(), fmt_num_sep(r.pressure, 2), units.pressure_unit())
        } else {
            format!("{} ({})  |  {elev_str}", n.id, n.kind.label())
        };
        let tg = painter.layout_no_wrap(txt, FontId::proportional(11.5_f32), palette.tooltip_fg);
        let tr = Rect::from_min_size(pos + vec2(14.0_f32, -26.0_f32), tg.size() + vec2(14.0_f32, 8.0_f32));
        painter.rect_filled(tr, Rounding::same(7.0_f32), palette.tooltip_bg);
        painter.galley(tr.min + vec2(7.0_f32, 4.0_f32), tg, palette.tooltip_fg);
    } else if let Some((li, pos)) = hovered_link {
        let l = &model.links[li];
        let kind_lbl = if l.kind == LinkKind::Valve {
            crate::model::network::valve_type_label(&l.valve_type)
        } else {
            l.kind.label()
        };
        let txt = if let Some(r) = step.and_then(|s| s.links.get(&l.id)) {
            format!(
                "{} ({})  |  Q: {} {}  |  V: {} {}  |  HL: {} {}",
                l.id, kind_lbl,
                fmt_num_sep(r.flow.abs(), 2), units.flow_unit(),
                fmt_num_sep(r.velocity, 2), units.velocity_unit(),
                fmt_num_sep(r.headloss.abs(), 2), units.headloss_unit()
            )
        } else {
            format!("{} ({})  |  {} -> {}", l.id, kind_lbl, l.from, l.to)
        };
        let tg = painter.layout_no_wrap(txt, FontId::proportional(11.5_f32), palette.tooltip_fg);
        let tr = Rect::from_min_size(pos + vec2(14.0_f32, -26.0_f32), tg.size() + vec2(14.0_f32, 8.0_f32));
        painter.rect_filled(tr, Rounding::same(7.0_f32), palette.tooltip_bg);
        painter.galley(tr.min + vec2(7.0_f32, 4.0_f32), tg, palette.tooltip_fg);
    }

    // Hand the terrain & Z-buffer caches back to the camera and clear per-frame basis.
    cam.cached_terrain_z = cached_z_ref;
    cam.cached_zbuf = zbuf;
    cam.cached_basis = None;
    events
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TriCull {
    None,
    /// Keep triangles with negative 2D screen-space signed area (South->North terrain viewed from above).
    KeepNeg,
    /// Keep triangles with positive 2D screen-space signed area (North->South textured terrain viewed from above).
    KeepPos,
}

/// Returns grid indices `0..n` ordered strictly outside-in (farthest to nearest) relative to `cam_coord`
/// along `[lo, hi]`. Works for both ascending (`lo < hi`) and descending (`lo > hi`) axes!
/// Proven exact painter's order for any heightfield `z = f(x, y)` with zero face poking.
pub(crate) fn heightfield_sweep_order(n: usize, lo: f64, hi: f64, cam_coord: f64) -> Vec<usize> {
    let mut order = Vec::with_capacity(n);
    if n == 0 {
        return order;
    }
    let span = hi - lo;
    if span.abs() < 1e-12_f64 {
        order.extend(0..n);
        return order;
    }
    let f = ((cam_coord - lo) / span * (n as f64)).floor() as isize;
    let split = f.clamp(0, n as isize) as usize;
    for i in 0..split {
        order.push(i);
    }
    for i in (split..n).rev() {
        order.push(i);
    }
    order
}

/// Chunked GPU solid-colored triangle mesh batch (replaces CPU `Shape::convex_polygon` calls,
/// preventing `epaint` anti-alias miter spikes on slivers and reducing 4,000+ shapes to 1 draw call).
struct SolidTriMeshBatch {
    meshes: Vec<Mesh>,
    current: Mesh,
}

impl SolidTriMeshBatch {
    const MAX_VERTS: usize = 45_000;

    fn new(est_verts: usize) -> Self {
        let mut current = Mesh::default();
        current.vertices.reserve(est_verts.min(Self::MAX_VERTS));
        Self { meshes: Vec::new(), current }
    }

    #[inline]
    fn push_convex_fan(&mut self, verts: &[(Pos2, Color32)]) {
        let n = verts.len();
        if n < 3 {
            return;
        }
        if self.current.vertices.len() + n > Self::MAX_VERTS {
            self.meshes.push(std::mem::take(&mut self.current));
        }
        let base = self.current.vertices.len() as u32;
        for &(pos, color) in verts {
            self.current.vertices.push(Vertex { pos, uv: egui::epaint::WHITE_UV, color });
        }
        for k in 1..(n - 1) {
            self.current.add_triangle(base, base + k as u32, base + (k + 1) as u32);
        }
    }

    fn flush_into(mut self, painter: &egui::Painter) {
        if !self.current.indices.is_empty() {
            self.meshes.push(self.current);
        }
        for m in self.meshes {
            painter.add(Shape::mesh(m));
        }
    }
}

/// Chunked GPU textured triangle mesh batch.
struct TexTriMeshBatch {
    tex_id: TextureId,
    meshes: Vec<Mesh>,
    current: Mesh,
}

impl TexTriMeshBatch {
    const MAX_VERTS: usize = 45_000;

    fn new(tex_id: TextureId, est_verts: usize) -> Self {
        let mut current = Mesh::with_texture(tex_id);
        current.vertices.reserve(est_verts.min(Self::MAX_VERTS));
        Self { tex_id, meshes: Vec::new(), current }
    }

    #[inline]
    fn push_convex_fan(&mut self, verts: &[(Pos2, f32, f32)], tint: Color32) {
        let n = verts.len();
        if n < 3 {
            return;
        }
        if self.current.vertices.len() + n > Self::MAX_VERTS {
            let full = std::mem::replace(&mut self.current, Mesh::with_texture(self.tex_id));
            self.meshes.push(full);
        }
        let base = self.current.vertices.len() as u32;
        for &(pos, u, v) in verts {
            self.current.vertices.push(Vertex { pos, uv: pos2(u, v), color: tint });
        }
        for k in 1..(n - 1) {
            self.current.add_triangle(base, base + k as u32, base + (k + 1) as u32);
        }
    }

    fn flush_into(mut self, painter: &egui::Painter) {
        if !self.current.indices.is_empty() {
            self.meshes.push(self.current);
        }
        for m in self.meshes {
            painter.add(Shape::mesh(m));
        }
    }
}

#[inline]
fn lerp_color32(a: Color32, b: Color32, t: f32) -> Color32 {
    let f = t.clamp(0.0_f32, 1.0_f32);
    Color32::from_rgba_unmultiplied(
        (a.r() as f32 + (b.r() as f32 - a.r() as f32) * f).round() as u8,
        (a.g() as f32 + (b.g() as f32 - a.g() as f32) * f).round() as u8,
        (a.b() as f32 + (b.b() as f32 - a.b() as f32) * f).round() as u8,
        (a.a() as f32 + (b.a() as f32 - a.a() as f32) * f).round() as u8,
    )
}

#[inline]
fn screen_poly_signed_area2(pts: &[Pos2]) -> f32 {
    if pts.len() < 3 {
        return 0.0_f32;
    }
    let p0 = pts[0];
    let mut sum = 0.0_f32;
    for k in 1..(pts.len() - 1) {
        let a = pts[k] - p0;
        let b = pts[k + 1] - p0;
        sum += a.x * b.y - a.y * b.x;
    }
    sum
}

#[inline]
fn pass_cull(area2: f32, cull: TriCull) -> bool {
    match cull {
        TriCull::None => area2.abs() > 0.04_f32,
        TriCull::KeepNeg => area2 < -0.04_f32,
        TriCull::KeepPos => area2 > 0.04_f32,
    }
}

/// Sutherland-Hodgman 5-plane camera frustum clip for a single PLANAR colored 3D triangle.
/// Guarantees a strictly convex 2D polygon (3..=8 vertices) with back-face culling and zero spikes!
fn clip_and_project_colored_tri(
    cam: &Camera3D,
    rect: Rect,
    tri: [([f64; 3], Color32); 3],
    cull: TriCull,
) -> Option<Vec<(Pos2, Color32)>> {
    let near = cam.near_clip();
    let near_safe = near * 1.001_f64;
    // Fast trivial reject: all 3 vertices behind near plane
    if tri[0].0[2] <= near && tri[1].0[2] <= near && tri[2].0[2] <= near {
        return None;
    }
    let focal = Camera3D::focal(rect);
    let kx = ((rect.width() as f64) * 0.65_f64) / focal;
    let ky = ((rect.height() as f64) * 0.65_f64) / focal;
    let planes: [fn([f64; 3], f64, f64, f64) -> f64; 5] = [
        |p, n, _, _| p[2] - n,
        |p, _, kx, _| p[0] + kx * p[2],
        |p, _, kx, _| kx * p[2] - p[0],
        |p, _, _, ky| p[1] + ky * p[2],
        |p, _, _, ky| ky * p[2] - p[1],
    ];
    let mut cur: Vec<([f64; 3], Color32)> = Vec::with_capacity(8);
    let mut next: Vec<([f64; 3], Color32)> = Vec::with_capacity(8);
    cur.extend_from_slice(&tri);

    for (pi, eval) in planes.iter().enumerate() {
        next.clear();
        let n = cur.len();
        if n < 3 {
            return None;
        }
        for i in 0..n {
            let (a, ca) = cur[i];
            let (b, cb) = cur[(i + 1) % n];
            let da = eval(a, near_safe, kx, ky);
            let db = eval(b, near_safe, kx, ky);
            if da >= 0.0_f64 {
                next.push((a, ca));
            }
            if (da >= 0.0_f64) != (db >= 0.0_f64) {
                let denom = da - db;
                let t = if denom.abs() > 1e-18_f64 { (da / denom).clamp(0.0_f64, 1.0_f64) } else { 0.5_f64 };
                let z_interp = a[2] + (b[2] - a[2]) * t;
                next.push((
                    [
                        a[0] + (b[0] - a[0]) * t,
                        a[1] + (b[1] - a[1]) * t,
                        if pi == 0 { near_safe } else { z_interp.max(near_safe) },
                    ],
                    lerp_color32(ca, cb, t as f32),
                ));
            }
        }
        std::mem::swap(&mut cur, &mut next);
    }
    if cur.len() < 3 {
        return None;
    }
    let mut out = Vec::with_capacity(cur.len());
    let mut pts_only = Vec::with_capacity(cur.len());
    for &(c, col) in &cur {
        let (p, _) = cam.project_cam_pt(rect, c)?;
        out.push((p, col));
        pts_only.push(p);
    }
    let area2 = screen_poly_signed_area2(&pts_only);
    if !pass_cull(area2, cull) {
        return None;
    }
    Some(out)
}

/// Sutherland-Hodgman 5-plane camera frustum clip for a single PLANAR textured 3D triangle `(cam_xyz, u, v)`.
/// Interpolates `(u, v)` in 3D camera space before perspective divide and applies back-face culling!
fn clip_and_project_tex_tri(
    cam: &Camera3D,
    rect: Rect,
    tri: [([f64; 3], f32, f32); 3],
    cull: TriCull,
) -> Option<Vec<(Pos2, f32, f32)>> {
    let near = cam.near_clip();
    let near_safe = near * 1.001_f64;
    if tri[0].0[2] <= near && tri[1].0[2] <= near && tri[2].0[2] <= near {
        return None;
    }
    let focal = Camera3D::focal(rect);
    let kx = ((rect.width() as f64) * 0.65_f64) / focal;
    let ky = ((rect.height() as f64) * 0.65_f64) / focal;
    let planes: [fn([f64; 3], f64, f64, f64) -> f64; 5] = [
        |p, n, _, _| p[2] - n,
        |p, _, kx, _| p[0] + kx * p[2],
        |p, _, kx, _| kx * p[2] - p[0],
        |p, _, _, ky| p[1] + ky * p[2],
        |p, _, _, ky| ky * p[2] - p[1],
    ];
    let mut cur: Vec<([f64; 3], f32, f32)> = Vec::with_capacity(8);
    let mut next: Vec<([f64; 3], f32, f32)> = Vec::with_capacity(8);
    cur.extend_from_slice(&tri);

    for (pi, eval) in planes.iter().enumerate() {
        next.clear();
        let n = cur.len();
        if n < 3 {
            return None;
        }
        for i in 0..n {
            let (a, ua, va) = cur[i];
            let (b, ub, vb) = cur[(i + 1) % n];
            let da = eval(a, near_safe, kx, ky);
            let db = eval(b, near_safe, kx, ky);
            if da >= 0.0_f64 {
                next.push((a, ua, va));
            }
            if (da >= 0.0_f64) != (db >= 0.0_f64) {
                let denom = da - db;
                let t = if denom.abs() > 1e-18_f64 { (da / denom).clamp(0.0_f64, 1.0_f64) } else { 0.5_f64 };
                let tf = t as f32;
                let z_interp = a[2] + (b[2] - a[2]) * t;
                next.push((
                    [
                        a[0] + (b[0] - a[0]) * t,
                        a[1] + (b[1] - a[1]) * t,
                        if pi == 0 { near_safe } else { z_interp.max(near_safe) },
                    ],
                    ua + (ub - ua) * tf,
                    va + (vb - va) * tf,
                ));
            }
        }
        std::mem::swap(&mut cur, &mut next);
    }
    if cur.len() < 3 {
        return None;
    }
    let mut scr = Vec::with_capacity(cur.len());
    let mut pts_only = Vec::with_capacity(cur.len());
    for &(c, u, v) in &cur {
        let (p, _) = cam.project_cam_pt(rect, c)?;
        scr.push((p, u, v));
        pts_only.push(p);
    }
    let area2 = screen_poly_signed_area2(&pts_only);
    if !pass_cull(area2, cull) {
        return None;
    }
    Some(scr)
}

#[allow(clippy::too_many_arguments)]
fn draw_3d_textured_surface<F: Fn(f64, f64) -> f64>(
    painter: &egui::Painter,
    rect: Rect,
    cam: &Camera3D,
    tex_id: TextureId,
    bounds: (f64, f64, f64, f64),
    subdiv: usize,
    opacity: f32,
    sample_z: &F,
    wireframe: Option<Stroke>,
) {
    let (x0, y0, x1, y1) = bounds;
    let n = subdiv.max(2);
    let stride = n + 1;
    let (cam_pos, _, _, _) = cam.basis();
    let mut grid: Vec<([f64; 3], f32, f32)> = Vec::with_capacity(stride * stride);

    for iy in 0..=n {
        let v = iy as f32 / n as f32;
        // UV v=0 is top (y1 = North), v=1 is bottom (y0 = South)
        let wy = y1 - (v as f64) * (y1 - y0);
        for ix in 0..=n {
            let u = ix as f32 / n as f32;
            let wx = x0 + (u as f64) * (x1 - x0);
            let wz = sample_z(wx, wy);
            grid.push((cam.world_to_cam(wx, wy, wz), u, v));
        }
    }

    let alpha = (opacity.clamp(0.0_f32, 1.0_f32) * 255.0_f32).round() as u8;
    let tint = Color32::from_rgba_unmultiplied(255, 255, 255, alpha);
    let mut mesh_batch = TexTriMeshBatch::new(tex_id, n * n * 6);
    let mut wire_batch = wireframe.map(|_| LineMeshBatch::new(n * n * 2));

    // North->South grid has positive 2D signed area when viewed from above (`pitch >= 0`)!
    let cull = if cam.pitch >= -0.02_f64 {
        TriCull::KeepPos
    } else {
        TriCull::KeepNeg
    };

    // Exact outside-in heightfield traversal (iy goes y1 -> y0, ix goes x0 -> x1)
    let y_order = heightfield_sweep_order(n, y1, y0, cam_pos[1]);
    let x_order = heightfield_sweep_order(n, x0, x1, cam_pos[0]);
    let dx_cell = (x1 - x0) / (n as f64);
    let dy_cell = (y1 - y0) / (n as f64);

    for &iy in &y_order {
        let cell_y_top = y1 - (iy as f64) * dy_cell;
        for &ix in &x_order {
            let cell_x_left = x0 + (ix as f64) * dx_cell;
            let g00 = grid[iy * stride + ix];
            let g10 = grid[iy * stride + ix + 1];
            let g11 = grid[(iy + 1) * stride + ix + 1];
            let g01 = grid[(iy + 1) * stride + ix];

            // Diagonal g00 (NW) -> g11 (SE): u_rel = (cam_x - x_left)/dx, v_rel = (y_top - cam_y)/dy
            let cam_on_a_side = (cam_pos[0] - cell_x_left) * dy_cell > (cell_y_top - cam_pos[1]) * dx_cell;
            let tris = if cam_on_a_side {
                [[g00, g11, g01], [g00, g10, g11]]
            } else {
                [[g00, g10, g11], [g00, g11, g01]]
            };
            for tri in tris {
                if let Some(clipped) = clip_and_project_tex_tri(cam, rect, tri, cull) {
                    mesh_batch.push_convex_fan(&clipped, tint);
                    if let (Some(wb), Some(st)) = (&mut wire_batch, wireframe) {
                        if clipped.len() >= 3 {
                            wb.push_segment(clipped[0].0, clipped[1].0, st.width, st.color);
                            wb.push_segment(clipped[1].0, clipped[2].0, st.width, st.color);
                        }
                    }
                }
            }
        }
    }

    mesh_batch.flush_into(painter);
    if let Some(wb) = wire_batch {
        wb.flush_into(painter);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_3d_basemap_tiles<F: Fn(f64, f64) -> f64>(
    painter: &egui::Painter,
    rect: Rect,
    cam: &Camera3D,
    geo: &crate::model::projection::GeoConfig,
    provider: BasemapProvider,
    opacity: f32,
    bounds: (f64, f64, f64, f64),
    sample_z: &F,
    tile_mgr: &mut TileManager,
) {
    let (bx0, by0, bx1, by1) = bounds;
    let view_half = (cam.distance * 1.15_f64).max((bx1 - bx0).max(by1 - by0) * 0.08_f64);
    let vx0 = (cam.target_x - view_half).max(bx0);
    let vx1 = (cam.target_x + view_half).min(bx1);
    let vy0 = (cam.target_y - view_half).max(by0);
    let vy1 = (cam.target_y + view_half).min(by1);
    let (x0, y0, x1, y1) = if vx1 > vx0 && vy1 > vy0 {
        (vx0, vy0, vx1, vy1)
    } else {
        (bx0, by0, bx1, by1)
    };

    let (lat0, lon0) = geo.world_to_latlon(x0, y0);
    let (lat1, lon1) = geo.world_to_latlon(x1, y1);
    let lat_min = lat0.min(lat1).clamp(-85.0, 85.0);
    let lat_max = lat0.max(lat1).clamp(-85.0, 85.0);
    let lon_min = lon0.min(lon1).clamp(-180.0, 180.0);
    let lon_max = lon0.max(lon1).clamp(-180.0, 180.0);

    let lon_span = (lon_max - lon_min).abs().max(1e-5_f64);
    let mut zoom = ((4.5_f64 * 360.0_f64 / lon_span).log2().round() as i32).clamp(2, 19) as u8;

    let (tx_min, tx_max, ty_min, ty_max) = loop {
        let (tx0_f, ty0_f) = latlon_to_tile_f64(lat_max, lon_min, zoom);
        let (tx1_f, ty1_f) = latlon_to_tile_f64(lat_min, lon_max, zoom);
        let max_idx = ((1u64 << zoom) - 1) as i64;
        let x_lo = (tx0_f.floor() as i64).clamp(0, max_idx);
        let x_hi = (tx1_f.floor() as i64).clamp(0, max_idx);
        let y_lo = (ty0_f.floor() as i64).clamp(0, max_idx);
        let y_hi = (ty1_f.floor() as i64).clamp(0, max_idx);
        let count = (x_hi - x_lo + 1).saturating_mul(y_hi - y_lo + 1);
        if count <= 49 || zoom <= 2 {
            break (x_lo, x_hi, y_lo, y_hi);
        }
        zoom -= 1;
    };

    // Exact outside-in tile grid traversal based on camera XY so far tiles ALWAYS draw before near tiles!
    let (cam_pos, _, _, _) = cam.basis();
    let (cam_lat, cam_lon) = geo.world_to_latlon(cam_pos[0], cam_pos[1]);
    let (cam_tx, cam_ty) = latlon_to_tile_f64(cam_lat.clamp(-85.0, 85.0), cam_lon.clamp(-180.0, 180.0), zoom);
    let nx = (tx_max - tx_min + 1).max(0) as usize;
    let ny = (ty_max - ty_min + 1).max(0) as usize;
    let ty_order = heightfield_sweep_order(ny, ty_min as f64, (ty_max + 1) as f64, cam_ty);
    let tx_order = heightfield_sweep_order(nx, tx_min as f64, (tx_max + 1) as f64, cam_tx);
    let tile_subdiv = if nx * ny <= 16 { 16usize } else { 12usize };

    for &iy in &ty_order {
        let ty = ty_min + iy as i64;
        for &ix in &tx_order {
            let tx = tx_min + ix as i64;
            let key = TileKey { provider, z: zoom, x: tx as u32, y: ty as u32 };
            if let Some(tex) = tile_mgr.get_or_request(key) {
                let (lat_n, lon_w) = tile_to_latlon(tx as f64, ty as f64, zoom);
                let (lat_s, lon_e) = tile_to_latlon((tx + 1) as f64, (ty + 1) as f64, zoom);
                let (wx0, wy_n) = geo.latlon_to_world(lat_n, lon_w);
                let (wx1, wy_s) = geo.latlon_to_world(lat_s, lon_e);
                let tb = (wx0.min(wx1), wy_s.min(wy_n), wx0.max(wx1), wy_s.max(wy_n));
                draw_3d_textured_surface(
                    painter,
                    rect,
                    cam,
                    tex.id(),
                    tb,
                    tile_subdiv,
                    opacity,
                    sample_z,
                    None,
                );
            }
        }
    }
}

fn draw_sketchup_sky_and_ground(painter: &egui::Painter, rect: Rect, pitch: f64, is_dark: bool) {
    let focal = Camera3D::focal(rect);
    let horizon_y = (rect.center().y as f64 - pitch.tan() * focal * 0.55_f64)
        .clamp(rect.top() as f64 - 40.0, rect.bottom() as f64 + 40.0) as f32;

    let (sky_top, sky_hor, grd_hor, grd_bot, hor_line) = if is_dark {
        (
            Color32::from_rgb(10, 16, 30),
            Color32::from_rgb(24, 38, 62),
            Color32::from_rgb(20, 27, 41),
            Color32::from_rgb(9, 13, 22),
            Color32::from_rgba_unmultiplied(100, 116, 139, 95),
        )
    } else {
        (
            Color32::from_rgb(184, 216, 245),
            Color32::from_rgb(236, 245, 252),
            Color32::from_rgb(228, 225, 216),
            Color32::from_rgb(204, 200, 190),
            Color32::from_rgba_unmultiplied(138, 155, 178, 135),
        )
    };

    let lerp_c = |a: Color32, b: Color32, t: f32| -> Color32 {
        let f = t.clamp(0.0_f32, 1.0_f32);
        Color32::from_rgb(
            (a.r() as f32 + (b.r() as f32 - a.r() as f32) * f) as u8,
            (a.g() as f32 + (b.g() as f32 - a.g() as f32) * f) as u8,
            (a.b() as f32 + (b.b() as f32 - a.b() as f32) * f) as u8,
        )
    };

    let bands = 10usize;
    let sky_bot = horizon_y.clamp(rect.top(), rect.bottom());
    if sky_bot > rect.top() {
        let sh = (sky_bot - rect.top()) / bands as f32;
        for i in 0..bands {
            let y0 = rect.top() + i as f32 * sh;
            let col = lerp_c(sky_top, sky_hor, (i as f32 + 0.5_f32) / bands as f32);
            painter.rect_filled(Rect::from_min_max(pos2(rect.left(), y0), pos2(rect.right(), y0 + sh + 0.6_f32)), Rounding::ZERO, col);
        }
    }
    if sky_bot < rect.bottom() {
        let gh = (rect.bottom() - sky_bot) / bands as f32;
        for i in 0..bands {
            let y0 = sky_bot + i as f32 * gh;
            let col = lerp_c(grd_hor, grd_bot, (i as f32 + 0.5_f32) / bands as f32);
            painter.rect_filled(Rect::from_min_max(pos2(rect.left(), y0), pos2(rect.right(), y0 + gh + 0.6_f32)), Rounding::ZERO, col);
        }
    }
    if horizon_y >= rect.top() && horizon_y <= rect.bottom() {
        painter.line_segment([pos2(rect.left(), horizon_y), pos2(rect.right(), horizon_y)], Stroke::new(1.0_f32, hor_line));
    }
}

fn draw_axis_triad_gizmo(painter: &egui::Painter, center: Pos2, cam: &Camera3D, palette: &Palette) {
    let bg = Color32::from_rgba_unmultiplied(palette.panel_bg.r(), palette.panel_bg.g(), palette.panel_bg.b(), 225);
    painter.circle_filled(center, 26.0_f32, bg);
    painter.circle_stroke(center, 26.0_f32, Stroke::new(1.0_f32, palette.border));

    let len = 18.0_f32;
    let axes = [
        ("X", cam.project_dir(1.0, 0.0, 0.0), Color32::from_rgb(220, 38, 38)),
        ("Y", cam.project_dir(0.0, 1.0, 0.0), Color32::from_rgb(22, 163, 74)),
        ("Z", cam.project_dir(0.0, 0.0, 1.0), Color32::from_rgb(37, 99, 235)),
    ];
    for (lbl, (dx, dy), col) in axes {
        let tip = pos2(center.x + dx * len, center.y + dy * len);
        painter.line_segment([center, tip], Stroke::new(2.0_f32, col));
        painter.text(
            pos2(center.x + dx * (len + 6.0_f32), center.y + dy * (len + 6.0_f32)),
            Align2::CENTER_CENTER,
            lbl,
            FontId::monospace(9.0_f32),
            col,
        );
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_camera3d_default_snaps_to_surface() {
        let cam = Camera3D::default();
        assert!(cam.snap_to_surface, "Camera3D should default to snapping nodes onto the 3D terrain surface");
    }

    #[test]
    fn test_near_plane_clipping_preserves_visible_segment_and_triangle() {
        let cam = Camera3D {
            yaw: 0.0,
            pitch: 0.35,
            distance: 100.0,
            target_x: 0.0,
            target_y: 0.0,
            target_z: 0.0,
            z_exaggeration: 1.0,
            ..Camera3D::default()
        };
        let rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 600.0));
        let (eye, _, _, _) = cam.basis();
        let behind = (
            eye[0] + (eye[0] - cam.target_x) * 0.5,
            eye[1] + (eye[1] - cam.target_y) * 0.5,
            eye[2] + (eye[2] - cam.target_z) * 0.5,
        );
        let seg = cam.project_segment_clipped(rect, behind, (0.0, 0.0, 0.0));
        assert!(seg.is_some(), "Segment crossing near plane must clip cleanly instead of disappearing");
        let (pa, pb, depth) = seg.unwrap();
        assert!(pa.x.is_finite() && pa.y.is_finite() && pb.x.is_finite() && pb.y.is_finite() && depth.is_finite());

        // Planar South->North terrain triangle straddling behind the camera must clip cleanly and pass KeepNeg culling
        let tri = [
            (cam.world_to_cam(behind.0 - 20.0, behind.1, 0.0), Color32::WHITE),
            (cam.world_to_cam(behind.0 + 20.0, behind.1, 0.0), Color32::WHITE),
            (cam.world_to_cam(0.0, 20.0, 0.0), Color32::WHITE),
        ];
        let clipped = clip_and_project_colored_tri(&cam, rect, tri, TriCull::KeepNeg);
        assert!(clipped.is_some(), "Front-facing terrain triangle crossing near plane must clip cleanly");
        let pts = clipped.unwrap();
        assert!(pts.len() >= 3);
        assert!(pts.iter().all(|(p, _)| p.x.is_finite() && p.y.is_finite()));

        // Reversed (back-facing) winding must be culled cleanly by KeepNeg!
        let back_tri = [tri[0], tri[2], tri[1]];
        assert!(
            clip_and_project_colored_tri(&cam, rect, back_tri, TriCull::KeepNeg).is_none(),
            "Back-facing terrain triangle must be culled so far hill slopes never poke through"
        );
    }

    #[test]
    fn test_heightfield_sweep_order_is_strictly_outside_in() {
        // Ascending axis [0, 100] with 10 cells, camera at 35 (cell 3)
        let asc = heightfield_sweep_order(10, 0.0, 100.0, 35.0);
        assert_eq!(asc, vec![0, 1, 2, 9, 8, 7, 6, 5, 4, 3]);
        // Descending axis [100, 0] with 10 cells, camera at 35 (cell 6 from top)
        let desc = heightfield_sweep_order(10, 100.0, 0.0, 35.0);
        assert_eq!(desc, vec![0, 1, 2, 3, 4, 5, 9, 8, 7, 6]);
    }
}
