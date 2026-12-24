use std::collections::{HashMap, HashSet};
use egui::{
    epaint::{Mesh, Vertex, WHITE_UV},
    pos2, vec2, Align2, Color32, ColorImage, Context, FontId, Id, Key, PointerButton, Pos2, Rect,
    Rounding, Sense, Shape, Stroke, TextureHandle, TextureId, TextureOptions, Ui,
};

/// GPU-cached procedural anti-aliased SDF circle & ring sprites shared by both 2D Canvas and 3D Viewport.
/// Renders thousands of large circular nodes as 2 triangles/quad in a single batched `epaint::Mesh`
/// instead of CPU-tessellating ~250 vertices per circle inside `epaint::Tessellator`.
#[derive(Clone)]
pub(crate) struct NodeSpriteTextures {
    pub disc: TextureHandle,
    pub ring: TextureHandle,
}

pub(crate) fn get_node_sprite_textures(ctx: &Context) -> NodeSpriteTextures {
    let id = Id::new("waterust_sdf_node_sprites_v1");
    if let Some(cached) = ctx.data(|d| d.get_temp::<NodeSpriteTextures>(id)) {
        return cached;
    }
    const DIM: usize = 128;
    let mut disc_px = vec![0u8; DIM * DIM * 4];
    let mut ring_px = vec![0u8; DIM * DIM * 4];
    let half = (DIM as f32 - 1.0_f32) * 0.5_f32;
    let inv_half = 1.0_f32 / half;
    let smoothstep = |e0: f32, e1: f32, x: f32| -> f32 {
        let t = ((x - e0) / (e1 - e0)).clamp(0.0_f32, 1.0_f32);
        t * t * (3.0_f32 - 2.0_f32 * t)
    };
    for y in 0..DIM {
        let dy = (y as f32 - half) * inv_half;
        for x in 0..DIM {
            let dx = (x as f32 - half) * inv_half;
            let r = (dx * dx + dy * dy).sqrt();
            let off = (y * DIM + x) * 4;
            // Anti-aliased filled disc (outer radius at r = 0.96 for clean bilinear margin)
            let a_disc = 1.0_f32 - smoothstep(0.91_f32, 0.97_f32, r);
            disc_px[off] = 255;
            disc_px[off + 1] = 255;
            disc_px[off + 2] = 255;
            disc_px[off + 3] = (a_disc * 255.0_f32).round() as u8;

            // Anti-aliased hollow ring (centered at r = 0.85, thickness ~0.16)
            let inner = smoothstep(0.70_f32, 0.77_f32, r);
            let outer = 1.0_f32 - smoothstep(0.91_f32, 0.97_f32, r);
            let a_ring = (inner * outer).clamp(0.0_f32, 1.0_f32);
            ring_px[off] = 255;
            ring_px[off + 1] = 255;
            ring_px[off + 2] = 255;
            ring_px[off + 3] = (a_ring * 255.0_f32).round() as u8;
        }
    }
    let disc = ctx.load_texture(
        "waterust_sdf_disc_128",
        ColorImage::from_rgba_unmultiplied([DIM, DIM], &disc_px),
        TextureOptions::LINEAR,
    );
    let ring = ctx.load_texture(
        "waterust_sdf_ring_128",
        ColorImage::from_rgba_unmultiplied([DIM, DIM], &ring_px),
        TextureOptions::LINEAR,
    );
    let textures = NodeSpriteTextures { disc, ring };
    ctx.data_mut(|d| d.insert_temp(id, textures.clone()));
    textures
}

/// Batched GPU mesh builder for textured sprite quads (auto-chunks at 48k vertices).
pub(crate) struct SpriteMeshBatch {
    tex_id: TextureId,
    meshes: Vec<Mesh>,
}

impl SpriteMeshBatch {
    const MAX_VERTS_PER_MESH: usize = 48_000;

    pub fn new(tex_id: TextureId, est_quads: usize) -> Self {
        let mut m = Mesh::with_texture(tex_id);
        let vcap = est_quads.saturating_mul(4).min(Self::MAX_VERTS_PER_MESH);
        let icap = est_quads.saturating_mul(6).min(Self::MAX_VERTS_PER_MESH / 4 * 6);
        m.vertices.reserve(vcap);
        m.indices.reserve(icap);
        Self { tex_id, meshes: vec![m] }
    }

    #[inline]
    pub fn push_quad(&mut self, center: Pos2, radius: f32, color: Color32) {
        // Compensate for SDF disc edge at r = 0.94 so visual radius matches `painter.circle` 1:1
        let half = radius * 1.064_f32;
        if self.meshes.last().map(|m| m.vertices.len() + 4 > Self::MAX_VERTS_PER_MESH).unwrap_or(true) {
            let mut m = Mesh::with_texture(self.tex_id);
            m.vertices.reserve(4096);
            m.indices.reserve(6144);
            self.meshes.push(m);
        }
        let m = self.meshes.last_mut().expect("mesh chunk exists");
        let base = m.vertices.len() as u32;
        m.vertices.push(Vertex { pos: pos2(center.x - half, center.y - half), uv: pos2(0.0, 0.0), color });
        m.vertices.push(Vertex { pos: pos2(center.x + half, center.y - half), uv: pos2(1.0, 0.0), color });
        m.vertices.push(Vertex { pos: pos2(center.x + half, center.y + half), uv: pos2(1.0, 1.0), color });
        m.vertices.push(Vertex { pos: pos2(center.x - half, center.y + half), uv: pos2(0.0, 1.0), color });
        m.indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    pub fn flush_into(self, painter: &egui::Painter) {
        for m in self.meshes {
            if !m.indices.is_empty() {
                painter.add(Shape::mesh(m));
            }
        }
    }
}

/// Batched GPU mesh builder for solid screen-space line quads (bypasses CPU `epaint::Tessellator`).
pub(crate) struct LineMeshBatch {
    meshes: Vec<Mesh>,
}

impl LineMeshBatch {
    const MAX_VERTS_PER_MESH: usize = 48_000;

    pub fn new(est_segs: usize) -> Self {
        let mut m = Mesh::default();
        let vcap = est_segs.saturating_mul(4).min(Self::MAX_VERTS_PER_MESH);
        let icap = est_segs.saturating_mul(6).min(Self::MAX_VERTS_PER_MESH / 4 * 6);
        m.vertices.reserve(vcap);
        m.indices.reserve(icap);
        Self { meshes: vec![m] }
    }

    #[inline]
    pub fn push_segment(&mut self, a: Pos2, b: Pos2, width: f32, color: Color32) {
        let dx = b.x - a.x;
        let dy = b.y - a.y;
        let len_sq = dx * dx + dy * dy;
        if !len_sq.is_finite() || len_sq < 1e-6_f32 {
            return;
        }
        let inv_len = len_sq.sqrt().recip();
        let hw = width * 0.5_f32;
        let nx = -dy * inv_len * hw;
        let ny = dx * inv_len * hw;

        if self.meshes.last().map(|m| m.vertices.len() + 4 > Self::MAX_VERTS_PER_MESH).unwrap_or(true) {
            let mut m = Mesh::default();
            m.vertices.reserve(4096);
            m.indices.reserve(6144);
            self.meshes.push(m);
        }
        let m = self.meshes.last_mut().expect("line mesh chunk exists");
        let base = m.vertices.len() as u32;
        m.vertices.push(Vertex { pos: pos2(a.x + nx, a.y + ny), uv: WHITE_UV, color });
        m.vertices.push(Vertex { pos: pos2(b.x + nx, b.y + ny), uv: WHITE_UV, color });
        m.vertices.push(Vertex { pos: pos2(b.x - nx, b.y - ny), uv: WHITE_UV, color });
        m.vertices.push(Vertex { pos: pos2(a.x - nx, a.y - ny), uv: WHITE_UV, color });
        m.indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    pub fn flush_into(self, painter: &egui::Painter) {
        for m in self.meshes {
            if !m.indices.is_empty() {
                painter.add(Shape::mesh(m));
            }
        }
    }
}

/// Precomputed per-frame 2D camera transform avoiding repeated `sin`/`cos` per node & vertex.
#[derive(Clone, Copy)]
struct Camera2DFast {
    center_x: f64,
    center_y: f64,
    px_per_unit: f64,
    rect_cx: f64,
    rect_cy: f64,
    cos_r: f64,
    sin_r: f64,
    rotated: bool,
}

impl Camera2DFast {
    #[inline]
    fn new(cam: &Camera2D, rect: Rect) -> Self {
        let rotated = cam.rotation_rad.abs() >= 1e-6_f64;
        let (cos_r, sin_r) = if rotated {
            (cam.rotation_rad.cos(), cam.rotation_rad.sin())
        } else {
            (1.0_f64, 0.0_f64)
        };
        Self {
            center_x: cam.center_x,
            center_y: cam.center_y,
            px_per_unit: cam.px_per_unit,
            rect_cx: rect.center().x as f64,
            rect_cy: rect.center().y as f64,
            cos_r,
            sin_r,
            rotated,
        }
    }

