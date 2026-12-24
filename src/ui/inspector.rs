use egui::{
    pos2, vec2, Align2, Color32, FontId, Frame, Margin, Rect, RichText, Rounding, ScrollArea,
    Sense, Stroke, Ui,
};

use crate::io::backdrop::BackdropLayer;
use crate::io::basemap::BasemapProvider;
use crate::io::dem::{DemColormap, DemLayer};
use crate::model::network::{
    valve_type_label,
    AlarmRuleSummary, CustomAttrType, FlowUnits, LinkKind, NetworkModel, NodeKind,
    ProjectDocument, QualityType, SimulationResults,
};
use crate::model::projection::MapProjection;
use crate::ui::canvas::{
    recompute_connected_pipe_lengths, CanvasDisplayOptions, GroupSelection, LabelColorMode,
    LabelRotationMode, LabelSizeMode, LinkLabelMetric, LinkSymbology, ModelAttrBounds,
    NodeLabelMetric, NodeSymbology, Selection,
};
use crate::ui::chart::{draw_dual_time_series_chart, draw_time_series_chart, SeriesPoint};
use crate::ui::theme::{fmt_num_sep, ramp_color, Palette};


#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeChartMetric {
    Pressure,
    Head,
    Demand,
    Quality,
}

impl NodeChartMetric {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pressure => "Pressure",
            Self::Head => "Total Head",
            Self::Demand => "Actual Demand",
            Self::Quality => "Water Quality",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkChartMetric {
    Flow,
    Velocity,
    Headloss,
    ValvePressureBeforeAfter,
}

impl LinkChartMetric {
    pub fn label(self) -> &'static str {
        match self {
            Self::Flow => "Flow |Q|",
            Self::Velocity => "Velocity",
            Self::Headloss => "Unit Headloss",
            Self::ValvePressureBeforeAfter => "Pressure Before & After",
        }
    }
}

#[derive(Clone, Debug)]
pub enum FullscreenChartTarget {
    Node {
        node_id: String,
        kind_label: String,
        metric: NodeChartMetric,
    },
    Link {
        link_id: String,
        from_id: String,
        to_id: String,
        is_valve: bool,
        valve_type: String,
        metric: LinkChartMetric,
    },
    SystemDemand {
        points: Vec<SeriesPoint>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideTab {
    Asset,
    Map,
    Scenarios,
}


#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupEditTarget {
    Nodes,
    Links,
    Customers,
    CustomAttrs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MathOp {
    Set,
    Add,
    Sub,
    Mul,
    Div,
}

impl MathOp {
    pub fn all() -> &'static [MathOp] {
        &[Self::Set, Self::Add, Self::Sub, Self::Mul, Self::Div]
    }
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Set => "=",
            Self::Add => "+",
            Self::Sub => "-",
            Self::Mul => "×",
            Self::Div => "÷",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Set => "= Set (Ganti)",
            Self::Add => "+ Tambah",
            Self::Sub => "- Kurang",
            Self::Mul => "× Kali",
            Self::Div => "÷ Bagi",
        }
    }
    pub fn apply(self, cur: f64, operand: f64) -> Option<f64> {
        let out = match self {
            Self::Set => operand,
            Self::Add => cur + operand,
            Self::Sub => cur - operand,
            Self::Mul => cur * operand,
            Self::Div => {
                if operand.abs() < 1e-12_f64 {
                    return None;
                }
                cur / operand
            }
        };
        if out.is_finite() { Some(out) } else { None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeBatchField {
    Elevation,
    RelativeElevation,
    BaseDemand,
    EmitterCoeff,
    InitQuality,
    TankInitLevel,
    TankMinLevel,
    TankMaxLevel,
    TankDiameter,
}

impl NodeBatchField {
    pub fn all() -> &'static [NodeBatchField] {
        &[
            Self::Elevation,
            Self::RelativeElevation,
            Self::BaseDemand,
            Self::EmitterCoeff,
            Self::InitQuality,
            Self::TankInitLevel,
            Self::TankMinLevel,
            Self::TankMaxLevel,
            Self::TankDiameter,
        ]
    }
    pub fn unit_str(self, units: FlowUnits, qtype: QualityType) -> String {
        match self {
            Self::Elevation
            | Self::RelativeElevation
            | Self::TankInitLevel
            | Self::TankMinLevel
            | Self::TankMaxLevel
            | Self::TankDiameter => units.head_unit().to_string(),
            Self::BaseDemand => units.flow_unit().to_string(),
            Self::EmitterCoeff => units.emitter_unit(),
            Self::InitQuality => {
                let u = qtype.unit();
                if u == "-" { "mg/L".into() } else { u.into() }
            }
        }
    }

    pub fn label_with_unit(self, units: FlowUnits, qtype: QualityType) -> String {
        format!("{} ({})", self.label(), self.unit_str(units, qtype))
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Elevation => "Ground Elevation",
            Self::RelativeElevation => "Relative Elevation (Z Offset)",
            Self::BaseDemand => "Base Demand (Junction)",
            Self::EmitterCoeff => "Emitter / Leakage Coeff",
            Self::InitQuality => "Initial Quality",
            Self::TankInitLevel => "Tank Init Level",
            Self::TankMinLevel => "Tank Min Level",
            Self::TankMaxLevel => "Tank Max Level",
            Self::TankDiameter => "Tank Diameter",
        }
    }
    pub fn read(self, n: &crate::model::network::Node) -> Option<f64> {
        match self {
            Self::Elevation => Some(n.elevation),
            Self::RelativeElevation => Some(n.relative_elevation),
            Self::BaseDemand => (n.kind == NodeKind::Junction).then_some(n.base_demand),
            Self::EmitterCoeff => (n.kind == NodeKind::Junction).then_some(n.emitter_coeff),
            Self::InitQuality => Some(n.init_quality),
            Self::TankInitLevel => (n.kind == NodeKind::Tank).then_some(n.init_level),
            Self::TankMinLevel => (n.kind == NodeKind::Tank).then_some(n.min_level),
            Self::TankMaxLevel => (n.kind == NodeKind::Tank).then_some(n.max_level),
            Self::TankDiameter => (n.kind == NodeKind::Tank).then_some(n.tank_diameter),
        }
    }
    pub fn write(self, n: &mut crate::model::network::Node, val: f64) -> bool {
        match self {
            Self::Elevation => { n.elevation = val; true }
            Self::RelativeElevation => { n.relative_elevation = val; true }
            Self::BaseDemand if n.kind == NodeKind::Junction => { n.base_demand = val; true }
            Self::EmitterCoeff if n.kind == NodeKind::Junction => { n.emitter_coeff = val.max(0.0_f64); true }
            Self::InitQuality => { n.init_quality = val.max(0.0_f64); true }
            Self::TankInitLevel if n.kind == NodeKind::Tank => { n.init_level = val.max(0.0_f64); true }
            Self::TankMinLevel if n.kind == NodeKind::Tank => { n.min_level = val.max(0.0_f64); true }
            Self::TankMaxLevel if n.kind == NodeKind::Tank => { n.max_level = val.max(0.0_f64); true }
            Self::TankDiameter if n.kind == NodeKind::Tank => { n.tank_diameter = val.max(0.5_f64); true }
            _ => false,
        }
    }
    pub fn clamp_preview(self, v: f64) -> f64 {
        match self {
            Self::Elevation | Self::RelativeElevation | Self::BaseDemand => v,
            Self::TankDiameter => v.max(0.5_f64),
            _ => v.max(0.0_f64),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkBatchField {
    Diameter,
    Roughness,
    Length,
    MinorLoss,
    ValveSetting,
}

impl LinkBatchField {
    pub fn all() -> &'static [LinkBatchField] {
        &[
            Self::Diameter,
            Self::Roughness,
            Self::Length,
            Self::MinorLoss,
            Self::ValveSetting,
        ]
    }
    pub fn unit_str(self, units: FlowUnits, headloss: &str) -> &'static str {
        match self {
            Self::Diameter => units.diameter_unit(),
            Self::Roughness => units.roughness_unit(headloss),
            Self::Length => units.length_unit(),
            Self::MinorLoss => "K",
            Self::ValveSetting => units.pressure_unit(),
        }
    }

    pub fn label_with_unit(self, units: FlowUnits, headloss: &str) -> String {
        format!("{} ({})", self.label(), self.unit_str(units, headloss))
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Diameter => "Diameter (Pipe / Valve)",
            Self::Roughness => "Roughness C (Pipe)",
            Self::Length => "Length (Pipe)",
            Self::MinorLoss => "Minor Loss (Pipe / Valve)",
            Self::ValveSetting => "Valve Setting",
        }
    }
    pub fn read(self, l: &crate::model::network::Link) -> Option<f64> {
        match self {
            Self::Diameter => (l.kind == LinkKind::Pipe || l.kind == LinkKind::Valve).then_some(l.diameter),
            Self::Roughness => (l.kind == LinkKind::Pipe).then_some(l.roughness),
            Self::Length => (l.kind == LinkKind::Pipe).then_some(l.length),
            Self::MinorLoss => (l.kind == LinkKind::Pipe || l.kind == LinkKind::Valve).then_some(l.minor_loss),
            Self::ValveSetting => (l.kind == LinkKind::Valve).then_some(l.valve_setting),
        }
    }
    pub fn write(self, l: &mut crate::model::network::Link, val: f64) -> bool {
        match self {
            Self::Diameter if l.kind == LinkKind::Pipe || l.kind == LinkKind::Valve => { l.diameter = val.max(1.0_f64); true }
            Self::Roughness if l.kind == LinkKind::Pipe => { l.roughness = val.max(0.001_f64); true }
            Self::Length if l.kind == LinkKind::Pipe => { l.length = val.max(0.1_f64); true }
            Self::MinorLoss if l.kind == LinkKind::Pipe || l.kind == LinkKind::Valve => { l.minor_loss = val.max(0.0_f64); true }
            Self::ValveSetting if l.kind == LinkKind::Valve => { l.valve_setting = val; true }
            _ => false,
        }
    }
    pub fn clamp_preview(self, v: f64) -> f64 {
        match self {
            Self::Diameter => v.max(1.0_f64),
            Self::Roughness => v.max(0.001_f64),
            Self::Length => v.max(0.1_f64),
            Self::MinorLoss => v.max(0.0_f64),
            Self::ValveSetting => v,
        }
    }
}

pub struct GroupEditState {
    pub target: GroupEditTarget,
    pub node_field: NodeBatchField,
    pub node_op: MathOp,
    pub node_val: f64,
    pub node_pattern: String,
    pub link_field: LinkBatchField,
    pub link_op: MathOp,
    pub link_val: f64,
    pub link_status: String,
    pub valve_type: String,
    pub pump_curve_id: String,
    pub customer_op: MathOp,
    pub customer_val: f64,
    pub custom_attr_key: String,
    pub custom_attr_val: String,
}

impl Default for GroupEditState {
    fn default() -> Self {
        Self {
            target: GroupEditTarget::Nodes,
            node_field: NodeBatchField::Elevation,
            node_op: MathOp::Add,
            node_val: 1.0_f64,
            node_pattern: String::new(),
            link_field: LinkBatchField::Diameter,
            link_op: MathOp::Set,
            link_val: 150.0_f64,
            link_status: "Open".into(),
            valve_type: "PRV".into(),
            pump_curve_id: String::new(),
            customer_op: MathOp::Mul,
            customer_val: 1.1_f64,
            custom_attr_key: String::new(),
            custom_attr_val: String::new(),
        }
    }
}

#[derive(Default)]
pub struct InspectorAction {
    pub status_msg: Option<String>,
    pub delete_group: bool,
    pub model_mutated: bool,
    pub delete_selection: bool,
    pub disconnect_customer: bool,
    pub run_allocation: bool,
    pub focus_world: Option<(f64, f64)>,
    pub fit_bounds: Option<(f64, f64, f64, f64)>,
    pub scrub_step: Option<usize>,
    pub switch_scenario: Option<usize>,
    pub create_scenario: Option<(String, String)>,
    pub delete_scenario: Option<usize>,
    pub promote_scenario: Option<usize>,
    pub open_custom_attrs: bool,
    pub add_backdrop: bool,
    pub load_dem: bool,
    pub remove_dem: bool,
    pub rebuild_dem_texture: bool,
    pub request_fetch_elev_dem: bool,
    pub revert_elev_manual: bool,
    pub request_fetch_dist_map: bool,
    pub revert_dist_manual: bool,
    pub refresh_basemap_tiles: bool,
    pub open_review_alarm: Option<usize>,
    pub open_edit_pattern: Option<String>,
    pub open_edit_curve: Option<String>,
    pub open_fullscreen_chart: Option<FullscreenChartTarget>,
}

#[allow(clippy::too_many_arguments)]
pub fn draw_side_panel(
    ui: &mut Ui,
    palette: &Palette,
    tab: &mut SideTab,
    doc: &mut ProjectDocument,
    results: Option<&SimulationResults>,
    alarm_summaries: &[AlarmRuleSummary],
    current_step: usize,
    selection: &mut Selection,
    group: &mut GroupSelection,
    group_edit: &mut GroupEditState,
    display: &mut CanvasDisplayOptions,
    dem: &mut Option<DemLayer>,
    can_revert_elev: bool,
    can_revert_dist: bool,
    backdrops: &mut Vec<BackdropLayer>,
    zones: &mut [crate::model::analysis::HydraulicZone],
    cached_tiles: usize,
    new_scenario_name: &mut String,
    new_scenario_desc: &mut String,
) -> InspectorAction {
    let mut action = InspectorAction::default();

    Frame::none()
        .fill(palette.surface_bg)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .rounding(Rounding::same(8.0_f32))
        .inner_margin(Margin::same(3.0_f32))
        .show(ui, |ui| {
            ui.columns(3, |cols| {
                tab_pill(&mut cols[0], palette, crate::ui::i18n::tr("Aset", "Asset"), *tab == SideTab::Asset, || *tab = SideTab::Asset);
                tab_pill(&mut cols[1], palette, crate::ui::i18n::tr("Peta", "Map"), *tab == SideTab::Map, || *tab = SideTab::Map);
                tab_pill(
                    &mut cols[2],
                    palette,
                    &format!("{} ({})", crate::ui::i18n::tr("Skenario", "Scenarios"), doc.scenarios.len()),
                    *tab == SideTab::Scenarios,
                    || *tab = SideTab::Scenarios,
                );
            });
        });

    ui.add_space(10.0_f32);

    ScrollArea::vertical()
        .id_salt("right_panel_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| match *tab {
            SideTab::Asset => {
                let model = doc.active_model_mut();
                group.sanitize(model.nodes.len(), model.links.len(), model.customers.len());
                if !group.is_empty() {
                    draw_group_edit_inspector(ui, palette, model, dem.as_ref(), selection, group, group_edit, &mut action);
                } else {
                    match *selection {
                        Selection::None => draw_asset_overview(ui, palette, model, results, current_step, alarm_summaries, &mut action),
                        Selection::Node(idx) if idx < model.nodes.len() => {
                            draw_node_inspector(ui, palette, model, idx, dem.as_ref(), false, results, current_step, &mut action)
                        }
                        Selection::Link(idx) if idx < model.links.len() => {
                            draw_link_inspector(ui, palette, model, idx, results, current_step, selection, &mut action)
                        }
                        Selection::Customer(idx) if idx < model.customers.len() => {
                            draw_customer_inspector(ui, palette, model, idx, dem.as_ref(), results, current_step, &mut action)
                        }
                        Selection::Annotation(idx) if idx < model.annotations.len() => {
                            draw_annotation_inspector(ui, palette, model, idx, &mut action)
                        }
                        Selection::Zone(zidx) if zidx < zones.len() => {
                            draw_zone_inspector(ui, palette, model, results, current_step, &mut zones[zidx], selection, group);
                        }
                        _ => *selection = Selection::None,
                    }
                }
            }
            SideTab::Map => {
                let model = doc.active_model_mut();
                draw_map_tab(ui, palette, model, results, display, dem, can_revert_elev, can_revert_dist, backdrops, zones, selection, tab, cached_tiles, &mut action);
            }
            SideTab::Scenarios => {
                draw_scenarios_tab(ui, palette, doc, new_scenario_name, new_scenario_desc, &mut action);
            }
        });

    action
}

fn tab_pill(ui: &mut Ui, palette: &Palette, label: &str, active: bool, on_click: impl FnOnce()) {
    let btn = egui::Button::new(
        RichText::new(label)
            .size(11.5_f32)
            .strong()
            .color(if active { palette.accent_text } else { palette.text_secondary }),
    )
    .fill(if active { palette.panel_bg } else { Color32::TRANSPARENT })
    .stroke(if active { Stroke::new(1.0_f32, palette.border) } else { Stroke::NONE })
    .rounding(Rounding::same(6.0_f32))
    .min_size(vec2(ui.available_width(), 26.0_f32));
    if ui.add(btn).clicked() {
        on_click();
    }
}

fn section_card(ui: &mut Ui, palette: &Palette, add_contents: impl FnOnce(&mut Ui)) {
    Frame::none()
        .fill(palette.surface_bg)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .rounding(Rounding::same(9.0_f32))
        .inner_margin(Margin::same(10.0_f32))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui);
        });
}

fn kpi_tile(ui: &mut Ui, palette: &Palette, label: &str, value: String, color: Color32) {
    Frame::none()
        .fill(palette.panel_bg)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .rounding(Rounding::same(8.0_f32))
        .inner_margin(Margin::symmetric(9.0_f32, 7.0_f32))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(label).size(10.0_f32).color(palette.text_secondary));
            ui.label(RichText::new(value).size(15.0_f32).strong().monospace().color(color));
        });
}

fn kpi_tile_sub(ui: &mut Ui, palette: &Palette, label: &str, value: String, sub: String, color: Color32) {
    Frame::none()
        .fill(palette.panel_bg)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .rounding(Rounding::same(8.0_f32))
        .inner_margin(Margin::symmetric(9.0_f32, 6.0_f32))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(label).size(10.0_f32).color(palette.text_secondary));
            ui.label(RichText::new(value).size(14.5_f32).strong().monospace().color(color));
            ui.label(RichText::new(sub).size(9.0_f32).monospace().color(palette.text_muted));
        });
}

fn badge(ui: &mut Ui, text: &str, bg: Color32, fg: Color32) {
    Frame::none()
        .fill(bg)
        .rounding(Rounding::same(6.0_f32))
        .inner_margin(Margin::symmetric(8.0_f32, 3.0_f32))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(10.5_f32).strong().color(fg));
        });
}

#[allow(clippy::too_many_arguments)]
fn draw_map_tab(
    ui: &mut Ui,
    palette: &Palette,
    model: &mut NetworkModel,
    results: Option<&SimulationResults>,
    display: &mut CanvasDisplayOptions,
    dem: &mut Option<DemLayer>,
    can_revert_elev: bool,
    can_revert_dist: bool,
    backdrops: &mut Vec<BackdropLayer>,
    zones: &mut [crate::model::analysis::HydraulicZone],
    selection: &mut Selection,
    tab: &mut SideTab,
    cached_tiles: usize,
    action: &mut InspectorAction,
) {
    let units = results.map(|r| r.units).unwrap_or(model.options.units);

    // 3. NETWORK SYMBOLOGY
    section_card(ui, palette, |ui| {
        ui.label(
            RichText::new(crate::ui::i18n::tr("Simbologi Jaringan", "Network Symbology"))
                .size(crate::ui::theme::TEXT_SECTION)
                .strong()
                .color(palette.text_primary),
        );
        ui.add_space(4.0_f32);
        ui.horizontal_wrapped(|ui| {
            if ui.small_button("Pressure + Velocity + Values").clicked() {
                display.node_symbology = NodeSymbology::Pressure;
                display.link_symbology = LinkSymbology::Velocity;
                display.node_labels.enabled = true;
                display.node_labels.show_value = true;
                display.link_labels.enabled = true;
                display.link_labels.show_value = true;
            }
            if ui.small_button("Reset").clicked() {
                display.node_symbology = NodeSymbology::None;
                display.link_symbology = LinkSymbology::None;
                display.node_labels.show_value = false;
                display.link_labels.enabled = false;
            }
        });
        ui.add_space(6.0_f32);

        let prev_ns = display.node_symbology;
        let ab = if display.node_symbology != NodeSymbology::None || display.link_symbology != LinkSymbology::None {
            Some(ModelAttrBounds::compute(model))
        } else {
            None
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new("Nodes").size(11.5_f32).color(palette.text_secondary));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                egui::ComboBox::from_id_salt("map_node_sym")
                    .width(172.0_f32)
                    .selected_text(display.node_symbology.label())
                    .show_ui(ui, |ui| {
                        for &opt in NodeSymbology::all() {
                            ui.selectable_value(&mut display.node_symbology, opt, opt.label());
                        }
                    });
            });
        });
        let _ = prev_ns;
        if display.node_symbology != NodeSymbology::None {
            let ab = ab.unwrap_or_else(|| ModelAttrBounds::compute(model));
            let (auto_lo, auto_hi, u_str): (f64, f64, String) = match (display.node_symbology, results) {
                (NodeSymbology::Pressure, Some(r)) => (r.min_pressure, r.max_pressure, units.pressure_unit().to_string()),
                (NodeSymbology::Head, Some(r)) => (r.min_head, r.max_head, units.head_unit().to_string()),
                (NodeSymbology::Demand, Some(r)) => (r.min_demand, r.max_demand, units.flow_unit().to_string()),
                (NodeSymbology::BaseDemand, _) => (ab.min_base_dem, ab.max_base_dem, units.flow_unit().to_string()),
                (NodeSymbology::Quality, Some(r)) => (r.min_quality, r.max_quality, r.quality_type.unit().to_string()),
                (NodeSymbology::InitQuality, _) => (ab.min_init_q, ab.max_init_q, model.options.quality_type.unit().to_string()),
                (NodeSymbology::Elevation, _) => (ab.min_elev, ab.max_elev, units.head_unit().to_string()),
                (NodeSymbology::Emitter, _) => (ab.min_emitter, ab.max_emitter, units.emitter_unit()),
                _ => (0.0, 50.0, units.head_unit().to_string()),
            };
            ui.horizontal(|ui| {
                if ui.checkbox(&mut display.node_range_auto, "Auto").changed() && !display.node_range_auto {
                    display.node_range_min = auto_lo;
                    display.node_range_max = auto_hi;
                }
                if !display.node_range_auto {
                    ui.add(egui::DragValue::new(&mut display.node_range_min).speed(0.5).prefix("Min: "));
                    ui.add(egui::DragValue::new(&mut display.node_range_max).speed(0.5).prefix("Max: "));
                }
            });
            let (lo, hi) = if display.node_range_auto {
                (auto_lo, auto_hi)
            } else {
                (display.node_range_min, display.node_range_max)
            };
            draw_gradient_bar(ui, palette, lo, hi, &u_str);
        }

        ui.add_space(4.0_f32);

        let prev_ls = display.link_symbology;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Links").size(11.5_f32).color(palette.text_secondary));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                egui::ComboBox::from_id_salt("map_link_sym")
                    .width(172.0_f32)
                    .selected_text(display.link_symbology.label())
                    .show_ui(ui, |ui| {
                        for &opt in LinkSymbology::all() {
                            ui.selectable_value(&mut display.link_symbology, opt, opt.label());
                        }
                    });
            });
        });
        let _ = prev_ls;
        if display.link_symbology != LinkSymbology::None {
            let ab = ab.unwrap_or_else(|| ModelAttrBounds::compute(model));
            let (auto_lo, auto_hi, u_str) = match (display.link_symbology, results) {
                (LinkSymbology::Velocity, Some(r)) => (r.min_velocity, r.max_velocity, units.velocity_unit()),
                (LinkSymbology::Flow, Some(r)) => (r.min_flow, r.max_flow, units.flow_unit()),
                (LinkSymbology::Headloss, Some(r)) => (r.min_headloss, r.max_headloss, units.headloss_unit()),
                (LinkSymbology::Diameter, _) => (ab.min_diam, ab.max_diam, units.diameter_unit()),
                (LinkSymbology::Length, _) => (ab.min_len, ab.max_len, units.length_unit()),
                (LinkSymbology::Roughness, _) => (ab.min_rough, ab.max_rough, units.roughness_unit(&model.options.headloss)),
                (LinkSymbology::MinorLoss, _) => (ab.min_minor, ab.max_minor, "K"),
                _ => (50.0, 300.0, units.diameter_unit()),
            };
            ui.horizontal(|ui| {
                if ui.checkbox(&mut display.link_range_auto, "Auto").changed() && !display.link_range_auto {
                    display.link_range_min = auto_lo;
                    display.link_range_max = auto_hi;
                }
                if !display.link_range_auto {
                    ui.add(egui::DragValue::new(&mut display.link_range_min).speed(0.2).prefix("Min: "));
                    ui.add(egui::DragValue::new(&mut display.link_range_max).speed(0.2).prefix("Max: "));
                }
            });
            let (lo, hi) = if display.link_range_auto {
                (auto_lo, auto_hi)
            } else {
                (display.link_range_min, display.link_range_max)
            };
            draw_gradient_bar(ui, palette, lo, hi, u_str);
        }

        ui.add_space(6.0_f32);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Size Mode").size(10.5_f32).strong().color(palette.text_secondary));
            ui.selectable_value(&mut display.size_mode, LabelSizeMode::Relative, "Relative")
                .on_hover_text("Ukuran tetap di layar (berlaku untuk Node, Pipe, Arrow, & Labels 2D/3D)");
            ui.selectable_value(&mut display.size_mode, LabelSizeMode::Absolute, "Absolute")
                .on_hover_text("Ukuran proporsional terhadap zoom/jarak dunia (berlaku untuk Node, Pipe, Arrow, & Labels 2D/3D)");
        });
        ui.add_space(3.0_f32);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Node Size").size(10.5_f32).color(palette.text_secondary));
            ui.add(egui::Slider::new(&mut display.node_size_scale, 0.2_f32..=2.0_f32).show_value(false));
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Pipe Width").size(10.5_f32).color(palette.text_secondary));
            ui.add(egui::Slider::new(&mut display.pipe_width_scale, 0.6_f32..=2.4_f32).show_value(false));
        });
    });

    ui.add_space(8.0_f32);

    // 4. FULLY CUSTOMIZABLE SYMBOLOGY VALUE LABELS (NODE & PIPE)
    section_card(ui, palette, |ui| {
        ui.label(
            RichText::new(crate::ui::i18n::tr("Label Nilai (Kustom)", "Value Labels (Customizable)"))
                .size(crate::ui::theme::TEXT_SECTION)
                .strong()
                .color(palette.text_primary),
        );
        ui.add_space(4.0_f32);

        let q_unit_lbl = results.map(|x| x.quality_type.unit()).unwrap_or("");
        let nl = &mut display.node_labels;
        ui.horizontal(|ui| {
            ui.checkbox(&mut nl.enabled, RichText::new("Node Labels").strong());
            ui.checkbox(&mut nl.show_id, "ID");
            ui.checkbox(&mut nl.show_value, "Value");
        });
        if nl.enabled {
            let nl_pill_id = egui::Id::new("cust_node_lbl_open");
            let mut nl_open = ui.ctx().data_mut(|d| *d.get_temp_mut_or(nl_pill_id, false));
            let pill_btn = egui::Button::new(
                RichText::new(if nl_open { "v  Customize Node Labels" } else { ">  Customize Node Labels" })
                    .size(11.0_f32).strong().color(palette.accent_text),
            )
            .fill(palette.accent_soft)
            .stroke(Stroke::new(1.0_f32, palette.accent))
            .rounding(Rounding::same(12.0_f32));
            if ui.add(pill_btn).clicked() {
                nl_open = !nl_open;
                ui.ctx().data_mut(|d| d.insert_temp(nl_pill_id, nl_open));
            }
            if nl_open {
                ui.add_space(4.0_f32);
                egui::Grid::new("nl_cfg_grid").num_columns(2).spacing(vec2(8.0_f32, 4.0_f32)).show(ui, |ui| {
                    ui.label(RichText::new("Metric 1").size(11.0_f32));
                    let prev_m1 = nl.metric;
                    egui::ComboBox::from_id_salt("nl_metric_cb").width(136.0_f32).selected_text(nl.metric.label()).show_ui(ui, |ui| {
                        for &m in NodeLabelMetric::primary_options() { ui.selectable_value(&mut nl.metric, m, m.label()); }
                    });
                    if nl.metric != prev_m1 {
                        nl.suffix_1 = nl.metric.default_suffix(display.node_symbology, units, q_unit_lbl);
                        nl.suffix_1_custom = false;
                    }
                    ui.end_row();
                    if !nl.suffix_1_custom { nl.suffix_1 = nl.metric.default_suffix(display.node_symbology, units, q_unit_lbl); }
                    ui.label(RichText::new("M1 Pre / Suf").size(10.5_f32).color(palette.text_secondary));
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut nl.prefix_1).hint_text("Pre").desired_width(50.0_f32));
                        if ui.add(egui::TextEdit::singleline(&mut nl.suffix_1).hint_text("Suf").desired_width(58.0_f32)).changed() { nl.suffix_1_custom = true; }
                    });
                    ui.end_row();

                    ui.label(RichText::new("Metric 2").size(11.0_f32));
                    let prev_m2 = nl.second_metric;
                    egui::ComboBox::from_id_salt("nl_metric2_cb").width(136.0_f32).selected_text(nl.second_metric.label()).show_ui(ui, |ui| {
                        for &m in NodeLabelMetric::secondary_options() { ui.selectable_value(&mut nl.second_metric, m, m.label()); }
                    });
                    if nl.second_metric != prev_m2 {
                        nl.suffix_2 = nl.second_metric.default_suffix(display.node_symbology, units, q_unit_lbl);
                        nl.suffix_2_custom = false;
                    }
                    ui.end_row();
                    if nl.second_metric != NodeLabelMetric::None {
                        if !nl.suffix_2_custom { nl.suffix_2 = nl.second_metric.default_suffix(display.node_symbology, units, q_unit_lbl); }
                        ui.label(RichText::new("M2 Pre / Suf").size(10.5_f32).color(palette.text_secondary));
                        ui.horizontal(|ui| {
                            ui.add(egui::TextEdit::singleline(&mut nl.prefix_2).hint_text("Pre").desired_width(50.0_f32));
                            if ui.add(egui::TextEdit::singleline(&mut nl.suffix_2).hint_text("Suf").desired_width(58.0_f32)).changed() { nl.suffix_2_custom = true; }
                        });
                        ui.end_row();
                    }
                    ui.label(RichText::new("Decimals").size(11.0_f32));
                    ui.add(egui::DragValue::new(&mut nl.decimals).range(0..=4).prefix("Dec: "));
                    ui.end_row();

                    ui.label(RichText::new("Rotation").size(11.0_f32));
                    egui::ComboBox::from_id_salt("nl_rot_mode_cb")
                        .width(136.0_f32)
                        .selected_text(nl.rotation_mode.label())
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut nl.rotation_mode, LabelRotationMode::Auto, LabelRotationMode::Auto.label());
                            ui.selectable_value(&mut nl.rotation_mode, LabelRotationMode::Perpendicular, LabelRotationMode::Perpendicular.label());
                        });
                    ui.end_row();
                    ui.label(RichText::new("Font Size").size(11.0_f32));
                    let nl_range = match display.size_mode {
                        LabelSizeMode::Relative => 4.0_f32..=28.0_f32,
                        LabelSizeMode::Absolute => 4.0_f32..=120.0_f32,
                    };
                    ui.add(egui::Slider::new(&mut nl.font_size, nl_range).suffix(" px"));
                    ui.end_row();
                    ui.label(RichText::new("Offset (X, Y)").size(11.0_f32));
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut nl.offset_x).speed(0.5).prefix("X: "));
                        ui.add(egui::DragValue::new(&mut nl.offset_y).speed(0.5).prefix("Y: "));
                    });
                    ui.end_row();
                    ui.label(RichText::new("Text Color").size(11.0_f32));
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt("nl_col_cb").width(105.0_f32).selected_text(nl.color_mode.label()).show_ui(ui, |ui| {
                            for cm in [LabelColorMode::AutoTheme, LabelColorMode::MatchSymbology, LabelColorMode::Custom] { ui.selectable_value(&mut nl.color_mode, cm, cm.label()); }
                        });
                        if nl.color_mode == LabelColorMode::Custom { egui::color_picker::color_edit_button_srgba(ui, &mut nl.custom_color, egui::color_picker::Alpha::Opaque); }
                    });
                    ui.end_row();
                    ui.label(RichText::new("Background Pill").size(11.0_f32));
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut nl.show_bg, "On");
                        if nl.show_bg {
                            ui.checkbox(&mut nl.use_custom_bg, "Tint");
                            if nl.use_custom_bg { egui::color_picker::color_edit_button_srgba(ui, &mut nl.custom_bg, egui::color_picker::Alpha::Opaque); }
                        }
                    });
                    ui.end_row();
                    if nl.show_bg {
                        ui.label(RichText::new("Pill Opacity").size(11.0_f32));
                        ui.add(egui::Slider::new(&mut nl.bg_opacity, 0.2_f32..=1.0_f32).show_value(false));
                        ui.end_row();
                    }
                });
            }
        }

        ui.separator();

        let ll = &mut display.link_labels;
        ui.horizontal(|ui| {
            ui.checkbox(&mut ll.enabled, RichText::new("Pipe / Link Labels").strong());
            ui.checkbox(&mut ll.show_id, "ID");
            ui.checkbox(&mut ll.show_value, "Value");
        });
        if ll.enabled {
            let ll_pill_id = egui::Id::new("cust_link_lbl_open");
            let mut ll_open = ui.ctx().data_mut(|d| *d.get_temp_mut_or(ll_pill_id, false));
            let pill_btn = egui::Button::new(
                RichText::new(if ll_open { "v  Customize Link Labels" } else { ">  Customize Link Labels" })
                    .size(11.0_f32).strong().color(palette.accent_text),
            )
            .fill(palette.accent_soft)
            .stroke(Stroke::new(1.0_f32, palette.accent))
            .rounding(Rounding::same(12.0_f32));
            if ui.add(pill_btn).clicked() {
                ll_open = !ll_open;
                ui.ctx().data_mut(|d| d.insert_temp(ll_pill_id, ll_open));
            }
            if ll_open {
                ui.add_space(4.0_f32);
                egui::Grid::new("ll_cfg_grid").num_columns(2).spacing(vec2(8.0_f32, 4.0_f32)).show(ui, |ui| {
                    ui.label(RichText::new("Metric 1").size(11.0_f32));
                    let prev_lm1 = ll.metric;
                    egui::ComboBox::from_id_salt("ll_metric_cb").width(136.0_f32).selected_text(ll.metric.label()).show_ui(ui, |ui| {
                        for &m in LinkLabelMetric::primary_options() { ui.selectable_value(&mut ll.metric, m, m.label()); }
                    });
                    if ll.metric != prev_lm1 {
                        ll.suffix_1 = ll.metric.default_suffix(display.link_symbology, units);
                        ll.suffix_1_custom = false;
                    }
                    ui.end_row();
                    if !ll.suffix_1_custom { ll.suffix_1 = ll.metric.default_suffix(display.link_symbology, units); }
                    ui.label(RichText::new("M1 Pre / Suf").size(10.5_f32).color(palette.text_secondary));
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut ll.prefix_1).hint_text("Pre").desired_width(50.0_f32));
                        if ui.add(egui::TextEdit::singleline(&mut ll.suffix_1).hint_text("Suf").desired_width(58.0_f32)).changed() { ll.suffix_1_custom = true; }
                    });
                    ui.end_row();

                    ui.label(RichText::new("Metric 2").size(11.0_f32));
                    let prev_lm2 = ll.second_metric;
                    egui::ComboBox::from_id_salt("ll_metric2_cb").width(136.0_f32).selected_text(ll.second_metric.label()).show_ui(ui, |ui| {
                        for &m in LinkLabelMetric::secondary_options() { ui.selectable_value(&mut ll.second_metric, m, m.label()); }
                    });
                    if ll.second_metric != prev_lm2 {
                        ll.suffix_2 = ll.second_metric.default_suffix(display.link_symbology, units);
                        ll.suffix_2_custom = false;
                    }
                    ui.end_row();
                    if ll.second_metric != LinkLabelMetric::None {
                        if !ll.suffix_2_custom { ll.suffix_2 = ll.second_metric.default_suffix(display.link_symbology, units); }
                        ui.label(RichText::new("M2 Pre / Suf").size(10.5_f32).color(palette.text_secondary));
                        ui.horizontal(|ui| {
                            ui.add(egui::TextEdit::singleline(&mut ll.prefix_2).hint_text("Pre").desired_width(50.0_f32));
                            if ui.add(egui::TextEdit::singleline(&mut ll.suffix_2).hint_text("Suf").desired_width(58.0_f32)).changed() { ll.suffix_2_custom = true; }
                        });
                        ui.end_row();
                    }
                    ui.label(RichText::new("Decimals").size(11.0_f32));
                    ui.add(egui::DragValue::new(&mut ll.decimals).range(0..=4).prefix("Dec: "));
                    ui.end_row();

                    ui.label(RichText::new("Rotation").size(11.0_f32));
                    egui::ComboBox::from_id_salt("ll_rot_mode_cb")
                        .width(136.0_f32)
                        .selected_text(ll.rotation_mode.label())
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut ll.rotation_mode, LabelRotationMode::Auto, LabelRotationMode::Auto.label());
                            ui.selectable_value(&mut ll.rotation_mode, LabelRotationMode::Perpendicular, LabelRotationMode::Perpendicular.label());
                        });
                    ui.end_row();
                    ui.label(RichText::new("Font Size").size(11.0_f32));
                    let ll_range = match display.size_mode {
                        LabelSizeMode::Relative => 4.0_f32..=28.0_f32,
                        LabelSizeMode::Absolute => 4.0_f32..=120.0_f32,
                    };
                    ui.add(egui::Slider::new(&mut ll.font_size, ll_range).suffix(" px"));
                    ui.end_row();
                    ui.label(RichText::new("Offset (X, Y)").size(11.0_f32));
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut ll.offset_x).speed(0.5).prefix("X: "));
                        ui.add(egui::DragValue::new(&mut ll.offset_y).speed(0.5).prefix("Y: "));
                    });
                    ui.end_row();
                    ui.label(RichText::new("Text Color").size(11.0_f32));
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt("ll_col_cb").width(105.0_f32).selected_text(ll.color_mode.label()).show_ui(ui, |ui| {
                            for cm in [LabelColorMode::AutoTheme, LabelColorMode::MatchSymbology, LabelColorMode::Custom] { ui.selectable_value(&mut ll.color_mode, cm, cm.label()); }
                        });
                        if ll.color_mode == LabelColorMode::Custom { egui::color_picker::color_edit_button_srgba(ui, &mut ll.custom_color, egui::color_picker::Alpha::Opaque); }
                    });
                    ui.end_row();
                    ui.label(RichText::new("Background Pill").size(11.0_f32));
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut ll.show_bg, "On");
                        if ll.show_bg {
                            ui.checkbox(&mut ll.use_custom_bg, "Tint");
                            if ll.use_custom_bg { egui::color_picker::color_edit_button_srgba(ui, &mut ll.custom_bg, egui::color_picker::Alpha::Opaque); }
                        }
                    });
                    ui.end_row();
                    if ll.show_bg {
                        ui.label(RichText::new("Pill Opacity").size(11.0_f32));
                        ui.add(egui::Slider::new(&mut ll.bg_opacity, 0.2_f32..=1.0_f32).show_value(false));
                        ui.end_row();
                    }
                    ui.label(RichText::new("Hide < px").size(11.0_f32));
                    ui.add(egui::Slider::new(&mut ll.hide_below_px, 0.0_f32..=120.0_f32).suffix(" px"));
                    ui.end_row();
                });
            }
        }
    });

    ui.add_space(8.0_f32);

    // 4B. MAP OVERLAYS (ABOVE GIS Fetch Actions! Item #2 + Item #11 Arrow Size slider)
    section_card(ui, palette, |ui| {
        ui.label(RichText::new("Map Overlays").size(12.0_f32).strong().color(palette.text_primary));
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut display.show_arrows, "Flow Arrows");
            ui.checkbox(&mut display.show_customers, "Customer Points");
            ui.checkbox(&mut display.show_grid, "Grid");
            ui.checkbox(&mut display.show_reservoir_zones, "Reservoir Zone");
            ui.checkbox(&mut display.show_tank_zones, "Tank Zone");
            ui.checkbox(&mut display.show_valve_zones, "Valve Zone");
        });
        if display.show_reservoir_zones || display.show_tank_zones || display.show_valve_zones {
            ui.add_space(5.0_f32);
            ui.separator();
            ui.add_space(3.0_f32);
            let mut any_shown = false;
            for (zidx, z) in zones.iter_mut().enumerate() {
                let kind_on = match z.kind {
                    crate::model::analysis::ZoneKind::Reservoir => display.show_reservoir_zones,
                    crate::model::analysis::ZoneKind::Tank => display.show_tank_zones,
                    crate::model::analysis::ZoneKind::Valve => display.show_valve_zones,
                };
                if !kind_on {
                    continue;
                }
                any_shown = true;
                ui.horizontal(|ui| {
                    ui.checkbox(&mut z.visible, "");
                    let (sw, _) = ui.allocate_exact_size(vec2(10.0_f32, 10.0_f32), Sense::hover());
                    ui.painter().rect_filled(
                        sw,
                        Rounding::same(3.0_f32),
                        Color32::from_rgb(z.color[0], z.color[1], z.color[2]),
                    );
                    let is_sel = *selection == Selection::Zone(zidx);
                    let lbl = format!("{} ({} node)", z.name, z.node_indices.len());
                    if ui.selectable_label(is_sel, RichText::new(lbl).size(10.5_f32)).clicked() {
                        *selection = Selection::Zone(zidx);
                        *tab = SideTab::Asset;
                    }
                });
            }
            if !any_shown {
                ui.label(
                    RichText::new(crate::ui::i18n::tr(
                        "Jalankan simulasi (Shift+Enter) agar Reservoir / Tank / Valve Zone otomatis terbentuk.",
                        "Run simulation (Shift+Enter) to auto-generate Reservoir / Tank / Valve Zones.",
                    ))
                    .size(crate::ui::theme::TEXT_CAPTION)
                    .color(palette.text_muted),
                );
            }
        }
        if display.show_arrows {
            ui.add_space(3.0_f32);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Arrow Size").size(10.5_f32).color(palette.text_secondary));
                ui.add(egui::Slider::new(&mut display.arrow_size_scale, 0.4_f32..=2.8_f32).show_value(false));
                ui.label(RichText::new(format!("{:.1}x", display.arrow_size_scale)).monospace().size(10.0_f32));
            });
        }
    });

    ui.add_space(8.0_f32);

    // GIS FETCH & REVERT ACTIONS (with Confirmation Dialog & Revert to Manual)
    section_card(ui, palette, |ui| {
        ui.label(
            RichText::new(crate::ui::i18n::tr("Aksi Ambil Data GIS", "GIS Fetch Actions"))
                .size(crate::ui::theme::TEXT_SECTION)
                .strong()
                .color(palette.text_primary),
        );
        ui.add_space(4.0_f32);

        ui.horizontal_wrapped(|ui| {
            let fetch_dem_btn = egui::Button::new(
                RichText::new(crate::ui::i18n::tr("Ambil Elevasi dari DEM", "Fetch Elevation from DEM"))
                    .size(11.0_f32)
                    .strong()
                    .color(if dem.is_some() { Color32::WHITE } else { palette.text_muted }),
            )
            .fill(if dem.is_some() { palette.accent } else { palette.panel_bg })
            .rounding(Rounding::same(6.0_f32));
            if ui
                .add_enabled(dem.is_some(), fetch_dem_btn)
                .on_hover_text(crate::ui::i18n::tr(
                    "Ambil elevasi DEM untuk semua Node & Customer Point (dengan konfirmasi)",
                    "Sample DEM elevation for all Nodes & Customer Points (with confirmation)",
                ))
                .clicked()
            {
                action.request_fetch_elev_dem = true;
            }
            if can_revert_elev {
                if ui
                    .button(RichText::new(crate::ui::i18n::tr("Kembalikan", "Revert")).size(11.0_f32).strong().color(palette.warning))
                    .on_hover_text(crate::ui::i18n::tr(
                        "Kembalikan seluruh elevasi ke nilai manual terakhir sebelum Fetch DEM",
                        "Revert all elevations to previous manual values before DEM Fetch",
                    ))
                    .clicked()
                {
                    action.revert_elev_manual = true;
                }
            }
        });

        ui.add_space(4.0_f32);

        ui.horizontal_wrapped(|ui| {
            let fetch_dist_btn = egui::Button::new(
                RichText::new("Fetch Distance from Map")
                    .size(11.0_f32)
                    .strong()
                    .color(Color32::WHITE),
            )
            .fill(palette.success)
            .rounding(Rounding::same(6.0_f32));
            if ui
                .add(fetch_dist_btn)
                .on_hover_text("Hitung panjang semua pipa dari peta GIS (dengan konfirmasi)")
                .clicked()
            {
                action.request_fetch_dist_map = true;
            }
            if can_revert_dist {
                if ui
                    .button(RichText::new("Revert").size(11.0_f32).strong().color(palette.warning))
                    .on_hover_text("Kembalikan seluruh panjang pipa ke nilai manual terakhir sebelum Fetch Map")
                    .clicked()
                {
                    action.revert_dist_manual = true;
                }
            }
        });
    });

    ui.add_space(8.0_f32);
    // 0B. DEM ELEVATION LAYER MANAGEMENT (Toggle Visual ON/OFF + Turbo/Terrain/Viridis Colormap + Hillshade)
    section_card(ui, palette, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(crate::ui::i18n::tr("Layer Elevasi DEM", "DEM Elevation Layer"))
                    .size(crate::ui::theme::TEXT_SECTION)
                    .strong()
                    .color(palette.text_primary),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button(RichText::new("+ Load DEM").strong().color(palette.accent_text))
                    .on_hover_text("GeoTIFF (.tif/.tiff) atau ESRI ASCII Grid (.asc/.grd)")
                    .clicked()
                {
                    action.load_dem = true;
                }
            });
        });
        ui.add_space(4.0_f32);

        if let Some(d) = dem.as_mut() {
            ui.horizontal(|ui| {
                ui.checkbox(&mut d.visible, RichText::new("Show Visual").strong());
                let short_n = if d.name.chars().count() > 16 {
                    let s: String = d.name.chars().take(15).collect();
                    format!("{s}...")
                } else {
                    d.name.clone()
                };
                if ui.selectable_label(d.expanded, RichText::new(short_n).size(11.0_f32)).on_hover_text(&d.path).clicked() {
                    d.expanded = !d.expanded;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button(RichText::new("X").color(palette.danger)).on_hover_text("Hapus DEM").clicked() {
                        action.remove_dem = true;
                    }
                });
            });

            if !d.visible {
                ui.label(
                    RichText::new("Visual OFF — sampling elevasi DEM tetap aktif untuk node & 3D.")
                        .size(10.0_f32)
                        .color(palette.success),
                );
            }

            ui.add_space(3.0_f32);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Colormap").size(11.0_f32).color(palette.text_secondary));
                let prev_cm = d.colormap;
                egui::ComboBox::from_id_salt("dem_colormap_cb")
                    .width(136.0_f32)
                    .selected_text(d.colormap.label())
                    .show_ui(ui, |ui| {
                        for &cm in DemColormap::all() {
                            ui.selectable_value(&mut d.colormap, cm, cm.label());
                        }
                    });
                if d.colormap != prev_cm {
                    action.rebuild_dem_texture = true;
                }
                if ui.checkbox(&mut d.hillshade, "Shade").changed() {
                    action.rebuild_dem_texture = true;
                }
            });

            draw_dem_gradient_bar(ui, palette, d.colormap, d.min_elev, d.max_elev, units.head_unit());

            ui.horizontal(|ui| {
                ui.label(RichText::new("Opacity").size(10.5_f32).color(palette.text_secondary));
                ui.add(egui::Slider::new(&mut d.opacity, 0.05_f32..=1.0_f32).show_value(false));
                ui.label(RichText::new(format!("{:.0}%", d.opacity * 100.0)).monospace().size(10.0_f32));
            });

            ui.horizontal(|ui| {
                if d.geo_detected {
                    badge(ui, "GeoTIFF", palette.success_soft, palette.success);
                } else {
                    badge(ui, "Manual", palette.warning_soft, palette.warning);
                }
                ui.label(
                    RichText::new(format!("{}x{}", d.width, d.height))
                        .monospace()
                        .size(10.0_f32)
                        .color(palette.text_muted),
                );
            });

            // Per-DEM Source CRS selector (on-the-fly reprojection without reloading file!)
            if draw_layer_crs_selector(ui, palette, "dem_src_crs", "Source CRS", &mut d.source_crs) {
                d.reproject_to_model(&model.geo);
                action.fit_bounds = Some((d.min_x, d.min_y, d.max_x, d.max_y));
                action.model_mutated = true;
            }

            if d.expanded {
                ui.add_space(4.0_f32);
                ui.horizontal(|ui| {
                    if ui.small_button("Zoom to DEM").clicked() {
                        action.fit_bounds = Some((d.min_x, d.min_y, d.max_x, d.max_y));
                    }
                    if let Some((x0, y0, x1, y1)) = model.bounds() {
                        if ui.small_button("Fit to Network").clicked() {
                            d.fit_to_bounds(x0, y0, x1, y1);
                        }
                    }
                });
                egui::Grid::new("dem_bounds_grid").num_columns(2).spacing(vec2(6.0_f32, 3.0_f32)).show(ui, |ui| {
                    ui.add(egui::DragValue::new(&mut d.min_x).speed(1.0).prefix("X0: "));
                    ui.add(egui::DragValue::new(&mut d.max_x).speed(1.0).prefix("X1: "));
                    ui.end_row();
                    ui.add(egui::DragValue::new(&mut d.min_y).speed(1.0).prefix("Y0: "));
                    ui.add(egui::DragValue::new(&mut d.max_y).speed(1.0).prefix("Y1: "));
                    ui.end_row();
                });
            }
        } else {
            ui.label(
                RichText::new("Belum ada DEM. Muat GeoTIFF DEM (Float32/Int16) atau ASCII Grid (.asc) untuk elevasi otomatis & 3D terrain.")
                    .size(10.5_f32)
                    .color(palette.text_muted),
            );
        }
    });

    ui.add_space(8.0_f32);

    // 1. ONLINE BASEMAP (Google Maps / Hybrid / Satellite / Terrain / OSM / Carto)
    section_card(ui, palette, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(crate::ui::i18n::tr("Peta Dasar Online", "Online Basemap"))
                    .size(crate::ui::theme::TEXT_SECTION)
                    .strong()
                    .color(palette.text_primary),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if display.basemap != BasemapProvider::None && ui.small_button("Reload").clicked() {
                    action.refresh_basemap_tiles = true;
                }
            });
        });
        ui.add_space(4.0_f32);

        egui::ComboBox::from_id_salt("basemap_provider_cb")
            .width(ui.available_width())
            .selected_text(display.basemap.label())
            .show_ui(ui, |ui| {
                for &prov in BasemapProvider::all() {
                    ui.selectable_value(&mut display.basemap, prov, prov.label());
                }
            });

        if display.basemap != BasemapProvider::None {
            ui.add_space(4.0_f32);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Opacity").size(11.0_f32).color(palette.text_secondary));
                ui.add(egui::Slider::new(&mut display.basemap_opacity, 0.1_f32..=1.0_f32).show_value(true));
            });

            egui::CollapsingHeader::new(RichText::new(format!("CRS: {}", model.geo.projection.label())).size(11.0_f32))
                .id_salt("crs_align_header")
                .default_open(false)
                .show(ui, |ui| {
                    let prev_proj = model.geo.projection;
                    ui.horizontal_wrapped(|ui| {
                        if ui.selectable_label(matches!(prev_proj, MapProjection::Wgs84LonLat), "EPSG:4326").clicked() {
                            model.geo.projection = MapProjection::Wgs84LonLat;
                        }
                        if ui.selectable_label(matches!(prev_proj, MapProjection::Utm { .. }), "UTM").clicked() {
                            model.geo.projection = MapProjection::Utm { zone: 49, south: true };
                        }
                        if ui.selectable_label(matches!(prev_proj, MapProjection::WebMercator3857), "EPSG:3857").clicked() {
                            model.geo.projection = MapProjection::WebMercator3857;
                        }
                        if ui.selectable_label(matches!(prev_proj, MapProjection::LocalXY), "Local XY").clicked() {
                            model.geo.projection = MapProjection::LocalXY;
                        }
                    });
                    let mut proj_changed = model.geo.projection != prev_proj;

                    match &mut model.geo.projection {
                        MapProjection::LocalXY => {
                            ui.label(RichText::new("Anchor (Lat, Lon) untuk grid lokal:").size(10.5_f32).color(palette.text_secondary));
                            ui.horizontal(|ui| {
                                if ui.add(egui::DragValue::new(&mut model.geo.anchor_lat).speed(0.001).prefix("Lat: ")).changed() {
                                    proj_changed = true;
                                }
                                if ui.add(egui::DragValue::new(&mut model.geo.anchor_lon).speed(0.001).prefix("Lon: ")).changed() {
                                    proj_changed = true;
                                }
                            });
                            ui.horizontal(|ui| {
                                if ui.add(egui::DragValue::new(&mut model.geo.meters_per_unit).speed(0.05).range(0.01..=100.0).prefix("m/unit: ")).changed() {
                                    proj_changed = true;
                                }
                                if ui.small_button("Semarang").clicked() {
                                    model.geo.anchor_lat = -7.0051;
                                    model.geo.anchor_lon = 110.4381;
                                    proj_changed = true;
                                }
                            });
                        }
                        MapProjection::Utm { zone, south } => {
                            ui.horizontal(|ui| {
                                ui.label("Zone:");
                                if ui.add(egui::DragValue::new(zone).range(1..=60)).changed() {
                                    proj_changed = true;
                                }
                                if ui.checkbox(south, "South (S)").changed() {
                                    proj_changed = true;
                                }
                            });
                        }
                        _ => {}
                    }

                    if proj_changed {
                        let mut fit_target = None;
                        if let Some(d) = dem.as_mut() {
                            d.reproject_to_model(&model.geo);
                            if d.geo_detected {
                                fit_target = Some((d.min_x, d.min_y, d.max_x, d.max_y));
                            }
                        }
                        for b in backdrops.iter_mut() {
                            b.reproject_to_model(&model.geo);
                            if fit_target.is_none() && b.geo_source != crate::io::backdrop::GeoSourceKind::Manual {
                                fit_target = Some((b.min_x, b.min_y, b.max_x, b.max_y));
                            }
                        }
                        if fit_target.is_some() {
                            action.fit_bounds = fit_target;
                        }
                        action.model_mutated = true;
                    }
                    ui.label(RichText::new(format!("Cached tiles: {cached_tiles}")).size(10.0_f32).color(palette.text_muted));
                });
        }
    });

    ui.add_space(8.0_f32);

    // 2. MULTI-LAYER BACKDROPS (JPG, PNG, TIFF, GeoTIFF, PDF, GeoPDF)
    section_card(ui, palette, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!(
                    "{} ({})",
                    crate::ui::i18n::tr("Layer Backdrop", "Backdrop Layers"),
                    backdrops.len(),
                ))
                    .size(12.5_f32)
                    .strong()
                    .color(palette.text_primary),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button(RichText::new("+ Add Backdrop").strong().color(palette.accent_text))
                    .on_hover_text("Pilih 1 atau lebih file JPG, PNG, TIFF/GeoTIFF, PDF/GeoPDF")
                    .clicked()
                {
                    action.add_backdrop = true;
                }
            });
        });
        ui.add_space(4.0_f32);

        if backdrops.is_empty() {
            ui.label(
                RichText::new("Mendukung multi-layer JPG, PNG, TIFF/GeoTIFF, PDF/GeoPDF + World File (.tfw/.jgw/.pgw/.wld).")
                    .size(10.5_f32)
                    .color(palette.text_muted),
            );
        } else {
            let mut move_up: Option<usize> = None;
            let mut move_down: Option<usize> = None;
            let mut remove_idx: Option<usize> = None;
            let net_bounds = model.bounds();
            let count = backdrops.len();

            for (i, layer) in backdrops.iter_mut().enumerate() {
                Frame::none()
                    .fill(palette.panel_bg)
                    .stroke(Stroke::new(1.0_f32, palette.border))
                    .rounding(Rounding::same(7.0_f32))
                    .inner_margin(Margin::same(7.0_f32))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut layer.visible, "");
                            let short_name = if layer.name.chars().count() > 20 {
                                let cut: String = layer.name.chars().take(19).collect();
                                format!("{cut}…")
                            } else {
                                layer.name.clone()
                            };
                            if ui
                                .selectable_label(layer.expanded, RichText::new(short_name).size(11.5_f32).strong())
                                .on_hover_text(&layer.path)
                                .clicked()
                            {
                                layer.expanded = !layer.expanded;
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button(RichText::new("X").color(palette.danger)).clicked() {
                                    remove_idx = Some(i);
                                }
                                if i + 1 < count && ui.small_button("Dn").on_hover_text("Turunkan urutan layer").clicked() {
                                    move_down = Some(i);
                                }
                                if i > 0 && ui.small_button("Up").on_hover_text("Naikkan urutan layer").clicked() {
                                    move_up = Some(i);
                                }
                            });
                        });

                        ui.horizontal(|ui| {
                            badge(ui, layer.geo_source.label(), palette.accent_soft, palette.accent_text);
                            ui.add(egui::Slider::new(&mut layer.opacity, 0.0_f32..=1.0_f32).show_value(false));
                            ui.label(RichText::new(format!("{:.0}%", layer.opacity * 100.0)).monospace().size(10.0_f32));
                        });
                        if draw_layer_crs_selector(
                            ui,
                            palette,
                            &format!("bd_src_crs_{}", layer.id),
                            "Source CRS",
                            &mut layer.source_crs,
                        ) {
                            layer.reproject_to_model(&model.geo);
                            action.fit_bounds = Some((layer.min_x, layer.min_y, layer.max_x, layer.max_y));
                            action.model_mutated = true;
                        }

                        if layer.expanded {
                            ui.add_space(4.0_f32);
                            ui.horizontal(|ui| {
                                if ui.small_button("Zoom to Layer").clicked() {
                                    action.fit_bounds = Some((layer.min_x, layer.min_y, layer.max_x, layer.max_y));
                                }
                                if let Some((x0, y0, x1, y1)) = net_bounds {
                                    if ui.small_button("Fit to Network").clicked() {
                                        layer.fit_to_bounds(x0, y0, x1, y1);
                                    }
                                }
                            });
                            egui::Grid::new(format!("bd_bounds_{}", layer.id))
                                .num_columns(2)
                                .spacing(vec2(6.0_f32, 3.0_f32))
                                .show(ui, |ui| {
                                    ui.add(egui::DragValue::new(&mut layer.min_x).speed(1.0).prefix("X0: "));
                                    ui.add(egui::DragValue::new(&mut layer.max_x).speed(1.0).prefix("X1: "));
                                    ui.end_row();
                                    ui.add(egui::DragValue::new(&mut layer.min_y).speed(1.0).prefix("Y0: "));
                                    ui.add(egui::DragValue::new(&mut layer.max_y).speed(1.0).prefix("Y1: "));
                                    ui.end_row();
                                });
                        }
                    });
                ui.add_space(4.0_f32);
            }

            if let Some(i) = move_up {
                backdrops.swap(i, i - 1);
            } else if let Some(i) = move_down {
                backdrops.swap(i, i + 1);
            } else if let Some(i) = remove_idx {
                backdrops.remove(i);
            }
        }
    });


}