    #[inline]
    fn project(&self, wx: f64, wy: f64) -> Pos2 {
        let dx = (wx - self.center_x) * self.px_per_unit;
        let dy = -(wy - self.center_y) * self.px_per_unit;
        if !self.rotated {
            return pos2((self.rect_cx + dx) as f32, (self.rect_cy + dy) as f32);
        }
        let rx = dx * self.cos_r - dy * self.sin_r;
        let ry = dx * self.sin_r + dy * self.cos_r;
        pos2((self.rect_cx + rx) as f32, (self.rect_cy + ry) as f32)
    }
}

use crate::io::backdrop::BackdropLayer;
use crate::io::basemap::{BasemapProvider, TileKey, TileManager};
use crate::io::dem::DemLayer;
use crate::model::analysis::HglProfileData;
use crate::model::network::{
    CustomerPoint, Link, LinkKind, MapAnnotation, NetworkModel, Node, NodeKind, SimulationResults,
    SimulationStep,
};
use crate::model::projection::{latlon_to_tile_f64, tile_to_latlon};
use crate::ui::theme::{ease_out_cubic, fmt_num_sep, pressure_ramp_color, ramp_color, Palette};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActiveTool {
    Select,
    MoveItem,
    SelectRegion,
    Trace,
    AddJunction,
    AddReservoir,
    AddTank,
    AddPipe,
    AddPump,
    AddValve,
    AddCustomer,
    AddText,
    HglPicker,
}

impl ActiveTool {
    pub fn hint_text(self) -> Option<&'static str> {
        use crate::ui::i18n::tr;
        match self {
            Self::Select => None,
            Self::MoveItem => Some(tr(
                "Move Item (M): Drag node/customer/teks, atau drag grup Region Select bersamaan · Esc/1 Select",
                "Move Item (M): Drag node/customer/text, or drag a selected region group together · Esc/1 Select",
            )),
            Self::SelectRegion => Some(tr(
                "Polygon Select (9 / B): Klik titik-titik poligon · Klik titik awal / Double-Click / Klik kanan / Enter untuk selesai · Shift+tutup = tambah grup",
                "Polygon Select (9 / B): Click polygon points · Click start / Double-Click / Right-Click / Enter to finish · Shift+close = add to group",
            )),
            Self::Trace => Some(tr(
                "Trace Jaringan (T): Klik node atau pipa untuk melacak hulu (hingga Reservoir/Tank) dan hilir terjauh · Esc/1 Select",
                "Network Trace (T): Click a node or pipe to trace upstream (to Reservoir/Tank) and farthest downstream · Esc/1 Select",
            )),
            Self::AddJunction => Some(tr(
                "Junction (2): Klik peta beruntun untuk tambah Junction · Esc/1 untuk Select",
                "Junction (2): Click map to place Junctions continuously · Esc/1 for Select",
            )),
            Self::AddReservoir => Some(tr(
                "Reservoir (3): Klik peta untuk tambah Reservoir · Esc/1 untuk Select",
                "Reservoir (3): Click map to place Reservoir · Esc/1 for Select",
            )),
            Self::AddTank => Some(tr(
                "Tank (4): Klik peta untuk tambah Tank · Esc/1 untuk Select",
                "Tank (4): Click map to place Tank · Esc/1 for Select",
            )),
            Self::AddPipe => Some(tr(
                "Pipe (5): Klik node awal -> klik area kosong untuk bikin Vertex -> klik node tujuan · Klik kanan batal",
                "Pipe (5): Click start node -> click empty space to add Vertex -> click end node · Right-click to cancel",
            )),
            Self::AddPump => Some(tr(
                "Pump (6): Klik node asal lalu node tujuan · Esc/1 untuk Select",
                "Pump (6): Click start node then end node · Esc/1 for Select",
            )),
            Self::AddValve => Some(tr(
                "Valve (7): Klik node asal lalu node tujuan · Esc/1 untuk Select",
                "Valve (7): Click start node then end node · Esc/1 for Select",
            )),
            Self::AddCustomer => Some(tr(
                "Customer Point (8): Klik peta untuk menempatkan titik pelanggan · Esc/1 untuk Select",
                "Customer Point (8): Click map to place Customer Points · Esc/1 for Select",
            )),
            Self::AddText => Some(tr(
                "Add Text (0): Klik peta atau klik dekat Node untuk membuat label teks ber-anchor · Esc/1 untuk Select",
                "Add Text (0): Click map or near a Node to create an anchored text label · Esc/1 for Select",
            )),
            Self::HglPicker => Some(tr(
                "EGL / HGL Profile: Klik node awal, waypoints opsional, lalu Double-Click node tujuan",
                "EGL / HGL Profile: Click start node, optional waypoints, then Double-Click end node",
            )),
        }
    }
}


#[derive(Clone, Debug)]
pub struct ToolCreationDefaults {
    pub elevation: f64,
    pub relative_elevation: f64,
    pub use_dem_elev: bool,
    pub base_demand: f64,
    pub demand_pattern: String,
    pub reservoir_head: f64,
    pub tank_init_level: f64,
    pub tank_min_level: f64,
    pub tank_max_level: f64,
    pub tank_diameter: f64,
    pub pipe_diameter: f64,
    pub pipe_roughness: f64,
    pub pipe_use_map_length: bool,
    pub pipe_manual_length: f64,
    pub pump_params: String,
    pub valve_type: String,
    pub valve_diameter: f64,
    pub valve_setting: f64,
    pub customer_demand_day: f64,
    pub text_content: String,
    pub text_font_size: f32,
}

impl Default for ToolCreationDefaults {
    fn default() -> Self {
        Self {
            elevation: 15.0_f64,
            relative_elevation: 0.0_f64,
            use_dem_elev: true,
            base_demand: 2.0_f64,
            demand_pattern: String::new(),
            reservoir_head: 55.0_f64,
            tank_init_level: 3.0_f64,
            tank_min_level: 0.5_f64,
            tank_max_level: 5.5_f64,
            tank_diameter: 12.0_f64,
            pipe_diameter: 150.0_f64,
            pipe_roughness: 130.0_f64,
            pipe_use_map_length: true,
            pipe_manual_length: 100.0_f64,
            pump_params: "HEAD 1".into(),
            valve_type: "PRV".into(),
            valve_diameter: 150.0_f64,
            valve_setting: 25.0_f64,
            customer_demand_day: 15_000.0_f64,
            text_content: "Catatan {id}".into(),
            text_font_size: 12.0_f32,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selection {
    None,
    Node(usize),
    Link(usize),
    Customer(usize),
    Annotation(usize),
    Zone(usize),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GroupSelection {
    pub nodes: Vec<usize>,
    pub links: Vec<usize>,
    pub customers: Vec<usize>,
    node_set: std::collections::HashSet<usize>,
    link_set: std::collections::HashSet<usize>,
    customer_set: std::collections::HashSet<usize>,
}

impl GroupSelection {
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty() && self.links.is_empty() && self.customers.is_empty()
    }
    pub fn total_count(&self) -> usize {
        self.nodes.len() + self.links.len() + self.customers.len()
    }
    pub fn clear(&mut self) {
        self.nodes.clear();
        self.links.clear();
        self.customers.clear();
        self.node_set.clear();
        self.link_set.clear();
        self.customer_set.clear();
    }
    pub fn clear_nodes(&mut self) {
        self.nodes.clear();
        self.node_set.clear();
    }
    pub fn clear_links(&mut self) {
        self.links.clear();
        self.link_set.clear();
    }
    pub fn clear_customers(&mut self) {
        self.customers.clear();
        self.customer_set.clear();
    }
    pub fn set_nodes(&mut self, idxs: impl IntoIterator<Item = usize>) {
        self.nodes.clear();
        self.node_set.clear();
        for idx in idxs {
            if self.node_set.insert(idx) {
                self.nodes.push(idx);
            }
        }
    }
    pub fn set_links(&mut self, idxs: impl IntoIterator<Item = usize>) {
        self.links.clear();
        self.link_set.clear();
        for idx in idxs {
            if self.link_set.insert(idx) {
                self.links.push(idx);
            }
        }
    }
    pub fn set_customers(&mut self, idxs: impl IntoIterator<Item = usize>) {
        self.customers.clear();
        self.customer_set.clear();
        for idx in idxs {
            if self.customer_set.insert(idx) {
                self.customers.push(idx);
            }
        }
    }
    pub fn contains_node(&self, idx: usize) -> bool { self.node_set.contains(&idx) }
    pub fn contains_link(&self, idx: usize) -> bool { self.link_set.contains(&idx) }
    pub fn contains_customer(&self, idx: usize) -> bool { self.customer_set.contains(&idx) }
    pub fn add_node(&mut self, idx: usize) {
        if self.node_set.insert(idx) {
            self.nodes.push(idx);
        }
    }
    pub fn add_link(&mut self, idx: usize) {
        if self.link_set.insert(idx) {
            self.links.push(idx);
        }
    }
    pub fn add_customer(&mut self, idx: usize) {
        if self.customer_set.insert(idx) {
            self.customers.push(idx);
        }
    }
    pub fn toggle_node(&mut self, idx: usize) {
        if self.node_set.remove(&idx) {
            if let Some(pos) = self.nodes.iter().position(|&x| x == idx) {
                self.nodes.remove(pos);
            }
        } else {
            self.node_set.insert(idx);
            self.nodes.push(idx);
        }
    }
    pub fn toggle_link(&mut self, idx: usize) {
        if self.link_set.remove(&idx) {
            if let Some(pos) = self.links.iter().position(|&x| x == idx) {
                self.links.remove(pos);
            }
        } else {
            self.link_set.insert(idx);
            self.links.push(idx);
        }
    }
    pub fn toggle_customer(&mut self, idx: usize) {
        if self.customer_set.remove(&idx) {
            if let Some(pos) = self.customers.iter().position(|&x| x == idx) {
                self.customers.remove(pos);
            }
        } else {
            self.customer_set.insert(idx);
            self.customers.push(idx);
        }
    }
    pub fn promote_single(&mut self, sel: Selection) {
        match sel {
            Selection::Node(i) => self.add_node(i),
            Selection::Link(i) => self.add_link(i),
            Selection::Customer(i) => self.add_customer(i),
            Selection::Annotation(_) | Selection::Zone(_) | Selection::None => {}
        }
    }
    pub fn sanitize(&mut self, n_nodes: usize, n_links: usize, n_customers: usize) {
        self.nodes.retain(|&i| i < n_nodes);
        self.links.retain(|&i| i < n_links);
        self.customers.retain(|&i| i < n_customers);
        self.node_set.retain(|&i| i < n_nodes);
        self.link_set.retain(|&i| i < n_links);
        self.customer_set.retain(|&i| i < n_customers);
    }
}


#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeSymbology {
    None,
    Pressure,
    Head,
    Demand,
    BaseDemand,
    Quality,
    InitQuality,
    Elevation,
    Emitter,
}

impl NodeSymbology {
    pub fn all() -> &'static [NodeSymbology] {
        &[
            Self::None,
            Self::Pressure,
            Self::Head,
            Self::Demand,
            Self::BaseDemand,
            Self::Elevation,
            Self::Quality,
            Self::InitQuality,
            Self::Emitter,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None (Default)",
            Self::Pressure => "Pressure",
            Self::Head => "Hydraulic Head",
            Self::Demand => "Actual Demand",
            Self::BaseDemand => "Base Demand",
            Self::Quality => "Water Quality",
            Self::InitQuality => "Initial Quality",
            Self::Elevation => "Elevation",
            Self::Emitter => "Emitter Coeff",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkSymbology {
    None,
    Velocity,
    Flow,
    Headloss,
    Diameter,
    Length,
    Roughness,
    MinorLoss,
}

impl LinkSymbology {
    pub fn all() -> &'static [LinkSymbology] {
        &[
            Self::None,
            Self::Velocity,
            Self::Flow,
            Self::Headloss,
            Self::Diameter,
            Self::Length,
            Self::Roughness,
            Self::MinorLoss,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None (Default)",
            Self::Velocity => "Velocity",
            Self::Flow => "Flow |Q|",
            Self::Headloss => "Unit Headloss",
            Self::Diameter => "Diameter",
            Self::Length => "Length",
            Self::Roughness => "Roughness",
            Self::MinorLoss => "Minor Loss (K)",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeLabelMetric {
    None,
    FollowSymbology,
    Pressure,
    Head,
    Demand,
    BaseDemand,
    Pattern,
    Quality,
    InitQuality,
    Elevation,
    Emitter,
}

impl NodeLabelMetric {
    pub fn primary_options() -> &'static [NodeLabelMetric] {
        &[
            Self::FollowSymbology,
            Self::Pressure,
            Self::Head,
            Self::Demand,
            Self::BaseDemand,
            Self::Pattern,
            Self::Elevation,
            Self::Quality,
            Self::InitQuality,
            Self::Emitter,
        ]
    }

    pub fn secondary_options() -> &'static [NodeLabelMetric] {
        &[
            Self::None,
            Self::Pressure,
            Self::Head,
            Self::Demand,
            Self::BaseDemand,
            Self::Pattern,
            Self::Elevation,
            Self::Quality,
            Self::InitQuality,
            Self::Emitter,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::FollowSymbology => "Follow Symbology",
            Self::Pressure => "Pressure",
            Self::Head => "Hydraulic Head",
            Self::Demand => "Actual Demand",
            Self::BaseDemand => "Base Demand",
            Self::Pattern => "Demand Pattern",
            Self::Quality => "Water Quality",
            Self::InitQuality => "Initial Quality",
            Self::Elevation => "Elevation",
            Self::Emitter => "Emitter Coeff",
        }
    }

    pub fn default_suffix(self, sym: NodeSymbology, units: crate::model::network::FlowUnits, q_unit: &str) -> String {
        let eff = match self {
            Self::FollowSymbology => match sym {
                NodeSymbology::Pressure | NodeSymbology::None => Self::Pressure,
                NodeSymbology::Head => Self::Head,
                NodeSymbology::Demand => Self::Demand,
                NodeSymbology::BaseDemand => Self::BaseDemand,
                NodeSymbology::Quality => Self::Quality,
                NodeSymbology::InitQuality => Self::InitQuality,
                NodeSymbology::Elevation => Self::Elevation,
                NodeSymbology::Emitter => Self::Emitter,
            },
            other => other,
        };
        match eff {
            Self::Pressure => units.pressure_unit().to_string(),
            Self::Head | Self::Elevation => units.head_unit().to_string(),
            Self::Demand | Self::BaseDemand => units.flow_unit().to_string(),
            Self::Quality | Self::InitQuality => if q_unit == "-" { String::new() } else { q_unit.to_string() },
            Self::Emitter => units.emitter_unit().to_string(),
            Self::Pattern | Self::None | Self::FollowSymbology => String::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkLabelMetric {
    None,
    FollowSymbology,
    Velocity,
    Flow,
    Headloss,
    Diameter,
    Length,
    Roughness,
    MinorLoss,
    Status,
    ValveType,
    ValveSetting,
}

impl LinkLabelMetric {
    pub fn primary_options() -> &'static [LinkLabelMetric] {
        &[
            Self::FollowSymbology,
            Self::Velocity,
            Self::Flow,
            Self::Headloss,
            Self::Diameter,
            Self::Length,
            Self::Roughness,
            Self::MinorLoss,
            Self::Status,
            Self::ValveType,
            Self::ValveSetting,
        ]
    }

    pub fn secondary_options() -> &'static [LinkLabelMetric] {
        &[
            Self::None,
            Self::Velocity,
            Self::Flow,
            Self::Headloss,
            Self::Diameter,
            Self::Length,
            Self::Roughness,
            Self::MinorLoss,
            Self::Status,
            Self::ValveType,
            Self::ValveSetting,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::FollowSymbology => "Follow Symbology",
            Self::Velocity => "Velocity",
            Self::Flow => "Flow |Q|",
            Self::Headloss => "Unit Headloss",
            Self::Diameter => "Diameter",
            Self::Length => "Length",
            Self::Roughness => "Roughness",
            Self::MinorLoss => "Minor Loss (K)",
            Self::Status => "Status",
            Self::ValveType => "Valve Type",
            Self::ValveSetting => "Valve Setting",
        }
    }

    pub fn default_suffix(self, sym: LinkSymbology, units: crate::model::network::FlowUnits) -> String {
        let eff = match self {
            Self::FollowSymbology => match sym {
                LinkSymbology::Velocity | LinkSymbology::None => Self::Velocity,
                LinkSymbology::Flow => Self::Flow,
                LinkSymbology::Headloss => Self::Headloss,
                LinkSymbology::Diameter => Self::Diameter,
                LinkSymbology::Length => Self::Length,
                LinkSymbology::Roughness => Self::Roughness,
                LinkSymbology::MinorLoss => Self::MinorLoss,
            },
            other => other,
        };
        match eff {
            Self::Velocity => units.velocity_unit().to_string(),
            Self::Flow => units.flow_unit().to_string(),
            Self::Headloss => units.headloss_unit().to_string(),
            Self::Diameter => units.diameter_unit().to_string(),
            Self::Length => units.length_unit().to_string(),
            Self::Roughness | Self::MinorLoss | Self::Status | Self::ValveType | Self::ValveSetting | Self::None | Self::FollowSymbology => String::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabelSizeMode {
    Relative,
    Absolute,
}

impl LabelSizeMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Relative => "Relative (Fixed Screen)",
            Self::Absolute => "Absolute (World Size)",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabelRotationMode {
    Auto,
    Perpendicular,
}

impl LabelRotationMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto (Horizontal)",
            Self::Perpendicular => "Perpendicular (90° Pipe)",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabelColorMode {
    AutoTheme,
    MatchSymbology,
    Custom,
}

impl LabelColorMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::AutoTheme => "Auto (Theme)",
            Self::MatchSymbology => "Match Symbology",
            Self::Custom => "Custom Color",
        }
    }
}

#[derive(Clone, Debug)]
pub struct NodeLabelConfig {
    pub enabled: bool,
    pub show_id: bool,
    pub show_value: bool,
    pub metric: NodeLabelMetric,
    pub second_metric: NodeLabelMetric,
    pub show_unit: bool,
    pub decimals: usize,
    pub font_size: f32,
    pub size_mode: LabelSizeMode,
    pub rotation_mode: LabelRotationMode,
    pub offset_x: f32,
    pub offset_y: f32,
    pub color_mode: LabelColorMode,
    pub custom_color: Color32,
    pub show_bg: bool,
    pub use_custom_bg: bool,
    pub custom_bg: Color32,
    pub bg_opacity: f32,
    pub prefix_1: String,
    pub suffix_1: String,
    pub suffix_1_custom: bool,
    pub prefix_2: String,
    pub suffix_2: String,
    pub suffix_2_custom: bool,
}

impl Default for NodeLabelConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            show_id: true,
            show_value: true,
            metric: NodeLabelMetric::FollowSymbology,
            second_metric: NodeLabelMetric::None,
            show_unit: true,
            decimals: 2,
            font_size: 10.5_f32,
            size_mode: LabelSizeMode::Relative,
            rotation_mode: LabelRotationMode::Auto,
            offset_x: 0.0_f32,
            offset_y: -15.0_f32,
            color_mode: LabelColorMode::AutoTheme,
            custom_color: Color32::from_rgb(30, 64, 175),
            show_bg: true,
            use_custom_bg: false,
            custom_bg: Color32::from_rgb(255, 255, 255),
            bg_opacity: 0.88_f32,
            prefix_1: String::new(),
            suffix_1: "m".into(),
            suffix_1_custom: false,
            prefix_2: String::new(),
            suffix_2: String::new(),
            suffix_2_custom: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct LinkLabelConfig {
    pub enabled: bool,
    pub show_id: bool,
    pub show_value: bool,
    pub metric: LinkLabelMetric,
    pub second_metric: LinkLabelMetric,
    pub show_unit: bool,
    pub decimals: usize,
    pub font_size: f32,
    pub size_mode: LabelSizeMode,
    pub rotation_mode: LabelRotationMode,
    pub offset_x: f32,
    pub offset_y: f32,
    pub color_mode: LabelColorMode,
    pub custom_color: Color32,
    pub show_bg: bool,
    pub use_custom_bg: bool,
    pub custom_bg: Color32,
    pub bg_opacity: f32,
    pub prefix_1: String,
    pub suffix_1: String,
    pub suffix_1_custom: bool,
    pub prefix_2: String,
    pub suffix_2: String,
    pub suffix_2_custom: bool,
    pub hide_below_px: f32,
}

impl Default for LinkLabelConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            show_id: false,
            show_value: true,
            metric: LinkLabelMetric::FollowSymbology,
            second_metric: LinkLabelMetric::None,
            show_unit: true,
            decimals: 2,
            font_size: 10.0_f32,
            size_mode: LabelSizeMode::Relative,
            rotation_mode: LabelRotationMode::Auto,
            offset_x: 0.0_f32,
            offset_y: -12.0_f32,
            color_mode: LabelColorMode::MatchSymbology,
            custom_color: Color32::from_rgb(15, 118, 110),
            show_bg: true,
            use_custom_bg: false,
            custom_bg: Color32::from_rgb(255, 255, 255),
            bg_opacity: 0.90_f32,
            prefix_1: String::new(),
            suffix_1: "m/s".into(),
            suffix_1_custom: false,
            prefix_2: String::new(),
            suffix_2: String::new(),
            suffix_2_custom: false,
            hide_below_px: 26.0_f32,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Camera2DAnim {
    pub start_x: f64,
    pub start_y: f64,
    pub start_zoom: f64,
    pub target_x: f64,
    pub target_y: f64,
    pub target_zoom: f64,
    pub started_at: std::time::Instant,
    pub duration_sec: f32,
}

#[derive(Clone, Debug)]
pub struct Camera2D {
    pub center_x: f64,
    pub center_y: f64,
    pub px_per_unit: f64,
    pub rotation_rad: f64,
    pub anim: Option<Camera2DAnim>,
}

impl Default for Camera2D {
    fn default() -> Self {
        Self {
            center_x: 500.0,
            center_y: 350.0,
            px_per_unit: 0.85,
            rotation_rad: 0.0,
            anim: None,
        }
    }
}

impl Camera2D {
    pub fn world_to_screen(&self, rect: Rect, wx: f64, wy: f64) -> Pos2 {
        let dx = (wx - self.center_x) * self.px_per_unit;
        let dy = -(wy - self.center_y) * self.px_per_unit;
        if self.rotation_rad.abs() < 1e-6_f64 {
            return pos2((rect.center().x as f64 + dx) as f32, (rect.center().y as f64 + dy) as f32);
        }
        let (c, s) = (self.rotation_rad.cos(), self.rotation_rad.sin());
        let rx = dx * c - dy * s;
        let ry = dx * s + dy * c;
        pos2((rect.center().x as f64 + rx) as f32, (rect.center().y as f64 + ry) as f32)
    }

    pub fn screen_to_world(&self, rect: Rect, sp: Pos2) -> (f64, f64) {
        let rx = sp.x as f64 - rect.center().x as f64;
        let ry = sp.y as f64 - rect.center().y as f64;
        let (dx, dy) = if self.rotation_rad.abs() < 1e-6_f64 {
            (rx, ry)
        } else {
            let (c, s) = (self.rotation_rad.cos(), self.rotation_rad.sin());
            (rx * c + ry * s, -rx * s + ry * c)
        };
        let wx = self.center_x + dx / self.px_per_unit;
        let wy = self.center_y - dy / self.px_per_unit;
        (wx, wy)
    }

    pub fn fit_network(&mut self, rect: Rect, model: &NetworkModel) {
        let Some((min_x, min_y, max_x, max_y)) = model.bounds() else {
            *self = Self::default();
            return;
        };
        let span_x = (max_x - min_x).abs().max(1e-4);
        let span_y = (max_y - min_y).abs().max(1e-4);
        let usable_w = (rect.width() as f64 - 160.0).max(120.0);
        let usable_h = (rect.height() as f64 - 160.0).max(120.0);
        self.px_per_unit = (usable_w / span_x).min(usable_h / span_y).clamp(1e-5, 1e8);
        self.center_x = (min_x + max_x) * 0.5;
        self.center_y = (min_y + max_y) * 0.5;
    }

    pub fn fit_bounds(&mut self, rect: Rect, min_x: f64, min_y: f64, max_x: f64, max_y: f64) {
        let span_x = (max_x - min_x).abs().max(1e-4);
        let span_y = (max_y - min_y).abs().max(1e-4);
        let usable_w = (rect.width() as f64 - 120.0).max(120.0);
        let usable_h = (rect.height() as f64 - 120.0).max(120.0);
        self.px_per_unit = (usable_w / span_x).min(usable_h / span_y).clamp(1e-5, 1e8);
        self.center_x = (min_x + max_x) * 0.5;
        self.center_y = (min_y + max_y) * 0.5;
    }

    pub fn cancel_anim(&mut self) {
        self.anim = None;
    }

    pub fn tick_anim(&mut self, ctx: &egui::Context) {
        if let Some(a) = &self.anim {
            let raw_t = (a.started_at.elapsed().as_secs_f32() / a.duration_sec.max(0.01_f32)).clamp(0.0_f32, 1.0_f32);
            let e = ease_out_cubic(raw_t) as f64;
            self.center_x = a.start_x + (a.target_x - a.start_x) * e;
            self.center_y = a.start_y + (a.target_y - a.start_y) * e;
            // Geometric interpolation for zoom feels linear to the eye
            let lz0 = a.start_zoom.max(1e-5_f64).ln();
            let lz1 = a.target_zoom.max(1e-5_f64).ln();
            self.px_per_unit = (lz0 + (lz1 - lz0) * e).exp();
            if raw_t >= 1.0_f32 {
                self.center_x = a.target_x;
                self.center_y = a.target_y;
                self.px_per_unit = a.target_zoom;
                self.anim = None;
            } else {
                ctx.request_repaint();
            }
        }
    }

    pub fn zoom_to_point(&mut self, wx: f64, wy: f64, min_px_per_unit: f64) {
        let target_zoom = self.px_per_unit.max(min_px_per_unit);
        self.anim = Some(Camera2DAnim {
            start_x: self.center_x,
            start_y: self.center_y,
            start_zoom: self.px_per_unit,
            target_x: wx,
            target_y: wy,
            target_zoom,
            started_at: std::time::Instant::now(),
            duration_sec: 0.22_f32,
        });
    }
}

#[derive(Clone)]
pub struct CanvasDisplayOptions {
    pub basemap: BasemapProvider,
    pub basemap_opacity: f32,
    pub show_grid: bool,
    pub show_arrows: bool,
    pub show_customers: bool,
    pub show_reservoir_zones: bool,
    pub show_tank_zones: bool,
    pub show_valve_zones: bool,
    pub node_symbology: NodeSymbology,
    pub link_symbology: LinkSymbology,
    pub node_range_auto: bool,
    pub node_range_min: f64,
    pub node_range_max: f64,
    pub link_range_auto: bool,
    pub link_range_min: f64,
    pub link_range_max: f64,
    pub node_labels: NodeLabelConfig,
    pub link_labels: LinkLabelConfig,
    pub size_mode: LabelSizeMode,
    pub node_size_scale: f32,
    pub pipe_width_scale: f32,
    pub arrow_size_scale: f32,
}

impl Default for CanvasDisplayOptions {
    fn default() -> Self {
        Self {
            basemap: BasemapProvider::None,
            basemap_opacity: 0.85_f32,
            show_grid: true,
            show_arrows: true,
            show_customers: true,
            show_reservoir_zones: false,
            show_tank_zones: false,
            show_valve_zones: false,
            node_symbology: NodeSymbology::None,
            link_symbology: LinkSymbology::None,
            node_range_auto: true,
            node_range_min: 0.0_f64,
            node_range_max: 60.0_f64,
            link_range_auto: true,
            link_range_min: 0.0_f64,
            link_range_max: 3.0_f64,
            node_labels: NodeLabelConfig::default(),
            link_labels: LinkLabelConfig::default(),
            size_mode: LabelSizeMode::Relative,
            node_size_scale: 1.0_f32,
            pipe_width_scale: 1.0_f32,
            arrow_size_scale: 1.0_f32,
        }
    }
}

pub struct CanvasState {
    pub camera: Camera2D,
    pub needs_fit: bool,
    pub hover_world: Option<(f64, f64)>,
    pub dragging_node: Option<usize>,
    pub dragging_customer: Option<usize>,
    pub dragging_annotation: Option<usize>,
    pub dragging_vertex: Option<(usize, usize)>,
    pub dragging_group: bool,
    pub drawing_link_from: Option<usize>,
    pub pending_pipe_vertices: Vec<(f64, f64)>,
    pub review_highlight: Option<(f64, f64)>,
    pub active_trace: Option<crate::model::analysis::NetworkTraceResult>,
    pub polygon_pts: Vec<(f64, f64)>,
    pub last_rect: Rect,
    /// Reusable generation-stamped screen-space occupancy grid for dense large-node overdraw culling.
    occ_grid: Vec<u32>,
    occ_gen: u32,
    /// Reusable polyline vertex buffer to avoid per-link heap allocations during rendering.
    pts_scratch: Vec<Pos2>,
}

impl Default for CanvasState {
    fn default() -> Self {
        Self {
            camera: Camera2D::default(),
            needs_fit: true,
            hover_world: None,
            dragging_node: None,
            dragging_customer: None,
            dragging_annotation: None,
            dragging_vertex: None,
            dragging_group: false,
            drawing_link_from: None,
            pending_pipe_vertices: Vec::new(),
            review_highlight: None,
            active_trace: None,
            polygon_pts: Vec::new(),
            last_rect: Rect::NOTHING,
            occ_grid: Vec::new(),
            occ_gen: 0,
            pts_scratch: Vec::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct PendingPipeSplitNode {
    pub kind: NodeKind,
    pub link_idx: usize,
    pub link_id: String,
    pub raw_world: (f64, f64),
    pub snap_world: (f64, f64),
    pub frac: f64,
    pub len1: f64,
    pub len2: f64,
}

pub struct CanvasEvents {
    pub model_mutated: bool,
    pub status_hint: Option<String>,
    pub hgl_clicked_node: Option<(usize, bool)>,
    pub hovered_node_id: Option<String>,
    pub group_changed: bool,
    pub pending_pipe_split: Option<PendingPipeSplitNode>,
}

#[allow(clippy::too_many_arguments)]
pub fn draw_canvas(
    ui: &mut Ui,
    palette: &Palette,
    model: &mut NetworkModel,
    results: Option<&SimulationResults>,
    current_step: usize,
    tool: ActiveTool,
    selection: &mut Selection,
    group: &mut GroupSelection,
    display: &CanvasDisplayOptions,
    dem: Option<&DemLayer>,
    create_defaults: &ToolCreationDefaults,
    backdrops: &[BackdropLayer],
    tile_mgr: &mut TileManager,
    hgl_waypoints: &[usize],
    hgl_profile: Option<&HglProfileData>,
    profile_synced_node: Option<&str>,
    zones: &[crate::model::analysis::HydraulicZone],
    attr_bounds: &ModelAttrBounds,
    state: &mut CanvasState,
) -> CanvasEvents {
    let mut events = CanvasEvents {
        model_mutated: false,
        status_hint: None,
        hgl_clicked_node: None,
        hovered_node_id: None,
        group_changed: false,
        pending_pipe_split: None,
    };
    group.sanitize(model.nodes.len(), model.links.len(), model.customers.len());

    let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    state.last_rect = rect;

    if state.needs_fit && rect.width() > 60.0 && rect.height() > 60.0 {
        state.camera.cancel_anim();
        state.camera.fit_network(rect, model);
        state.needs_fit = false;
    }
    state.camera.tick_anim(ui.ctx());

    // On touchscreens (Android), `hover_pos()` is None on tap release — always fall back to interact/latest pointer pos!
    let pointer_pos = response
        .hover_pos()
        .or_else(|| response.interact_pointer_pos())
        .or_else(|| {
            ui.input(|i| i.pointer.interact_pos().or_else(|| i.pointer.latest_pos()))
                .filter(|p| rect.contains(*p))
        });
    state.hover_world = pointer_pos.map(|p| state.camera.screen_to_world(rect, p));

    // Multi-touch (Touchscreen 2-finger pinch zoom + pinch rotate + 2-finger pan) & Touchpad pinch-zoom (`zoom_delta`)
    let multi_touch_active = if let Some(mt) = ui.input(|i| i.multi_touch()) {
        if rect.contains(mt.start_pos) {
            state.camera.cancel_anim();
            // Two-finger pinch zoom anchored at touch center
            if (mt.zoom_delta - 1.0_f32).abs() > 1e-4_f32 {
                let factor = (mt.zoom_delta as f64).clamp(0.45_f64, 2.25_f64);
                let (wx_before, wy_before) = state.camera.screen_to_world(rect, mt.start_pos);
                state.camera.px_per_unit = (state.camera.px_per_unit * factor).clamp(1e-5_f64, 1e8_f64);
                let (wx_after, wy_after) = state.camera.screen_to_world(rect, mt.start_pos);
                state.camera.center_x += wx_before - wx_after;
                state.camera.center_y += wy_before - wy_after;
            }
            // Two-finger pinch rotate anchored at touch center
            if mt.rotation_delta.abs() > 1e-4_f32 {
                let (wx_before, wy_before) = state.camera.screen_to_world(rect, mt.start_pos);
                state.camera.rotation_rad = (state.camera.rotation_rad + mt.rotation_delta as f64)
                    .rem_euclid(std::f64::consts::TAU);
                let (wx_after, wy_after) = state.camera.screen_to_world(rect, mt.start_pos);
                state.camera.center_x += wx_before - wx_after;
                state.camera.center_y += wy_before - wy_after;
            }
            // Two-finger pan
            if mt.translation_delta.length_sq() > 1e-4_f32 {
                let delta = mt.translation_delta;
                let (dx, dy) = if state.camera.rotation_rad.abs() < 1e-6_f64 {
                    (delta.x as f64, delta.y as f64)
                } else {
                    let (c, s) = (state.camera.rotation_rad.cos(), state.camera.rotation_rad.sin());
                    (delta.x as f64 * c + delta.y as f64 * s, -delta.x as f64 * s + delta.y as f64 * c)
                };
                state.camera.center_x -= dx / state.camera.px_per_unit;
                state.camera.center_y += dy / state.camera.px_per_unit;
            }
            true
        } else {
            false
        }
    } else {
        false
    };

    if response.hovered() && !multi_touch_active {
        let (scroll_y, scroll_x, shift_zoom, pinch_zoom) = ui.input(|i| {
            (i.smooth_scroll_delta.y, i.smooth_scroll_delta.x, i.modifiers.shift, i.zoom_delta())
        });
        // Trackpad / Precision Touchpad pinch-in & pinch-out (or Ctrl+Scroll)
        if (pinch_zoom - 1.0_f32).abs() > 1e-4_f32 {
            state.camera.cancel_anim();
            let factor = (pinch_zoom as f64).clamp(0.45_f64, 2.25_f64);
            let anchor = pointer_pos.unwrap_or_else(|| rect.center());
            let (wx_before, wy_before) = state.camera.screen_to_world(rect, anchor);
            state.camera.px_per_unit = (state.camera.px_per_unit * factor).clamp(1e-5_f64, 1e8_f64);
            let (wx_after, wy_after) = state.camera.screen_to_world(rect, anchor);
            state.camera.center_x += wx_before - wx_after;
            state.camera.center_y += wy_before - wy_after;
        } else {
            let scroll = if scroll_y.abs() >= scroll_x.abs() { scroll_y } else if shift_zoom { scroll_x } else { scroll_y };
            if scroll.abs() > 0.01_f32 {
                state.camera.cancel_anim();
                // Normal scroll / touchpad scroll: snappy zoom; Shift+Scroll: ultra-fine precision
                let speed = if shift_zoom { 0.0010_f64 } else { 0.0068_f64 };
                let factor = (scroll as f64 * speed).exp().clamp(0.45_f64, 2.25_f64);
                if let Some(p) = pointer_pos {
                    let (wx_before, wy_before) = state.camera.screen_to_world(rect, p);
                    state.camera.px_per_unit = (state.camera.px_per_unit * factor).clamp(1e-5_f64, 1e8_f64);
                    let (wx_after, wy_after) = state.camera.screen_to_world(rect, p);
                    state.camera.center_x += wx_before - wx_after;
                    state.camera.center_y += wy_before - wy_after;
                } else {
                    state.camera.px_per_unit = (state.camera.px_per_unit * factor).clamp(1e-5_f64, 1e8_f64);
                }
            }
        }
    }

    let space_down = ui.input(|i| i.key_down(Key::Space)) && !ui.ctx().wants_keyboard_input();
    // Unified Select + Pan: left-click drag in Select mode ALWAYS pans (even when starting on a node/link) + touch drag!
    let is_panning = !multi_touch_active
        && (response.dragged_by(PointerButton::Middle)
            || response.dragged_by(PointerButton::Secondary)
            || (response.dragged_by(PointerButton::Primary)
                && (tool == ActiveTool::Select || space_down)));

    if is_panning {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        state.camera.cancel_anim();
        let delta = response.drag_delta();
        let (dx, dy) = if state.camera.rotation_rad.abs() < 1e-6_f64 {
            (delta.x as f64, delta.y as f64)
        } else {
            let (c, s) = (state.camera.rotation_rad.cos(), state.camera.rotation_rad.sin());
            (delta.x as f64 * c + delta.y as f64 * s, -delta.x as f64 * s + delta.y as f64 * c)
        };
        state.camera.center_x -= dx / state.camera.px_per_unit;
        state.camera.center_y += dy / state.camera.px_per_unit;
    }

    if response.double_clicked_by(PointerButton::Middle) {
        state.camera.fit_network(rect, model);
    }

    if response.secondary_clicked() && state.drawing_link_from.is_some() {
        state.drawing_link_from = None;
        state.pending_pipe_vertices.clear();
        events.status_hint = Some("Gambar pipa dibatalkan (alat tetap aktif)".into());
    }

    let fast_cam = Camera2DFast::new(&state.camera, rect);
    let skip_hit_test = is_panning;
    let node_hit_r = if cfg!(target_os = "android") { 24.0_f32 } else { 14.0_f32 };
    let cust_hit_r = if cfg!(target_os = "android") { 18.0_f32 } else { 11.0_f32 };
    let link_hit_r = if cfg!(target_os = "android") { 16.0_f32 } else { 9.0_f32 };
    let hovered_node = if skip_hit_test {
        None
    } else {
        pointer_pos.and_then(|p| find_node_at_fast(&fast_cam, &model.nodes, p, node_hit_r))
    };
    let hovered_annotation = if !skip_hit_test && hovered_node.is_none() && !model.annotations.is_empty() {
        let nm: HashMap<&str, usize> = model.nodes.iter().enumerate().map(|(i, n)| (n.id.as_str(), i)).collect();
        pointer_pos.and_then(|p| find_annotation_at(&fast_cam, &model.nodes, &nm, &model.annotations, p))
    } else {
        None
    };
    let hovered_customer = if !skip_hit_test && hovered_node.is_none() && hovered_annotation.is_none() && display.show_customers {
        pointer_pos.and_then(|p| find_customer_at_fast(&fast_cam, &model.customers, p, cust_hit_r))
    } else {
        None
    };
    let hovered_link = if !skip_hit_test && hovered_node.is_none() && hovered_annotation.is_none() && hovered_customer.is_none() {
        let nm: HashMap<&str, usize> = model.nodes.iter().enumerate().map(|(i, n)| (n.id.as_str(), i)).collect();
        pointer_pos.and_then(|p| find_link_at_fast(&fast_cam, &model.nodes, &nm, &model.links, p, link_hit_r))
    } else {
        None
    };

    // Detect hovered vertex handle on currently selected Pipe (for double-click delete & drag)
    let hovered_vertex: Option<(usize, usize)> = if let (Selection::Link(lidx), Some(ptr)) = (*selection, pointer_pos) {
        model.links.get(lidx).and_then(|l| {
            if l.kind != LinkKind::Pipe {
                return None;
            }
            l.vertices.iter().enumerate().find_map(|(vi, &(vx, vy))| {
                let sp = state.camera.world_to_screen(rect, vx, vy);
                if sp.distance(ptr) <= 10.0_f32 { Some((lidx, vi)) } else { None }
            })
        })
    } else {
        None
    };

    if let Some(nidx) = hovered_node {
        events.hovered_node_id = Some(model.nodes[nidx].id.clone());
    } else if let (Some(lidx), Some(ptr)) = (hovered_link, pointer_pos) {
        let link = &model.links[lidx];
        let on_profile = hgl_profile
            .map(|p| p.path_link_ids.iter().any(|id| id == &link.id))
            .unwrap_or(false);
        if on_profile {
            if let (Some(na), Some(nb)) = (
                model.nodes.iter().find(|n| n.id == link.from),
                model.nodes.iter().find(|n| n.id == link.to),
            ) {
                let pa = fast_cam.project(na.x, na.y);
                let pb = fast_cam.project(nb.x, nb.y);
                let chosen = if pa.distance_sq(ptr) <= pb.distance_sq(ptr) { &link.from } else { &link.to };
                events.hovered_node_id = Some(chosen.clone());
            }
        }
    }

    let shift_down = ui.input(|i| i.modifiers.shift);
    let enter_pressed = ui.input(|i| i.key_pressed(Key::Enter)) && !ui.ctx().wants_keyboard_input();

    if tool != ActiveTool::SelectRegion && !state.polygon_pts.is_empty() {
        state.polygon_pts.clear();
    }
    if tool != ActiveTool::AddPipe && !state.pending_pipe_vertices.is_empty() {
        state.pending_pipe_vertices.clear();
    }

    // Dragging nodes, customers, text annotations, OR entire GroupSelection ONLY in MoveItem mode
    if tool == ActiveTool::MoveItem && !space_down {
        if response.drag_started_by(PointerButton::Primary) && !shift_down {
            if let Some((li, vi)) = hovered_vertex {
                state.dragging_vertex = Some((li, vi));
            } else if tool == ActiveTool::MoveItem && !group.is_empty() {
                state.dragging_group = true;
            } else if let Some(nidx) = hovered_node {
                if group.contains_node(nidx) {
                    state.dragging_group = true;
                } else {
                    state.dragging_node = Some(nidx);
                    *selection = Selection::Node(nidx);
                    group.clear();
                }
            } else if let Some(aidx) = hovered_annotation {
                state.dragging_annotation = Some(aidx);
                *selection = Selection::Annotation(aidx);
                group.clear();
            } else if let Some(cidx) = hovered_customer {
                if group.contains_customer(cidx) {
                    state.dragging_group = true;
                } else {
                    state.dragging_customer = Some(cidx);
                    *selection = Selection::Customer(cidx);
                    group.clear();
                }
            }
        }
        if response.dragged_by(PointerButton::Primary) {
            if let Some((li, vi)) = state.dragging_vertex {
                if let Some((wx, wy)) = state.hover_world {
                    if let Some(l) = model.links.get_mut(li) {
                        if let Some(v) = l.vertices.get_mut(vi) {
                            *v = (wx, wy);
                            if l.auto_length_map {
                                if let (Some(na), Some(nb)) = (
                                    model.nodes.iter().find(|n| n.id == l.from),
                                    model.nodes.iter().find(|n| n.id == l.to),
                                ) {
                                    let mut pts = Vec::with_capacity(l.vertices.len() + 2);
                                    pts.push((na.x, na.y));
                                    pts.extend_from_slice(&l.vertices);
                                    pts.push((nb.x, nb.y));
                                    let nl = model.geo.polyline_length_in_units(&pts, model.options.units.is_si());
                                    if nl.is_finite() && nl > 0.1_f64 {
                                        l.length = nl;
                                    }
                                }
                            }
                            events.model_mutated = true;
                        }
                    }
                }
            } else if state.dragging_group {
                let d_scr = response.drag_delta();
                let (rot_dx, rot_dy) = if state.camera.rotation_rad.abs() < 1e-6_f64 {
                    (d_scr.x as f64, d_scr.y as f64)
                } else {
                    let (c, s) = (state.camera.rotation_rad.cos(), state.camera.rotation_rad.sin());
                    (d_scr.x as f64 * c + d_scr.y as f64 * s, -d_scr.x as f64 * s + d_scr.y as f64 * c)
                };
                let dwx = rot_dx / state.camera.px_per_unit;
                let dwy = -rot_dy / state.camera.px_per_unit;
                if dwx.abs() > 1e-9_f64 || dwy.abs() > 1e-9_f64 {
                    let mut moved_ids = Vec::with_capacity(group.nodes.len());
                    for &ni in &group.nodes {
                        if let Some(n) = model.nodes.get_mut(ni) {
                            n.x += dwx;
                            n.y += dwy;
                            if n.auto_elev_dem {
                                if let Some(e) = dem.and_then(|d| d.sample(n.x, n.y)) {
                                    n.elevation = e;
                                }
                            }
                            moved_ids.push(n.id.clone());
                        }
                    }
                    for &li in &group.links {
                        if let Some(l) = model.links.get_mut(li) {
                            for v in &mut l.vertices {
                                v.0 += dwx;
                                v.1 += dwy;
                            }
                        }
                    }
                    for &ci in &group.customers {
                        if let Some(c) = model.customers.get_mut(ci) {
                            c.x += dwx;
                            c.y += dwy;
                            if c.auto_elev_dem {
                                if let Some(e) = dem.and_then(|d| d.sample(c.x, c.y)) {
                                    c.elevation = e;
                                }
                            }
                        }
                    }
                    for mid in moved_ids {
                        recompute_connected_pipe_lengths(model, &mid, false);
                    }
                    events.model_mutated = true;
                }
            } else if let Some(aidx) = state.dragging_annotation {
                let delta = response.drag_delta();
                if let Some(ann) = model.annotations.get_mut(aidx) {
                    if ann.anchor_node_id.is_some() {
                        ann.offset_x += delta.x;
                        ann.offset_y += delta.y;
                    } else if let Some((wx, wy)) = state.hover_world {
                        ann.x = wx;
                        ann.y = wy;
                    }
                    events.model_mutated = true;
                }
            } else if let Some((wx, wy)) = state.hover_world {
                if let Some(nidx) = state.dragging_node {
                    if let Some(node) = model.nodes.get_mut(nidx) {
                        node.x = wx;
                        node.y = wy;
                        if node.auto_elev_dem {
                            if let Some(elev) = dem.and_then(|d| d.sample(wx, wy)) {
                                node.elevation = elev;
                            }
                        }
                        let moved_id = node.id.clone();
                        recompute_connected_pipe_lengths(model, &moved_id, false);
                        events.model_mutated = true;
                    }
                } else if let Some(cidx) = state.dragging_customer {
                    if let Some(cp) = model.customers.get_mut(cidx) {
                        cp.x = wx;
                        cp.y = wy;
                        if cp.auto_elev_dem {
                            if let Some(elev) = dem.and_then(|d| d.sample(wx, wy)) {
                                cp.elevation = elev;
                            }
                        }
                        events.model_mutated = true;
                    }
                }
            }
        }
        if response.drag_stopped() {
            state.dragging_node = None;
            state.dragging_customer = None;
            state.dragging_annotation = None;
            state.dragging_vertex = None;
            state.dragging_group = false;
        }
    } else {
        state.dragging_node = None;
        state.dragging_customer = None;
        state.dragging_annotation = None;
        state.dragging_vertex = None;
        state.dragging_group = false;
    }

    // Polygon Region Select: finish via Double-Click, Right-Click, or Enter
    let mut finish_polygon = false;
    if tool == ActiveTool::SelectRegion && state.polygon_pts.len() >= 3 {
        if response.double_clicked_by(PointerButton::Primary)
            || response.secondary_clicked()
            || enter_pressed
        {
            finish_polygon = true;
        }
    }

    if tool == ActiveTool::HglPicker && response.double_clicked_by(PointerButton::Primary) {
        if let Some(nidx) = hovered_node {
            events.hgl_clicked_node = Some((nidx, true));
        }
    } else if tool == ActiveTool::Select && !space_down && response.double_clicked_by(PointerButton::Primary) {
        if let Some((li, vi)) = hovered_vertex {
            // Double-click on existing vertex -> DELETE vertex
            if let Some(l) = model.links.get_mut(li) {
                if vi < l.vertices.len() {
                    l.vertices.remove(vi);
                    if l.auto_length_map {
                        if let (Some(na), Some(nb)) = (
                            model.nodes.iter().find(|n| n.id == l.from),
                            model.nodes.iter().find(|n| n.id == l.to),
                        ) {
                            let mut pts = Vec::with_capacity(l.vertices.len() + 2);
                            pts.push((na.x, na.y));
                            pts.extend_from_slice(&l.vertices);
                            pts.push((nb.x, nb.y));
                            let nl = model.geo.polyline_length_in_units(&pts, model.options.units.is_si());
                            if nl.is_finite() && nl > 0.1_f64 {
                                l.length = nl;
                            }
                        }
                    }
                    events.model_mutated = true;
                    events.status_hint = Some(format!("Vertex pipa {} dihapus.", l.id));
                }
            }
        } else if let Some(ptr) = pointer_pos {
            // Double-click on a Pipe line -> INSERT vertex on closest segment
            let target_lidx = match *selection {
                Selection::Link(li) => Some(li),
                _ => hovered_link,
            };
            if let Some(li) = target_lidx {
                if let Some(l) = model.links.get_mut(li) {
                    if l.kind == LinkKind::Pipe {
                        if let (Some(na_xy), Some(nb_xy)) = (
                            model.nodes.iter().find(|n| n.id == l.from).map(|n| (n.x, n.y)),
                            model.nodes.iter().find(|n| n.id == l.to).map(|n| (n.x, n.y)),
                        ) {
                            let mut world_pts = Vec::with_capacity(l.vertices.len() + 2);
                            world_pts.push(na_xy);
                            world_pts.extend_from_slice(&l.vertices);
                            world_pts.push(nb_xy);

                            let mut best_seg = 0usize;
                            let mut best_dist = f32::INFINITY;
                            let mut best_t = 0.5_f64;
                            for (si, w) in world_pts.windows(2).enumerate() {
                                let sa = fast_cam.project(w[0].0, w[0].1);
                                let sb = fast_cam.project(w[1].0, w[1].1);
                                let ab = sb - sa;
                                let l2 = ab.length_sq();
                                let t = if l2 < 1e-6_f32 { 0.5_f32 } else { ((ptr - sa).dot(ab) / l2).clamp(0.0_f32, 1.0_f32) };
                                let d = ptr.distance(sa + ab * t);
                                if d < best_dist {
                                    best_dist = d;
                                    best_seg = si;
                                    best_t = t as f64;
                                }
                            }
                            if best_dist <= 14.0_f32 {
                                let a = world_pts[best_seg];
                                let b = world_pts[best_seg + 1];
                                let new_vx = a.0 + (b.0 - a.0) * best_t;
                                let new_vy = a.1 + (b.1 - a.1) * best_t;
                                l.vertices.insert(best_seg, (new_vx, new_vy));
                                *selection = Selection::Link(li);
                                if l.auto_length_map {
                                    let mut pts = Vec::with_capacity(l.vertices.len() + 2);
                                    pts.push(na_xy);
                                    pts.extend_from_slice(&l.vertices);
                                    pts.push(nb_xy);
                                    let nl = model.geo.polyline_length_in_units(&pts, model.options.units.is_si());
                                    if nl.is_finite() && nl > 0.1_f64 {
                                        l.length = nl;
                                    }
                                }
                                events.model_mutated = true;
                                events.status_hint = Some(format!(
                                    "Vertex baru ditambahkan ke pipa {} (double-click vertex untuk hapus, drag untuk geser).",
                                    l.id
                                ));
                            }
                        }
                    }
                }
            }
        }
    } else if !finish_polygon && response.clicked_by(PointerButton::Primary) && !space_down {
        match tool {
            ActiveTool::Select | ActiveTool::MoveItem => {
                if shift_down {
                    group.promote_single(*selection);
                    *selection = Selection::None;
                    if let Some(nidx) = hovered_node {
                        group.toggle_node(nidx);
                        events.group_changed = true;
                    } else if let Some(cidx) = hovered_customer {
                        group.toggle_customer(cidx);
                        events.group_changed = true;
                    } else if let Some(lidx) = hovered_link {
                        group.toggle_link(lidx);
                        events.group_changed = true;
                    }
                    if group.total_count() == 1 {
                        if let Some(&ni) = group.nodes.first() {
                            *selection = Selection::Node(ni);
                        } else if let Some(&li) = group.links.first() {
                            *selection = Selection::Link(li);
                        } else if let Some(&ci) = group.customers.first() {
                            *selection = Selection::Customer(ci);
                        }
                        group.clear();
                    }
                } else {
                    group.clear();
                    if let Some(nidx) = hovered_node {
                        *selection = Selection::Node(nidx);
                    } else if let Some(aidx) = hovered_annotation {
                        *selection = Selection::Annotation(aidx);
                    } else if let Some(cidx) = hovered_customer {
                        *selection = Selection::Customer(cidx);
                    } else if let Some(lidx) = hovered_link {
                        *selection = Selection::Link(lidx);
                    } else if let Some((wx, wy)) = state.hover_world {
                        // Clickable Hydraulic Zones (pick smallest-area matching zone when nested)
                        let mut best_zone: Option<(usize, f64)> = None;
                        for (zidx, z) in zones.iter().enumerate() {
                            let kind_on = match z.kind {
                                crate::model::analysis::ZoneKind::Reservoir => display.show_reservoir_zones,
                                crate::model::analysis::ZoneKind::Tank => display.show_tank_zones,
                                crate::model::analysis::ZoneKind::Valve => display.show_valve_zones,
                            };
                            if !kind_on || !z.visible || z.hull_world.len() < 3 {
                                continue;
                            }
                            if crate::model::analysis::point_in_polygon(wx, wy, &z.hull_world) {
                                let area = crate::model::analysis::polygon_area(&z.hull_world);
                                if best_zone.map(|(_, ba)| area < ba).unwrap_or(true) {
                                    best_zone = Some((zidx, area));
                                }
                            }
                        }
                        if let Some((zidx, _)) = best_zone {
                            *selection = Selection::Zone(zidx);
                        } else {
                            *selection = Selection::None;
                        }
                    } else {
                        *selection = Selection::None;
                    }
                }
            }
            ActiveTool::SelectRegion => {
                if let (Some(ptr), Some((wx, wy))) = (pointer_pos, state.hover_world) {
                    // Snap-close when clicking near the first vertex with >= 3 points
                    let close_snap = if state.polygon_pts.len() >= 3 {
                        let first_scr = state.camera.world_to_screen(rect, state.polygon_pts[0].0, state.polygon_pts[0].1);
                        first_scr.distance(ptr) <= 14.0_f32
                    } else {
                        false
                    };
                    if close_snap {
                        finish_polygon = true;
                    } else {
                        state.polygon_pts.push((wx, wy));
                        events.status_hint = Some(format!(
                            "Polygon vertex #{} — klik titik awal / Double-Click / Klik kanan / Enter untuk selesai",
                            state.polygon_pts.len()
                        ));
                    }
                }
            }
            ActiveTool::Trace => {
                let trace_opt = if let Some(nidx) = hovered_node {
                    *selection = Selection::Node(nidx);
                    crate::model::analysis::trace_network_from_node(model, results, current_step, nidx)
                } else if let Some(lidx) = hovered_link {
                    *selection = Selection::Link(lidx);
                    crate::model::analysis::trace_network_from_link(model, results, current_step, lidx)
                } else {
                    state.active_trace = None;
                    group.clear();
                    None
                };
                if let Some(tr) = trace_opt {
                    let mut all_nodes: Vec<usize> = tr.upstream_nodes.clone();
                    all_nodes.extend(&tr.downstream_nodes);
                    all_nodes.sort_unstable();
                    all_nodes.dedup();
                    let mut all_links: Vec<usize> = tr.upstream_links.clone();
                    all_links.extend(&tr.downstream_links);
                    all_links.sort_unstable();
                    all_links.dedup();
                    group.clear();
                    group.set_nodes(all_nodes);
                    group.set_links(all_links);
                    events.group_changed = true;
                    let src_str = if tr.source_ids.is_empty() {
                        "-".to_string()
                    } else {
                        tr.source_ids.join(", ")
                    };
                    let len_u = model.options.units.length_unit();
                    events.status_hint = Some(format!(
                        "Trace {}: Hulu {} node (Sumber: {}) · Hilir {} node · Total Pipa {:.1} {}",
                        tr.origin_label,
                        tr.upstream_nodes.len(),
                        src_str,
                        tr.downstream_nodes.len(),
                        tr.total_length,
                        len_u
                    ));
                    state.active_trace = Some(tr);
                }
            }
            ActiveTool::HglPicker => {
                if let Some(nidx) = hovered_node {
                    events.hgl_clicked_node = Some((nidx, false));
                }
            }
            ActiveTool::AddJunction => {
                if let Some((wx, wy)) = state.hover_world {
                    if hovered_node.is_none() {
                        if let Some(lidx) = hovered_link {
                            if model.links.get(lidx).map(|l| l.kind == LinkKind::Pipe).unwrap_or(false) {
                                if let Some((sx, sy, frac)) = model.project_point_onto_pipe(lidx, wx, wy) {
                                    if frac > 0.01 && frac < 0.99 {
                                        let orig_len = model.links[lidx].length;
                                        events.pending_pipe_split = Some(PendingPipeSplitNode {
                                            kind: NodeKind::Junction,
                                            link_idx: lidx,
                                            link_id: model.links[lidx].id.clone(),
                                            raw_world: (wx, wy),
                                            snap_world: (sx, sy),
                                            frac,
                                            len1: (orig_len * frac).max(0.1),
                                            len2: (orig_len * (1.0 - frac)).max(0.1),
                                        });
                                        return events;
                                    }
                                }
                            }
                        }
                    }
                    let id = model.next_node_id("J");
                    let mut n = Node::new_junction(id.clone(), wx, wy);
                    n.elevation = create_defaults.elevation;
                    n.relative_elevation = create_defaults.relative_elevation;
                    n.base_demand = create_defaults.base_demand;
                    n.demand_pattern = create_defaults.demand_pattern.clone();
                    n.auto_elev_dem = create_defaults.use_dem_elev;
                    let mut dem_note = String::new();
                    if create_defaults.use_dem_elev {
                        if let Some(e) = dem.and_then(|d| d.sample(wx, wy)) {
                            n.elevation = e;
                            dem_note = format!(" (Ground DEM: {} {})", fmt_num_sep(e, 2), model.options.units.head_unit());
                        }
                    }
                    model.nodes.push(n);
                    *selection = Selection::Node(model.nodes.len() - 1);
                    group.clear();
                    events.model_mutated = true;
                    events.status_hint = Some(format!("Junction {id} ditambahkan{dem_note}"));
                }
            }
            ActiveTool::AddReservoir => {
                if let Some((wx, wy)) = state.hover_world {
                    if hovered_node.is_none() {
                        if let Some(lidx) = hovered_link {
                            if model.links.get(lidx).map(|l| l.kind == LinkKind::Pipe).unwrap_or(false) {
                                if let Some((sx, sy, frac)) = model.project_point_onto_pipe(lidx, wx, wy) {
                                    if frac > 0.01 && frac < 0.99 {
                                        let orig_len = model.links[lidx].length;
                                        events.pending_pipe_split = Some(PendingPipeSplitNode {
                                            kind: NodeKind::Reservoir,
                                            link_idx: lidx,
                                            link_id: model.links[lidx].id.clone(),
                                            raw_world: (wx, wy),
                                            snap_world: (sx, sy),
                                            frac,
                                            len1: (orig_len * frac).max(0.1),
                                            len2: (orig_len * (1.0 - frac)).max(0.1),
                                        });
                                        return events;
                                    }
                                }
                            }
                        }
                    }
                    let id = model.next_node_id("R");
                    let mut n = Node::new_reservoir(id.clone(), wx, wy);
                    n.elevation = create_defaults.reservoir_head;
                    n.relative_elevation = create_defaults.relative_elevation;
                    n.auto_elev_dem = create_defaults.use_dem_elev;
                    if create_defaults.use_dem_elev {
                        if let Some(e) = dem.and_then(|d| d.sample(wx, wy)) {
                            n.elevation = e;
                        }
                    }
                    model.nodes.push(n);
                    *selection = Selection::Node(model.nodes.len() - 1);
                    group.clear();
                    events.model_mutated = true;
                    events.status_hint = Some(format!("Reservoir {id} ditambahkan"));
                }
            }
            ActiveTool::AddTank => {
                if let Some((wx, wy)) = state.hover_world {
                    if hovered_node.is_none() {
                        if let Some(lidx) = hovered_link {
                            if model.links.get(lidx).map(|l| l.kind == LinkKind::Pipe).unwrap_or(false) {
                                if let Some((sx, sy, frac)) = model.project_point_onto_pipe(lidx, wx, wy) {
                                    if frac > 0.01 && frac < 0.99 {
                                        let orig_len = model.links[lidx].length;
                                        events.pending_pipe_split = Some(PendingPipeSplitNode {
                                            kind: NodeKind::Tank,
                                            link_idx: lidx,
                                            link_id: model.links[lidx].id.clone(),
                                            raw_world: (wx, wy),
                                            snap_world: (sx, sy),
                                            frac,
                                            len1: (orig_len * frac).max(0.1),
                                            len2: (orig_len * (1.0 - frac)).max(0.1),
                                        });
                                        return events;
                                    }
                                }
                            }
                        }
                    }
                    let id = model.next_node_id("T");
                    let mut n = Node::new_tank(id.clone(), wx, wy);
                    n.elevation = create_defaults.elevation;
                    n.relative_elevation = create_defaults.relative_elevation;
                    n.init_level = create_defaults.tank_init_level;
                    n.min_level = create_defaults.tank_min_level;
                    n.max_level = create_defaults.tank_max_level;
                    n.tank_diameter = create_defaults.tank_diameter;
                    n.auto_elev_dem = create_defaults.use_dem_elev;
                    if create_defaults.use_dem_elev {
                        if let Some(e) = dem.and_then(|d| d.sample(wx, wy)) {
                            n.elevation = e;
                        }
                    }
                    model.nodes.push(n);
                    *selection = Selection::Node(model.nodes.len() - 1);
                    group.clear();
                    events.model_mutated = true;
                    events.status_hint = Some(format!("Tank {id} ditambahkan"));
                }
            }
            ActiveTool::AddCustomer => {
                if let Some((wx, wy)) = state.hover_world {
                    let id = model.next_customer_id();
                    let mut cp = CustomerPoint::new(id.clone(), wx, wy, create_defaults.customer_demand_day);
                    cp.elevation = create_defaults.elevation;
                    cp.auto_elev_dem = create_defaults.use_dem_elev;
                    if create_defaults.use_dem_elev {
                        if let Some(e) = dem.and_then(|d| d.sample(wx, wy)) {
                            cp.elevation = e;
                        }
                    }
                    model.customers.push(cp);
                    *selection = Selection::Customer(model.customers.len() - 1);
                    group.clear();
                    events.model_mutated = true;
                    events.status_hint = Some(format!("Customer Point {id} ditambahkan"));
                }
            }
            ActiveTool::AddText => {
                if let Some((wx, wy)) = state.hover_world {
                    let id = model.next_annotation_id();
                    let anchor_id = hovered_node.map(|ni| model.nodes[ni].id.clone());
                    let (ax, ay) = if let Some(ni) = hovered_node {
                        (model.nodes[ni].x, model.nodes[ni].y)
                    } else {
                        (wx, wy)
                    };
                    let mut ann = MapAnnotation::new(id.clone(), ax, ay, anchor_id.clone());
                    if !create_defaults.text_content.trim().is_empty() {
                        ann.text = create_defaults.text_content.clone();
                    }
                    ann.font_size = create_defaults.text_font_size;
                    if anchor_id.is_none() {
                        ann.offset_x = 0.0_f32;
                        ann.offset_y = 0.0_f32;
                        ann.show_leader = false;
                    }
                    model.annotations.push(ann);
                    *selection = Selection::Annotation(model.annotations.len() - 1);
                    group.clear();
                    events.model_mutated = true;
                    let note = match anchor_id {
                        Some(nid) => format!("Text {id} ditambahkan (anchor: {nid})"),
                        None => format!("Text {id} ditambahkan di peta"),
                    };
                    events.status_hint = Some(note);
                }
            }
            ActiveTool::AddPipe => {
                if let Some(tidx) = hovered_node {
                    if let Some(start_idx) = state.drawing_link_from {
                        if start_idx != tidx && start_idx < model.nodes.len() {
                            let a = &model.nodes[start_idx];
                            let b = &model.nodes[tidx];
                            let verts = std::mem::take(&mut state.pending_pipe_vertices);
                            let mut poly_pts = Vec::with_capacity(verts.len() + 2);
                            poly_pts.push((a.x, a.y));
                            poly_pts.extend_from_slice(&verts);
                            poly_pts.push((b.x, b.y));
                            let len = if create_defaults.pipe_use_map_length {
                                model.geo.polyline_length_in_units(&poly_pts, model.options.units.is_si())
                            } else {
                                create_defaults.pipe_manual_length
                            };
                            let pid = model.next_link_id("P");
                            let mut pipe = Link::new_pipe(pid.clone(), a.id.clone(), b.id.clone(), len.max(1.0_f64));
                            let pipe_diam = create_defaults.pipe_diameter.max(1.0_f64);
                            pipe.diameter = pipe_diam;
                            pipe.roughness = create_defaults.pipe_roughness.max(0.001_f64);
                            pipe.auto_length_map = create_defaults.pipe_use_map_length;
                            pipe.vertices = verts;
                            model.links.push(pipe);
                            *selection = Selection::Link(model.links.len() - 1);
                            group.clear();
                            state.drawing_link_from = Some(tidx);
                            events.model_mutated = true;
                            events.status_hint = Some(format!(
                                "Pipa {pid} dibuat (L = {} {}, D = {} {}) · Klik lanjut atau klik kanan putus",
                                fmt_num_sep(len.max(1.0_f64), 1),
                                model.options.units.length_unit(),
                                fmt_num_sep(pipe_diam, 0),
                                model.options.units.diameter_unit()
                            ));
                        }
                    } else {
                        state.drawing_link_from = Some(tidx);
                        state.pending_pipe_vertices.clear();
                        events.status_hint = Some(format!(
                            "Mulai pipa dari {} — klik area kosong untuk Vertex, klik node tujuan untuk selesai",
                            model.nodes[tidx].id
                        ));
                    }
                } else if state.drawing_link_from.is_some() {
                    if let Some((wx, wy)) = state.hover_world {
                        state.pending_pipe_vertices.push((wx, wy));
                        events.status_hint = Some(format!(
                            "Vertex pipa #{} ditambahkan — klik node tujuan untuk menyelesaikan pipa",
                            state.pending_pipe_vertices.len()
                        ));
                    }
                } else {
                    events.status_hint = Some("Klik sebuah Node terlebih dahulu untuk memulai pipa.".into());
                }
            }
            ActiveTool::AddPump | ActiveTool::AddValve => {
                if let Some(target_idx) = hovered_node {
                    if let Some(start_idx) = state.drawing_link_from {
                        if start_idx != target_idx && start_idx < model.nodes.len() {
                            let from_id = model.nodes[start_idx].id.clone();
                            let to_id = model.nodes[target_idx].id.clone();
                            let link = if tool == ActiveTool::AddPump {
                                let mut pu = Link::new_pump(model.next_link_id("PU"), from_id, to_id);
                                if !create_defaults.pump_params.trim().is_empty() {
                                    pu.pump_params = create_defaults.pump_params.clone();
                                }
                                pu
                            } else {
                                let mut v = Link::new_valve(model.next_link_id("V"), from_id, to_id);
                                v.valve_type = create_defaults.valve_type.clone();
                                v.diameter = create_defaults.valve_diameter.max(1.0_f64);
                                v.valve_setting = create_defaults.valve_setting;
                                v
                            };
                            let lid = link.id.clone();
                            model.links.push(link);
                            *selection = Selection::Link(model.links.len() - 1);
                            group.clear();
                            state.drawing_link_from = None;
                            events.model_mutated = true;
                            events.status_hint = Some(format!("Link {lid} dibuat"));
                        }
                    } else {
                        state.drawing_link_from = Some(target_idx);
                        events.status_hint = Some(format!(
                            "Node awal {} dipilih — klik node tujuan",
                            model.nodes[target_idx].id
                        ));
                    }
                } else {
                    state.drawing_link_from = None;
                }
            }
        }
    }

    if finish_polygon && state.polygon_pts.len() >= 3 {
        let poly = std::mem::take(&mut state.polygon_pts);
        if !shift_down {
            group.clear();
            *selection = Selection::None;
        } else {
            group.promote_single(*selection);
            *selection = Selection::None;
        }
        let nm: HashMap<&str, usize> = model.nodes.iter().enumerate().map(|(i, n)| (n.id.as_str(), i)).collect();
        collect_elements_in_polygon(model, &nm, display.show_customers, &poly, group);
        if group.total_count() == 1 {
            if let Some(&ni) = group.nodes.first() {
                *selection = Selection::Node(ni);
            } else if let Some(&li) = group.links.first() {
                *selection = Selection::Link(li);
            } else if let Some(&ci) = group.customers.first() {
                *selection = Selection::Customer(ci);
            }
            group.clear();
        } else if !group.is_empty() {
            events.group_changed = true;
            events.status_hint = Some(format!(
                "Polygon Select: {} node, {} link, {} customer terpilih — buka Group Edit di kanan",
                group.nodes.len(),
                group.links.len(),
                group.customers.len()
            ));
        } else {
            events.status_hint = Some("Polygon kosong — tidak ada elemen di dalam area.".into());
        }
    }

    // Zero-clone borrowed node ID -> index map for the entire rendering pass
    let node_index_map: HashMap<&str, usize> = model
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id.as_str(), i))
        .collect();
    let fast_cam = Camera2DFast::new(&state.camera, rect);
    let step: Option<&SimulationStep> = results.and_then(|r| r.step(current_step));
    let units = results.map(|r| r.units).unwrap_or(model.options.units);
    let hgl_link_set: HashSet<&str> = hgl_profile
        .map(|p| p.path_link_ids.iter().map(|s| s.as_str()).collect())
        .unwrap_or_default();

    // ---- RENDERING ----
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, Rounding::ZERO, palette.canvas_bg);

    // 0A. Online Basemap Tiles
    if display.basemap != BasemapProvider::None {
        draw_basemap_tiles(
            &painter,
            rect,
            &state.camera,
            &model.geo,
            display.basemap,
            display.basemap_opacity,
            tile_mgr,
        );
    }

    for layer in backdrops {
        if !layer.visible || layer.opacity <= 0.01_f32 { continue; }
        draw_world_textured_quad(&painter, rect, &state.camera, layer.texture.id(), layer.min_x, layer.min_y, layer.max_x, layer.max_y, layer.opacity);
    }
    if let Some(dem_layer) = dem {
        if dem_layer.visible && dem_layer.opacity > 0.01_f32 {
            draw_world_textured_quad(&painter, rect, &state.camera, dem_layer.texture.id(), dem_layer.min_x, dem_layer.min_y, dem_layer.max_x, dem_layer.max_y, dem_layer.opacity);
        }
    }

    if display.show_grid {
        draw_adaptive_grid(&painter, rect, &state.camera, palette);
    }

    // Hydraulic Zones (Reservoir / Tank / Valve Zones) — translucent polygons + clickable badges
    if display.show_reservoir_zones || display.show_tank_zones || display.show_valve_zones {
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
            let scr_pts: Vec<Pos2> = z
                .hull_world
                .iter()
                .map(|&(wx, wy)| fast_cam.project(wx, wy))
                .collect();
            let fill_a = if is_sel { 78u8 } else { 40u8 };
            let stroke_a = if is_sel { 245u8 } else { 185u8 };
            let fill_col = Color32::from_rgba_unmultiplied(z.color[0], z.color[1], z.color[2], fill_a);
            let stroke_col = Color32::from_rgba_unmultiplied(z.color[0], z.color[1], z.color[2], stroke_a);
            let stroke_w = if is_sel { 3.0_f32 } else { 1.8_f32 };
            painter.add(Shape::convex_polygon(
                scr_pts,
                fill_col,
                Stroke::new(stroke_w, stroke_col),
            ));
            let c_scr = fast_cam.project(z.centroid_world.0, z.centroid_world.1);
            if rect.contains(c_scr) {
                let font = FontId::proportional(if is_sel { 11.5_f32 } else { 10.5_f32 });
                let gal = painter.layout_no_wrap(z.name.clone(), font, Color32::WHITE);
                let pad = vec2(6.0_f32, 2.5_f32);
                let pill = Rect::from_center_size(c_scr, gal.size() + pad * 2.0_f32);
                painter.rect_filled(
                    pill,
                    Rounding::same(5.0_f32),
                    Color32::from_rgba_unmultiplied(z.color[0], z.color[1], z.color[2], if is_sel { 235 } else { 190 }),
                );
                painter.galley(pill.min + pad, gal, Color32::WHITE);
            }
        }
    }

    let attr_bounds = *attr_bounds;
    let px_per_meter_2d: f32 = {
        let m_per_world = match model.geo.projection {
            crate::model::projection::MapProjection::Wgs84LonLat => 111_139.0_f64,
            crate::model::projection::MapProjection::LocalXY => model.geo.meters_per_unit.max(1e-4_f64),
            _ => 1.0_f64,
        };
        (state.camera.px_per_unit / m_per_world) as f32
    };
    let abs_scale_2d = (px_per_meter_2d / 1.2_f32).clamp(0.04_f32, 24.0_f32);
    let unified_scale_2d = match display.size_mode {
        LabelSizeMode::Relative => 1.0_f32,
        LabelSizeMode::Absolute => abs_scale_2d,
    };
    let fast_pan_lod = is_panning && (model.nodes.len() > 1200 || model.links.len() > 1200);
    let mut labels_drawn_budget: usize = if fast_pan_lod { 0 } else { 360 };
    let link_cull_rect = rect.expand(36.0_f32);
    let mut node_pipe_dir: Vec<Option<egui::Vec2>> = if display.node_labels.rotation_mode == LabelRotationMode::Perpendicular {
        vec![None; model.nodes.len()]
    } else {
        Vec::new()
    };

    // 1. Customer Connectors
    if display.show_customers {
        let conn_stroke = Stroke::new(
            1.1_f32,
            Color32::from_rgba_unmultiplied(palette.customer.r(), palette.customer.g(), palette.customer.b(), 145),
        );
        for cp in &model.customers {
            if !cp.active {
                continue;
            }
            if let Some((sx, sy)) = cp.snap_point {
                let p1 = state.camera.world_to_screen(rect, cp.x, cp.y);
                let p2 = state.camera.world_to_screen(rect, sx, sy);
                draw_dashed_segment(&painter, p1, p2, conn_stroke, 4.0_f32, 3.0_f32);
            }
        }
    }

    // 2. Links + Customizable Link Value Labels
    // Batch all solid straight/polyline pipe segments into a single GPU LineMeshBatch (bypasses epaint CPU tessellator!)
    let mut pipe_batch = LineMeshBatch::new(model.links.len());
    let mut deferred_link_overlays: Vec<(usize, Pos2, egui::Vec2, f32, Color32, bool, bool)> = Vec::new();
    let mut pts_buf = std::mem::take(&mut state.pts_scratch);

    for (lidx, link) in model.links.iter().enumerate() {
        let (Some(&ai), Some(&bi)) = (node_index_map.get(link.from.as_str()), node_index_map.get(link.to.as_str())) else {
            continue;
        };
        let na = &model.nodes[ai];
        let nb = &model.nodes[bi];

        let pa_scr = fast_cam.project(na.x, na.y);
        let pb_scr = fast_cam.project(nb.x, nb.y);
        pts_buf.clear();
        if link.vertices.is_empty() {
            let lx0 = pa_scr.x.min(pb_scr.x);
            let lx1 = pa_scr.x.max(pb_scr.x);
            let ly0 = pa_scr.y.min(pb_scr.y);
            let ly1 = pa_scr.y.max(pb_scr.y);
            if lx1 < link_cull_rect.left() || lx0 > link_cull_rect.right() || ly1 < link_cull_rect.top() || ly0 > link_cull_rect.bottom() {
                continue;
            }
        } else {
            pts_buf.push(pa_scr);
            let mut lx0 = pa_scr.x.min(pb_scr.x);
            let mut lx1 = pa_scr.x.max(pb_scr.x);
            let mut ly0 = pa_scr.y.min(pb_scr.y);
            let mut ly1 = pa_scr.y.max(pb_scr.y);
            for &(vx, vy) in &link.vertices {
                let sv = fast_cam.project(vx, vy);
                lx0 = lx0.min(sv.x);
                lx1 = lx1.max(sv.x);
                ly0 = ly0.min(sv.y);
                ly1 = ly1.max(sv.y);
                pts_buf.push(sv);
            }
            pts_buf.push(pb_scr);
            if lx1 < link_cull_rect.left() || lx0 > link_cull_rect.right() || ly1 < link_cull_rect.top() || ly0 > link_cull_rect.bottom() {
                continue;
            }
        }

        let is_selected = *selection == Selection::Link(lidx) || group.contains_link(lidx);
        let is_hovered = hovered_link == Some(lidx);
        let is_hgl = hgl_link_set.contains(link.id.as_str());
        let is_inactive = !link.active || !na.active || !nb.active;
        let link_res = if is_inactive { None } else { step.and_then(|s| s.links.get(&link.id)) };

        let mut color = if is_inactive {
            Color32::from_rgba_unmultiplied(palette.text_muted.r(), palette.text_muted.g(), palette.text_muted.b(), 120)
        } else {
            link_color(link, link_res, results, display, &attr_bounds, palette)
        };
        let is_closed = link_res.map(|r| r.status == 0).unwrap_or(false)
            || link.status.eq_ignore_ascii_case("Closed");
        if is_closed && !is_inactive {
            color = palette.text_muted;
        }

        let base_w = match link.kind {
            LinkKind::Pipe => {
                let d_norm = ((link.diameter - 50.0) / 350.0).clamp(0.0, 1.0) as f32;
                ((2.3_f32 + d_norm * 2.2_f32) * display.pipe_width_scale * unified_scale_2d).clamp(0.7_f32, 24.0_f32)
            }
            LinkKind::Pump | LinkKind::Valve => (3.0_f32 * display.pipe_width_scale * unified_scale_2d).clamp(0.8_f32, 24.0_f32),
        };

        let is_dashed = is_inactive || is_closed;
        if pts_buf.is_empty() {
            if is_hgl {
                pipe_batch.push_segment(pa_scr, pb_scr, base_w + 7.0_f32, Color32::from_rgba_unmultiplied(palette.hgl_path.r(), palette.hgl_path.g(), palette.hgl_path.b(), 85));
            }
            if is_selected {
                pipe_batch.push_segment(pa_scr, pb_scr, base_w + 5.5_f32, Color32::from_rgba_unmultiplied(palette.accent.r(), palette.accent.g(), palette.accent.b(), 90));
            } else if is_hovered {
                pipe_batch.push_segment(pa_scr, pb_scr, base_w + 4.0_f32, Color32::from_rgba_unmultiplied(palette.accent.r(), palette.accent.g(), palette.accent.b(), 48));
            }
            if is_dashed {
                draw_dashed_segment(&painter, pa_scr, pb_scr, Stroke::new(base_w, color), 6.0_f32, 5.0_f32);
            } else {
                pipe_batch.push_segment(pa_scr, pb_scr, base_w, color);
            }
        } else {
            if is_hgl {
                let hc = Color32::from_rgba_unmultiplied(palette.hgl_path.r(), palette.hgl_path.g(), palette.hgl_path.b(), 85);
                for w in pts_buf.windows(2) { pipe_batch.push_segment(w[0], w[1], base_w + 7.0_f32, hc); }
            }
            if is_selected {
                let sc = Color32::from_rgba_unmultiplied(palette.accent.r(), palette.accent.g(), palette.accent.b(), 90);
                for w in pts_buf.windows(2) { pipe_batch.push_segment(w[0], w[1], base_w + 5.5_f32, sc); }
            } else if is_hovered {
                let hc = Color32::from_rgba_unmultiplied(palette.accent.r(), palette.accent.g(), palette.accent.b(), 48);
                for w in pts_buf.windows(2) { pipe_batch.push_segment(w[0], w[1], base_w + 4.0_f32, hc); }
            }
            if is_dashed {
                draw_dashed_polyline(&painter, &pts_buf, Stroke::new(base_w, color), 6.0_f32, 5.0_f32);
            } else {
                for w in pts_buf.windows(2) { pipe_batch.push_segment(w[0], w[1], base_w, color); }
            }
        }

        let (mid, dir, screen_len) = if pts_buf.is_empty() {
            let v = pb_scr - pa_scr;
            let len = v.length();
            let d = if len > 1e-4 { v / len } else { vec2(1.0, 0.0) };
            (pos2((pa_scr.x + pb_scr.x) * 0.5_f32, (pa_scr.y + pb_scr.y) * 0.5_f32), d, len)
        } else {
            polyline_midpoint_and_len(&pts_buf)
        };

        if !node_pipe_dir.is_empty() {
            if node_pipe_dir[ai].is_none() { node_pipe_dir[ai] = Some(dir); }
            if node_pipe_dir[bi].is_none() { node_pipe_dir[bi] = Some(dir); }
        }

        let needs_overlay = (display.show_arrows && link.kind == LinkKind::Pipe && !is_inactive && link_res.map(|r| r.flow.abs() > 1e-4).unwrap_or(false))
            || (is_selected && link.kind == LinkKind::Pipe && !link.vertices.is_empty())
            || link.kind != LinkKind::Pipe
            || (labels_drawn_budget > 0 && display.link_labels.enabled && !is_inactive && screen_len >= display.link_labels.hide_below_px);
        if needs_overlay {
            deferred_link_overlays.push((lidx, mid, dir, screen_len, color, is_selected, is_inactive));
        }
    }
    state.pts_scratch = pts_buf;
    pipe_batch.flush_into(&painter);

    // Draw Link symbols (pumps/valves), flow arrows, vertex handles, and labels on top of batched pipes
    let sym_scale = (display.node_size_scale * unified_scale_2d).clamp(0.15_f32, 4.5_f32);
    for (lidx, mid, dir, screen_len, color, is_selected, is_inactive) in deferred_link_overlays {
        let link = &model.links[lidx];
        let link_res = if is_inactive { None } else { step.and_then(|s| s.links.get(&link.id)) };

        if display.show_arrows && link.kind == LinkKind::Pipe && !is_inactive {
            if let Some(lr) = link_res {
                if lr.flow.abs() > 1e-4 {
                    let flow_dir = if lr.flow >= 0.0 { dir } else { -dir };
                    draw_flow_chevron(&painter, mid, flow_dir, (display.arrow_size_scale * unified_scale_2d).clamp(0.25_f32, 4.5_f32), color, palette.node_halo);
                }
            }
        }

        if is_selected && link.kind == LinkKind::Pipe && !link.vertices.is_empty() {
            for (vi, &(vx, vy)) in link.vertices.iter().enumerate() {
                let sp = fast_cam.project(vx, vy);
                let is_hov_v = hovered_vertex == Some((lidx, vi));
                let r = if is_hov_v { 5.8_f32 } else { 4.4_f32 };
                let fill_v = if is_hov_v { palette.danger } else { Color32::WHITE };
                painter.circle(sp, r, fill_v, Stroke::new(1.8_f32, palette.accent));
            }
        }

        match link.kind {
            LinkKind::Pump => draw_pump_symbol(
                &painter,
                mid,
                dir,
                sym_scale,
                if is_inactive { palette.text_muted } else { palette.pump },
                palette.node_halo,
                is_selected,
            ),
            LinkKind::Valve => draw_valve_symbol(
                &painter,
                mid,
                dir,
                sym_scale,
                if is_inactive { palette.text_muted } else { palette.valve },
                palette.node_halo,
                is_selected,
            ),
            LinkKind::Pipe => {}
        }

        let ll = &display.link_labels;
        if labels_drawn_budget > 0 && ll.enabled && !is_inactive && screen_len >= ll.hide_below_px && rect.expand(30.0_f32).contains(mid) {
            if let Some(text) = format_link_label(link, link_res, display.link_symbology, ll, units) {
                let eff_fs = ll.font_size * unified_scale_2d;
                let ang = match ll.rotation_mode {
                    LabelRotationMode::Auto => 0.0_f32,
                    LabelRotationMode::Perpendicular => perpendicular_angle(dir),
                };
                let label_pos = mid + compute_label_offset(ll.offset_x, ll.offset_y, display.size_mode, abs_scale_2d, ll.rotation_mode, Some(dir));
                labels_drawn_budget -= 1;
                let fg = match ll.color_mode {
                    LabelColorMode::AutoTheme => palette.text_primary,
                    LabelColorMode::MatchSymbology => color,
                    LabelColorMode::Custom => ll.custom_color,
                };
                let bg_base = if ll.use_custom_bg { ll.custom_bg } else { palette.panel_bg };
                draw_custom_label_rotated(&painter, label_pos, &text, eff_fs, ang, fg, ll.show_bg, bg_base, ll.bg_opacity, palette);
            }
        }
    }

    // Multi-vertex rubber-band preview
    if let (Some(start_idx), Some(cursor)) = (state.drawing_link_from, pointer_pos) {
        if let Some(start_node) = model.nodes.get(start_idx) {
            let mut scr_chain = Vec::with_capacity(state.pending_pipe_vertices.len() + 2);
            let mut world_chain = Vec::with_capacity(state.pending_pipe_vertices.len() + 2);
            let p_start = state.camera.world_to_screen(rect, start_node.x, start_node.y);
            scr_chain.push(p_start);
            world_chain.push((start_node.x, start_node.y));
            for &(vx, vy) in &state.pending_pipe_vertices {
                let sv = state.camera.world_to_screen(rect, vx, vy);
                scr_chain.push(sv);
                world_chain.push((vx, vy));
                painter.circle(sv, 4.0_f32, palette.accent, Stroke::new(1.5_f32, Color32::WHITE));
            }
            let p_end = hovered_node
                .and_then(|hi| model.nodes.get(hi))
                .map(|n| state.camera.world_to_screen(rect, n.x, n.y))
                .unwrap_or(cursor);
            scr_chain.push(p_end);
            if let Some((wx, wy)) = state.hover_world {
                world_chain.push((wx, wy));
            }
            for w in scr_chain.windows(2) {
                draw_dashed_segment(&painter, w[0], w[1], Stroke::new(2.2_f32, palette.accent), 7.0_f32, 4.0_f32);
            }
            painter.circle_stroke(p_start, 10.0_f32, Stroke::new(2.0_f32, palette.accent));
            if world_chain.len() >= 2 {
                let d = model.geo.polyline_length_in_units(&world_chain, units.is_si());
                let prev = scr_chain[scr_chain.len() - 2];
                let mid = pos2((prev.x + p_end.x) * 0.5_f32, (prev.y + p_end.y) * 0.5_f32 - 14.0_f32);
                let tag = if create_defaults.pipe_use_map_length {
                    format!("L = {} {} (Map)", fmt_num_sep(d, 1), units.length_unit())
                } else {
                    format!("Map: {} {} (Manual {})", fmt_num_sep(d, 1), units.length_unit(), fmt_num_sep(create_defaults.pipe_manual_length, 0))
                };
                draw_pill_tooltip(&painter, mid, &tag, palette);
            }
        }
    }

    // 3. Customer Points
    if display.show_customers {
        for (cidx, cp) in model.customers.iter().enumerate() {
            let pos = state.camera.world_to_screen(rect, cp.x, cp.y);
            if !rect.expand(24.0_f32).contains(pos) {
                continue;
            }
            let is_sel = *selection == Selection::Customer(cidx) || group.contains_customer(cidx);
            let is_hov = hovered_customer == Some(cidx);
            let cp_scale = (display.node_size_scale * unified_scale_2d).clamp(0.15_f32, 4.5_f32);
            let cp_side = (7.0_f32 * cp_scale).max(2.0_f32);
            if is_sel {
                painter.circle_stroke(pos, (9.5_f32 * cp_scale).max(4.5_f32), Stroke::new(2.0_f32, palette.accent));
            } else if is_hov {
                painter.circle_filled(
                    pos,
                    (8.5_f32 * cp_scale).max(4.0_f32),
                    Color32::from_rgba_unmultiplied(palette.customer.r(), palette.customer.g(), palette.customer.b(), 55),
                );
            }
            let col = if !cp.active {
                palette.text_muted
            } else if cp.connected_node_id.is_some() {
                palette.customer
            } else {
                palette.warning
            };
            let sq = Rect::from_center_size(pos, vec2(cp_side, cp_side));
            let halo_pad = (1.2_f32 * cp_scale).clamp(0.5_f32, 1.8_f32);
            painter.rect_filled(sq.expand(halo_pad), Rounding::same(2.0_f32), palette.node_halo);
            painter.rect_filled(sq, Rounding::same(1.5_f32), col);
        }
    }

    // 4. Nodes + Customizable Node Value Labels
    // Ultra-fast GPU SDF Sprite Batching: renders 10,000+ large circular nodes in 1-2 draw calls
    // with ZERO CPU `epaint::Tessellator` circle tessellation + screen-space overdraw culling!
    let nr_scale = (display.node_size_scale * unified_scale_2d).clamp(0.15_f32, 4.5_f32);
    let junc_rad = (5.8_f32 * nr_scale).max(1.2_f32);
    let halo_w = (2.0_f32 * nr_scale).clamp(0.6_f32, 2.0_f32);
    let cull_rect = rect.expand((junc_rad + 24.0_f32).max(48.0_f32));

    let sprites = get_node_sprite_textures(ui.ctx());
    let mut disc_batch = SpriteMeshBatch::new(sprites.disc.id(), model.nodes.len().min(8192) * 2);
    let mut ring_batch = SpriteMeshBatch::new(sprites.ring.id(), 256);
    let mut special_nodes: Vec<(usize, Pos2, Color32, bool, bool, bool, bool)> = Vec::new();
    let mut pending_node_labels: Vec<(usize, Pos2, Color32)> = Vec::new();

    // Screen-space overdraw culling for huge dense node clouds (>1,200 nodes & large circles).
    // Uses a reusable generation-counter grid so clearing is O(1) and GPU fill-rate stays blazing fast.
    let use_occ_cull = model.nodes.len() > 1200 && junc_rad >= 3.0_f32;
    let occ_cell_px = (junc_rad * 0.35_f32).clamp(2.0_f32, 5.5_f32);
    let occ_w = if use_occ_cull { ((rect.width() / occ_cell_px).ceil() as usize).clamp(1, 2048) } else { 0 };
    let occ_h = if use_occ_cull { ((rect.height() / occ_cell_px).ceil() as usize).clamp(1, 2048) } else { 0 };
    let occ_gen = if use_occ_cull {
        let needed = occ_w * occ_h;
        if state.occ_grid.len() < needed {
            state.occ_grid.resize(needed, 0);
        }
        state.occ_gen = state.occ_gen.wrapping_add(1);
        if state.occ_gen == 0 {
            state.occ_grid.fill(0);
            state.occ_gen = 1;
        }
        state.occ_gen
    } else {
        0
    };

    let sel_glow = Color32::from_rgba_unmultiplied(palette.accent.r(), palette.accent.g(), palette.accent.b(), 65);
    let hov_glow = Color32::from_rgba_unmultiplied(palette.accent.r(), palette.accent.g(), palette.accent.b(), 42);
    let draw_halo = junc_rad >= 2.2_f32;

    for (nidx, node) in model.nodes.iter().enumerate() {
        let pos = fast_cam.project(node.x, node.y);
        if !cull_rect.contains(pos) {
            continue;
        }
        let is_selected = *selection == Selection::Node(nidx) || group.contains_node(nidx);
        let is_hovered = hovered_node == Some(nidx);
        let is_waypoint = !hgl_waypoints.is_empty() && hgl_waypoints.contains(&nidx);
        let node_res = if node.active { step.and_then(|s| s.nodes.get(&node.id)) } else { None };
        let is_neg_p = node.kind == NodeKind::Junction && node_res.map(|nr| nr.pressure < 0.0).unwrap_or(false);

        let fill = if !node.active {
            Color32::from_rgba_unmultiplied(palette.text_muted.r(), palette.text_muted.g(), palette.text_muted.b(), 120)
        } else {
            node_color(node, node_res, results, display, &attr_bounds, palette)
        };

        // Defer Tanks, Reservoirs, Selected, Hovered, Waypoint, and Negative-Pressure nodes so they ALWAYS draw on top
        if node.kind != NodeKind::Junction || is_selected || is_hovered || is_waypoint || is_neg_p {
            special_nodes.push((nidx, pos, fill, is_selected, is_hovered, is_waypoint, is_neg_p));
            if labels_drawn_budget > 0 && display.node_labels.enabled && node.active {
                pending_node_labels.push((nidx, pos, fill));
            }
            continue;
        }

        // Plain Junction: screen-space overdraw cull when zoomed out with huge dense nodes
        if use_occ_cull {
            let gx = ((pos.x - rect.left()) / occ_cell_px) as i32;
            let gy = ((pos.y - rect.top()) / occ_cell_px) as i32;
            if gx >= 0 && gx < occ_w as i32 && gy >= 0 && gy < occ_h as i32 {
                let slot = (gy as usize) * occ_w + (gx as usize);
                if state.occ_grid[slot] == occ_gen {
                    continue;
                }
                state.occ_grid[slot] = occ_gen;
            }
        }

        if draw_halo {
            disc_batch.push_quad(pos, junc_rad + halo_w, palette.node_halo);
        }
        disc_batch.push_quad(pos, junc_rad, fill);

        if labels_drawn_budget > 0 && display.node_labels.enabled && node.active && pending_node_labels.len() < labels_drawn_budget {
            pending_node_labels.push((nidx, pos, fill));
        }
    }

    // Add special Junctions & batched rings (always on top of plain Junctions, never culled)
    let mut special_non_junc: Vec<(usize, Pos2, bool, bool, bool)> = Vec::new();
    for (nidx, pos, fill, is_selected, is_hovered, is_waypoint, is_neg_p) in special_nodes {
        let node = &model.nodes[nidx];
        if is_selected {
            disc_batch.push_quad(pos, 14.5_f32 * nr_scale, sel_glow);
            ring_batch.push_quad(pos, 14.5_f32 * nr_scale, palette.accent);
        } else if is_hovered {
            disc_batch.push_quad(pos, 12.5_f32 * nr_scale, hov_glow);
        }
        if is_waypoint {
            ring_batch.push_quad(pos, 15.0_f32 * nr_scale, palette.hgl_path);
        }
        if is_neg_p {
            ring_batch.push_quad(pos, 12.2_f32 * nr_scale, palette.danger);
        }
        if node.kind == NodeKind::Junction {
            if draw_halo {
                disc_batch.push_quad(pos, junc_rad + halo_w, palette.node_halo);
            }
            disc_batch.push_quad(pos, junc_rad, fill);
        } else {
            special_non_junc.push((nidx, pos, is_selected, is_hovered, is_waypoint));
        }
    }

    disc_batch.flush_into(&painter);
    ring_batch.flush_into(&painter);

    // Draw Reservoirs & Tanks on top (small count, distinct vector symbols)
    for (nidx, pos, _is_selected, _is_hovered, _is_waypoint) in special_non_junc {
        let node = &model.nodes[nidx];
        match node.kind {
            NodeKind::Reservoir => {
                draw_reservoir_node(
                    &painter,
                    pos,
                    nr_scale,
                    if node.active { palette.reservoir } else { palette.text_muted },
                    palette.node_halo,
                );
            }
            NodeKind::Tank => {
                draw_tank_node(
                    &painter,
                    pos,
                    nr_scale,
                    if node.active { palette.tank } else { palette.text_muted },
                    palette.node_halo,
                );
            }
            NodeKind::Junction => {}
        }
    }

    // Draw budgeted Node Labels on top of all node symbols
    let nl = &display.node_labels;
    if labels_drawn_budget > 0 && nl.enabled {
        for (nidx, pos, fill) in pending_node_labels {
            if labels_drawn_budget == 0 {
                break;
            }
            let node = &model.nodes[nidx];
            let node_res = if node.active { step.and_then(|s| s.nodes.get(&node.id)) } else { None };
            if let Some(text) = format_node_label(node, node_res, results, display.node_symbology, nl, units) {
                let pdir = node_pipe_dir.get(nidx).and_then(|d| *d);
                let eff_fs = nl.font_size * unified_scale_2d;
                let ang = match nl.rotation_mode {
                    LabelRotationMode::Auto => 0.0_f32,
                    LabelRotationMode::Perpendicular => pdir.map(perpendicular_angle).unwrap_or(0.0_f32),
                };
                let label_pos = pos + compute_label_offset(nl.offset_x, nl.offset_y, display.size_mode, abs_scale_2d, nl.rotation_mode, pdir);
                labels_drawn_budget -= 1;
                let fg = match nl.color_mode {
                    LabelColorMode::AutoTheme => palette.text_primary,
                    LabelColorMode::MatchSymbology => fill,
                    LabelColorMode::Custom => nl.custom_color,
                };
                let bg_base = if nl.use_custom_bg { nl.custom_bg } else { palette.panel_bg };
                draw_custom_label_rotated(&painter, label_pos, &text, eff_fs, ang, fg, nl.show_bg, bg_base, nl.bg_opacity, palette);
            }
        }
    }

    // 4E. Active Hydraulic Trace Highlight (Upstream = Cyan, Downstream = Amber)
    if let Some(tr) = state.active_trace.as_ref() {
        let up_col = Color32::from_rgba_unmultiplied(2, 132, 199, 215);
        let dn_col = Color32::from_rgba_unmultiplied(234, 88, 12, 215);
        let draw_trace_links = |link_ids: &[usize], col: Color32, width: f32| {
            for &li in link_ids {
                if let Some(link) = model.links.get(li) {
                    if let (Some(&ia), Some(&ib)) = (node_index_map.get(link.from.as_str()), node_index_map.get(link.to.as_str())) {
                        let na = &model.nodes[ia];
                        let nb = &model.nodes[ib];
                        let mut pts = Vec::with_capacity(link.vertices.len() + 2);
                        pts.push(fast_cam.project(na.x, na.y));
                        for &(vx, vy) in &link.vertices {
                            pts.push(fast_cam.project(vx, vy));
                        }
                        pts.push(fast_cam.project(nb.x, nb.y));
                        painter.add(Shape::line(pts, Stroke::new(width, col)));
                    }
                }
            }
        };
        draw_trace_links(&tr.downstream_links, dn_col, (5.5_f32 * display.pipe_width_scale).clamp(3.5, 11.0));
        draw_trace_links(&tr.upstream_links, up_col, (5.5_f32 * display.pipe_width_scale).clamp(3.5, 11.0));
        for &ni in &tr.downstream_nodes {
            if let Some(n) = model.nodes.get(ni) {
                let p = fast_cam.project(n.x, n.y);
                painter.circle_stroke(p, (8.5_f32 * display.node_size_scale).clamp(6.0, 18.0), Stroke::new(2.2_f32, dn_col));
            }
        }
        for &ni in &tr.upstream_nodes {
            if let Some(n) = model.nodes.get(ni) {
                let p = fast_cam.project(n.x, n.y);
                painter.circle_stroke(p, (8.5_f32 * display.node_size_scale).clamp(6.0, 18.0), Stroke::new(2.4_f32, up_col));
            }
        }
        if let Some(oni) = tr.origin_node {
            if let Some(n) = model.nodes.get(oni) {
                let p = fast_cam.project(n.x, n.y);
                painter.circle_stroke(p, (13.0_f32 * display.node_size_scale).clamp(9.0, 22.0), Stroke::new(3.0_f32, Color32::from_rgb(219, 39, 119)));
            }
        }
    }

    // 5. Network Review Focus Ring
    if let Some((rx, ry)) = state.review_highlight {
        let p = state.camera.world_to_screen(rect, rx, ry);
        painter.circle_stroke(p, 18.0_f32, Stroke::new(2.5_f32, palette.danger));
        painter.circle_stroke(
            p,
            25.0_f32,
            Stroke::new(
                1.5_f32,
                Color32::from_rgba_unmultiplied(palette.danger.r(), palette.danger.g(), palette.danger.b(), 120),
            ),
        );
    }

    // 5B. Profile Chart -> Map Bidirectional Hover Sync Highlight
    if let Some(sync_id) = profile_synced_node {
        if let Some(&nidx) = node_index_map.get(sync_id) {
            let node = &model.nodes[nidx];
            let p = state.camera.world_to_screen(rect, node.x, node.y);
            if rect.expand(40.0_f32).contains(p) {
                let glow = Color32::from_rgb(234, 88, 12);
                painter.circle_filled(p, 22.0_f32, Color32::from_rgba_unmultiplied(glow.r(), glow.g(), glow.b(), 45));
                painter.circle_stroke(p, 16.0_f32, Stroke::new(2.8_f32, glow));
                painter.circle_stroke(p, 24.0_f32, Stroke::new(1.6_f32, palette.hgl_path));
                let st_cross = Stroke::new(1.6_f32, glow);
                painter.line_segment([pos2(p.x - 28.0_f32, p.y), pos2(p.x - 19.0_f32, p.y)], st_cross);
                painter.line_segment([pos2(p.x + 19.0_f32, p.y), pos2(p.x + 28.0_f32, p.y)], st_cross);
                painter.line_segment([pos2(p.x, p.y - 28.0_f32), pos2(p.x, p.y - 19.0_f32)], st_cross);
                painter.line_segment([pos2(p.x, p.y + 19.0_f32), pos2(p.x, p.y + 28.0_f32)], st_cross);

                let callout = if let Some(st) = hgl_profile.and_then(|pr| pr.stations.iter().find(|s| s.node_id == sync_id)) {
                    let h_s = st.hgl.map(|h| format!("HGL {:.2}{}", h, units.head_unit())).unwrap_or_default();
                    let e_s = st.egl.map(|e| format!("EGL {:.3}{}", e, units.head_unit())).unwrap_or_default();
                    let p_s = st.pressure.map(|pv| format!("P {:.2}{}", pv, units.pressure_unit())).unwrap_or_default();
                    format!("Profile: {}  |  {}  ·  {}  ·  {}", sync_id, h_s, e_s, p_s)
                } else {
                    format!("Profile: {sync_id}")
                };
                draw_pill_tooltip(&painter, p + vec2(18.0_f32, -32.0_f32), &callout, palette);
            }
        }
    }

    // 5C. Render Custom Text Annotations (Anchored to Node or Free World)
    for (aidx, ann) in model.annotations.iter().enumerate() {
        let (anchor_scr, anchor_node) = resolve_annotation_anchor(&fast_cam, &model.nodes, &node_index_map, ann);
        let text_pos = anchor_scr + vec2(ann.offset_x, ann.offset_y);
        if !rect.expand(120.0_f32).contains(text_pos) && !rect.expand(120.0_f32).contains(anchor_scr) {
            continue;
        }
        let is_sel = *selection == Selection::Annotation(aidx);
        let is_hov = hovered_annotation == Some(aidx);

        let fg = Color32::from_rgba_unmultiplied(ann.text_color[0], ann.text_color[1], ann.text_color[2], ann.text_color[3]);
        let bg = Color32::from_rgba_unmultiplied(ann.bg_color[0], ann.bg_color[1], ann.bg_color[2], ann.bg_color[3]);
        let bd = Color32::from_rgba_unmultiplied(ann.border_color[0], ann.border_color[1], ann.border_color[2], ann.border_color[3]);

        if ann.show_leader && ann.anchor_node_id.is_some() {
            painter.line_segment([anchor_scr, text_pos], Stroke::new(1.3_f32, bd));
            painter.circle_filled(anchor_scr, 3.0_f32, bd);
        }

        let display_text = expand_annotation_tokens(ann, anchor_node, step, units);
        let font = if ann.monospace {
            FontId::monospace(ann.font_size.clamp(8.0_f32, 36.0_f32))
        } else {
            FontId::proportional(ann.font_size.clamp(8.0_f32, 36.0_f32))
        };
        let galley = painter.layout(display_text, font, fg, 340.0_f32);
        let box_rect = Rect::from_center_size(text_pos, galley.size() + vec2(14.0_f32, 8.0_f32));

        if ann.show_bg {
            painter.rect_filled(box_rect, Rounding::same(ann.rounding), bg);
        }
        if is_sel {
            painter.rect_stroke(box_rect.expand(2.0_f32), Rounding::same(ann.rounding + 1.0_f32), Stroke::new(2.0_f32, palette.accent));
        } else if is_hov {
            painter.rect_stroke(box_rect.expand(1.5_f32), Rounding::same(ann.rounding + 1.0_f32), Stroke::new(1.5_f32, palette.accent));
        } else if ann.show_border {
            painter.rect_stroke(box_rect, Rounding::same(ann.rounding), Stroke::new(1.1_f32, bd));
        }
        painter.galley(box_rect.min + vec2(7.0_f32, 4.0_f32), galley, fg);
        if ann.bold {
            // Clean crisp faux-bold pass at +0.45px
            let font2 = if ann.monospace {
                FontId::monospace(ann.font_size.clamp(8.0_f32, 36.0_f32))
            } else {
                FontId::proportional(ann.font_size.clamp(8.0_f32, 36.0_f32))
            };
            let galley2 = painter.layout(expand_annotation_tokens(ann, anchor_node, step, units), font2, fg, 340.0_f32);
            painter.galley(box_rect.min + vec2(7.45_f32, 4.0_f32), galley2, fg);
        }
    }

    // 5D. Live Polygon Region Select Overlay
    if !state.polygon_pts.is_empty() {
        let mut scr_pts: Vec<Pos2> = state
            .polygon_pts
            .iter()
            .map(|&(wx, wy)| state.camera.world_to_screen(rect, wx, wy))
            .collect();
        let mut world_preview = state.polygon_pts.clone();
        if let Some((wx, wy)) = state.hover_world {
            world_preview.push((wx, wy));
            scr_pts.push(state.camera.world_to_screen(rect, wx, wy));
        }

        // Translucent fan fill for live polygon preview
        if scr_pts.len() >= 3 {
            let fill_col = Color32::from_rgba_unmultiplied(palette.accent.r(), palette.accent.g(), palette.accent.b(), 32);
            let p0 = scr_pts[0];
            for w in scr_pts[1..].windows(2) {
                painter.add(Shape::convex_polygon(vec![p0, w[0], w[1]], fill_col, Stroke::NONE));
            }
        }
        // Solid edges between placed vertices
        let placed_len = state.polygon_pts.len();
        if placed_len >= 2 {
            painter.add(Shape::line(scr_pts[..placed_len].to_vec(), Stroke::new(2.0_f32, palette.accent)));
        }
        // Dashed preview edges to cursor and back to start
        if let Some(&cur_scr) = scr_pts.last() {
            if placed_len >= 1 {
                draw_dashed_segment(&painter, scr_pts[placed_len - 1], cur_scr, Stroke::new(1.6_f32, palette.accent), 6.0_f32, 4.0_f32);
            }
            if placed_len >= 2 {
                draw_dashed_segment(&painter, cur_scr, scr_pts[0], Stroke::new(1.4_f32, palette.accent), 5.0_f32, 5.0_f32);
            }
        }
        // Vertex dots + close-snap ring on first vertex
        for (vi, &sp) in scr_pts[..placed_len].iter().enumerate() {
            let r = if vi == 0 && placed_len >= 3 { 6.0_f32 } else { 4.0_f32 };
            let col = if vi == 0 && placed_len >= 3 { palette.success } else { palette.accent };
            painter.circle(sp, r, col, Stroke::new(1.5_f32, Color32::WHITE));
        }

        if world_preview.len() >= 3 {
            let mut preview_grp = GroupSelection::default();
            collect_elements_in_polygon(model, &node_index_map, display.show_customers, &world_preview, &mut preview_grp);
            if let Some(ptr) = pointer_pos {
                let badge_txt = format!(
                    "Polygon ({} vtx): {} node | {} link | {} cust",
                    placed_len,
                    preview_grp.nodes.len(),
                    preview_grp.links.len(),
                    preview_grp.customers.len()
                );
                draw_pill_tooltip(&painter, ptr + vec2(14.0_f32, 14.0_f32), &badge_txt, palette);
            }
        }
    }

    // 6. Active Tool Hint Banner
    if let Some(hint) = tool.hint_text() {
        let font = FontId::proportional(11.5_f32);
        let galley = painter.layout_no_wrap(hint.to_string(), font, Color32::WHITE);
        let pill = Rect::from_center_size(
            pos2(rect.center().x, rect.top() + 24.0_f32),
            galley.size() + vec2(22.0_f32, 10.0_f32),
        );
        painter.rect_filled(pill, Rounding::same(99.0_f32), palette.accent);
        painter.galley(pill.min + vec2(11.0_f32, 5.0_f32), galley, Color32::WHITE);
    }

    // 7. Rich Hover Tooltip
    if let Some(p) = pointer_pos {
        if let Some(nidx) = hovered_node {
            let node = &model.nodes[nidx];
            let mut text = format!("{} · {}", node.id, node.kind.label());
            if !node.active {
                text.push_str(" [INACTIVE]");
            } else if let Some(nr) = step.and_then(|s| s.nodes.get(&node.id)) {
                text.push_str(&format!(
                    "  |  P: {:.2} {}  H: {:.2} {}  D: {:.2} {}",
                    nr.pressure,
                    units.pressure_unit(),
                    nr.head,
                    units.head_unit(),
                    nr.demand,
                    units.flow_unit()
                ));
            } else {
                if node.relative_elevation.abs() > 1e-6_f64 {
                    text.push_str(&format!(
                        "  |  Ground: {:.2} {}  Rel: {:+.2} {}  (Actual: {:.2} {})",
                        node.elevation,
                        units.head_unit(),
                        node.relative_elevation,
                        units.head_unit(),
                        node.actual_elevation(),
                        units.head_unit()
                    ));
                } else {
                    text.push_str(&format!("  |  Ground Elev: {:.1} {}", node.elevation, units.head_unit()));
                }
            }
            draw_pill_tooltip(&painter, p + vec2(14.0_f32, -22.0_f32), &text, palette);
        } else if let Some(cidx) = hovered_customer {
            let cp = &model.customers[cidx];
            let conn = cp.connected_node_id.as_deref().unwrap_or("Unallocated");
            let q_flow = units.convert_daily_demand(cp.demand_per_day);
            let res_p = cp
                .connected_node_id
                .as_deref()
                .and_then(|nid| step.and_then(|s| s.nodes.get(nid)))
                .map(|nr| nr.head - cp.elevation);
            let p_str = res_p
                .map(|pv| format!("  |  Sisa Tekan: {} {}", fmt_num_sep(pv, 2), units.pressure_unit()))
                .unwrap_or_default();
            let text = format!(
                "{} · Customer  |  Elev: {} {}  |  Q: {} {}{}  |  Node: {}",
                cp.id,
                fmt_num_sep(cp.elevation, 1),
                units.head_unit(),
                fmt_num_sep(q_flow, 3),
                units.flow_unit(),
                p_str,
                conn
            );
            draw_pill_tooltip(&painter, p + vec2(14.0_f32, -22.0_f32), &text, palette);
        } else if let Some(lidx) = hovered_link {
            let link = &model.links[lidx];
            let mut text = format!("{} ({} -> {})", link.id, link.from, link.to);
            if !link.active {
                text.push_str(" [INACTIVE]");
            } else if let Some(lr) = step.and_then(|s| s.links.get(&link.id)) {
                text.push_str(&format!(
                    "  |  Q: {:.2} {}  V: {:.2} {}  HL: {:.2} {}",
                    lr.flow.abs(),
                    units.flow_unit(),
                    lr.velocity,
                    units.velocity_unit(),
                    lr.headloss.abs(),
                    units.headloss_unit()
                ));
            } else {
                text.push_str(&format!(
                    "  |  D: {:.0} {}  L: {:.0} {}",
                    link.diameter,
                    units.diameter_unit(),
                    link.length,
                    units.length_unit()
                ));
            }
            draw_pill_tooltip(&painter, p + vec2(14.0_f32, -22.0_f32), &text, palette);
        }
    }

    // 8. Scale Bar + Basemap Attribution
    draw_scale_bar(&painter, rect, &state.camera, units.length_unit(), display.basemap, palette);

    events
}

fn draw_basemap_tiles(
    painter: &egui::Painter,
    rect: Rect,
    cam: &Camera2D,
    geo: &crate::model::projection::GeoConfig,
    provider: BasemapProvider,
    opacity: f32,
    tile_mgr: &mut TileManager,
) {
    // Project all 4 viewport corners so rotated 2D canvases never clip corner basemap tiles
    let corners = [
        cam.screen_to_world(rect, rect.left_top()),
        cam.screen_to_world(rect, rect.right_top()),
        cam.screen_to_world(rect, rect.right_bottom()),
        cam.screen_to_world(rect, rect.left_bottom()),
    ];
    if corners.iter().any(|&(x, y)| !x.is_finite() || !y.is_finite()) {
        return;
    }

    let mut lat_min = f64::INFINITY;
    let mut lat_max = f64::NEG_INFINITY;
    let mut lon_min = f64::INFINITY;
    let mut lon_max = f64::NEG_INFINITY;
    for &(wx, wy) in &corners {
        let (lat, lon) = geo.world_to_latlon(wx, wy);
        lat_min = lat_min.min(lat);
        lat_max = lat_max.max(lat);
        lon_min = lon_min.min(lon);
        lon_max = lon_max.max(lon);
    }
    let lat_min = lat_min.clamp(-85.0, 85.0);
    let lat_max = lat_max.clamp(-85.0, 85.0);
    let lon_min = lon_min.clamp(-180.0, 180.0);
    let lon_max = lon_max.clamp(-180.0, 180.0);

    let lon_span = (lon_max - lon_min).abs().max(1e-6);
    let desired_tiles_x = (rect.width() as f64 / 256.0).max(1.0);
    let zoom = ((desired_tiles_x * 360.0 / lon_span).log2().round() as i32).clamp(2, 19) as u8;

    let (tx0_f, ty0_f) = latlon_to_tile_f64(lat_max, lon_min, zoom);
    let (tx1_f, ty1_f) = latlon_to_tile_f64(lat_min, lon_max, zoom);

    let max_idx = ((1u64 << zoom) - 1) as i64;
    let tx_min = (tx0_f.floor() as i64).clamp(0, max_idx);
    let tx_max = (tx1_f.floor() as i64).clamp(0, max_idx);
    let ty_min = (ty0_f.floor() as i64).clamp(0, max_idx);
    let ty_max = (ty1_f.floor() as i64).clamp(0, max_idx);

    if (tx_max - tx_min + 1) * (ty_max - ty_min + 1) > 80 {
        return;
    }

    let uv = Rect::from_min_max(pos2(0.0_f32, 0.0_f32), pos2(1.0_f32, 1.0_f32));
    let alpha = (opacity.clamp(0.0_f32, 1.0_f32) * 255.0_f32).round() as u8;
    let tint = Color32::from_rgba_unmultiplied(255, 255, 255, alpha);

    for tx in tx_min..=tx_max {
        for ty in ty_min..=ty_max {
            let key = TileKey {
                provider,
                z: zoom,
                x: tx as u32,
                y: ty as u32,
            };
            if let Some(tex) = tile_mgr.get_or_request(key) {
                let (lat_n, lon_w) = tile_to_latlon(tx as f64, ty as f64, zoom);
                let (lat_s, lon_e) = tile_to_latlon((tx + 1) as f64, (ty + 1) as f64, zoom);
                let (wx0, wy0) = geo.latlon_to_world(lat_n, lon_w);
                let (wx1, wy1) = geo.latlon_to_world(lat_s, lon_e);
                let _ = (uv, tint);
                draw_world_textured_quad(painter, rect, cam, tex.id(), wx0.min(wx1), wy0.min(wy1), wx0.max(wx1), wy0.max(wy1), opacity);
            }
        }
    }
}

fn format_single_node_metric(
    metric: NodeLabelMetric,
    node: &Node,
    res: Option<&crate::model::network::NodeStepResult>,
    results: Option<&SimulationResults>,
    sym: NodeSymbology,
    dec: usize,
    show_unit: bool,
    prefix: &str,
    suffix: &str,
    suffix_custom: bool,
    units: crate::model::network::FlowUnits,
) -> Option<String> {
    let effective = match metric {
        NodeLabelMetric::None => return None,
        NodeLabelMetric::FollowSymbology => match sym {
            NodeSymbology::Pressure | NodeSymbology::None => NodeLabelMetric::Pressure,
            NodeSymbology::Head => NodeLabelMetric::Head,
            NodeSymbology::Demand => NodeLabelMetric::Demand,
            NodeSymbology::BaseDemand => NodeLabelMetric::BaseDemand,
            NodeSymbology::Quality => NodeLabelMetric::Quality,
            NodeSymbology::InitQuality => NodeLabelMetric::InitQuality,
            NodeSymbology::Elevation => NodeLabelMetric::Elevation,
            NodeSymbology::Emitter => NodeLabelMetric::Emitter,
        },
        other => other,
    };
    let q_unit = results.map(|x| x.quality_type.unit()).unwrap_or("");
    let raw_val: Option<String> = match effective {
        NodeLabelMetric::Pressure => res.map(|r| format!("{:.*}", dec, r.pressure)),
        NodeLabelMetric::Head => res.map(|r| format!("{:.*}", dec, r.head)),
        NodeLabelMetric::Demand => res.map(|r| format!("{:.*}", dec, r.demand)),
        NodeLabelMetric::BaseDemand => Some(format!("{:.*}", dec, node.base_demand)),
        NodeLabelMetric::Pattern => if node.demand_pattern.trim().is_empty() { None } else { Some(node.demand_pattern.clone()) },
        NodeLabelMetric::Quality => res.map(|r| format!("{:.*}", dec, r.quality)),
        NodeLabelMetric::InitQuality => Some(format!("{:.*}", dec, node.init_quality)),
        NodeLabelMetric::Elevation => Some(format!("{:.*}", dec, node.actual_elevation())),
        NodeLabelMetric::Emitter => Some(format!("{:.*}", dec, node.emitter_coeff)),
        NodeLabelMetric::None | NodeLabelMetric::FollowSymbology => None,
    };
    let val = raw_val?;
    let _ = show_unit;
    let raw_suf = if suffix_custom {
        suffix.to_string()
    } else {
        effective.default_suffix(sym, units, q_unit)
    };
    let suf_part = if raw_suf.is_empty() {
        String::new()
    } else if raw_suf.starts_with(' ') {
        raw_suf
    } else {
        format!(" {raw_suf}")
    };
    Some(format!("{prefix}{val}{suf_part}"))
}

pub fn format_node_label(
    node: &Node,
    res: Option<&crate::model::network::NodeStepResult>,
    results: Option<&SimulationResults>,
    sym: NodeSymbology,
    cfg: &NodeLabelConfig,
    units: crate::model::network::FlowUnits,
) -> Option<String> {
    if !cfg.show_id && !cfg.show_value { return None; }
    let dec = cfg.decimals.min(4);
    let mut parts: Vec<String> = Vec::new();
    if cfg.show_value {
        if let Some(v1) = format_single_node_metric(cfg.metric, node, res, results, sym, dec, cfg.show_unit, &cfg.prefix_1, &cfg.suffix_1, cfg.suffix_1_custom, units) {
            parts.push(v1);
        }
        if cfg.second_metric != NodeLabelMetric::None {
            if let Some(v2) = format_single_node_metric(cfg.second_metric, node, res, results, sym, dec, cfg.show_unit, &cfg.prefix_2, &cfg.suffix_2, cfg.suffix_2_custom, units) {
                parts.push(v2);
            }
        }
    }
    let val_str = if parts.is_empty() { None } else { Some(parts.join(" | ")) };
    match (cfg.show_id, val_str) {
        (true, Some(v)) => Some(format!("{} ({v})", node.id)),
        (true, None) => Some(node.id.clone()),
        (false, Some(v)) => Some(v),
        (false, None) => None,
    }
}

fn format_single_link_metric(
    metric: LinkLabelMetric,
    link: &Link,
    res: Option<&crate::model::network::LinkStepResult>,
    sym: LinkSymbology,
    dec: usize,
    show_unit: bool,
    prefix: &str,
    suffix: &str,
    suffix_custom: bool,
    units: crate::model::network::FlowUnits,
) -> Option<String> {
    let effective = match metric {
        LinkLabelMetric::None => return None,
        LinkLabelMetric::FollowSymbology => match sym {
            LinkSymbology::Velocity | LinkSymbology::None => LinkLabelMetric::Velocity,
            LinkSymbology::Flow => LinkLabelMetric::Flow,
            LinkSymbology::Headloss => LinkLabelMetric::Headloss,
            LinkSymbology::Diameter => LinkLabelMetric::Diameter,
            LinkSymbology::Length => LinkLabelMetric::Length,
            LinkSymbology::Roughness => LinkLabelMetric::Roughness,
            LinkSymbology::MinorLoss => LinkLabelMetric::MinorLoss,
        },
        other => other,
    };
    let raw_val: Option<String> = match effective {
        LinkLabelMetric::Velocity => res.map(|r| format!("{:.*}", dec, r.velocity)),
        LinkLabelMetric::Flow => res.map(|r| format!("{:.*}", dec, r.flow.abs())),
        LinkLabelMetric::Headloss => res.map(|r| format!("{:.*}", dec, r.headloss.abs())),
        LinkLabelMetric::Diameter => Some(format!("{:.*}", dec, link.diameter)),
        LinkLabelMetric::Length => Some(format!("{:.*}", dec, link.length)),
        LinkLabelMetric::Roughness => Some(format!("{:.*}", dec, link.roughness)),
        LinkLabelMetric::MinorLoss => Some(format!("{:.*}", dec, link.minor_loss)),
        LinkLabelMetric::Status => Some(link.status.clone()),
        LinkLabelMetric::ValveType => if link.kind == LinkKind::Valve && !link.valve_type.is_empty() { Some(link.valve_type.clone()) } else { None },
        LinkLabelMetric::ValveSetting => if link.kind == LinkKind::Valve {
            if link.valve_type.eq_ignore_ascii_case("GPV") && !link.valve_curve.is_empty() { Some(link.valve_curve.clone()) } else { Some(format!("{:.*}", dec, link.valve_setting)) }
        } else { None },
        LinkLabelMetric::None | LinkLabelMetric::FollowSymbology => None,
    };
    let val = raw_val?;
    let _ = show_unit;
    let raw_suf = if suffix_custom {
        suffix.to_string()
    } else {
        effective.default_suffix(sym, units)
    };
    let suf_part = if raw_suf.is_empty() {
        String::new()
    } else if raw_suf.starts_with(' ') {
        raw_suf
    } else {
        format!(" {raw_suf}")
    };
    Some(format!("{prefix}{val}{suf_part}"))
}

pub fn format_link_label(
    link: &Link,
    res: Option<&crate::model::network::LinkStepResult>,
    sym: LinkSymbology,
    cfg: &LinkLabelConfig,
    units: crate::model::network::FlowUnits,
) -> Option<String> {
    if !cfg.show_id && !cfg.show_value { return None; }
    let dec = cfg.decimals.min(4);
    let mut parts: Vec<String> = Vec::new();
    if cfg.show_value {
        if let Some(v1) = format_single_link_metric(cfg.metric, link, res, sym, dec, cfg.show_unit, &cfg.prefix_1, &cfg.suffix_1, cfg.suffix_1_custom, units) {
            parts.push(v1);
        }
        if cfg.second_metric != LinkLabelMetric::None {
            if let Some(v2) = format_single_link_metric(cfg.second_metric, link, res, sym, dec, cfg.show_unit, &cfg.prefix_2, &cfg.suffix_2, cfg.suffix_2_custom, units) {
                parts.push(v2);
            }
        }
    }
    let val_str = if parts.is_empty() { None } else { Some(parts.join(" · ")) };
    match (cfg.show_id, val_str) {
        (true, Some(v)) => Some(format!("{} ({v})", link.id)),
        (true, None) => Some(link.id.clone()),
        (false, Some(v)) => Some(v),
        (false, None) => None,
    }
}

pub fn draw_custom_label(
    painter: &egui::Painter,
    pos: Pos2,
    text: &str,
    font_size: f32,
    fg: Color32,
    show_bg: bool,
    bg_base: Color32,
    bg_opacity: f32,
    palette: &Palette,
) {
    draw_custom_label_rotated(painter, pos, text, font_size, 0.0_f32, fg, show_bg, bg_base, bg_opacity, palette);
}

#[allow(clippy::too_many_arguments)]
pub fn draw_custom_label_rotated(
    painter: &egui::Painter,
    pos: Pos2,
    text: &str,
    font_size: f32,
    angle_rad: f32,
    fg: Color32,
    show_bg: bool,
    bg_base: Color32,
    bg_opacity: f32,
    palette: &Palette,
) {
    if !font_size.is_finite() || font_size < 2.0_f32 {
        return;
    }
    let eff_size = font_size.clamp(2.0_f32, 160.0_f32);
    let font = FontId::proportional(eff_size);
    let galley = painter.layout_no_wrap(text.to_string(), font, fg);
    let pad_x = (eff_size * 0.36_f32).clamp(2.0_f32, 10.0_f32);
    let pad_y = (eff_size * 0.16_f32).clamp(1.0_f32, 5.0_f32);
    let gsz = galley.size();

    if angle_rad.abs() < 1e-3_f32 {
        let bg = Rect::from_center_size(pos, gsz + vec2(pad_x * 2.0_f32, pad_y * 2.0_f32));
        if show_bg {
            let a = (bg_opacity.clamp(0.0_f32, 1.0_f32) * 255.0_f32).round() as u8;
            painter.rect_filled(bg, Rounding::same(4.0_f32), Color32::from_rgba_unmultiplied(bg_base.r(), bg_base.g(), bg_base.b(), a));
            painter.rect_stroke(bg, Rounding::same(4.0_f32), Stroke::new(0.7_f32, Color32::from_rgba_unmultiplied(palette.border.r(), palette.border.g(), palette.border.b(), a)));
        }
        painter.galley(bg.min + vec2(pad_x, pad_y), galley, fg);
        return;
    }

    let mut ang = angle_rad;
    while ang > std::f32::consts::FRAC_PI_2 { ang -= std::f32::consts::PI; }
    while ang <= -std::f32::consts::FRAC_PI_2 { ang += std::f32::consts::PI; }

    let (ca, sa) = (ang.cos(), ang.sin());
    let rot = |dx: f32, dy: f32| -> Pos2 {
        pos2(pos.x + dx * ca - dy * sa, pos.y + dx * sa + dy * ca)
    };
    let hw = gsz.x * 0.5_f32 + pad_x;
    let hh = gsz.y * 0.5_f32 + pad_y;

    if show_bg {
        let a = (bg_opacity.clamp(0.0_f32, 1.0_f32) * 255.0_f32).round() as u8;
        let pts = vec![rot(-hw, -hh), rot(hw, -hh), rot(hw, hh), rot(-hw, hh)];
        painter.add(Shape::convex_polygon(
            pts,
            Color32::from_rgba_unmultiplied(bg_base.r(), bg_base.g(), bg_base.b(), a),
            Stroke::new(0.7_f32, Color32::from_rgba_unmultiplied(palette.border.r(), palette.border.g(), palette.border.b(), a)),
        ));
    }
    let text_origin = rot(-gsz.x * 0.5_f32, -gsz.y * 0.5_f32);
    painter.add(egui::epaint::TextShape::new(text_origin, galley, fg).with_angle(ang));
}

pub fn perpendicular_angle(dir: egui::Vec2) -> f32 {
    if dir.length_sq() < 1e-6_f32 {
        return 0.0_f32;
    }
    dir.y.atan2(dir.x) + std::f32::consts::FRAC_PI_2
}

/// Compute screen-space label offset respecting both:
/// - `size_mode == Absolute`: offset scales proportionally with world-to-screen zoom (`abs_scale`)
/// - `rotation_mode == Perpendicular`: `offset_x` shifts strictly to the RIGHT of pipe direction (`(-dir.y, dir.x)`),
///   and `offset_y` shifts along pipe direction (`dir`).
pub fn compute_label_offset(
    offset_x: f32,
    offset_y: f32,
    size_mode: LabelSizeMode,
    abs_scale: f32,
    rotation_mode: LabelRotationMode,
    pipe_dir: Option<egui::Vec2>,
) -> egui::Vec2 {
    let s = match size_mode {
        LabelSizeMode::Relative => 1.0_f32,
        LabelSizeMode::Absolute => abs_scale.clamp(0.05_f32, 20.0_f32),
    };
    let (ox, oy) = (offset_x * s, offset_y * s);
    match (rotation_mode, pipe_dir) {
        (LabelRotationMode::Perpendicular, Some(d)) if d.length_sq() > 1e-6_f32 => {
            let fwd = d.normalized();
            // Right-hand perpendicular vector in screen coords (+X right, +Y down)
            let right_perp = vec2(-fwd.y, fwd.x);
            right_perp * ox + fwd * oy
        }
        _ => vec2(ox, oy),
    }
}

#[derive(Clone, Copy)]
pub struct ModelAttrBounds {
    pub min_elev: f64,
    pub max_elev: f64,
    pub min_base_dem: f64,
    pub max_base_dem: f64,
    pub min_init_q: f64,
    pub max_init_q: f64,
    pub min_emitter: f64,
    pub max_emitter: f64,
    pub min_diam: f64,
    pub max_diam: f64,
    pub min_len: f64,
    pub max_len: f64,
    pub min_rough: f64,
    pub max_rough: f64,
    pub min_minor: f64,
    pub max_minor: f64,
}

impl ModelAttrBounds {
    pub fn compute(model: &NetworkModel) -> Self {
        let mut b = Self {
            min_elev: f64::INFINITY, max_elev: f64::NEG_INFINITY,
            min_base_dem: f64::INFINITY, max_base_dem: f64::NEG_INFINITY,
            min_init_q: f64::INFINITY, max_init_q: f64::NEG_INFINITY,
            min_emitter: f64::INFINITY, max_emitter: f64::NEG_INFINITY,
            min_diam: f64::INFINITY, max_diam: f64::NEG_INFINITY,
            min_len: f64::INFINITY, max_len: f64::NEG_INFINITY,
            min_rough: f64::INFINITY, max_rough: f64::NEG_INFINITY,
            min_minor: f64::INFINITY, max_minor: f64::NEG_INFINITY,
        };
        for n in &model.nodes {
            let eff_e = n.actual_elevation();
            b.min_elev = b.min_elev.min(eff_e); b.max_elev = b.max_elev.max(eff_e);
            b.min_base_dem = b.min_base_dem.min(n.base_demand); b.max_base_dem = b.max_base_dem.max(n.base_demand);
            b.min_init_q = b.min_init_q.min(n.init_quality); b.max_init_q = b.max_init_q.max(n.init_quality);
            b.min_emitter = b.min_emitter.min(n.emitter_coeff); b.max_emitter = b.max_emitter.max(n.emitter_coeff);
        }
        for l in &model.links {
            b.min_diam = b.min_diam.min(l.diameter); b.max_diam = b.max_diam.max(l.diameter);
            b.min_len = b.min_len.min(l.length); b.max_len = b.max_len.max(l.length);
            b.min_rough = b.min_rough.min(l.roughness); b.max_rough = b.max_rough.max(l.roughness);
            b.min_minor = b.min_minor.min(l.minor_loss); b.max_minor = b.max_minor.max(l.minor_loss);
        }
        let fix = |mn: &mut f64, mx: &mut f64, def_hi: f64| {
            if !mn.is_finite() { *mn = 0.0; *mx = def_hi; }
            else if (*mx - *mn).abs() < 1e-6 { *mx = *mn + 1.0; }
        };
        fix(&mut b.min_elev, &mut b.max_elev, 50.0);
        fix(&mut b.min_base_dem, &mut b.max_base_dem, 10.0);
        fix(&mut b.min_init_q, &mut b.max_init_q, 2.0);
        fix(&mut b.min_emitter, &mut b.max_emitter, 1.0);
        fix(&mut b.min_diam, &mut b.max_diam, 300.0);
        fix(&mut b.min_len, &mut b.max_len, 500.0);
        fix(&mut b.min_rough, &mut b.max_rough, 150.0);
        fix(&mut b.min_minor, &mut b.max_minor, 10.0);
        b
    }
}

fn node_color(
    node: &Node,
    res: Option<&crate::model::network::NodeStepResult>,
    results: Option<&SimulationResults>,
    display: &CanvasDisplayOptions,
    ab: &ModelAttrBounds,
    palette: &Palette,
) -> Color32 {
    let norm = |val: f64, auto_lo: f64, auto_hi: f64| -> f32 {
        let (lo, hi) = if display.node_range_auto { (auto_lo, auto_hi) } else { (display.node_range_min, display.node_range_max) };
        ((val - lo) / (hi - lo).max(1e-6_f64)) as f32
    };
    match display.node_symbology {
        NodeSymbology::None => palette.node_default,
        NodeSymbology::Elevation => ramp_color(norm(node.actual_elevation(), ab.min_elev, ab.max_elev)),
        NodeSymbology::BaseDemand => ramp_color(norm(node.base_demand, ab.min_base_dem, ab.max_base_dem)),
        NodeSymbology::InitQuality => ramp_color(norm(node.init_quality, ab.min_init_q, ab.max_init_q)),
        NodeSymbology::Emitter => ramp_color(norm(node.emitter_coeff, ab.min_emitter, ab.max_emitter)),
        NodeSymbology::Pressure => {
            if let (Some(nr), Some(r)) = (res, results) {
                let (lo, hi) = if display.node_range_auto { (r.min_pressure, r.max_pressure) } else { (display.node_range_min, display.node_range_max) };
                pressure_ramp_color(nr.pressure, lo, hi)
            } else { palette.node_default }
        }
        NodeSymbology::Head => if let (Some(nr), Some(r)) = (res, results) { ramp_color(norm(nr.head, r.min_head, r.max_head)) } else { palette.node_default },
        NodeSymbology::Demand => if let (Some(nr), Some(r)) = (res, results) { ramp_color(norm(nr.demand.abs(), r.min_demand, r.max_demand)) } else { palette.node_default },
        NodeSymbology::Quality => if let (Some(nr), Some(r)) = (res, results) { ramp_color(norm(nr.quality.abs(), r.min_quality, r.max_quality)) } else { palette.node_default },
    }
}

fn link_color(
    link: &Link,
    res: Option<&crate::model::network::LinkStepResult>,
    results: Option<&SimulationResults>,
    display: &CanvasDisplayOptions,
    ab: &ModelAttrBounds,
    palette: &Palette,
) -> Color32 {
    let norm = |val: f64, auto_lo: f64, auto_hi: f64| -> f32 {
        let (lo, hi) = if display.link_range_auto { (auto_lo, auto_hi) } else { (display.link_range_min, display.link_range_max) };
        ((val - lo) / (hi - lo).max(1e-6_f64)) as f32
    };
    match display.link_symbology {
        LinkSymbology::None => palette.pipe_default,
        LinkSymbology::Diameter => ramp_color(norm(link.diameter, ab.min_diam, ab.max_diam)),
        LinkSymbology::Length => ramp_color(norm(link.length, ab.min_len, ab.max_len)),
        LinkSymbology::Roughness => ramp_color(norm(link.roughness, ab.min_rough, ab.max_rough)),
        LinkSymbology::MinorLoss => ramp_color(norm(link.minor_loss, ab.min_minor, ab.max_minor)),
        LinkSymbology::Velocity => if let (Some(lr), Some(r)) = (res, results) { ramp_color(norm(lr.velocity.abs(), r.min_velocity, r.max_velocity)) } else { palette.pipe_default },
        LinkSymbology::Flow => if let (Some(lr), Some(r)) = (res, results) { ramp_color(norm(lr.flow.abs(), r.min_flow, r.max_flow)) } else { palette.pipe_default },
        LinkSymbology::Headloss => if let (Some(lr), Some(r)) = (res, results) { ramp_color(norm(lr.headloss.abs(), r.min_headloss, r.max_headloss)) } else { palette.pipe_default },
    }
}

fn clip_segment_to_rect(a: Pos2, b: Pos2, r: Rect) -> Option<(Pos2, Pos2)> {
    let (mut t0, mut t1) = (0.0_f32, 1.0_f32);
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let checks = [
        (-dx, a.x - r.left()),
        (dx, r.right() - a.x),
        (-dy, a.y - r.top()),
        (dy, r.bottom() - a.y),
    ];
    for (p, q) in checks {
        if p.abs() < 1e-6_f32 {
            if q < 0.0_f32 {
                return None;
            }
        } else {
            let t = q / p;
            if p < 0.0_f32 {
                if t > t1 { return None; }
                if t > t0 { t0 = t; }
            } else {
                if t < t0 { return None; }
                if t < t1 { t1 = t; }
            }
        }
    }
    Some((pos2(a.x + dx * t0, a.y + dy * t0), pos2(a.x + dx * t1, a.y + dy * t1)))
}

fn draw_dashed_segment(painter: &egui::Painter, a: Pos2, b: Pos2, stroke: Stroke, dash: f32, gap: f32) {
    if !a.x.is_finite() || !a.y.is_finite() || !b.x.is_finite() || !b.y.is_finite() {
        return;
    }
    // Clip to visible viewport FIRST so zoomed-in EPSG:4326 or off-screen segments NEVER spin millions of dashes!
    let Some((ca, cb)) = clip_segment_to_rect(a, b, painter.clip_rect().expand(24.0_f32)) else {
        return;
    };
    let diff = cb - ca;
    let total = diff.length();
    if !total.is_finite() || total < 1e-3_f32 {
        return;
    }
    let dir = diff / total;
    let mut step = (dash + gap).max(2.0_f32);
    // Hard cap at 200 dashes per segment to guarantee bounded frame time
    if total / step > 200.0_f32 {
        step = total / 200.0_f32;
    }
    let dash_len = dash.min(step * 0.7_f32);
    let mut d = 0.0_f32;
    let mut iter = 0usize;
    while d < total && iter < 204 {
        painter.line_segment([ca + dir * d, ca + dir * (d + dash_len).min(total)], stroke);
        d += step;
        iter += 1;
    }
}

fn draw_dashed_polyline(painter: &egui::Painter, pts: &[Pos2], stroke: Stroke, dash: f32, gap: f32) {
    for w in pts.windows(2) {
        draw_dashed_segment(painter, w[0], w[1], stroke, dash, gap);
    }
}

fn draw_adaptive_grid(painter: &egui::Painter, rect: Rect, cam: &Camera2D, palette: &Palette) {
    if !cam.px_per_unit.is_finite() || cam.px_per_unit <= 1e-9_f64 {
        return;
    }
    let target_px = 56.0_f64;
    let raw_step = target_px / cam.px_per_unit;
    if !raw_step.is_finite() || raw_step <= 1e-12_f64 {
        return;
    }
    let exp = raw_step.log10().floor();
    let base = 10.0_f64.powf(exp);
    let frac = raw_step / base;
    let step = if frac < 1.5 {
        base
    } else if frac < 3.5 {
        base * 2.0
    } else if frac < 7.5 {
        base * 5.0
    } else {
        base * 10.0
    };
    if !step.is_finite() || step <= 1e-12_f64 {
        return;
    }

    // Project all 4 viewport corners so rotated 2D canvases compute exact world bounds
    let corners = [
        cam.screen_to_world(rect, rect.left_top()),
        cam.screen_to_world(rect, rect.right_top()),
        cam.screen_to_world(rect, rect.right_bottom()),
        cam.screen_to_world(rect, rect.left_bottom()),
    ];
    if corners.iter().any(|&(x, y)| !x.is_finite() || !y.is_finite()) {
        return;
    }
    let w_min_x = corners.iter().map(|c| c.0).fold(f64::INFINITY, f64::min);
    let w_max_x = corners.iter().map(|c| c.0).fold(f64::NEG_INFINITY, f64::max);
    let w_min_y = corners.iter().map(|c| c.1).fold(f64::INFINITY, f64::min);
    let w_max_y = corners.iter().map(|c| c.1).fold(f64::NEG_INFINITY, f64::max);

    let start_x = (w_min_x / step).floor() as i64;
    let end_x = (w_max_x / step).ceil() as i64;
    if end_x >= start_x && end_x.saturating_sub(start_x) < 180 {
        for gx in start_x..=end_x {
            let wx = gx as f64 * step;
            let p0 = cam.world_to_screen(rect, wx, w_min_y);
            let p1 = cam.world_to_screen(rect, wx, w_max_y);
            let col = if gx % 5 == 0 { palette.grid_major } else { palette.grid_minor };
            painter.line_segment([p0, p1], Stroke::new(1.0_f32, col));
        }
    }

    let start_y = (w_min_y / step).floor() as i64;
    let end_y = (w_max_y / step).ceil() as i64;
    if end_y >= start_y && end_y.saturating_sub(start_y) < 180 {
        for gy in start_y..=end_y {
            let wy = gy as f64 * step;
            let p0 = cam.world_to_screen(rect, w_min_x, wy);
            let p1 = cam.world_to_screen(rect, w_max_x, wy);
            let col = if gy % 5 == 0 { palette.grid_major } else { palette.grid_minor };
            painter.line_segment([p0, p1], Stroke::new(1.0_f32, col));
        }
    }
}

fn draw_reservoir_node(painter: &egui::Painter, pos: Pos2, scale: f32, color: Color32, halo: Color32) {
    let r = Rect::from_center_size(pos, vec2(20.0_f32 * scale, 15.0_f32 * scale));
    painter.rect_filled(r.expand(2.0_f32), Rounding::same(4.0_f32), halo);
    painter.rect_filled(r, Rounding::same(3.0_f32), color);
    let wave = Stroke::new(1.5_f32, Color32::WHITE);
    painter.line_segment([pos2(r.left() + 3.5, r.center().y - 1.5), pos2(r.right() - 3.5, r.center().y - 1.5)], wave);
    painter.line_segment([pos2(r.left() + 5.5, r.center().y + 2.5), pos2(r.right() - 5.5, r.center().y + 2.5)], wave);
}

fn draw_tank_node(painter: &egui::Painter, pos: Pos2, scale: f32, color: Color32, halo: Color32) {
    let body = Rect::from_center_size(pos - vec2(0.0_f32, 3.0_f32 * scale), vec2(18.0_f32 * scale, 11.0_f32 * scale));
    painter.rect_filled(body.expand(2.0_f32), Rounding::same(4.0_f32), halo);
    painter.rect_filled(body, Rounding::same(3.0_f32), color);
    let leg = Stroke::new(2.0_f32, color);
    painter.line_segment([pos2(body.left() + 3.0, body.bottom()), pos2(pos.x - 7.0 * scale, pos.y + 9.0 * scale)], leg);
    painter.line_segment([pos2(body.right() - 3.0, body.bottom()), pos2(pos.x + 7.0 * scale, pos.y + 9.0 * scale)], leg);
    painter.line_segment(
        [pos2(body.left() + 3.0, body.center().y), pos2(body.right() - 3.0, body.center().y)],
        Stroke::new(1.4_f32, Color32::WHITE),
    );
}

fn draw_pump_symbol(painter: &egui::Painter, mid: Pos2, dir: egui::Vec2, scale: f32, color: Color32, halo: Color32, selected: bool) {
    let r = ((if selected { 11.5_f32 } else { 10.0_f32 }) * scale).max(2.6_f32);
    let sw = (2.2_f32 * scale).clamp(0.7_f32, 2.4_f32);
    painter.circle(mid, r, color, Stroke::new(sw, halo));
    let perp = vec2(-dir.y, dir.x);
    let tip = mid + dir * (5.0_f32 * scale);
    let b1 = mid - dir * (3.5_f32 * scale) + perp * (4.2_f32 * scale);
    let b2 = mid - dir * (3.5_f32 * scale) - perp * (4.2_f32 * scale);
    painter.add(Shape::convex_polygon(vec![tip, b1, b2], Color32::WHITE, Stroke::NONE));
}

fn draw_valve_symbol(painter: &egui::Painter, mid: Pos2, dir: egui::Vec2, scale: f32, color: Color32, halo: Color32, selected: bool) {
    let perp = vec2(-dir.y, dir.x);
    let s = ((if selected { 9.0_f32 } else { 7.8_f32 }) * scale).max(2.4_f32);
    let t1 = vec![mid, mid - dir * s + perp * (s * 0.72), mid - dir * s - perp * (s * 0.72)];
    let t2 = vec![mid, mid + dir * s + perp * (s * 0.72), mid + dir * s - perp * (s * 0.72)];
    painter.circle_filled(mid, s + (2.0_f32 * scale).clamp(0.7_f32, 2.4_f32), halo);
    painter.add(Shape::convex_polygon(t1, color, Stroke::NONE));
    painter.add(Shape::convex_polygon(t2, color, Stroke::NONE));
}

pub fn draw_flow_chevron(painter: &egui::Painter, mid: Pos2, dir: egui::Vec2, scale: f32, color: Color32, halo: Color32) {
    let s = scale.clamp(0.4_f32, 3.0_f32);
    let perp = vec2(-dir.y, dir.x);
    let tip = mid + dir * (6.2_f32 * s);
    let left = mid - dir * (3.8_f32 * s) + perp * (4.6_f32 * s);
    let right = mid - dir * (3.8_f32 * s) - perp * (4.6_f32 * s);
    painter.add(Shape::convex_polygon(vec![tip, left, right], color, Stroke::new((1.2_f32 * s).clamp(0.7_f32, 2.2_f32), halo)));
}

fn draw_pill_tooltip(painter: &egui::Painter, anchor: Pos2, text: &str, palette: &Palette) {
    let font = FontId::proportional(11.5_f32);
    let galley = painter.layout_no_wrap(text.to_string(), font, palette.tooltip_fg);
    let rect = Rect::from_min_size(anchor, galley.size() + vec2(14.0_f32, 8.0_f32));
    painter.rect_filled(rect, Rounding::same(7.0_f32), palette.tooltip_bg);
    painter.galley(rect.min + vec2(7.0_f32, 4.0_f32), galley, palette.tooltip_fg);
}

fn draw_scale_bar(
    painter: &egui::Painter,
    rect: Rect,
    cam: &Camera2D,
    len_unit: &str,
    basemap: BasemapProvider,
    palette: &Palette,
) {
    let desired_px = 90.0_f64;
    let raw_units = desired_px / cam.px_per_unit;
    let exp = raw_units.log10().floor();
    let base = 10.0_f64.powf(exp);
    let nice = if raw_units / base < 2.0 {
        base
    } else if raw_units / base < 5.0 {
        base * 2.0
    } else {
        base * 5.0
    };
    if !nice.is_finite() || nice <= 0.0_f64 { return; }
    let bar_px = ((nice * cam.px_per_unit) as f32).clamp(24.0_f32, 220.0_f32);
    let right = rect.right() - 18.0_f32;
    let bottom = rect.bottom() - 16.0_f32;
    let left = right - bar_px;
    let pill = Rect::from_min_max(pos2(left - 8.0_f32, bottom - 22.0_f32), pos2(right + 8.0_f32, bottom + 5.0_f32));
    painter.rect_filled(
        pill,
        Rounding::same(5.0_f32),
        Color32::from_rgba_unmultiplied(palette.panel_bg.r(), palette.panel_bg.g(), palette.panel_bg.b(), 205),
    );
    let st = Stroke::new(2.0_f32, palette.text_primary);
    painter.line_segment([pos2(left, bottom), pos2(right, bottom)], st);
    painter.line_segment([pos2(left, bottom - 5.0_f32), pos2(left, bottom)], st);
    painter.line_segment([pos2(right, bottom - 5.0_f32), pos2(right, bottom)], st);
    painter.text(
        pos2((left + right) * 0.5_f32, bottom - 7.0_f32),
        Align2::CENTER_BOTTOM,
        format!("{nice:.0} {len_unit}"),
        FontId::monospace(10.0_f32),
        palette.text_primary,
    );

    if basemap != BasemapProvider::None {
        painter.text(
            pos2(rect.left() + 62.0_f32, rect.bottom() - 10.0_f32),
            Align2::LEFT_BOTTOM,
            format!("Basemap: {}", basemap.label()),
            FontId::proportional(9.5_f32),
            palette.text_secondary,
        );
    }
}

fn find_node_at_fast(cam: &Camera2DFast, nodes: &[Node], pointer: Pos2, radius: f32) -> Option<usize> {
    let r2 = radius * radius;
    let mut best: Option<(usize, f32)> = None;
    for (i, n) in nodes.iter().enumerate() {
        let p = cam.project(n.x, n.y);
        let d2 = p.distance_sq(pointer);
        if d2 <= r2 && best.map(|(_, bd)| d2 < bd).unwrap_or(true) {
            best = Some((i, d2));
        }
    }
    best.map(|(i, _)| i)
}

fn find_customer_at_fast(cam: &Camera2DFast, customers: &[CustomerPoint], pointer: Pos2, radius: f32) -> Option<usize> {
    let r2 = radius * radius;
    let mut best: Option<(usize, f32)> = None;
    for (i, c) in customers.iter().enumerate() {
        let p = cam.project(c.x, c.y);
        let d2 = p.distance_sq(pointer);
        if d2 <= r2 && best.map(|(_, bd)| d2 < bd).unwrap_or(true) {
            best = Some((i, d2));
        }
    }
    best.map(|(i, _)| i)
}

fn find_link_at_fast(
    cam: &Camera2DFast,
    nodes: &[Node],
    node_map: &HashMap<&str, usize>,
    links: &[Link],
    pointer: Pos2,
    threshold: f32,
) -> Option<usize> {
    let t2 = threshold * threshold;
    let mut best: Option<(usize, f32)> = None;
    for (i, link) in links.iter().enumerate() {
        let (Some(&ai), Some(&bi)) = (node_map.get(link.from.as_str()), node_map.get(link.to.as_str())) else { continue };
        let pa = cam.project(nodes[ai].x, nodes[ai].y);
        let pb = cam.project(nodes[bi].x, nodes[bi].y);
        if link.vertices.is_empty() {
            if pointer.x < pa.x.min(pb.x) - threshold
                || pointer.x > pa.x.max(pb.x) + threshold
                || pointer.y < pa.y.min(pb.y) - threshold
                || pointer.y > pa.y.max(pb.y) + threshold
            {
                continue;
            }
            let d2 = point_segment_dist_sq(pointer, pa, pb);
            if d2 <= t2 && best.map(|(_, bd)| d2 < bd).unwrap_or(true) {
                best = Some((i, d2));
            }
        } else {
            let mut prev = pa;
            for &(vx, vy) in &link.vertices {
                let cur = cam.project(vx, vy);
                let d2 = point_segment_dist_sq(pointer, prev, cur);
                if d2 <= t2 && best.map(|(_, bd)| d2 < bd).unwrap_or(true) {
                    best = Some((i, d2));
                }
                prev = cur;
            }
            let d2 = point_segment_dist_sq(pointer, prev, pb);
            if d2 <= t2 && best.map(|(_, bd)| d2 < bd).unwrap_or(true) {
                best = Some((i, d2));
            }
        }
    }
    best.map(|(i, _)| i)
}

#[inline]
fn point_segment_dist_sq(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let len_sq = ab.length_sq();
    if len_sq < 1e-6_f32 {
        return p.distance_sq(a);
    }
    let t = ((p - a).dot(ab) / len_sq).clamp(0.0_f32, 1.0_f32);
    p.distance_sq(a + ab * t)
}

fn polyline_midpoint_and_len(pts: &[Pos2]) -> (Pos2, egui::Vec2, f32) {
    if pts.len() < 2 {
        return (pts.first().copied().unwrap_or(Pos2::ZERO), vec2(1.0_f32, 0.0_f32), 0.0_f32);
    }
    let mut total = 0.0_f32;
    for w in pts.windows(2) {
        total += w[0].distance(w[1]);
    }
    let half = total * 0.5_f32;
    let mut acc = 0.0_f32;
    for w in pts.windows(2) {
        let seg = w[0].distance(w[1]);
        if acc + seg >= half && seg > 1e-4 {
            let t = (half - acc) / seg;
            let mid = pos2(w[0].x + (w[1].x - w[0].x) * t, w[0].y + (w[1].y - w[0].y) * t);
            return (mid, (w[1] - w[0]) / seg, total);
        }
        acc += seg;
    }
    let a = pts[0];
    let b = pts.last().copied().unwrap_or(a);
    (pos2((a.x + b.x) * 0.5, (a.y + b.y) * 0.5), (b - a).normalized(), total)
}


pub fn recompute_connected_pipe_lengths(
    model: &mut NetworkModel,
    moved_node_id: &str,
    global_auto_distance: bool,
) {
    let node_map = model.node_index_map();
    let is_si = model.options.units.is_si();
    let geo = model.geo;
    let coords: Vec<(f64, f64)> = model.nodes.iter().map(|n| (n.x, n.y)).collect();
    for l in &mut model.links {
        if l.kind != LinkKind::Pipe || (!l.auto_length_map && !global_auto_distance) {
            continue;
        }
        if l.from != moved_node_id && l.to != moved_node_id {
            continue;
        }
        if let (Some(&ai), Some(&bi)) = (node_map.get(&l.from), node_map.get(&l.to)) {
            let mut pts = Vec::with_capacity(l.vertices.len() + 2);
            pts.push(coords[ai]);
            pts.extend_from_slice(&l.vertices);
            pts.push(coords[bi]);
            let new_len = geo.polyline_length_in_units(&pts, is_si);
            if new_len.is_finite() && new_len > 0.1_f64 {
                l.length = new_len;
            }
        }
    }
}

fn resolve_annotation_anchor<'a>(
    cam: &Camera2DFast,
    nodes: &'a [Node],
    node_map: &HashMap<&str, usize>,
    ann: &MapAnnotation,
) -> (Pos2, Option<&'a Node>) {
    if let Some(nid) = &ann.anchor_node_id {
        if let Some(&ni) = node_map.get(nid.as_str()) {
            let n = &nodes[ni];
            return (cam.project(n.x, n.y), Some(n));
        }
    }
    (cam.project(ann.x, ann.y), None)
}

pub fn expand_annotation_tokens(
    ann: &MapAnnotation,
    anchor_node: Option<&Node>,
    step: Option<&SimulationStep>,
    units: crate::model::network::FlowUnits,
) -> String {
    let mut text = ann.text.clone();
    if let Some(n) = anchor_node {
        text = text.replace("{id}", &n.id);
        text = text.replace("{elev}", &format!("{:.2} {}", n.actual_elevation(), units.head_unit()));
        if let Some(nr) = step.and_then(|s| s.nodes.get(&n.id)) {
            text = text.replace("{pressure}", &format!("{:.2} {}", nr.pressure, units.pressure_unit()));
            text = text.replace("{head}", &format!("{:.2} {}", nr.head, units.head_unit()));
            text = text.replace("{demand}", &format!("{:.2} {}", nr.demand, units.flow_unit()));
        }
    }
    text
}

fn find_annotation_at(
    cam: &Camera2DFast,
    nodes: &[Node],
    node_map: &HashMap<&str, usize>,
    annotations: &[MapAnnotation],
    pointer: Pos2,
) -> Option<usize> {
    for (i, ann) in annotations.iter().enumerate().rev() {
        let (anchor, _) = resolve_annotation_anchor(cam, nodes, node_map, ann);
        let center = anchor + vec2(ann.offset_x, ann.offset_y);
        let approx_w = (ann.text.lines().map(|l| l.len()).max().unwrap_or(6) as f32 * ann.font_size * 0.56_f32 + 16.0_f32).max(40.0_f32);
        let approx_h = (ann.text.lines().count().max(1) as f32 * (ann.font_size + 3.0_f32) + 12.0_f32).max(22.0_f32);
        let hit_rect = Rect::from_center_size(center, vec2(approx_w, approx_h));
        if hit_rect.contains(pointer) {
            return Some(i);
        }
    }
    None
}

fn collect_elements_in_polygon(
    model: &NetworkModel,
    node_map: &HashMap<&str, usize>,
    include_customers: bool,
    poly: &[(f64, f64)],
    out: &mut GroupSelection,
) {
    if poly.len() < 3 {
        return;
    }
    for (i, n) in model.nodes.iter().enumerate() {
        if point_in_polygon(n.x, n.y, poly) {
            out.add_node(i);
        }
    }
    for (i, l) in model.links.iter().enumerate() {
        let (Some(&ai), Some(&bi)) = (node_map.get(l.from.as_str()), node_map.get(l.to.as_str())) else { continue };
        let mut pts = Vec::with_capacity(l.vertices.len() + 2);
        pts.push((model.nodes[ai].x, model.nodes[ai].y));
        pts.extend_from_slice(&l.vertices);
        pts.push((model.nodes[bi].x, model.nodes[bi].y));

        let hit = pts.iter().any(|&(x, y)| point_in_polygon(x, y, poly))
            || pts.windows(2).any(|w| {
                let mx = (w[0].0 + w[1].0) * 0.5_f64;
                let my = (w[0].1 + w[1].1) * 0.5_f64;
                point_in_polygon(mx, my, poly) || segment_intersects_polygon(w[0], w[1], poly)
            });
        if hit {
            out.add_link(i);
        }
    }
    if include_customers {
        for (i, c) in model.customers.iter().enumerate() {
            if point_in_polygon(c.x, c.y, poly) {
                out.add_customer(i);
            }
        }
    }
}

fn point_in_polygon(x: f64, y: f64, poly: &[(f64, f64)]) -> bool {
    let mut inside = false;
    let n = poly.len();
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = poly[i];
        let (xj, yj) = poly[j];
        let intersect = ((yi > y) != (yj > y))
            && (x < (xj - xi) * (y - yi) / ((yj - yi) + 1e-18_f64) + xi);
        if intersect {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn segment_intersects_polygon(a: (f64, f64), b: (f64, f64), poly: &[(f64, f64)]) -> bool {
    let n = poly.len();
    for i in 0..n {
        let c = poly[i];
        let d = poly[(i + 1) % n];
        if segs_intersect_f64(a, b, c, d) {
            return true;
        }
    }
    false
}

fn segs_intersect_f64(a: (f64, f64), b: (f64, f64), c: (f64, f64), d: (f64, f64)) -> bool {
    let cross = |p: (f64, f64), q: (f64, f64), r: (f64, f64)| -> f64 {
        (q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0)
    };
    let d1 = cross(a, b, c);
    let d2 = cross(a, b, d);
    let d3 = cross(c, d, a);
    let d4 = cross(c, d, b);
    ((d1 > 0.0_f64 && d2 < 0.0_f64) || (d1 < 0.0_f64 && d2 > 0.0_f64))
        && ((d3 > 0.0_f64 && d4 < 0.0_f64) || (d3 < 0.0_f64 && d4 > 0.0_f64))
}


#[allow(clippy::too_many_arguments)]
fn draw_world_textured_quad(
    painter: &egui::Painter,
    rect: Rect,
    cam: &Camera2D,
    tex_id: egui::TextureId,
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
    opacity: f32,
) {
    let p_tl = cam.world_to_screen(rect, min_x, max_y);
    let p_tr = cam.world_to_screen(rect, max_x, max_y);
    let p_br = cam.world_to_screen(rect, max_x, min_y);
    let p_bl = cam.world_to_screen(rect, min_x, min_y);

    let bx0 = p_tl.x.min(p_tr.x).min(p_br.x).min(p_bl.x);
    let bx1 = p_tl.x.max(p_tr.x).max(p_br.x).max(p_bl.x);
    let by0 = p_tl.y.min(p_tr.y).min(p_br.y).min(p_bl.y);
    let by1 = p_tl.y.max(p_tr.y).max(p_br.y).max(p_bl.y);
    let bbox = Rect::from_min_max(pos2(bx0, by0), pos2(bx1, by1));
    if !bbox.intersects(rect) { return; }

    let alpha = (opacity.clamp(0.0_f32, 1.0_f32) * 255.0_f32).round() as u8;
    let tint = Color32::from_rgba_unmultiplied(255, 255, 255, alpha);
    if cam.rotation_rad.abs() < 1e-6_f64 {
        let uv = Rect::from_min_max(pos2(0.0_f32, 0.0_f32), pos2(1.0_f32, 1.0_f32));
        painter.image(tex_id, bbox.expand(0.4_f32), uv, tint);
        return;
    }
    let mut mesh = egui::epaint::Mesh::with_texture(tex_id);
    mesh.vertices.push(egui::epaint::Vertex { pos: p_tl, uv: pos2(0.0, 0.0), color: tint });
    mesh.vertices.push(egui::epaint::Vertex { pos: p_tr, uv: pos2(1.0, 0.0), color: tint });
    mesh.vertices.push(egui::epaint::Vertex { pos: p_br, uv: pos2(1.0, 1.0), color: tint });
    mesh.vertices.push(egui::epaint::Vertex { pos: p_bl, uv: pos2(0.0, 1.0), color: tint });
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(Shape::mesh(mesh));
}