fn draw_asset_overview(
    ui: &mut Ui,
    palette: &Palette,
    model: &NetworkModel,
    results: Option<&SimulationResults>,
    current_step: usize,
    alarm_summaries: &[AlarmRuleSummary],
    action: &mut InspectorAction,
) {
    ui.label(
        RichText::new(crate::ui::i18n::tr("Ringkasan Model", "Model Summary"))
            .size(crate::ui::theme::TEXT_TITLE)
            .strong()
            .color(palette.text_primary),
    );
    ui.label(RichText::new(&model.title).size(crate::ui::theme::TEXT_BODY).color(palette.text_secondary));
    ui.add_space(6.0_f32);

    let (j, r, t, p, pu, v, cp) = model.count_by_kind();
    ui.columns(3, |cols| {
        kpi_tile(&mut cols[0], palette, "Junctions", j.to_string(), palette.accent);
        kpi_tile(&mut cols[1], palette, "Reservoirs", r.to_string(), palette.reservoir);
        kpi_tile(&mut cols[2], palette, "Tanks", t.to_string(), palette.tank);
    });
    ui.add_space(5.0_f32);
    ui.columns(3, |cols| {
        kpi_tile(&mut cols[0], palette, crate::ui::i18n::tr("Pipa", "Pipes"), p.to_string(), palette.text_primary);
        kpi_tile(&mut cols[1], palette, crate::ui::i18n::tr("Pompa", "Pumps"), pu.to_string(), palette.pump);
        kpi_tile(&mut cols[2], palette, "Valves", v.to_string(), palette.valve);
    });
    ui.add_space(5.0_f32);
    let allocated = model.customers.iter().filter(|c| c.active && c.connected_node_id.is_some()).count();
    let u_flow = results.map(|r| r.units).unwrap_or(model.options.units);
    let (flow_lbl, total_flow_val) = if let Some(step) = results.and_then(|r| r.step(current_step)) {
        let sum_actual: f64 = model
            .nodes
            .iter()
            .filter(|n| n.active && n.kind == NodeKind::Junction)
            .filter_map(|n| step.nodes.get(&n.id))
            .map(|nr| nr.demand.max(0.0_f64))
            .sum();
        (crate::ui::i18n::tr("Total Debit (Aktual)", "Total Flow (Actual Demand)"), sum_actual)
    } else {
        let alloc_map = model.allocated_demand_by_node();
        let sum_base: f64 = model
            .nodes
            .iter()
            .filter(|n| n.active && n.kind == NodeKind::Junction)
            .map(|n| (n.base_demand + alloc_map.get(&n.id).copied().unwrap_or(0.0_f64)).max(0.0_f64))
            .sum();
        (crate::ui::i18n::tr("Total Debit (Dasar)", "Total Flow (Base Demand)"), sum_base)
    };
    ui.columns(2, |cols| {
        kpi_tile(&mut cols[0], palette, crate::ui::i18n::tr("Pelanggan (Alok / Aktif)", "Customers (Alloc / Act)"), format!("{allocated} / {cp}"), palette.customer);
        kpi_tile(
            &mut cols[1],
            palette,
            flow_lbl,
            format!("{} {}", fmt_num_sep(total_flow_val, 2), u_flow.flow_unit()),
            palette.success,
        );
    });

    ui.add_space(10.0_f32);

    section_card(ui, palette, |ui| {
        ui.label(
            RichText::new(crate::ui::i18n::tr("Ringkasan Hidraulis", "Hydraulic Summary"))
                .size(crate::ui::theme::TEXT_SECTION)
                .strong()
                .color(palette.text_primary),
        );
        ui.add_space(4.0_f32);
        if let Some(res) = results {
            if res.completion == crate::model::network::SimulationCompletion::Truncated {
                Frame::none()
                    .fill(palette.warning_soft)
                    .stroke(Stroke::new(1.0_f32, palette.warning))
                    .rounding(Rounding::same(6.0_f32))
                    .inner_margin(Margin::same(7.0_f32))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            RichText::new("Status: TRUNCATED — simulasi berhenti di batas maksimum langkah; hasil belum mencakup seluruh durasi.")
                                .size(10.5_f32)
                                .strong()
                                .color(palette.danger),
                        );
                    });
                ui.add_space(5.0_f32);
            }
            let u = res.units;
            ui.columns(2, |cols| {
                kpi_tile(&mut cols[0], palette, "Min Pressure", format!("{} {}", fmt_num_sep(res.min_pressure, 2), u.pressure_unit()), if res.min_pressure < 0.0 { palette.danger } else { palette.success });
                kpi_tile(&mut cols[1], palette, "Max Pressure", format!("{} {}", fmt_num_sep(res.max_pressure, 2), u.pressure_unit()), palette.accent);
            });
            ui.add_space(5.0_f32);
            ui.columns(2, |cols| {
                kpi_tile(&mut cols[0], palette, "Min Velocity", format!("{} {}", fmt_num_sep(res.min_velocity, 2), u.velocity_unit()), palette.text_secondary);
                kpi_tile(&mut cols[1], palette, "Max Velocity", format!("{} {}", fmt_num_sep(res.max_velocity, 2), u.velocity_unit()), palette.accent);
            });
            ui.add_space(8.0_f32);
            let demand_pts: Vec<SeriesPoint> = res
                .steps
                .iter()
                .map(|st| {
                    let tot: f64 = model
                        .nodes
                        .iter()
                        .filter(|n| n.active && n.kind == NodeKind::Junction)
                        .filter_map(|n| st.nodes.get(&n.id))
                        .map(|nr| nr.demand.max(0.0_f64))
                        .sum();
                    SeriesPoint {
                        time_sec: st.time_sec,
                        value: tot,
                    }
                })
                .collect();
            ui.horizontal(|ui| {
                ui.label(RichText::new("Total Actual Demand").size(11.5_f32).strong().color(palette.text_secondary));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (btn_r, resp) = ui.allocate_exact_size(vec2(22.0_f32, 22.0_f32), Sense::click());
                    let bg = if resp.hovered() { palette.surface_hover } else { Color32::TRANSPARENT };
                    ui.painter().rect_filled(btn_r, Rounding::same(5.0_f32), bg);
                    crate::ui::icons::draw_icon(
                        ui.painter(),
                        btn_r.shrink(3.5_f32),
                        crate::ui::icons::ToolIcon::Fullscreen,
                        if resp.hovered() { palette.accent } else { palette.text_secondary },
                    );
                    if resp.on_hover_text("Buka Grafik Layar Penuh & Export (JPEG / PNG / PDF)").clicked() {
                        action.open_fullscreen_chart = Some(FullscreenChartTarget::SystemDemand {
                            points: demand_pts.clone(),
                        });
                    }
                });
            });
            ui.add_space(2.0_f32);
            if let Some(scrub) = draw_time_series_chart(
                ui,
                palette,
                "Total Actual Demand",
                u.flow_unit(),
                palette.success,
                &demand_pts,
                current_step,
            ) {
                action.scrub_step = Some(scrub);
            }

            if !res.warnings.is_empty() {
                ui.add_space(8.0_f32);
                egui::CollapsingHeader::new(
                    RichText::new(format!("[!] Simulation Warnings ({})", res.warnings.len()))
                        .size(11.5_f32)
                        .strong()
                        .color(palette.warning),
                )
                .id_salt("hyd_summary_sim_warnings")
                .default_open(true)
                .show(ui, |ui| {
                    for w in res.warnings.iter().take(12) {
                        let tr = crate::engine::glossary::translate_epanet_message(w);
                        Frame::none()
                            .fill(palette.warning_soft)
                            .stroke(Stroke::new(1.0_f32, palette.warning))
                            .rounding(Rounding::same(6.0_f32))
                            .inner_margin(Margin::same(6.0_f32))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(RichText::new(&tr.title).size(10.5_f32).strong().color(palette.danger));
                                ui.label(RichText::new(&tr.explanation).size(10.0_f32).color(palette.text_primary));
                                ui.label(RichText::new(format!("Saran: {}", tr.suggestion)).size(9.5_f32).color(palette.text_secondary));
                                ui.label(RichText::new(&tr.raw).monospace().size(8.8_f32).color(palette.text_muted));
                            });
                        ui.add_space(3.0_f32);
                    }
                    if res.warnings.len() > 12 {
                        ui.label(
                            RichText::new(format!("... +{} warning lainnya (buka View Report untuk melihat semua)", res.warnings.len() - 12))
                                .size(9.5_f32)
                                .color(palette.text_muted),
                        );
                    }
                });
            }

            if !alarm_summaries.is_empty() {
                ui.add_space(8.0_f32);
                ui.label(RichText::new("Active Alarms (klik untuk buka Review)").size(11.0_f32).strong().color(palette.text_secondary));
                ui.add_space(3.0_f32);

                for sum in alarm_summaries {
                    let has_issue = sum.count > 0;
                    let (bg, border_col, val_col) = if has_issue {
                        if sum.is_negative_pressure {
                            (palette.danger_soft, palette.danger, palette.danger)
                        } else {
                            (palette.warning_soft, palette.warning, palette.warning)
                        }
                    } else {
                        (palette.success_soft, palette.success, palette.success)
                    };

                    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0_f32), Sense::click());
                    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                    let fill = if resp.hovered() {
                        Color32::from_rgba_unmultiplied(border_col.r(), border_col.g(), border_col.b(), 36)
                    } else {
                        bg
                    };
                    let stroke_w = if resp.hovered() { 1.5_f32 } else { 1.0_f32 };
                    ui.painter().rect_filled(rect, Rounding::same(7.0_f32), fill);
                    ui.painter().rect_stroke(rect, Rounding::same(7.0_f32), Stroke::new(stroke_w, border_col));

                    ui.painter().text(pos2(rect.left() + 9.0_f32, rect.center().y - 5.5_f32), Align2::LEFT_CENTER, &sum.rule_name, FontId::proportional(11.5_f32), palette.text_primary);
                    ui.painter().text(pos2(rect.left() + 9.0_f32, rect.center().y + 7.0_f32), Align2::LEFT_CENTER, &sum.range_desc, FontId::monospace(9.0_f32), palette.text_secondary);

                    let count_txt = if sum.count == 0 { "0 (OK)".to_string() } else { format!("{}  >", sum.count) };
                    ui.painter().text(pos2(rect.right() - 10.0_f32, rect.center().y), Align2::RIGHT_CENTER, count_txt, FontId::monospace(12.0_f32), val_col);

                    if resp.on_hover_text("Klik untuk membuka Network Review & lihat daftar pelanggaran alarm ini").clicked() {
                        action.open_review_alarm = Some(sum.rule_id);
                    }
                    ui.add_space(4.0_f32);
                }
            }
        } else {
            ui.label(RichText::new("Tekan Shift+Enter atau tombol Simulate untuk menjalankan mesin OWA-EPANET 2.3.").size(11.5_f32).color(palette.text_secondary));
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn draw_node_inspector(
    ui: &mut Ui,
    palette: &Palette,
    model: &mut NetworkModel,
    idx: usize,
    dem: Option<&DemLayer>,
    global_auto_distance: bool,
    results: Option<&SimulationResults>,
    current_step: usize,
    action: &mut InspectorAction,
) {
    let units = results.map(|r| r.units).unwrap_or(model.options.units);
    let node_id = model.nodes[idx].id.clone();
    let node_kind = model.nodes[idx].kind;

    ui.horizontal(|ui| {
        let (bg, fg) = match node_kind {
            NodeKind::Junction => (palette.accent_soft, palette.accent_text),
            NodeKind::Reservoir => (palette.accent_soft, palette.reservoir),
            NodeKind::Tank => (palette.success_soft, palette.tank),
        };
        badge(ui, node_kind.label(), bg, fg);
        ui.label(RichText::new(&node_id).size(16.0_f32).strong().color(palette.text_primary));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(RichText::new("Delete").size(11.0_f32).color(palette.danger)).clicked() {
                action.delete_selection = true;
            }
        });
    });

    ui.add_space(4.0_f32);
    if ui.checkbox(&mut model.nodes[idx].active, "Active Topology (Shift+A)").changed() {
        action.model_mutated = true;
    }
    ui.add_space(6.0_f32);

    if model.nodes[idx].active {
        if let Some(res) = results {
            if let Some(nr) = res.step(current_step).and_then(|s| s.nodes.get(&node_id)) {
                let (mut p_mn, mut p_mx) = (f64::INFINITY, f64::NEG_INFINITY);
                let (mut h_mn, mut h_mx) = (f64::INFINITY, f64::NEG_INFINITY);
                let (mut d_mn, mut d_mx) = (f64::INFINITY, f64::NEG_INFINITY);
                let (mut q_mn, mut q_mx) = (f64::INFINITY, f64::NEG_INFINITY);
                let mut def_mx = 0.0_f64;
                let mut leak_mx = 0.0_f64;
                for st in &res.steps {
                    if let Some(r) = st.nodes.get(&node_id) {
                        p_mn = p_mn.min(r.pressure); p_mx = p_mx.max(r.pressure);
                        h_mn = h_mn.min(r.head); h_mx = h_mx.max(r.head);
                        d_mn = d_mn.min(r.demand); d_mx = d_mx.max(r.demand);
                        q_mn = q_mn.min(r.quality); q_mx = q_mx.max(r.quality);
                        def_mx = def_mx.max(r.demand_deficit);
                        leak_mx = leak_mx.max(r.leakage.abs());
                    }
                }
                ui.columns(2, |cols| {
                    kpi_tile_sub(&mut cols[0], palette, "Pressure", format!("{:.2} {}", nr.pressure, units.pressure_unit()), format!("Min {p_mn:.1} · Max {p_mx:.1}"), if nr.pressure < 0.0 { palette.danger } else { palette.accent });
                    kpi_tile_sub(&mut cols[1], palette, "Total Head", format!("{:.2} {}", nr.head, units.head_unit()), format!("Min {h_mn:.1} · Max {h_mx:.1}"), palette.text_primary);
                });
                ui.add_space(5.0_f32);
                if res.quality_type != QualityType::None {
                    ui.columns(2, |cols| {
                        kpi_tile_sub(&mut cols[0], palette, "Actual Demand", format!("{:.2} {}", nr.demand, units.flow_unit()), format!("Min {d_mn:.2} · Max {d_mx:.2}"), palette.success);
                        kpi_tile_sub(&mut cols[1], palette, res.quality_type.label(), format!("{:.2} {}", nr.quality, res.quality_type.unit()), format!("Min {q_mn:.2} · Max {q_mx:.2}"), palette.valve);
                    });
                } else {
                    kpi_tile_sub(ui, palette, "Actual Demand", format!("{:.2} {}", nr.demand, units.flow_unit()), format!("Min {d_mn:.2} · Max {d_mx:.2}"), palette.success);
                }
                let show_pda = model.options.demand_model == crate::model::network::DemandModel::Pda || res.max_demand_deficit > 1e-6 || def_mx > 1e-6;
                let show_leak = model.options.favad_enabled || res.max_node_leakage > 1e-6 || leak_mx > 1e-6;
                if show_pda || show_leak {
                    ui.add_space(5.0_f32);
                    ui.columns(2, |cols| {
                        kpi_tile_sub(
                            &mut cols[0],
                            palette,
                            "PDA Deficit",
                            format!("{:.3} {}", nr.demand_deficit, units.flow_unit()),
                            format!("Max {def_mx:.3} (EPANET 2.3)"),
                            if nr.demand_deficit > 1e-6 { palette.danger } else { palette.success },
                        );
                        kpi_tile_sub(
                            &mut cols[1],
                            palette,
                            "Node Leakage",
                            format!("{:.3} {}", nr.leakage.abs(), units.flow_unit()),
                            format!("Max {leak_mx:.3} (FAVAD)"),
                            if nr.leakage.abs() > 1e-6 { palette.warning } else { palette.text_muted },
                        );
                    });
                }
                ui.add_space(8.0_f32);
            }

            let metric_id = egui::Id::new("node_ts_metric_v10");
            let mut metric = ui.ctx().data_mut(|d| *d.get_temp_mut_or(metric_id, NodeChartMetric::Pressure));
            if metric == NodeChartMetric::Quality && res.quality_type == QualityType::None {
                metric = NodeChartMetric::Pressure;
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new("Timeseries:").size(11.0_f32).strong().color(palette.text_secondary));
                egui::ComboBox::from_id_salt("node_ts_metric_cb")
                    .width(132.0_f32)
                    .selected_text(metric.label())
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut metric, NodeChartMetric::Pressure, NodeChartMetric::Pressure.label());
                        ui.selectable_value(&mut metric, NodeChartMetric::Head, NodeChartMetric::Head.label());
                        ui.selectable_value(&mut metric, NodeChartMetric::Demand, NodeChartMetric::Demand.label());
                        if res.quality_type != QualityType::None {
                            ui.selectable_value(&mut metric, NodeChartMetric::Quality, res.quality_type.label());
                        }
                    });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (btn_r, resp) = ui.allocate_exact_size(vec2(22.0_f32, 22.0_f32), Sense::click());
                    let bg = if resp.hovered() { palette.surface_hover } else { Color32::TRANSPARENT };
                    ui.painter().rect_filled(btn_r, Rounding::same(5.0_f32), bg);
                    crate::ui::icons::draw_icon(
                        ui.painter(),
                        btn_r.shrink(3.5_f32),
                        crate::ui::icons::ToolIcon::Fullscreen,
                        if resp.hovered() { palette.accent } else { palette.text_secondary },
                    );
                    if resp.on_hover_text("Buka Grafik Layar Penuh & Export (JPEG / PNG / PDF)").clicked() {
                        action.open_fullscreen_chart = Some(FullscreenChartTarget::Node {
                            node_id: node_id.clone(),
                            kind_label: model.nodes[idx].kind.label().to_string(),
                            metric,
                        });
                    }
                });
            });
            ui.ctx().data_mut(|d| d.insert_temp(metric_id, metric));
            ui.add_space(3.0_f32);

            let (chart_title, chart_unit, chart_col) = match metric {
                NodeChartMetric::Pressure => ("Pressure", units.pressure_unit(), palette.accent),
                NodeChartMetric::Head => ("Total Head", units.head_unit(), palette.hgl_path),
                NodeChartMetric::Demand => ("Actual Demand", units.flow_unit(), palette.success),
                NodeChartMetric::Quality => (res.quality_type.label(), res.quality_type.unit(), palette.valve),
            };
            let pts: Vec<SeriesPoint> = res
                .steps
                .iter()
                .filter_map(|st| {
                    st.nodes.get(&node_id).map(|nr| SeriesPoint {
                        time_sec: st.time_sec,
                        value: match metric {
                            NodeChartMetric::Pressure => nr.pressure,
                            NodeChartMetric::Head => nr.head,
                            NodeChartMetric::Demand => nr.demand,
                            NodeChartMetric::Quality => nr.quality,
                        },
                    })
                })
                .collect();
            if let Some(scrub) = draw_time_series_chart(ui, palette, chart_title, chart_unit, chart_col, &pts, current_step) {
                action.scrub_step = Some(scrub);
            }
            ui.add_space(10.0_f32);
        }
    }

    let alloc_map = model.allocated_demand_by_node();
    if let Some(&alloc_q) = alloc_map.get(&node_id) {
        if alloc_q > 0.0 {
            Frame::none()
                .fill(palette.surface_bg)
                .stroke(Stroke::new(1.0_f32, palette.customer))
                .rounding(Rounding::same(7.0_f32))
                .inner_margin(Margin::symmetric(10.0_f32, 6.0_f32))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(format!("Allocated Customer Demand: +{:.3} {}", alloc_q, units.flow_unit()))
                            .size(11.0_f32)
                            .color(palette.customer),
                    );
                });
            ui.add_space(8.0_f32);
        }
    }

    let q_unit = { let u = model.options.quality_type.unit(); if u == "-" { "mg/L" } else { u } };
    let pattern_ids: Vec<String> = model.patterns.iter().map(|p| p.id.clone()).collect();
    let mut coords_changed = false;

    section_card(ui, palette, |ui| {
        ui.label(RichText::new("Physical Properties").size(12.5_f32).strong().color(palette.text_primary));
        ui.add_space(4.0_f32);
        let node = &mut model.nodes[idx];
        egui::Grid::new("node_props_grid").num_columns(2).spacing(vec2(10.0_f32, 6.0_f32)).show(ui, |ui| {
            let elev_lbl = format!("Ground Elevation ({})", units.head_unit());
            let elev_tip = if node.kind == NodeKind::Reservoir {
                "Elevasi muka tanah di lokasi reservoir (Total Head EPANET = Ground Elevation + Relative Elevation)"
            } else {
                "Elevasi muka tanah di lokasi node/tangki (digunakan sebagai dasar permukaan tanah 3D)"
            };
            ui.label(RichText::new(elev_lbl).size(11.5_f32).color(palette.text_secondary))
                .on_hover_text(elev_tip);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        !(node.auto_elev_dem && dem.is_some()),
                        egui::DragValue::new(&mut node.elevation).speed(0.2).suffix(format!(" {}", units.head_unit())),
                    )
                    .changed()
                {
                    action.model_mutated = true;
                }
                let dem_active = node.auto_elev_dem;
                let dem_btn = egui::Button::new(
                    RichText::new("DEM").size(10.0_f32).strong().color(if dem_active { Color32::WHITE } else { palette.text_secondary }),
                )
                .fill(if dem_active { palette.accent } else { palette.panel_bg })
                .stroke(Stroke::new(1.0_f32, if dem_active { palette.accent } else { palette.border }))
                .rounding(Rounding::same(5.0_f32))
                .min_size(vec2(38.0_f32, 20.0_f32));
                let dem_tip = if dem.is_some() {
                    "Switch Auto Get Ground Elevation from DEM untuk node ini"
                } else {
                    "Auto Get Ground Elevation from DEM (muat DEM di tab Map)"
                };
                if ui.add(dem_btn).on_hover_text(dem_tip).clicked() {
                    node.auto_elev_dem = !node.auto_elev_dem;
                    if node.auto_elev_dem {
                        if let Some(e) = dem.and_then(|d| d.sample(node.x, node.y)) {
                            node.elevation = e;
                            action.status_msg = Some(format!("Ground Elevation {} diambil dari DEM: {:.2} {}", node.id, e, units.head_unit()));
                        } else if dem.is_none() {
                            action.status_msg = Some("Auto-Elev DEM ON — muat file DEM di tab Map.".into());
                        }
                    }
                    action.model_mutated = true;
                }
            });
            ui.end_row();

            ui.label(RichText::new(format!("Relative Elevation ({})", units.head_unit())).size(11.5_f32).color(palette.text_secondary))
                .on_hover_text("Posisi vertikal terhadap tanah (Z Offset): negatif (-) untuk pipa/tangki tertanam di bawah tanah, positif (+) untuk menara/plumbing bertingkat.");
            ui.horizontal(|ui| {
                if ui
                    .add(egui::DragValue::new(&mut node.relative_elevation).speed(0.1).suffix(format!(" {}", units.head_unit())))
                    .changed()
                {
                    action.model_mutated = true;
                }
                if node.relative_elevation.abs() > 1e-6_f64 {
                    let act_tag = if node.kind == NodeKind::Reservoir { "Head" } else { "Actual" };
                    ui.label(
                        RichText::new(format!("{act_tag}: {:.2} {}", node.actual_elevation(), units.head_unit()))
                            .monospace()
                            .size(10.5_f32)
                            .color(palette.accent_text),
                    );
                }
            });
            ui.end_row();

            if node.kind == NodeKind::Junction {
                ui.label(RichText::new(format!("Base Demand ({})", units.flow_unit())).size(11.5_f32).color(palette.text_secondary));
                if ui.add(egui::DragValue::new(&mut node.base_demand).speed(0.1).suffix(format!(" {}", units.flow_unit()))).changed() {
                    action.model_mutated = true;
                }
                ui.end_row();
                ui.label(RichText::new("Demand Pattern").size(11.5_f32).color(palette.text_secondary));
                ui.horizontal(|ui| {
                    let pat_disp = if node.demand_pattern.trim().is_empty() { "No Pattern".to_string() } else { node.demand_pattern.clone() };
                    egui::ComboBox::from_id_salt("node_pat_cb")
                        .width(110.0_f32)
                        .selected_text(&pat_disp)
                        .show_ui(ui, |ui| {
                            if ui.selectable_label(node.demand_pattern.trim().is_empty(), "No Pattern").clicked() {
                                node.demand_pattern.clear();
                                action.model_mutated = true;
                            }
                            for pid in &pattern_ids {
                                if ui.selectable_label(node.demand_pattern == *pid, pid).clicked() {
                                    node.demand_pattern = pid.clone();
                                    action.model_mutated = true;
                                }
                            }
                        });
                    if ui
                        .small_button(RichText::new("Edit").color(palette.accent_text))
                        .on_hover_text("Buka & edit Demand Pattern ini di Operational Data")
                        .clicked()
                    {
                        action.open_edit_pattern = Some(node.demand_pattern.clone());
                    }
                });
                ui.end_row();
                ui.label(RichText::new(format!("Emitter Coeff ({})", units.emitter_unit())).size(11.0_f32).color(palette.text_secondary));
                if ui.add(egui::DragValue::new(&mut node.emitter_coeff).speed(0.01).range(0.0..=100.0)).changed() {
                    action.model_mutated = true;
                }
                ui.end_row();
            }

            if node.kind == NodeKind::Tank {
                ui.label(RichText::new(format!("Init Level ({})", units.head_unit())).size(11.5_f32).color(palette.text_secondary));
                if ui.add(egui::DragValue::new(&mut node.init_level).speed(0.1).suffix(format!(" {}", units.head_unit()))).changed() {
                    action.model_mutated = true;
                }
                ui.end_row();
                ui.label(RichText::new(format!("Min / Max Level ({})", units.head_unit())).size(11.5_f32).color(palette.text_secondary));
                ui.horizontal(|ui| {
                    if ui.add(egui::DragValue::new(&mut node.min_level).speed(0.1).suffix(format!(" {}", units.head_unit()))).changed() { action.model_mutated = true; }
                    if ui.add(egui::DragValue::new(&mut node.max_level).speed(0.1).suffix(format!(" {}", units.head_unit()))).changed() { action.model_mutated = true; }
                });
                ui.end_row();
                ui.label(RichText::new(format!("Tank Diameter ({})", units.head_unit())).size(11.5_f32).color(palette.text_secondary));
                if ui.add(egui::DragValue::new(&mut node.tank_diameter).speed(0.2).range(0.5..=200.0).suffix(format!(" {}", units.head_unit()))).changed() {
                    action.model_mutated = true;
                }
                ui.end_row();
            }

            ui.label(RichText::new(format!("Init Quality ({q_unit})")).size(11.5_f32).color(palette.text_secondary));
            if ui.add(egui::DragValue::new(&mut node.init_quality).speed(0.05).range(0.0..=1000.0).suffix(format!(" {q_unit}"))).changed() {
                action.model_mutated = true;
            }
            ui.end_row();

            ui.label(RichText::new(format!("Coords X, Y ({})", units.length_unit())).size(11.5_f32).color(palette.text_secondary));
            ui.horizontal(|ui| {
                if ui.add(egui::DragValue::new(&mut node.x).speed(1.0)).changed() { coords_changed = true; action.model_mutated = true; }
                if ui.add(egui::DragValue::new(&mut node.y).speed(1.0)).changed() { coords_changed = true; action.model_mutated = true; }
            });
            ui.end_row();
        });
    });

    if coords_changed {
        let nid = model.nodes[idx].id.clone();
        if model.nodes[idx].auto_elev_dem {
            let (nx, ny) = (model.nodes[idx].x, model.nodes[idx].y);
            if let Some(e) = dem.and_then(|d| d.sample(nx, ny)) {
                model.nodes[idx].elevation = e;
            }
        }
        recompute_connected_pipe_lengths(model, &nid, global_auto_distance);
    }

    ui.add_space(8.0_f32);
    let defs = model.custom_attr_defs.clone();
    draw_custom_attrs_editor(ui, palette, &defs, &mut model.nodes[idx].custom_attrs, action);
}

#[allow(clippy::too_many_arguments)]
fn draw_link_inspector(
    ui: &mut Ui,
    palette: &Palette,
    model: &mut NetworkModel,
    idx: usize,
    results: Option<&SimulationResults>,
    current_step: usize,
    selection: &mut Selection,
    action: &mut InspectorAction,
) {
    let units = results.map(|r| r.units).unwrap_or(model.options.units);
    let link_id = model.links[idx].id.clone();
    let link_kind = model.links[idx].kind;
    let from_id = model.links[idx].from.clone();
    let to_id = model.links[idx].to.clone();

    ui.horizontal(|ui| {
        let (bg, fg) = match link_kind {
            LinkKind::Pipe => (palette.accent_soft, palette.accent_text),
            LinkKind::Pump => (palette.warning_soft, palette.pump),
            LinkKind::Valve => (palette.accent_soft, palette.valve),
        };
        badge(ui, link_kind.label(), bg, fg);
        ui.label(RichText::new(&link_id).size(16.0_f32).strong().color(palette.text_primary));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(RichText::new("Delete").size(11.0_f32).color(palette.danger)).clicked() {
                action.delete_selection = true;
            }
        });
    });

    ui.add_space(4.0_f32);
    if ui.checkbox(&mut model.links[idx].active, "Active Topology (Shift+A)").changed() {
        action.model_mutated = true;
    }

    ui.horizontal(|ui| {
        ui.label(RichText::new("Nodes:").size(11.5_f32).color(palette.text_secondary));
        if ui.small_button(&from_id).clicked() {
            if let Some(ni) = model.nodes.iter().position(|n| n.id == from_id) {
                *selection = Selection::Node(ni);
                action.focus_world = Some((model.nodes[ni].x, model.nodes[ni].y));
            }
        }
        ui.label("->");
        if ui.small_button(&to_id).clicked() {
            if let Some(ni) = model.nodes.iter().position(|n| n.id == to_id) {
                *selection = Selection::Node(ni);
                action.focus_world = Some((model.nodes[ni].x, model.nodes[ni].y));
            }
        }
    });

    ui.add_space(6.0_f32);

    if model.links[idx].active {
        if let Some(res) = results {
            if let Some(lr) = res.step(current_step).and_then(|s| s.links.get(&link_id)) {
                let (mut f_mn, mut f_mx) = (f64::INFINITY, f64::NEG_INFINITY);
                let (mut v_mn, mut v_mx) = (f64::INFINITY, f64::NEG_INFINITY);
                let (mut hl_mn, mut hl_mx) = (f64::INFINITY, f64::NEG_INFINITY);
                let mut lk_mx = 0.0_f64;
                let mut en_mx = 0.0_f64;
                for st in &res.steps {
                    if let Some(r) = st.links.get(&link_id) {
                        f_mn = f_mn.min(r.flow.abs()); f_mx = f_mx.max(r.flow.abs());
                        v_mn = v_mn.min(r.velocity.abs()); v_mx = v_mx.max(r.velocity.abs());
                        hl_mn = hl_mn.min(r.headloss.abs()); hl_mx = hl_mx.max(r.headloss.abs());
                        lk_mx = lk_mx.max(r.leakage.abs());
                        en_mx = en_mx.max(r.energy_kw);
                    }
                }
                ui.columns(2, |cols| {
                    kpi_tile_sub(&mut cols[0], palette, "Flow |Q|", format!("{:.2} {}", lr.flow.abs(), units.flow_unit()), format!("Min {f_mn:.2} · Max {f_mx:.2}"), palette.accent);
                    kpi_tile_sub(&mut cols[1], palette, "Velocity", format!("{:.2} {}", lr.velocity, units.velocity_unit()), format!("Min {v_mn:.2} · Max {v_mx:.2}"), palette.success);
                });
                ui.add_space(5.0_f32);
                ui.columns(2, |cols| {
                    let (hl_lbl, hl_unit) = if link_kind == LinkKind::Pipe {
                        ("Unit Headloss", units.headloss_unit())
                    } else if link_kind == LinkKind::Pump {
                        ("Pump Head", units.head_unit())
                    } else {
                        ("Headloss", units.head_unit())
                    };
                    kpi_tile_sub(&mut cols[0], palette, hl_lbl, format!("{:.2} {}", lr.headloss.abs(), hl_unit), format!("Min {hl_mn:.2} · Max {hl_mx:.2}"), palette.warning);
                    let st_text = match lr.status { 0 => "Closed", 2 => "Active", _ => "Open" };
                    kpi_tile(&mut cols[1], palette, "Status", st_text.into(), palette.text_primary);
                });
                if link_kind == LinkKind::Pump {
                    ui.add_space(5.0_f32);
                    let pwr_unit = if units.is_si() { "kW" } else { "hp" };
                    let (ps_lbl, ps_col) = match lr.pump_state {
                        0 => ("Exceeds Head", palette.danger),
                        2 => ("Closed", palette.text_muted),
                        3 => ("Open (Normal)", palette.success),
                        5 => ("Exceeds Flow", palette.warning),
                        _ => ("N/A", palette.text_muted),
                    };
                    ui.columns(2, |cols| {
                        kpi_tile_sub(&mut cols[0], palette, "Pump Power", format!("{:.2} {pwr_unit}", lr.energy_kw), format!("Max {en_mx:.2} {pwr_unit}"), palette.accent);
                        kpi_tile(&mut cols[1], palette, "Pump State", ps_lbl.into(), ps_col);
                    });
                } else if link_kind == LinkKind::Pipe && (model.options.favad_enabled || res.max_link_leakage > 1e-6 || lk_mx > 1e-6) {
                    ui.add_space(5.0_f32);
                    kpi_tile_sub(
                        ui,
                        palette,
                        "FAVAD Pipe Leakage",
                        format!("{:.3} {}", lr.leakage.abs(), units.flow_unit()),
                        format!("Max {lk_mx:.3} (EPANET 2.3)"),
                        if lr.leakage.abs() > 1e-6 { palette.warning } else { palette.text_muted },
                    );
                }
                ui.add_space(8.0_f32);
            }

            let is_pressure_valve = link_kind == LinkKind::Valve
                && matches!(model.links[idx].valve_type.as_str(), "PRV" | "PSV" | "PBV");
            let metric_id = egui::Id::new(("link_ts_metric_v10", link_kind == LinkKind::Valve, is_pressure_valve));
            let default_m = if is_pressure_valve {
                LinkChartMetric::ValvePressureBeforeAfter
            } else {
                LinkChartMetric::Flow
            };
            let mut metric = ui.ctx().data_mut(|d| *d.get_temp_mut_or(metric_id, default_m));
            if link_kind != LinkKind::Valve && metric == LinkChartMetric::ValvePressureBeforeAfter {
                metric = LinkChartMetric::Flow;
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new("Timeseries:").size(11.0_f32).strong().color(palette.text_secondary));
                egui::ComboBox::from_id_salt("link_ts_metric_cb")
                    .width(148.0_f32)
                    .selected_text(metric.label())
                    .show_ui(ui, |ui| {
                        if link_kind == LinkKind::Valve {
                            ui.selectable_value(
                                &mut metric,
                                LinkChartMetric::ValvePressureBeforeAfter,
                                LinkChartMetric::ValvePressureBeforeAfter.label(),
                            );
                        }
                        ui.selectable_value(&mut metric, LinkChartMetric::Flow, LinkChartMetric::Flow.label());
                        ui.selectable_value(&mut metric, LinkChartMetric::Velocity, LinkChartMetric::Velocity.label());
                        ui.selectable_value(&mut metric, LinkChartMetric::Headloss, LinkChartMetric::Headloss.label());
                    });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (btn_r, resp) = ui.allocate_exact_size(vec2(22.0_f32, 22.0_f32), Sense::click());
                    let bg = if resp.hovered() { palette.surface_hover } else { Color32::TRANSPARENT };
                    ui.painter().rect_filled(btn_r, Rounding::same(5.0_f32), bg);
                    crate::ui::icons::draw_icon(
                        ui.painter(),
                        btn_r.shrink(3.5_f32),
                        crate::ui::icons::ToolIcon::Fullscreen,
                        if resp.hovered() { palette.accent } else { palette.text_secondary },
                    );
                    if resp.on_hover_text("Buka Grafik Layar Penuh & Export (JPEG / PNG / PDF)").clicked() {
                        action.open_fullscreen_chart = Some(FullscreenChartTarget::Link {
                            link_id: link_id.clone(),
                            from_id: from_id.clone(),
                            to_id: to_id.clone(),
                            is_valve: link_kind == LinkKind::Valve,
                            valve_type: model.links[idx].valve_type.clone(),
                            metric,
                        });
                    }
                });
            });
            ui.ctx().data_mut(|d| d.insert_temp(metric_id, metric));
            ui.add_space(3.0_f32);

            if metric == LinkChartMetric::ValvePressureBeforeAfter && link_kind == LinkKind::Valve {
                let mut pts_before = Vec::with_capacity(res.steps.len());
                let mut pts_after = Vec::with_capacity(res.steps.len());
                for st in &res.steps {
                    if let (Some(na), Some(nb)) = (st.nodes.get(&from_id), st.nodes.get(&to_id)) {
                        pts_before.push(SeriesPoint { time_sec: st.time_sec, value: na.pressure });
                        pts_after.push(SeriesPoint { time_sec: st.time_sec, value: nb.pressure });
                    }
                }
                let lbl_a = format!("Before ({from_id})");
                let lbl_b = format!("After ({to_id})");
                let title = format!("{} Pressure Before vs After", model.links[idx].valve_type);
                if let Some(scrub) = draw_dual_time_series_chart(
                    ui,
                    palette,
                    &title,
                    units.pressure_unit(),
                    &lbl_a,
                    palette.warning,
                    &pts_before,
                    &lbl_b,
                    palette.accent,
                    &pts_after,
                    current_step,
                ) {
                    action.scrub_step = Some(scrub);
                }
            } else {
                let (chart_title, chart_unit, chart_col) = match metric {
                    LinkChartMetric::Flow => ("Flow |Q|", units.flow_unit(), palette.success),
                    LinkChartMetric::Velocity => ("Velocity", units.velocity_unit(), palette.accent),
                    LinkChartMetric::Headloss => ("Unit Headloss", units.headloss_unit(), palette.warning),
                    LinkChartMetric::ValvePressureBeforeAfter => ("Flow |Q|", units.flow_unit(), palette.success),
                };
                let pts: Vec<SeriesPoint> = res
                    .steps
                    .iter()
                    .filter_map(|st| {
                        st.links.get(&link_id).map(|lr| SeriesPoint {
                            time_sec: st.time_sec,
                            value: match metric {
                                LinkChartMetric::Flow | LinkChartMetric::ValvePressureBeforeAfter => lr.flow.abs(),
                                LinkChartMetric::Velocity => lr.velocity,
                                LinkChartMetric::Headloss => lr.headloss.abs(),
                            },
                        })
                    })
                    .collect();
                if let Some(scrub) = draw_time_series_chart(ui, palette, chart_title, chart_unit, chart_col, &pts, current_step) {
                    action.scrub_step = Some(scrub);
                }
            }
            ui.add_space(10.0_f32);
        }
    }

    let all_node_ids: Vec<String> = model.nodes.iter().map(|n| n.id.clone()).collect();
    let curve_ids: Vec<String> = model.curves.iter().map(|c| c.id.clone()).collect();
    let rough_unit = units.roughness_unit(&model.options.headloss);
    let map_len_opt: Option<f64> = {
        let l = &model.links[idx];
        let a = model.nodes.iter().find(|n| n.id == l.from);
        let b = model.nodes.iter().find(|n| n.id == l.to);
        if let (Some(na), Some(nb)) = (a, b) {
            let mut pts = Vec::with_capacity(l.vertices.len() + 2);
            pts.push((na.x, na.y));
            pts.extend_from_slice(&l.vertices);
            pts.push((nb.x, nb.y));
            Some(model.geo.polyline_length_in_units(&pts, units.is_si()).max(0.1_f64))
        } else {
            None
        }
    };

    section_card(ui, palette, |ui| {
        ui.label(RichText::new("Link Properties").size(12.5_f32).strong().color(palette.text_primary));
        ui.add_space(4.0_f32);
        let link = &mut model.links[idx];
        egui::Grid::new("link_props_grid").num_columns(2).spacing(vec2(10.0_f32, 6.0_f32)).show(ui, |ui| {
            ui.label(RichText::new("Start Node (Awal)").size(11.5_f32).color(palette.text_secondary));
            ui.horizontal(|ui| {
                let prev_from = link.from.clone();
                egui::ComboBox::from_id_salt("link_from_node_cb")
                    .width(105.0_f32)
                    .selected_text(&link.from)
                    .show_ui(ui, |ui| {
                        for nid in &all_node_ids {
                            if *nid != link.to {
                                ui.selectable_value(&mut link.from, nid.clone(), nid);
                            }
                        }
                    });
                if link.from != prev_from {
                    action.model_mutated = true;
                }
                if ui.small_button("Swap").on_hover_text("Tukar arah Node Awal <-> Node Akhir").clicked() {
                    std::mem::swap(&mut link.from, &mut link.to);
                    link.vertices.reverse();
                    action.model_mutated = true;
                }
            });
            ui.end_row();

            ui.label(RichText::new("End Node (Akhir)").size(11.5_f32).color(palette.text_secondary));
            let prev_to = link.to.clone();
            egui::ComboBox::from_id_salt("link_to_node_cb")
                .width(105.0_f32)
                .selected_text(&link.to)
                .show_ui(ui, |ui| {
                    for nid in &all_node_ids {
                        if *nid != link.from {
                            ui.selectable_value(&mut link.to, nid.clone(), nid);
                        }
                    }
                });
            if link.to != prev_to {
                action.model_mutated = true;
            }
            ui.end_row();
            if link.kind == LinkKind::Pipe {
                ui.label(RichText::new(format!("Length ({})", units.length_unit())).size(11.5_f32).color(palette.text_secondary));
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            !link.auto_length_map,
                            egui::DragValue::new(&mut link.length).speed(1.0).range(0.1..=100000.0).suffix(format!(" {}", units.length_unit())),
                        )
                        .changed()
                    {
                        action.model_mutated = true;
                    }
                    let map_active = link.auto_length_map;
                    let map_btn = egui::Button::new(
                        RichText::new("Map").size(10.0_f32).strong().color(if map_active { Color32::WHITE } else { palette.text_secondary }),
                    )
                    .fill(if map_active { palette.success } else { palette.panel_bg })
                    .stroke(Stroke::new(1.0_f32, if map_active { palette.success } else { palette.border }))
                    .rounding(Rounding::same(5.0_f32))
                    .min_size(vec2(38.0_f32, 20.0_f32));
                    if ui.add(map_btn).on_hover_text("Switch Auto Get Pipe Length from GIS Map untuk pipa ini").clicked() {
                        link.auto_length_map = !link.auto_length_map;
                        if link.auto_length_map {
                            if let Some(ml) = map_len_opt {
                                link.length = ml;
                                action.status_msg = Some(format!("Panjang {} dihitung dari peta: {:.1} {}", link.id, ml, units.length_unit()));
                            }
                        }
                        action.model_mutated = true;
                    }
                });
                ui.end_row();
                ui.label(RichText::new(format!("Diameter ({})", units.diameter_unit())).size(11.5_f32).color(palette.text_secondary));
                if ui.add(egui::DragValue::new(&mut link.diameter).speed(5.0).range(1.0..=5000.0).suffix(format!(" {}", units.diameter_unit()))).changed() {
                    action.model_mutated = true;
                }
                ui.end_row();
                ui.label(RichText::new(format!("Roughness ({rough_unit})")).size(11.5_f32).color(palette.text_secondary));
                if ui.add(egui::DragValue::new(&mut link.roughness).speed(1.0).range(0.001..=500.0).suffix(format!(" {rough_unit}"))).changed() {
                    action.model_mutated = true;
                }
                ui.end_row();
                ui.label(RichText::new("Minor Loss (K)").size(11.5_f32).color(palette.text_secondary));
                if ui.add(egui::DragValue::new(&mut link.minor_loss).speed(0.1).range(0.0..=100.0)).changed() {
                    action.model_mutated = true;
                }
                ui.end_row();
                ui.label(RichText::new("Initial Status").size(11.5_f32).color(palette.text_secondary));
                egui::ComboBox::from_id_salt("pipe_status_cb")
                    .selected_text(&link.status)
                    .show_ui(ui, |ui| {
                        for opt in ["Open", "Closed", "CV"] {
                            if ui.selectable_label(link.status == opt, opt).clicked() {
                                link.status = opt.to_string();
                                action.model_mutated = true;
                            }
                        }
                    });
                ui.end_row();
            } else if link.kind == LinkKind::Pump {
                ui.label(RichText::new("Pump Curve").size(11.5_f32).color(palette.text_secondary));
                let cur_curve = {
                    let parts: Vec<&str> = link.pump_params.split_whitespace().collect();
                    if parts.len() >= 2 && parts[0].eq_ignore_ascii_case("HEAD") {
                        format!("HEAD {}", parts[1])
                    } else if link.pump_params.trim().is_empty() {
                        "No Curve".to_string()
                    } else {
                        link.pump_params.clone()
                    }
                };
                ui.horizontal(|ui| {
                    let selected_curve_id = {
                        let parts: Vec<&str> = link.pump_params.split_whitespace().collect();
                        if parts.len() >= 2 && parts[0].eq_ignore_ascii_case("HEAD") {
                            parts[1].to_string()
                        } else {
                            String::new()
                        }
                    };
                    egui::ComboBox::from_id_salt("pump_curve_cb")
                        .width(110.0_f32)
                        .selected_text(&cur_curve)
                        .show_ui(ui, |ui| {
                            for cid in &curve_ids {
                                let target = format!("HEAD {cid}");
                                if ui.selectable_label(link.pump_params.eq_ignore_ascii_case(&target), &target).clicked() {
                                    link.pump_params = target;
                                    action.model_mutated = true;
                                }
                            }
                        });
                    if ui
                        .small_button(RichText::new("Edit").color(palette.accent_text))
                        .on_hover_text("Buka & edit Pump Curve ini di Operational Data")
                        .clicked()
                    {
                        action.open_edit_curve = Some(selected_curve_id);
                    }
                });
                ui.end_row();
            } else if link.kind == LinkKind::Valve {
                ui.label(RichText::new("Valve Type").size(11.5_f32).color(palette.text_secondary));
                egui::ComboBox::from_id_salt("valve_type_cb")
                    .width(168.0_f32)
                    .selected_text(valve_type_label(&link.valve_type))
                    .show_ui(ui, |ui| {
                        for opt in ["PRV", "PSV", "PBV", "FCV", "TCV", "GPV"] {
                            if ui.selectable_label(link.valve_type == opt, valve_type_label(opt)).clicked() {
                                link.valve_type = opt.to_string();
                                action.model_mutated = true;
                            }
                        }
                    });
                ui.end_row();
                ui.label(RichText::new(format!("Diameter ({})", units.diameter_unit())).size(11.5_f32).color(palette.text_secondary));
                if ui.add(egui::DragValue::new(&mut link.diameter).speed(5.0).range(1.0..=5000.0).suffix(format!(" {}", units.diameter_unit()))).changed() {
                    action.model_mutated = true;
                }
                ui.end_row();
                let set_unit = match link.valve_type.as_str() {
                    "FCV" => units.flow_unit(),
                    "TCV" => "K",
                    "GPV" => "curve",
                    _ => units.pressure_unit(),
                };
                if link.valve_type.eq_ignore_ascii_case("GPV") {
                    ui.label(RichText::new("Headloss Curve").size(11.5_f32).color(palette.text_secondary));
                    ui.horizontal(|ui| {
                        let cur_vc = if link.valve_curve.trim().is_empty() { "Pilih Curve".to_string() } else { link.valve_curve.clone() };
                        egui::ComboBox::from_id_salt("gpv_curve_cb")
                            .width(110.0_f32)
                            .selected_text(&cur_vc)
                            .show_ui(ui, |ui| {
                                for cid in &curve_ids {
                                    if ui.selectable_label(link.valve_curve == *cid, cid).clicked() {
                                        link.valve_curve = cid.clone();
                                        action.model_mutated = true;
                                    }
                                }
                            });
                        if ui.small_button(RichText::new("Edit").color(palette.accent_text)).clicked() {
                            action.open_edit_curve = Some(link.valve_curve.clone());
                        }
                    });
                    ui.end_row();
                } else {
                    ui.label(RichText::new(format!("Setting ({set_unit})")).size(11.5_f32).color(palette.text_secondary));
                    if ui.add(egui::DragValue::new(&mut link.valve_setting).speed(0.5).suffix(format!(" {set_unit}"))).changed() {
                        action.model_mutated = true;
                    }
                    ui.end_row();
                }

                if link.valve_type.eq_ignore_ascii_case("PRV") {
                    if let Some(step) = results.and_then(|r| r.step(current_step)) {
                        if let (Some(na), Some(nb)) = (step.nodes.get(&link.from), step.nodes.get(&link.to)) {
                            if na.pressure > 0.1_f64 {
                                let red_pct = ((na.pressure - nb.pressure) / na.pressure) * 100.0_f64;
                                ui.label(RichText::new("Actual Reduce").size(11.5_f32).color(palette.text_secondary));
                                badge(
                                    ui,
                                    &format!("{red_pct:.1}%"),
                                    palette.accent_soft,
                                    palette.accent_text,
                                );
                                ui.end_row();
                            }
                        }
                    }
                }
            }
        });
    });

    ui.add_space(8.0_f32);
    let defs = model.custom_attr_defs.clone();
    draw_custom_attrs_editor(ui, palette, &defs, &mut model.links[idx].custom_attrs, action);
}

#[allow(clippy::too_many_arguments)]
fn draw_customer_inspector(
    ui: &mut Ui,
    palette: &Palette,
    model: &mut NetworkModel,
    idx: usize,
    dem: Option<&DemLayer>,
    results: Option<&SimulationResults>,
    current_step: usize,
    action: &mut InspectorAction,
) {
    let units = results.map(|r| r.units).unwrap_or(model.options.units);
    let cp_id = model.customers[idx].id.clone();

    ui.horizontal(|ui| {
        badge(ui, "Customer Point", palette.accent_soft, palette.customer);
        ui.label(RichText::new(&cp_id).size(16.0_f32).strong().color(palette.text_primary));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(RichText::new("Delete").size(11.0_f32).color(palette.danger)).clicked() {
                action.delete_selection = true;
            }
        });
    });

    ui.add_space(4.0_f32);
    if ui.checkbox(&mut model.customers[idx].active, "Active Customer Point").changed() {
        action.model_mutated = true;
    }

    // Live Hydraulic Evaluation (Flow & Residual Pressure at Customer Point, treated like a Junction!)
    let flow_q = units.convert_daily_demand(model.customers[idx].demand_per_day);
    let connected_head = model.customers[idx]
        .connected_node_id
        .as_deref()
        .and_then(|nid| results.and_then(|r| r.step(current_step)).and_then(|s| s.nodes.get(nid)))
        .map(|nr| nr.head);
    let residual_p = connected_head.map(|h| h - model.customers[idx].elevation);

    ui.add_space(6.0_f32);
    ui.columns(2, |cols| {
        kpi_tile(
            &mut cols[0],
            palette,
            "Sisa Tekan (Residual P)",
            residual_p
                .map(|p| format!("{} {}", fmt_num_sep(p, 2), units.pressure_unit()))
                .unwrap_or_else(|| "—".into()),
            match residual_p {
                Some(p) if p < 0.0_f64 => palette.danger,
                Some(_) => palette.accent,
                None => palette.text_muted,
            },
        );
        kpi_tile(
            &mut cols[1],
            palette,
            "Evaluasi Debit (Q)",
            format!("{} {}", fmt_num_sep(flow_q, 3), units.flow_unit()),
            palette.success,
        );
    });

    ui.add_space(6.0_f32);
    section_card(ui, palette, |ui| {
        ui.label(RichText::new("Elevation, Demand & Allocation").size(12.5_f32).strong().color(palette.text_primary));
        ui.add_space(4.0_f32);
        let cp_pattern_ids: Vec<String> = model.patterns.iter().map(|p| p.id.clone()).collect();
        let cp = &mut model.customers[idx];
        egui::Grid::new("cp_grid").num_columns(2).spacing(vec2(10.0_f32, 6.0_f32)).show(ui, |ui| {
            ui.label(RichText::new(format!("Elevation ({})", units.head_unit())).size(11.5_f32).color(palette.text_secondary));
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        !(cp.auto_elev_dem && dem.is_some()),
                        egui::DragValue::new(&mut cp.elevation).speed(0.2).suffix(format!(" {}", units.head_unit())),
                    )
                    .changed()
                {
                    action.model_mutated = true;
                }
                let dem_active = cp.auto_elev_dem;
                let dem_btn = egui::Button::new(
                    RichText::new("DEM").size(10.0_f32).strong().color(if dem_active { Color32::WHITE } else { palette.text_secondary }),
                )
                .fill(if dem_active { palette.accent } else { palette.panel_bg })
                .stroke(Stroke::new(1.0_f32, if dem_active { palette.accent } else { palette.border }))
                .rounding(Rounding::same(5.0_f32))
                .min_size(vec2(38.0_f32, 20.0_f32));
                if ui.add(dem_btn).on_hover_text("Switch Auto Get Elevation from DEM untuk customer ini").clicked() {
                    cp.auto_elev_dem = !cp.auto_elev_dem;
                    if cp.auto_elev_dem {
                        if let Some(e) = dem.and_then(|d| d.sample(cp.x, cp.y)) {
                            cp.elevation = e;
                        }
                    }
                    action.model_mutated = true;
                }
            });
            ui.end_row();

            ui.label(RichText::new(format!("Demand ({})", units.daily_demand_unit())).size(11.5_f32).color(palette.text_secondary));
            if ui.add(egui::DragValue::new(&mut cp.demand_per_day).speed(100.0).range(0.0..=1e9).suffix(format!(" {}", units.daily_demand_unit()))).changed() {
                action.model_mutated = true;
            }
            ui.end_row();

            ui.label(RichText::new("Demand Pattern").size(11.5_f32).color(palette.text_secondary));
            let cp_pat_disp = if cp.pattern.trim().is_empty() { "No Pattern".to_string() } else { cp.pattern.clone() };
            egui::ComboBox::from_id_salt("cp_pat_cb")
                .width(124.0_f32)
                .selected_text(&cp_pat_disp)
                .show_ui(ui, |ui| {
                    if ui.selectable_label(cp.pattern.trim().is_empty(), "No Pattern").clicked() {
                        cp.pattern.clear();
                        action.model_mutated = true;
                    }
                    for pid in &cp_pattern_ids {
                        if ui.selectable_label(cp.pattern == *pid, pid).clicked() {
                            cp.pattern = pid.clone();
                            action.model_mutated = true;
                        }
                    }
                });
            ui.end_row();

            ui.label(RichText::new("Connected Pipe").size(11.5_f32).color(palette.text_secondary));
            ui.label(cp.connected_link_id.as_deref().unwrap_or("—"));
            ui.end_row();

            ui.label(RichText::new("Assigned Junction").size(11.5_f32).color(palette.text_secondary));
            ui.label(cp.connected_node_id.as_deref().unwrap_or("Unallocated"));
            ui.end_row();

            if let Some(h) = connected_head {
                ui.label(RichText::new(format!("Node Head ({})", units.head_unit())).size(11.5_f32).color(palette.text_secondary));
                ui.label(RichText::new(format!("{} {}", fmt_num_sep(h, 2), units.head_unit())).monospace());
                ui.end_row();
            }
        });

        ui.add_space(8.0_f32);
        ui.horizontal(|ui| {
            if ui.button(RichText::new("Disconnect (Shift+D)").size(11.5_f32).color(palette.danger)).clicked() {
                action.disconnect_customer = true;
            }
            if ui.button("Re-Allocate All").clicked() {
                action.run_allocation = true;
            }
        });
    });

    ui.add_space(8.0_f32);
    let defs = model.custom_attr_defs.clone();
    draw_custom_attrs_editor(ui, palette, &defs, &mut model.customers[idx].custom_attrs, action);
}
fn draw_custom_attrs_editor(
    ui: &mut Ui,
    palette: &Palette,
    defs: &[crate::model::network::CustomAttributeDef],
    map: &mut std::collections::BTreeMap<String, String>,
    action: &mut InspectorAction,
) {
    section_card(ui, palette, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Custom Attributes").size(12.5_f32).strong().color(palette.text_primary));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Manage...").clicked() {
                    action.open_custom_attrs = true;
                }
            });
        });
        ui.add_space(4.0_f32);
        if defs.is_empty() {
            ui.label(RichText::new("Belum ada Custom Attribute.").size(11.0_f32).color(palette.text_muted));
            return;
        }
        egui::Grid::new("custom_attr_grid").num_columns(2).spacing(vec2(10.0_f32, 5.0_f32)).show(ui, |ui| {
            for def in defs {
                ui.label(RichText::new(format!("{} ({})", def.name, def.attr_type.label())).size(11.0_f32).color(palette.text_secondary));
                let entry = map.entry(def.name.clone()).or_insert_with(|| def.default_value.clone());
                if ui.add(egui::TextEdit::singleline(entry).desired_width(120.0_f32)).changed() {
                    if def.attr_type == CustomAttrType::Number {
                        entry.retain(|c| c.is_ascii_digit() || c == '.' || c == '-');
                    }
                    action.model_mutated = true;
                }
                ui.end_row();
            }
        });
    });
}

fn draw_scenarios_tab(
    ui: &mut Ui,
    palette: &Palette,
    doc: &ProjectDocument,
    new_name: &mut String,
    new_desc: &mut String,
    action: &mut InspectorAction,
) {
    ui.label(RichText::new("Scenario Manager").size(14.5_f32).strong().color(palette.text_primary));
    ui.label(
        RichText::new("Uji alternatif desain (tutup katup, ganti diameter, proyeksi 10 thn) tanpa duplikasi file .inp.")
            .size(11.0_f32)
            .color(palette.text_secondary),
    );
    ui.add_space(8.0_f32);

    section_card(ui, palette, |ui| {
        ui.label(RichText::new("Buat Cabang Skenario Baru").size(12.0_f32).strong().color(palette.text_primary));
        ui.add_space(4.0_f32);
        ui.add(egui::TextEdit::singleline(new_name).hint_text("Nama skenario (mis. Proyeksi 2035)").desired_width(f32::INFINITY));
        ui.add(egui::TextEdit::singleline(new_desc).hint_text("Catatan singkat (opsional)").desired_width(f32::INFINITY));
        ui.add_space(4.0_f32);
        if ui.button(RichText::new("+ Branch dari Skenario Aktif").strong().color(palette.accent)).clicked() {
            let name = if new_name.trim().is_empty() {
                format!("Scenario {}", doc.scenarios.len())
            } else {
                new_name.trim().to_string()
            };
            action.create_scenario = Some((name, new_desc.trim().to_string()));
            new_name.clear();
            new_desc.clear();
        }
    });

    ui.add_space(10.0_f32);

    for (idx, sc) in doc.scenarios.iter().enumerate() {
        let is_active = idx == doc.active_scenario;
        Frame::none()
            .fill(if is_active { palette.accent_soft } else { palette.surface_bg })
            .stroke(Stroke::new(
                if is_active { 1.4_f32 } else { 1.0_f32 },
                if is_active { palette.accent } else { palette.border },
            ))
            .rounding(Rounding::same(8.0_f32))
            .inner_margin(Margin::same(9.0_f32))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let prefix = if idx == 0 { "[Base] " } else { "[Scen] " };
                    ui.label(
                        RichText::new(format!("{prefix}{}", sc.name))
                            .size(12.5_f32)
                            .strong()
                            .color(if is_active { palette.accent_text } else { palette.text_primary }),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !is_active && ui.small_button("Switch").clicked() {
                            action.switch_scenario = Some(idx);
                        }
                        if idx > 0 {
                            if ui.small_button(RichText::new("X").color(palette.danger)).clicked() {
                                action.delete_scenario = Some(idx);
                            }

                        }
                    });
                });
                if !sc.description.is_empty() {
                    ui.label(RichText::new(&sc.description).size(10.5_f32).color(palette.text_secondary));
                }
                if let Some(sum) = &sc.last_summary {
                    let u = sc.model.options.units;
                    ui.label(
                        RichText::new(format!(
                            "Pmin: {:.1}{} · Vmax: {:.2}{} · NegP: {}",
                            sum.min_pressure,
                            u.pressure_unit(),
                            sum.max_velocity,
                            u.velocity_unit(),
                            sum.neg_pressure_nodes
                        ))
                        .size(10.5_f32)
                        .monospace()
                        .color(palette.text_secondary),
                    );
                }
            });
        ui.add_space(5.0_f32);
    }

    if doc.active_scenario > 0 {
        if let (Some(base), Some(cur)) = (
            doc.scenarios[0].last_summary.as_ref(),
            doc.scenarios[doc.active_scenario].last_summary.as_ref(),
        ) {
            ui.add_space(6.0_f32);
            section_card(ui, palette, |ui| {
                ui.label(RichText::new("Delta vs Baseline").size(12.0_f32).strong().color(palette.text_primary));
                ui.add_space(4.0_f32);
                let dp = cur.min_pressure - base.min_pressure;
                let dv = cur.max_velocity - base.max_velocity;
                let dq = cur.total_demand - base.total_demand;
                egui::Grid::new("sc_cmp_grid").num_columns(3).spacing(vec2(8.0_f32, 4.0_f32)).show(ui, |ui| {
                    ui.label(RichText::new("Metric").strong().size(10.5_f32));
                    ui.label(RichText::new("Baseline").strong().size(10.5_f32));
                    ui.label(RichText::new("Delta").strong().size(10.5_f32));
                    ui.end_row();
                    ui.label("Min Press");
                    ui.label(format!("{:.2}", base.min_pressure));
                    ui.label(RichText::new(format!("{dp:+.2}")).color(if dp >= 0.0 { palette.success } else { palette.danger }));
                    ui.end_row();
                    ui.label("Max Vel");
                    ui.label(format!("{:.2}", base.max_velocity));
                    ui.label(RichText::new(format!("{dv:+.2}")).color(if dv <= 0.0 { palette.success } else { palette.warning }));
                    ui.end_row();
                    ui.label("Demand");
                    ui.label(format!("{:.2}", base.total_demand));
                    ui.label(format!("{dq:+.2}"));
                    ui.end_row();
                });
            });
        }
    }
}

fn draw_gradient_bar(ui: &mut Ui, palette: &Palette, lo: f64, hi: f64, unit: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0_f32), Sense::hover());
    let bar = Rect::from_min_size(rect.min, vec2(rect.width(), 8.0_f32));
    let steps = 28usize;
    let sw = bar.width() / steps as f32;
    for i in 0..steps {
        let t = i as f32 / (steps - 1) as f32;
        let seg = Rect::from_min_size(pos2(bar.left() + i as f32 * sw, bar.top()), vec2(sw + 0.6_f32, bar.height()));
        ui.painter().rect_filled(seg, Rounding::ZERO, ramp_color(t));
    }
    ui.painter().rect_stroke(bar, Rounding::same(3.0_f32), Stroke::new(1.0_f32, palette.border));

    let font = FontId::monospace(9.5_f32);
    ui.painter().text(pos2(bar.left(), bar.bottom() + 2.0_f32), Align2::LEFT_TOP, format!("{lo:.1}"), font.clone(), palette.text_muted);
    ui.painter().text(pos2(bar.center().x, bar.bottom() + 2.0_f32), Align2::CENTER_TOP, format!("{:.1} {unit}", (lo + hi) * 0.5), font.clone(), palette.text_muted);
    ui.painter().text(pos2(bar.right(), bar.bottom() + 2.0_f32), Align2::RIGHT_TOP, format!("{hi:.1}"), font, palette.text_muted);
}


#[allow(clippy::too_many_arguments)]
fn draw_group_edit_inspector(
    ui: &mut Ui,
    palette: &Palette,
    model: &mut NetworkModel,
    dem: Option<&DemLayer>,
    selection: &mut Selection,
    group: &mut GroupSelection,
    ge: &mut GroupEditState,
    action: &mut InspectorAction,
) {
    let units = model.options.units;

    ui.horizontal(|ui| {
        badge(ui, &format!("Group ({})", group.total_count()), palette.accent_soft, palette.accent_text);
        ui.label(RichText::new("Group Edit").size(15.5_f32).strong().color(palette.text_primary));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.small_button(RichText::new("Clear").color(palette.text_secondary)).clicked() {
                group.clear();
                *selection = Selection::None;
            }
        });
    });

    ui.add_space(6.0_f32);
    ui.columns(3, |cols| {
        kpi_tile(&mut cols[0], palette, "Nodes", group.nodes.len().to_string(), palette.accent);
        kpi_tile(&mut cols[1], palette, "Links", group.links.len().to_string(), palette.success);
        kpi_tile(&mut cols[2], palette, "Customers", group.customers.len().to_string(), palette.customer);
    });

    ui.add_space(6.0_f32);
    ui.horizontal_wrapped(|ui| {
        if !group.nodes.is_empty() && (!group.links.is_empty() || !group.customers.is_empty()) {
            if ui.small_button("Nodes Only").clicked() {
                group.clear_links();
                group.clear_customers();
                ge.target = GroupEditTarget::Nodes;
            }
        }
        if !group.links.is_empty() && (!group.nodes.is_empty() || !group.customers.is_empty()) {
            if ui.small_button("Links Only").clicked() {
                group.clear_nodes();
                group.clear_customers();
                ge.target = GroupEditTarget::Links;
            }
        }
        if ui.small_button("All Nodes").on_hover_text("Pilih semua node di peta").clicked() {
            group.set_nodes(0..model.nodes.len());
            ge.target = GroupEditTarget::Nodes;
        }
        if ui.small_button("All Pipes").on_hover_text("Pilih semua pipa di peta").clicked() {
            group.set_links(
                model
                    .links
                    .iter()
                    .enumerate()
                    .filter(|(_, l)| l.kind == LinkKind::Pipe)
                    .map(|(i, _)| i),
            );
            ge.target = GroupEditTarget::Links;
        }
    });

    ui.add_space(8.0_f32);

    if ge.target == GroupEditTarget::Nodes && group.nodes.is_empty() && !group.links.is_empty() {
        ge.target = GroupEditTarget::Links;
    } else if ge.target == GroupEditTarget::Links && group.links.is_empty() && !group.nodes.is_empty() {
        ge.target = GroupEditTarget::Nodes;
    } else if ge.target == GroupEditTarget::Customers && group.customers.is_empty() {
        if !group.nodes.is_empty() {
            ge.target = GroupEditTarget::Nodes;
        } else if !group.links.is_empty() {
            ge.target = GroupEditTarget::Links;
        }
    }

    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut ge.target, GroupEditTarget::Nodes, format!("Nodes ({})", group.nodes.len()));
        ui.selectable_value(&mut ge.target, GroupEditTarget::Links, format!("Links ({})", group.links.len()));
        ui.selectable_value(&mut ge.target, GroupEditTarget::Customers, format!("Cust ({})", group.customers.len()));
        ui.selectable_value(&mut ge.target, GroupEditTarget::CustomAttrs, "Topology & Attr");
    });

    ui.add_space(6.0_f32);

    match ge.target {
        GroupEditTarget::Nodes => {
            if group.nodes.is_empty() {
                section_card(ui, palette, |ui| {
                    ui.label(RichText::new("Tidak ada Node dalam seleksi grup.").size(11.5_f32).color(palette.text_muted));
                });
            } else {
                section_card(ui, palette, |ui| {
                    ui.label(RichText::new("Batch Math — Edit Parameter Node").size(12.5_f32).strong().color(palette.text_primary));
                    ui.add_space(4.0_f32);

                    egui::Grid::new("grp_node_math_grid")
                        .num_columns(2)
                        .spacing(vec2(8.0_f32, 6.0_f32))
                        .show(ui, |ui| {
                            ui.label(RichText::new("Parameter").size(11.5_f32).color(palette.text_secondary));
                            let qtype = model.options.quality_type;
                            egui::ComboBox::from_id_salt("grp_node_field_cb")
                                .width(178.0_f32)
                                .selected_text(ge.node_field.label_with_unit(units, qtype))
                                .show_ui(ui, |ui| {
                                    for &f in NodeBatchField::all() {
                                        ui.selectable_value(&mut ge.node_field, f, f.label_with_unit(units, qtype));
                                    }
                                });
                            ui.end_row();

                            ui.label(RichText::new("Operasi").size(11.5_f32).color(palette.text_secondary));
                            ui.horizontal(|ui| {
                                for &op in MathOp::all() {
                                    let active = ge.node_op == op;
                                    let btn = egui::Button::new(
                                        RichText::new(op.symbol())
                                            .strong()
                                            .size(13.0_f32)
                                            .color(if active { Color32::WHITE } else { palette.text_primary }),
                                    )
                                    .fill(if active { palette.accent } else { palette.panel_bg })
                                    .rounding(Rounding::same(5.0_f32))
                                    .min_size(vec2(28.0_f32, 24.0_f32));
                                    if ui.add(btn).on_hover_text(op.label()).clicked() {
                                        ge.node_op = op;
                                    }
                                }
                            });
                            ui.end_row();

                            ui.label(RichText::new("Nilai").size(11.5_f32).color(palette.text_secondary));
                            ui.add(egui::DragValue::new(&mut ge.node_val).speed(0.1).max_decimals(4));
                            ui.end_row();
                        });

                    let cur_vals: Vec<f64> = group
                        .nodes
                        .iter()
                        .filter_map(|&idx| model.nodes.get(idx).and_then(|n| ge.node_field.read(n)))
                        .collect();
                    let next_vals: Vec<f64> = cur_vals
                        .iter()
                        .filter_map(|&v| ge.node_op.apply(v, ge.node_val).map(|nv| ge.node_field.clamp_preview(nv)))
                        .collect();

                    ui.add_space(6.0_f32);
                    draw_batch_preview_box(ui, palette, cur_vals.len(), &cur_vals, &next_vals, ge.node_op, ge.node_val);
                    ui.add_space(6.0_f32);

                    let can_apply = !cur_vals.is_empty() && !(ge.node_op == MathOp::Div && ge.node_val.abs() < 1e-12_f64);
                    let apply_btn = egui::Button::new(
                        RichText::new(format!("Apply ({} {:.3}) ke {} Node", ge.node_op.symbol(), ge.node_val, cur_vals.len()))
                            .strong()
                            .color(Color32::WHITE),
                    )
                    .fill(palette.accent)
                    .stroke(Stroke::NONE)
                    .rounding(Rounding::same(7.0_f32))
                    .min_size(vec2(ui.available_width(), 28.0_f32));

                    if ui.add_enabled(can_apply, apply_btn).clicked() {
                        let mut updated = 0usize;
                        for &idx in &group.nodes {
                            if let Some(n) = model.nodes.get_mut(idx) {
                                if let Some(cur) = ge.node_field.read(n) {
                                    if let Some(nv) = ge.node_op.apply(cur, ge.node_val) {
                                        if ge.node_field.write(n, nv) {
                                            updated += 1;
                                        }
                                    }
                                }
                            }
                        }
                        if updated > 0 {
                            action.model_mutated = true;
                            action.status_msg = Some(format!(
                                "Group Edit: {} diperbarui ({} {:.3}) pada {} node.",
                                ge.node_field.label(),
                                ge.node_op.symbol(),
                                ge.node_val,
                                updated
                            ));
                        }
                    }
                });

                ui.add_space(8.0_f32);
                section_card(ui, palette, |ui| {
                    ui.label(RichText::new("Batch Demand Pattern (Junctions)").size(12.0_f32).strong().color(palette.text_primary));
                    ui.add_space(4.0_f32);
                    let pat_ids: Vec<String> = model.patterns.iter().map(|p| p.id.clone()).collect();
                    let cur_pat_lbl = if ge.node_pattern.trim().is_empty() { "No Pattern".to_string() } else { ge.node_pattern.clone() };
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt("grp_node_pat_cb")
                            .width(140.0_f32)
                            .selected_text(&cur_pat_lbl)
                            .show_ui(ui, |ui| {
                                if ui.selectable_label(ge.node_pattern.trim().is_empty(), "No Pattern").clicked() {
                                    ge.node_pattern.clear();
                                }
                                for pid in &pat_ids {
                                    ui.selectable_value(&mut ge.node_pattern, pid.clone(), pid);
                                }
                            });
                        if ui.button("Set Pattern").clicked() {
                            let mut cnt = 0usize;
                            for &idx in &group.nodes {
                                if let Some(n) = model.nodes.get_mut(idx) {
                                    if n.kind == NodeKind::Junction {
                                        n.demand_pattern = ge.node_pattern.trim().to_string();
                                        cnt += 1;
                                    }
                                }
                            }
                            if cnt > 0 {
                                action.model_mutated = true;
                                action.status_msg = Some(format!("Pattern diatur pada {cnt} junction."));
                            }
                        }
                    });
                });

                ui.add_space(8.0_f32);
                section_card(ui, palette, |ui| {
                    let on_cnt = group.nodes.iter().filter(|&&i| model.nodes.get(i).map(|n| n.auto_elev_dem).unwrap_or(false)).count();
                    ui.label(RichText::new(format!("Batch Auto-Elevation dari DEM ({on_cnt}/{} ON)", group.nodes.len())).size(12.0_f32).strong().color(palette.text_primary));
                    ui.add_space(4.0_f32);
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(RichText::new("DEM Auto-Elev: ON & Sample").strong().color(palette.accent_text)).clicked() {
                            let mut sampled = 0usize;
                            for &idx in &group.nodes {
                                if let Some(n) = model.nodes.get_mut(idx) {
                                    n.auto_elev_dem = true;
                                    if let Some(e) = dem.and_then(|d| d.sample(n.x, n.y)) {
                                        n.elevation = e;
                                        sampled += 1;
                                    }
                                }
                            }
                            action.model_mutated = true;
                            action.status_msg = Some(if dem.is_some() {
                                format!("DEM Auto-Elev ON pada {} node ({sampled} elevasi diperbarui).", group.nodes.len())
                            } else {
                                format!("DEM Auto-Elev ON pada {} node (muat DEM di tab Map).", group.nodes.len())
                            });
                        }
                        if ui.button("OFF (Manual)").clicked() {
                            for &idx in &group.nodes {
                                if let Some(n) = model.nodes.get_mut(idx) { n.auto_elev_dem = false; }
                            }
                            action.model_mutated = true;
                            action.status_msg = Some(format!("DEM Auto-Elev OFF pada {} node.", group.nodes.len()));
                        }
                    });
                });
            }
        }
        GroupEditTarget::Links => {
            if group.links.is_empty() {
                section_card(ui, palette, |ui| {
                    ui.label(RichText::new("Tidak ada Pipe/Link dalam seleksi grup.").size(11.5_f32).color(palette.text_muted));
                });
            } else {
                section_card(ui, palette, |ui| {
                    ui.label(RichText::new("Batch Math — Edit Parameter Pipe / Link").size(12.5_f32).strong().color(palette.text_primary));
                    ui.add_space(4.0_f32);

                    egui::Grid::new("grp_link_math_grid")
                        .num_columns(2)
                        .spacing(vec2(8.0_f32, 6.0_f32))
                        .show(ui, |ui| {
                            ui.label(RichText::new("Parameter").size(11.5_f32).color(palette.text_secondary));
                            let hl_formula = model.options.headloss.clone();
                            egui::ComboBox::from_id_salt("grp_link_field_cb")
                                .width(178.0_f32)
                                .selected_text(ge.link_field.label_with_unit(units, &hl_formula))
                                .show_ui(ui, |ui| {
                                    for &f in LinkBatchField::all() {
                                        ui.selectable_value(&mut ge.link_field, f, f.label_with_unit(units, &hl_formula));
                                    }
                                });
                            ui.end_row();

                            ui.label(RichText::new("Operasi").size(11.5_f32).color(palette.text_secondary));
                            ui.horizontal(|ui| {
                                for &op in MathOp::all() {
                                    let active = ge.link_op == op;
                                    let btn = egui::Button::new(
                                        RichText::new(op.symbol())
                                            .strong()
                                            .size(13.0_f32)
                                            .color(if active { Color32::WHITE } else { palette.text_primary }),
                                    )
                                    .fill(if active { palette.accent } else { palette.panel_bg })
                                    .rounding(Rounding::same(5.0_f32))
                                    .min_size(vec2(28.0_f32, 24.0_f32));
                                    if ui.add(btn).on_hover_text(op.label()).clicked() {
                                        ge.link_op = op;
                                    }
                                }
                            });
                            ui.end_row();

                            ui.label(RichText::new("Nilai").size(11.5_f32).color(palette.text_secondary));
                            ui.add(egui::DragValue::new(&mut ge.link_val).speed(1.0).max_decimals(4));
                            ui.end_row();
                        });

                    let cur_vals: Vec<f64> = group
                        .links
                        .iter()
                        .filter_map(|&idx| model.links.get(idx).and_then(|l| ge.link_field.read(l)))
                        .collect();
                    let next_vals: Vec<f64> = cur_vals
                        .iter()
                        .filter_map(|&v| ge.link_op.apply(v, ge.link_val).map(|nv| ge.link_field.clamp_preview(nv)))
                        .collect();

                    ui.add_space(6.0_f32);
                    draw_batch_preview_box(ui, palette, cur_vals.len(), &cur_vals, &next_vals, ge.link_op, ge.link_val);
                    ui.add_space(6.0_f32);

                    let can_apply = !cur_vals.is_empty() && !(ge.link_op == MathOp::Div && ge.link_val.abs() < 1e-12_f64);
                    let apply_btn = egui::Button::new(
                        RichText::new(format!("Apply ({} {:.3}) ke {} Link", ge.link_op.symbol(), ge.link_val, cur_vals.len()))
                            .strong()
                            .color(Color32::WHITE),
                    )
                    .fill(palette.success)
                    .stroke(Stroke::NONE)
                    .rounding(Rounding::same(7.0_f32))
                    .min_size(vec2(ui.available_width(), 28.0_f32));

                    if ui.add_enabled(can_apply, apply_btn).clicked() {
                        let mut updated = 0usize;
                        for &idx in &group.links {
                            if let Some(l) = model.links.get_mut(idx) {
                                if let Some(cur) = ge.link_field.read(l) {
                                    if let Some(nv) = ge.link_op.apply(cur, ge.link_val) {
                                        if ge.link_field.write(l, nv) {
                                            updated += 1;
                                        }
                                    }
                                }
                            }
                        }
                        if updated > 0 {
                            action.model_mutated = true;
                            action.status_msg = Some(format!(
                                "Group Edit: {} diperbarui ({} {:.3}) pada {} link.",
                                ge.link_field.label(),
                                ge.link_op.symbol(),
                                ge.link_val,
                                updated
                            ));
                        }
                    }
                });

                ui.add_space(8.0_f32);
                section_card(ui, palette, |ui| {
                    ui.label(RichText::new("Batch Pipe Status / Valve Type").size(12.0_f32).strong().color(palette.text_primary));
                    ui.add_space(4.0_f32);
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt("grp_pipe_status_cb")
                            .width(105.0_f32)
                            .selected_text(&ge.link_status)
                            .show_ui(ui, |ui| {
                                for s in ["Open", "Closed", "CV"] {
                                    ui.selectable_value(&mut ge.link_status, s.to_string(), s);
                                }
                            });
                        if ui.button("Set Pipe Status").clicked() {
                            let mut cnt = 0usize;
                            for &idx in &group.links {
                                if let Some(l) = model.links.get_mut(idx) {
                                    if l.kind == LinkKind::Pipe {
                                        l.status = ge.link_status.clone();
                                        cnt += 1;
                                    }
                                }
                            }
                            if cnt > 0 {
                                action.model_mutated = true;
                                action.status_msg = Some(format!("Status {} diterapkan pada {cnt} pipa.", ge.link_status));
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt("grp_valve_type_cb")
                            .width(168.0_f32)
                            .selected_text(valve_type_label(&ge.valve_type))
                            .show_ui(ui, |ui| {
                                for s in ["PRV", "PSV", "PBV", "FCV", "TCV", "GPV"] {
                                    ui.selectable_value(&mut ge.valve_type, s.to_string(), valve_type_label(s));
                                }
                            });
                        if ui.button("Set Valve Type").clicked() {
                            let mut cnt = 0usize;
                            for &idx in &group.links {
                                if let Some(l) = model.links.get_mut(idx) {
                                    if l.kind == LinkKind::Valve {
                                        l.valve_type = ge.valve_type.clone();
                                        cnt += 1;
                                    }
                                }
                            }
                            if cnt > 0 {
                                action.model_mutated = true;
                                action.status_msg = Some(format!("Tipe {} diterapkan pada {cnt} valve.", ge.valve_type));
                            }
                        }
                    });
    let curve_ids: Vec<String> = model.curves.iter().map(|c| c.id.clone()).collect();
                    if !curve_ids.is_empty() {
                        if ge.pump_curve_id.is_empty() {
                            ge.pump_curve_id = curve_ids[0].clone();
                        }
                        ui.horizontal(|ui| {
                            egui::ComboBox::from_id_salt("grp_pump_curve_cb")
                                .width(105.0_f32)
                                .selected_text(format!("HEAD {}", ge.pump_curve_id))
                                .show_ui(ui, |ui| {
                                    for cid in &curve_ids {
                                        ui.selectable_value(&mut ge.pump_curve_id, cid.clone(), format!("HEAD {cid}"));
                                    }
                                });
                            if ui.button("Set Pump Curve").clicked() {
                                let mut cnt = 0usize;
                                for &idx in &group.links {
                                    if let Some(l) = model.links.get_mut(idx) {
                                        if l.kind == LinkKind::Pump {
                                            l.pump_params = format!("HEAD {}", ge.pump_curve_id);
                                            cnt += 1;
                                        }
                                    }
                                }
                                if cnt > 0 {
                                    action.model_mutated = true;
                                    action.status_msg = Some(format!("Pump Curve HEAD {} diterapkan pada {cnt} pompa.", ge.pump_curve_id));
                                }
                            }
                        });
                    }
                });

                ui.add_space(8.0_f32);
                section_card(ui, palette, |ui| {
                    let pipe_cnt = group.links.iter().filter(|&&i| model.links.get(i).map(|l| l.kind == LinkKind::Pipe).unwrap_or(false)).count();
                    let on_cnt = group.links.iter().filter(|&&i| model.links.get(i).map(|l| l.kind == LinkKind::Pipe && l.auto_length_map).unwrap_or(false)).count();
                    ui.label(RichText::new(format!("Batch Auto-Length dari Peta GIS ({on_cnt}/{pipe_cnt} ON)")).size(12.0_f32).strong().color(palette.text_primary));
                    ui.add_space(4.0_f32);
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(RichText::new("Map Auto-Length: ON & Recalc").strong().color(palette.success)).clicked() {
                            let node_map = model.node_index_map();
                            let coords: Vec<(f64, f64)> = model.nodes.iter().map(|n| (n.x, n.y)).collect();
                            let geo = model.geo;
                            let is_si = units.is_si();
                            let mut updated = 0usize;
                            for &idx in &group.links {
                                if let Some(l) = model.links.get_mut(idx) {
                                    if l.kind != LinkKind::Pipe { continue; }
                                    l.auto_length_map = true;
                                    if let (Some(&ai), Some(&bi)) = (node_map.get(&l.from), node_map.get(&l.to)) {
                                        let mut pts = Vec::with_capacity(l.vertices.len() + 2);
                                        pts.push(coords[ai]);
                                        pts.extend_from_slice(&l.vertices);
                                        pts.push(coords[bi]);
                                        let len = geo.polyline_length_in_units(&pts, is_si);
                                        if len.is_finite() && len > 0.1_f64 {
                                            l.length = len;
                                            updated += 1;
                                        }
                                    }
                                }
                            }
                            action.model_mutated = true;
                            action.status_msg = Some(format!("Map Auto-Length ON & dihitung ulang pada {updated} pipa."));
                        }
                        if ui.button("OFF (Manual)").clicked() {
                            for &idx in &group.links {
                                if let Some(l) = model.links.get_mut(idx) {
                                    if l.kind == LinkKind::Pipe { l.auto_length_map = false; }
                                }
                            }
                            action.model_mutated = true;
                            action.status_msg = Some(format!("Map Auto-Length OFF pada {pipe_cnt} pipa."));
                        }
                    });
                });
            }
        }
        GroupEditTarget::Customers => {
            if group.customers.is_empty() {
                section_card(ui, palette, |ui| {
                    ui.label(RichText::new("Tidak ada Customer Point dalam seleksi grup.").size(11.5_f32).color(palette.text_muted));
                });
            } else {
                section_card(ui, palette, |ui| {
                    ui.label(
                        RichText::new(format!("Batch Math — Customer Demand ({})", units.daily_demand_unit()))
                            .size(12.5_f32)
                            .strong()
                            .color(palette.text_primary),
                    );
                    ui.add_space(4.0_f32);
                    ui.horizontal(|ui| {
                        for &op in MathOp::all() {
                            let active = ge.customer_op == op;
                            let btn = egui::Button::new(
                                RichText::new(op.symbol())
                                    .strong()
                                    .size(13.0_f32)
                                    .color(if active { Color32::WHITE } else { palette.text_primary }),
                            )
                            .fill(if active { palette.customer } else { palette.panel_bg })
                            .rounding(Rounding::same(5.0_f32))
                            .min_size(vec2(28.0_f32, 24.0_f32));
                            if ui.add(btn).on_hover_text(op.label()).clicked() {
                                ge.customer_op = op;
                            }
                        }
                        ui.add(egui::DragValue::new(&mut ge.customer_val).speed(10.0).max_decimals(4));
                    });

                    let cur_vals: Vec<f64> = group
                        .customers
                        .iter()
                        .filter_map(|&idx| model.customers.get(idx).map(|c| c.demand_per_day))
                        .collect();
                    let next_vals: Vec<f64> = cur_vals
                        .iter()
                        .filter_map(|&v| ge.customer_op.apply(v, ge.customer_val).map(|nv| nv.max(0.0_f64)))
                        .collect();

                    ui.add_space(6.0_f32);
                    draw_batch_preview_box(ui, palette, cur_vals.len(), &cur_vals, &next_vals, ge.customer_op, ge.customer_val);
                    ui.add_space(6.0_f32);

                    let can_apply = !cur_vals.is_empty() && !(ge.customer_op == MathOp::Div && ge.customer_val.abs() < 1e-12_f64);
                    let apply_btn = egui::Button::new(
                        RichText::new(format!("Apply ke {} Customer", cur_vals.len())).strong().color(Color32::WHITE),
                    )
                    .fill(palette.customer)
                    .stroke(Stroke::NONE)
                    .rounding(Rounding::same(7.0_f32))
                    .min_size(vec2(ui.available_width(), 28.0_f32));

                    if ui.add_enabled(can_apply, apply_btn).clicked() {
                        let mut cnt = 0usize;
                        for &idx in &group.customers {
                            if let Some(c) = model.customers.get_mut(idx) {
                                if let Some(nv) = ge.customer_op.apply(c.demand_per_day, ge.customer_val) {
                                    c.demand_per_day = nv.max(0.0_f64);
                                    cnt += 1;
                                }
                            }
                        }
                        if cnt > 0 {
                            action.model_mutated = true;
                            action.status_msg = Some(format!("Demand diperbarui pada {cnt} customer."));
                        }
                    }
                });
            }
        }
        GroupEditTarget::CustomAttrs => {
            section_card(ui, palette, |ui| {
                ui.label(RichText::new("Active Topology Massal").size(12.5_f32).strong().color(palette.text_primary));
                ui.add_space(4.0_f32);
                ui.horizontal(|ui| {
                    if ui.button(RichText::new("Activate All").color(palette.success)).clicked() {
                        set_group_active(model, group, true);
                        action.model_mutated = true;
                        action.status_msg = Some(format!("{} aset diaktifkan.", group.total_count()));
                    }
                    if ui.button(RichText::new("Deactivate All").color(palette.warning)).clicked() {
                        set_group_active(model, group, false);
                        action.model_mutated = true;
                        action.status_msg = Some(format!("{} aset dinonaktifkan.", group.total_count()));
                    }
                });
            });

            ui.add_space(8.0_f32);
            section_card(ui, palette, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Batch Custom Attribute").size(12.5_f32).strong().color(palette.text_primary));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Manage...").clicked() {
                            action.open_custom_attrs = true;
                        }
                    });
                });
                ui.add_space(4.0_f32);
                if model.custom_attr_defs.is_empty() {
                    ui.label(RichText::new("Belum ada Custom Attribute.").size(11.0_f32).color(palette.text_muted));
                } else {
                    if ge.custom_attr_key.is_empty() {
                        ge.custom_attr_key = model.custom_attr_defs[0].name.clone();
                    }
                    egui::ComboBox::from_id_salt("grp_cattr_cb")
                        .width(ui.available_width())
                        .selected_text(&ge.custom_attr_key)
                        .show_ui(ui, |ui| {
                            for d in &model.custom_attr_defs {
                                ui.selectable_value(&mut ge.custom_attr_key, d.name.clone(), &d.name);
                            }
                        });
                    ui.add_space(4.0_f32);
                    ui.add(egui::TextEdit::singleline(&mut ge.custom_attr_val).hint_text("Nilai baru untuk semua aset terpilih...").desired_width(f32::INFINITY));
                    ui.add_space(4.0_f32);
                    if ui.button("Apply Attribute ke Semua Aset Grup").clicked() && !ge.custom_attr_key.is_empty() {
                        let k = ge.custom_attr_key.clone();
                        let v = ge.custom_attr_val.clone();
                        for &i in &group.nodes {
                            if let Some(n) = model.nodes.get_mut(i) { n.custom_attrs.insert(k.clone(), v.clone()); }
                        }
                        for &i in &group.links {
                            if let Some(l) = model.links.get_mut(i) { l.custom_attrs.insert(k.clone(), v.clone()); }
                        }
                        for &i in &group.customers {
                            if let Some(c) = model.customers.get_mut(i) { c.custom_attrs.insert(k.clone(), v.clone()); }
                        }
                        action.model_mutated = true;
                        action.status_msg = Some(format!("Custom attribute '{k}' diterapkan ke {} aset.", group.total_count()));
                    }
                }
            });
        }
    }

    ui.add_space(10.0_f32);
    section_card(ui, palette, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Hapus Seleksi Grup").size(11.5_f32).color(palette.text_secondary));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let del_btn = egui::Button::new(
                    RichText::new(format!("Delete ({}) [Del]", group.total_count()))
                        .size(11.0_f32)
                        .strong()
                        .color(Color32::WHITE),
                )
                .fill(palette.danger)
                .stroke(Stroke::NONE)
                .rounding(Rounding::same(6.0_f32));
                if ui.add(del_btn).clicked() {
                    action.delete_group = true;
                }
            });
        });
    });
}

fn set_group_active(model: &mut NetworkModel, group: &GroupSelection, active: bool) {
    for &i in &group.nodes { if let Some(n) = model.nodes.get_mut(i) { n.active = active; } }
    for &i in &group.links { if let Some(l) = model.links.get_mut(i) { l.active = active; } }
    for &i in &group.customers { if let Some(c) = model.customers.get_mut(i) { c.active = active; } }
}

fn draw_batch_preview_box(
    ui: &mut Ui,
    palette: &Palette,
    affected: usize,
    cur_vals: &[f64],
    next_vals: &[f64],
    op: MathOp,
    operand: f64,
) {
    Frame::none()
        .fill(palette.panel_bg)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .rounding(Rounding::same(7.0_f32))
        .inner_margin(Margin::same(8.0_f32))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if affected == 0 {
                ui.label(RichText::new("Tidak ada elemen cocok untuk parameter ini.").size(10.5_f32).color(palette.text_muted));
                return;
            }
            if op == MathOp::Div && operand.abs() < 1e-12_f64 {
                ui.label(RichText::new("Pembagi tidak boleh 0!").size(11.0_f32).strong().color(palette.danger));
                return;
            }
            let stats = |vs: &[f64]| -> (f64, f64, f64) {
                let mn = vs.iter().copied().fold(f64::INFINITY, f64::min);
                let mx = vs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                let avg = vs.iter().sum::<f64>() / (vs.len().max(1) as f64);
                (mn, avg, mx)
            };
            let (c_mn, c_avg, c_mx) = stats(cur_vals);
            let (n_mn, n_avg, n_mx) = stats(next_vals);
            ui.label(RichText::new(format!("Preview ({affected} elemen):")).size(10.5_f32).strong().color(palette.text_secondary));
            ui.label(RichText::new(format!("Saat ini : min {c_mn:.2} · avg {c_avg:.2} · max {c_mx:.2}")).size(10.2_f32).monospace().color(palette.text_secondary));
            ui.label(RichText::new(format!("Sesudah  : min {n_mn:.2} · avg {n_avg:.2} · max {n_mx:.2}")).size(10.2_f32).monospace().strong().color(palette.accent_text));
        });
}


fn draw_annotation_inspector(
    ui: &mut Ui,
    palette: &Palette,
    model: &mut NetworkModel,
    idx: usize,
    action: &mut InspectorAction,
) {
    let ann_id = model.annotations[idx].id.clone();
    let node_ids: Vec<String> = model.nodes.iter().map(|n| n.id.clone()).collect();

    ui.horizontal(|ui| {
        badge(ui, "Text Label", palette.accent_soft, palette.accent_text);
        ui.label(RichText::new(&ann_id).size(16.0_f32).strong().color(palette.text_primary));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(RichText::new("Delete").size(11.0_f32).color(palette.danger)).clicked() {
                action.delete_selection = true;
            }
        });
    });

    ui.add_space(8.0_f32);

    section_card(ui, palette, |ui| {
        ui.label(RichText::new("Text Content").size(12.5_f32).strong().color(palette.text_primary));
        ui.add_space(4.0_f32);
        let ann = &mut model.annotations[idx];
        if ui
            .add(
                egui::TextEdit::multiline(&mut ann.text)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY)
                    .hint_text("Tulis teks bebas atau pakai token {id}, {elev}, {pressure}, {head}..."),
            )
            .changed()
        {
            action.model_mutated = true;
        }
        ui.add_space(4.0_f32);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Insert token:").size(10.0_f32).color(palette.text_muted));
            for tok in ["{id}", "{elev}", "{pressure}", "{head}"] {
                if ui.small_button(tok).clicked() {
                    if !ann.text.is_empty() && !ann.text.ends_with(' ') && !ann.text.ends_with('\n') {
                        ann.text.push(' ');
                    }
                    ann.text.push_str(tok);
                    action.model_mutated = true;
                }
            }
        });
    });

    ui.add_space(8.0_f32);

    section_card(ui, palette, |ui| {
        ui.label(RichText::new("Anchor & Position").size(12.5_f32).strong().color(palette.text_primary));
        ui.add_space(4.0_f32);
        let ann = &mut model.annotations[idx];
        let cur_anchor = ann.anchor_node_id.clone().unwrap_or_else(|| "(Free Map)".into());
        egui::Grid::new("ann_anchor_grid").num_columns(2).spacing(vec2(10.0_f32, 6.0_f32)).show(ui, |ui| {
            ui.label(RichText::new("Anchor Node").size(11.5_f32).color(palette.text_secondary));
            egui::ComboBox::from_id_salt("ann_anchor_cb")
                .width(155.0_f32)
                .selected_text(&cur_anchor)
                .show_ui(ui, |ui| {
                    if ui.selectable_label(ann.anchor_node_id.is_none(), "(Free Map)").clicked() {
                        ann.anchor_node_id = None;
                        ann.show_leader = false;
                        action.model_mutated = true;
                    }
                    for nid in &node_ids {
                        let is_this = ann.anchor_node_id.as_deref() == Some(nid.as_str());
                        if ui.selectable_label(is_this, nid).clicked() {
                            ann.anchor_node_id = Some(nid.clone());
                            ann.show_leader = true;
                            action.model_mutated = true;
                        }
                    }
                });
            ui.end_row();

            if ann.anchor_node_id.is_some() {
                ui.label(RichText::new("Offset (X, Y)").size(11.5_f32).color(palette.text_secondary));
                ui.horizontal(|ui| {
                    if ui.add(egui::DragValue::new(&mut ann.offset_x).speed(1.0).prefix("X: ")).changed() {
                        action.model_mutated = true;
                    }
                    if ui.add(egui::DragValue::new(&mut ann.offset_y).speed(1.0).prefix("Y: ")).changed() {
                        action.model_mutated = true;
                    }
                });
                ui.end_row();

                ui.label(RichText::new("Leader Line").size(11.5_f32).color(palette.text_secondary));
                if ui.checkbox(&mut ann.show_leader, "Garis penunjuk ke Node").changed() {
                    action.model_mutated = true;
                }
                ui.end_row();
            } else {
                ui.label(RichText::new("World (X, Y)").size(11.5_f32).color(palette.text_secondary));
                ui.horizontal(|ui| {
                    if ui.add(egui::DragValue::new(&mut ann.x).speed(1.0).prefix("X: ")).changed() {
                        action.model_mutated = true;
                    }
                    if ui.add(egui::DragValue::new(&mut ann.y).speed(1.0).prefix("Y: ")).changed() {
                        action.model_mutated = true;
                    }
                });
                ui.end_row();
            }
        });
    });

    ui.add_space(8.0_f32);

    section_card(ui, palette, |ui| {
        ui.label(RichText::new("Typography & Style").size(12.5_f32).strong().color(palette.text_primary));
        ui.add_space(4.0_f32);
        let ann = &mut model.annotations[idx];
        egui::Grid::new("ann_style_grid").num_columns(2).spacing(vec2(10.0_f32, 6.0_f32)).show(ui, |ui| {
            ui.label(RichText::new("Font Size").size(11.5_f32).color(palette.text_secondary));
            if ui.add(egui::Slider::new(&mut ann.font_size, 8.0_f32..=32.0_f32).suffix(" px")).changed() {
                action.model_mutated = true;
            }
            ui.end_row();

            ui.label(RichText::new("Style").size(11.5_f32).color(palette.text_secondary));
            ui.horizontal(|ui| {
                if ui.checkbox(&mut ann.bold, "Bold").changed() { action.model_mutated = true; }
                if ui.checkbox(&mut ann.monospace, "Mono").changed() { action.model_mutated = true; }
            });
            ui.end_row();

            ui.label(RichText::new("Text Color").size(11.5_f32).color(palette.text_secondary));
            let mut tc = Color32::from_rgba_unmultiplied(ann.text_color[0], ann.text_color[1], ann.text_color[2], ann.text_color[3]);
            if egui::color_picker::color_edit_button_srgba(ui, &mut tc, egui::color_picker::Alpha::OnlyBlend).changed() {
                ann.text_color = [tc.r(), tc.g(), tc.b(), tc.a()];
                action.model_mutated = true;
            }
            ui.end_row();

            ui.label(RichText::new("Background").size(11.5_f32).color(palette.text_secondary));
            ui.horizontal(|ui| {
                if ui.checkbox(&mut ann.show_bg, "On").changed() { action.model_mutated = true; }
                if ann.show_bg {
                    let mut bc = Color32::from_rgba_unmultiplied(ann.bg_color[0], ann.bg_color[1], ann.bg_color[2], ann.bg_color[3]);
                    if egui::color_picker::color_edit_button_srgba(ui, &mut bc, egui::color_picker::Alpha::OnlyBlend).changed() {
                        ann.bg_color = [bc.r(), bc.g(), bc.b(), bc.a()];
                        action.model_mutated = true;
                    }
                }
            });
            ui.end_row();

            ui.label(RichText::new("Border").size(11.5_f32).color(palette.text_secondary));
            ui.horizontal(|ui| {
                if ui.checkbox(&mut ann.show_border, "On").changed() { action.model_mutated = true; }
                if ann.show_border {
                    let mut bdc = Color32::from_rgba_unmultiplied(ann.border_color[0], ann.border_color[1], ann.border_color[2], ann.border_color[3]);
                    if egui::color_picker::color_edit_button_srgba(ui, &mut bdc, egui::color_picker::Alpha::OnlyBlend).changed() {
                        ann.border_color = [bdc.r(), bdc.g(), bdc.b(), bdc.a()];
                        action.model_mutated = true;
                    }
                }
            });
            ui.end_row();

            ui.label(RichText::new("Corner Radius").size(11.5_f32).color(palette.text_secondary));
            if ui.add(egui::Slider::new(&mut ann.rounding, 0.0_f32..=16.0_f32).suffix(" px")).changed() {
                action.model_mutated = true;
            }
            ui.end_row();
        });
    });
}

fn draw_dem_gradient_bar(ui: &mut Ui, palette: &Palette, cmap: DemColormap, lo: f64, hi: f64, unit: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0_f32), Sense::hover());
    let bar = Rect::from_min_size(rect.min, vec2(rect.width(), 8.0_f32));
    let steps = 28usize;
    let sw = bar.width() / steps as f32;
    for i in 0..steps {
        let t = i as f32 / (steps - 1) as f32;
        let seg = Rect::from_min_size(pos2(bar.left() + i as f32 * sw, bar.top()), vec2(sw + 0.6_f32, bar.height()));
        ui.painter().rect_filled(seg, Rounding::ZERO, cmap.sample_color32(t));
    }
    ui.painter().rect_stroke(bar, Rounding::same(3.0_f32), Stroke::new(1.0_f32, palette.border));

    let font = FontId::monospace(9.5_f32);
    ui.painter().text(pos2(bar.left(), bar.bottom() + 2.0_f32), Align2::LEFT_TOP, format!("{lo:.1}"), font.clone(), palette.text_muted);
    ui.painter().text(pos2(bar.center().x, bar.bottom() + 2.0_f32), Align2::CENTER_TOP, format!("{:.1} {unit}", (lo + hi) * 0.5), font.clone(), palette.text_muted);
    ui.painter().text(pos2(bar.right(), bar.bottom() + 2.0_f32), Align2::RIGHT_TOP, format!("{hi:.1}"), font, palette.text_muted);
}


fn draw_layer_crs_selector(
    ui: &mut Ui,
    palette: &Palette,
    id_salt: &str,
    label: &str,
    crs: &mut MapProjection,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(10.0_f32).color(palette.text_secondary));
        let prev = *crs;
        egui::ComboBox::from_id_salt(id_salt)
            .width(122.0_f32)
            .selected_text(crs.label())
            .show_ui(ui, |ui| {
                if ui.selectable_label(matches!(*crs, MapProjection::Wgs84LonLat), "WGS84 (EPSG:4326)").clicked() {
                    *crs = MapProjection::Wgs84LonLat;
                }
                if ui.selectable_label(matches!(*crs, MapProjection::Utm { .. }), "UTM (WGS84)").clicked() {
                    *crs = MapProjection::Utm { zone: 49, south: true };
                }
                if ui.selectable_label(matches!(*crs, MapProjection::WebMercator3857), "Web Mercator (3857)").clicked() {
                    *crs = MapProjection::WebMercator3857;
                }
                if ui.selectable_label(matches!(*crs, MapProjection::LocalXY), "Local XY").clicked() {
                    *crs = MapProjection::LocalXY;
                }
            });
        if *crs != prev {
            changed = true;
        }
    });
    if let MapProjection::Utm { zone, south } = crs {
        ui.horizontal(|ui| {
            ui.label(RichText::new("UTM Zone:").size(10.0_f32).color(palette.text_muted));
            if ui.add(egui::DragValue::new(zone).range(1..=60)).changed() {
                changed = true;
            }
            if ui.checkbox(south, "South (S)").changed() {
                changed = true;
            }
        });
    }
    changed
}

fn draw_zone_inspector(
    ui: &mut Ui,
    palette: &Palette,
    model: &NetworkModel,
    results: Option<&SimulationResults>,
    current_step: usize,
    zone: &mut crate::model::analysis::HydraulicZone,
    selection: &mut Selection,
    group: &mut GroupSelection,
) {
    let units = results.map(|r| r.units).unwrap_or(model.options.units);
    let zcol = Color32::from_rgb(zone.color[0], zone.color[1], zone.color[2]);
    let step_m = crate::model::analysis::zone_step_metrics(zone, model, results, current_step);
    let step_time = results
        .and_then(|r| r.step(current_step))
        .map(|s| SimulationResults::format_time(s.time_sec))
        .unwrap_or_else(|| "00:00".to_string());

    section_card(ui, palette, |ui| {
        ui.horizontal(|ui| {
            let (sw, _) = ui.allocate_exact_size(vec2(14.0_f32, 14.0_f32), Sense::hover());
            ui.painter().rect_filled(sw, Rounding::same(4.0_f32), zcol);
            ui.label(RichText::new(&zone.name).size(13.5_f32).strong().color(palette.text_primary));
        });
        ui.add_space(4.0_f32);
        ui.horizontal(|ui| {
            badge(ui, zone.kind.label(), Color32::from_rgba_unmultiplied(zone.color[0], zone.color[1], zone.color[2], 32), zcol);
            ui.label(RichText::new(format!("Sumber: {}", zone.source_id)).size(11.0_f32).color(palette.text_secondary));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.checkbox(&mut zone.visible, "Tampil");
            });
        });
        ui.add_space(6.0_f32);
        if ui.button("Pilih Semua Elemen Zone di Peta").clicked() {
            group.clear();
            group.set_nodes(zone.node_indices.iter().copied());
            group.set_links(zone.link_indices.iter().copied());
            group.set_customers(zone.customer_indices.iter().copied());
            *selection = Selection::None;
        }
    });

    ui.add_space(8.0_f32);

    // 1. Topology & Elevation Summary
    section_card(ui, palette, |ui| {
        ui.label(RichText::new("Topologi & Elevasi Zone").size(12.0_f32).strong().color(palette.text_primary));
        ui.add_space(5.0_f32);
        egui::Grid::new("zone_topo_grid")
            .num_columns(2)
            .spacing([12.0, 5.0])
            .striped(true)
            .show(ui, |ui| {
                ui.label(RichText::new("Jumlah Node").size(11.0).color(palette.text_secondary));
                ui.label(RichText::new(format!("{}", zone.node_indices.len())).monospace().strong());
                ui.end_row();

                ui.label(RichText::new("Jumlah Customer").size(11.0).color(palette.text_secondary));
                ui.label(RichText::new(format!("{}", zone.customer_indices.len())).monospace().strong());
                ui.end_row();

                ui.label(RichText::new("Panjang Pipa Total").size(11.0).color(palette.text_secondary));
                let len_str = if units.is_si() && zone.total_pipe_length >= 1000.0 {
                    format!("{} km ({} m)", fmt_num_sep(zone.total_pipe_length / 1000.0, 2), fmt_num_sep(zone.total_pipe_length, 1))
                } else {
                    format!("{} {}", fmt_num_sep(zone.total_pipe_length, 1), units.length_unit())
                };
                ui.label(RichText::new(len_str).monospace().strong());
                ui.end_row();

                ui.label(RichText::new("Jumlah Segmen Pipa").size(11.0).color(palette.text_secondary));
                ui.label(RichText::new(format!("{}", zone.pipe_segment_count)).monospace().strong());
                ui.end_row();

                ui.label(RichText::new("Min Elevation").size(11.0).color(palette.text_secondary));
                ui.label(RichText::new(format!("{} {}", fmt_num_sep(zone.min_elevation, 2), units.head_unit())).monospace());
                ui.end_row();

                ui.label(RichText::new("Max Elevation").size(11.0).color(palette.text_secondary));
                ui.label(RichText::new(format!("{} {}", fmt_num_sep(zone.max_elevation, 2), units.head_unit())).monospace());
                ui.end_row();
            });
    });

    ui.add_space(8.0_f32);

    // 2. Hydraulic Range (All Steps) & Live P/Q at Current Simulation Hour
    section_card(ui, palette, |ui| {
        ui.label(RichText::new("Ringkasan Hidraulis Zone (Semua Jam)").size(12.0_f32).strong().color(palette.text_primary));
        ui.add_space(5.0_f32);
        let p_u = units.pressure_unit();
        let q_u = units.flow_unit();
        egui::Grid::new("zone_hyd_all_grid")
            .num_columns(2)
            .spacing([12.0, 5.0])
            .striped(true)
            .show(ui, |ui| {
                ui.label(RichText::new("Min Pressure").size(11.0).color(palette.text_secondary));
                ui.label(RichText::new(format!("{} {p_u}", fmt_num_sep(zone.min_pressure_all, 2))).monospace().strong());
                ui.end_row();

                ui.label(RichText::new("Max Pressure").size(11.0).color(palette.text_secondary));
                ui.label(RichText::new(format!("{} {p_u}", fmt_num_sep(zone.max_pressure_all, 2))).monospace().strong());
                ui.end_row();

                ui.label(RichText::new("Flow Min").size(11.0).color(palette.text_secondary));
                ui.label(RichText::new(format!("{} {q_u}", fmt_num_sep(zone.min_flow_all, 3))).monospace());
                ui.end_row();

                ui.label(RichText::new("Flow Max").size(11.0).color(palette.text_secondary));
                ui.label(RichText::new(format!("{} {q_u}", fmt_num_sep(zone.max_flow_all, 3))).monospace().strong());
                ui.end_row();
            });

        ui.add_space(8.0_f32);
        ui.separator();
        ui.add_space(6.0_f32);
        ui.label(RichText::new(format!("Nilai P & Q pada Jam Simulasi ({step_time})")).size(12.0_f32).strong().color(palette.accent_text));
        ui.add_space(5.0_f32);
        egui::Grid::new("zone_hyd_step_grid")
            .num_columns(2)
            .spacing([12.0, 5.0])
            .striped(true)
            .show(ui, |ui| {
                ui.label(RichText::new("Pressure (Min / Avg / Max)").size(11.0).color(palette.text_secondary));
                let p_now = match (step_m.p_min, step_m.p_avg, step_m.p_max) {
                    (Some(mn), Some(av), Some(mx)) => format!(
                        "{} / {} / {} {p_u}",
                        fmt_num_sep(mn, 2),
                        fmt_num_sep(av, 2),
                        fmt_num_sep(mx, 2)
                    ),
                    _ => "-".to_string(),
                };
                ui.label(RichText::new(p_now).monospace().strong().color(palette.accent));
                ui.end_row();

                ui.label(RichText::new("Total Demand (Q)").size(11.0).color(palette.text_secondary));
                ui.label(RichText::new(format!("{} {q_u}", fmt_num_sep(step_m.q_total_demand, 3))).monospace().strong());
                ui.end_row();

                ui.label(RichText::new("Pipe Flow (Min / Max)").size(11.0).color(palette.text_secondary));
                let q_now = match (step_m.q_min_flow, step_m.q_max_flow) {
                    (Some(mn), Some(mx)) => format!("{} / {} {q_u}", fmt_num_sep(mn, 3), fmt_num_sep(mx, 3)),
                    _ => "-".to_string(),
                };
                ui.label(RichText::new(q_now).monospace());
                ui.end_row();
            });
    });
}
