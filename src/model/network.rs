use std::collections::{BTreeMap, HashMap};
use serde::{Deserialize, Serialize};
use crate::model::projection::GeoConfig;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NodeKind {
    Junction,
    Reservoir,
    Tank,
}

impl NodeKind {
    pub fn label(self) -> &'static str {
        match self {
            NodeKind::Junction => "Junction",
            NodeKind::Reservoir => "Reservoir",
            NodeKind::Tank => "Tank",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LinkKind {
    Pipe,
    Pump,
    Valve,
}

impl LinkKind {
    pub fn label(self) -> &'static str {
        match self {
            LinkKind::Pipe => "Pipe",
            LinkKind::Pump => "Pump",
            LinkKind::Valve => "Valve",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FlowUnits {
    Cfs,
    Gpm,
    Mgd,
    Imgd,
    Afd,
    Lps,
    Lpm,
    Mld,
    Cmh,
    Cmd,
    Cms,
}

impl FlowUnits {
    pub fn all() -> &'static [FlowUnits] {
        &[
            Self::Lps,
            Self::Lpm,
            Self::Mld,
            Self::Cmh,
            Self::Cmd,
            Self::Cms,
            Self::Gpm,
            Self::Cfs,
            Self::Mgd,
            Self::Imgd,
            Self::Afd,
        ]
    }

    pub fn from_epanet_code(code: i32) -> Self {
        match code {
            0 => Self::Cfs,
            1 => Self::Gpm,
            2 => Self::Mgd,
            3 => Self::Imgd,
            4 => Self::Afd,
            5 => Self::Lps,
            6 => Self::Lpm,
            7 => Self::Mld,
            8 => Self::Cmh,
            9 => Self::Cmd,
            10 => Self::Cms,
            _ => Self::Lps,
        }
    }

    pub fn from_inp_str(s: &str) -> Self {
        match s.trim().to_uppercase().as_str() {
            "CFS" => Self::Cfs,
            "GPM" => Self::Gpm,
            "MGD" => Self::Mgd,
            "IMGD" => Self::Imgd,
            "AFD" => Self::Afd,
            "LPS" => Self::Lps,
            "LPM" => Self::Lpm,
            "MLD" => Self::Mld,
            "CMH" => Self::Cmh,
            "CMD" => Self::Cmd,
            "CMS" => Self::Cms,
            _ => Self::Lps,
        }
    }

    pub fn inp_code(self) -> &'static str {
        match self {
            Self::Cfs => "CFS",
            Self::Gpm => "GPM",
            Self::Mgd => "MGD",
            Self::Imgd => "IMGD",
            Self::Afd => "AFD",
            Self::Lps => "LPS",
            Self::Lpm => "LPM",
            Self::Mld => "MLD",
            Self::Cmh => "CMH",
            Self::Cmd => "CMD",
            Self::Cms => "CMS",
        }
    }

    pub fn is_si(self) -> bool {
        matches!(
            self,
            Self::Lps | Self::Lpm | Self::Mld | Self::Cmh | Self::Cmd | Self::Cms
        )
    }

    /// Convert demand in Liters/day (SI) or Gallons/day (US) into the network's flow unit.
    pub fn convert_daily_demand(self, demand_per_day: f64) -> f64 {
        match self {
            Self::Lps => demand_per_day / 86_400.0,
            Self::Lpm => demand_per_day / 1_440.0,
            Self::Mld => demand_per_day / 1_000_000.0,
            Self::Cmh => demand_per_day / 24_000.0,
            Self::Cmd => demand_per_day / 1_000.0,
            Self::Cms => demand_per_day / 86_400_000.0,
            Self::Gpm => demand_per_day / 1_440.0,
            Self::Cfs => demand_per_day / 646_316.88,
            Self::Mgd | Self::Imgd => demand_per_day / 1_000_000.0,
            Self::Afd => demand_per_day / 325_851.4,
        }
    }

    pub fn daily_demand_unit(self) -> &'static str {
        if self.is_si() { "L/day" } else { "gal/day" }
    }

    pub fn flow_unit(self) -> &'static str {
        match self {
            Self::Cfs => "cfs",
            Self::Gpm => "GPM",
            Self::Mgd => "MGD",
            Self::Imgd => "IMGD",
            Self::Afd => "AFD",
            Self::Lps => "L/s",
            Self::Lpm => "L/min",
            Self::Mld => "MLD",
            Self::Cmh => "m3/h",
            Self::Cmd => "m3/d",
            Self::Cms => "m3/s",
        }
    }

    pub fn pressure_unit(self) -> &'static str {
        if self.is_si() { "m" } else { "psi" }
    }

    pub fn head_unit(self) -> &'static str {
        if self.is_si() { "m" } else { "ft" }
    }

    pub fn velocity_unit(self) -> &'static str {
        if self.is_si() { "m/s" } else { "ft/s" }
    }

    pub fn headloss_unit(self) -> &'static str {
        if self.is_si() { "m/km" } else { "ft/kft" }
    }

    pub fn diameter_unit(self) -> &'static str {
        if self.is_si() { "mm" } else { "in" }
    }

    pub fn length_unit(self) -> &'static str {
        if self.is_si() { "m" } else { "ft" }
    }

    pub fn roughness_unit(self, headloss: &str) -> &'static str {
        match headloss.trim().to_uppercase().as_str() {
            "D-W" => if self.is_si() { "mm" } else { "mft" },
            "C-M" => "n",
            _ => "C",
        }
    }

    pub fn emitter_unit(self) -> String {
        format!("{}/{}^n", self.flow_unit(), self.pressure_unit())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DemandModel {
    Dda,
    Pda,
}

impl DemandModel {
    pub fn label(self) -> &'static str {
        match self {
            Self::Dda => "DDA (Demand-Driven)",
            Self::Pda => "PDA (Pressure-Driven / PDD)",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum QualityType {
    None,
    Age,
    Trace,
    Chemical,
}

impl QualityType {
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Age => "Water Age (hours)",
            Self::Trace => "Source Trace (%)",
            Self::Chemical => "Chemical (Chlorine mg/L)",
        }
    }

    pub fn unit(self) -> &'static str {
        match self {
            Self::None => "-",
            Self::Age => "hr",
            Self::Trace => "%",
            Self::Chemical => "mg/L",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CoordinateMode {
    LocalXY,
    ProjectedMap,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CustomAttrType {
    Text,
    Number,
}

impl Default for CustomAttrType {
    fn default() -> Self {
        Self::Text
    }
}

impl CustomAttrType {
    pub fn label(self) -> &'static str {
        match self {
            Self::Text => "Text",
            Self::Number => "Number",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CustomAttributeDef {
    pub name: String,
    pub attr_type: CustomAttrType,
    pub default_value: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TimePattern {
    pub id: String,
    pub multipliers: Vec<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CurveKind {
    Pump,
    Efficiency,
    Volume,
    Headloss,
}

impl CurveKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pump => "PUMP",
            Self::Efficiency => "EFFICIENCY",
            Self::Volume => "VOLUME",
            Self::Headloss => "HEADLOSS",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DataCurve {
    pub id: String,
    pub kind: CurveKind,
    pub points: Vec<(f64, f64)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AllocationRule {
    pub name: String,
    pub max_diameter: f64,
    pub max_distance: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CustomerPoint {
    pub id: String,
    pub label: String,
    pub x: f64,
    pub y: f64,
    #[serde(default)]
    pub elevation: f64,
    #[serde(default)]
    pub auto_elev_dem: bool,
    #[serde(default)]
    pub saved_manual_elevation: Option<f64>,
    pub demand_per_day: f64,
    pub pattern: String,
    pub active: bool,
    pub connected_link_id: Option<String>,
    pub connected_node_id: Option<String>,
    pub snap_point: Option<(f64, f64)>,
    pub custom_attrs: BTreeMap<String, String>,
}

impl CustomerPoint {
    pub fn new(id: String, x: f64, y: f64, demand_per_day: f64) -> Self {
        Self {
            label: id.clone(),
            id,
            x,
            y,
            elevation: 15.0_f64,
            auto_elev_dem: false,
            saved_manual_elevation: None,
            demand_per_day,
            pattern: String::new(),
            active: true,
            connected_link_id: None,
            connected_node_id: None,
            snap_point: None,
            custom_attrs: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Node {
    pub id: String,
    pub kind: NodeKind,
    pub active: bool,
    pub x: f64,
    pub y: f64,
    /// Ground elevation at this node's XY location (auto-updated when DEM auto-elev is enabled).
    pub elevation: f64,
    /// Vertical offset relative to ground elevation (`+` above ground, `-` buried underground).
    #[serde(default)]
    pub relative_elevation: f64,
    #[serde(default)]
    pub auto_elev_dem: bool,
    #[serde(default)]
    pub saved_manual_elevation: Option<f64>,
    pub base_demand: f64,
    pub demand_pattern: String,
    pub emitter_coeff: f64,
    pub init_quality: f64,
    // Tank properties
    pub init_level: f64,
    pub min_level: f64,
    pub max_level: f64,
    pub tank_diameter: f64,
    pub min_volume: f64,
    // Reservoir head pattern
    pub head_pattern: String,
    #[serde(default)]
    pub vol_curve: String,
    pub custom_attrs: BTreeMap<String, String>,
}

impl Node {
    /// Effective hydraulic and 3D elevation (`ground elevation + relative_elevation`).
    #[inline]
    pub fn actual_elevation(&self) -> f64 {
        self.elevation + self.relative_elevation
    }

    pub fn new_junction(id: String, x: f64, y: f64) -> Self {
        Self {
            id,
            kind: NodeKind::Junction,
            active: true,
            x,
            y,
            elevation: 15.0,
            relative_elevation: 0.0,
            auto_elev_dem: false,
            saved_manual_elevation: None,
            base_demand: 2.0,
            demand_pattern: String::new(),
            emitter_coeff: 0.0,
            init_quality: 0.0,
            init_level: 0.0,
            min_level: 0.0,
            max_level: 0.0,
            tank_diameter: 0.0,
            min_volume: 0.0,
            head_pattern: String::new(),
            vol_curve: String::new(),
            custom_attrs: BTreeMap::new(),
        }
    }

    pub fn new_reservoir(id: String, x: f64, y: f64) -> Self {
        Self {
            id,
            kind: NodeKind::Reservoir,
            active: true,
            x,
            y,
            elevation: 55.0,
            relative_elevation: 0.0,
            auto_elev_dem: false,
            saved_manual_elevation: None,
            base_demand: 0.0,
            demand_pattern: String::new(),
            emitter_coeff: 0.0,
            init_quality: 1.0,
            init_level: 0.0,
            min_level: 0.0,
            max_level: 0.0,
            tank_diameter: 0.0,
            min_volume: 0.0,
            head_pattern: String::new(),
            vol_curve: String::new(),
            custom_attrs: BTreeMap::new(),
        }
    }

    pub fn new_tank(id: String, x: f64, y: f64) -> Self {
        Self {
            id,
            kind: NodeKind::Tank,
            active: true,
            x,
            y,
            elevation: 40.0,
            relative_elevation: 0.0,
            auto_elev_dem: false,
            saved_manual_elevation: None,
            base_demand: 0.0,
            demand_pattern: String::new(),
            emitter_coeff: 0.0,
            init_quality: 0.8,
            init_level: 3.5,
            min_level: 0.5,
            max_level: 6.0,
            tank_diameter: 12.0,
            min_volume: 0.0,
            head_pattern: String::new(),
            vol_curve: String::new(),
            custom_attrs: BTreeMap::new(),
        }
    }
}

fn default_prv_max_reduce_pct() -> f64 {
    70.0
}

/// Sanitize an arbitrary string (from KML/GeoJSON/CSV/DXF) into a valid, unique EPANET ID:
/// - Strips/replaces whitespace, `;`, `[`, `]`, `"`, and control characters with `_`
/// - Truncates to 31 ASCII characters (EPANET MAXID = 31)
/// - Guarantees uniqueness against `used` in O(1) amortized time
pub fn sanitize_epanet_id(raw: &str, fallback_prefix: &str, used: &mut std::collections::HashSet<String>) -> String {
    let mut clean: String = raw
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    // Collapse repeated underscores & trim leading/trailing underscores
    while clean.contains("__") {
        clean = clean.replace("__", "_");
    }
    clean = clean.trim_matches('_').to_string();
    if clean.is_empty() {
        clean = format!("{fallback_prefix}1");
    }
    if clean.len() > 31 {
        clean.truncate(31);
    }
    if !used.contains(&clean) {
        used.insert(clean.clone());
        return clean;
    }
    let mut n = 2usize;
    loop {
        let suffix = format!("_{n}");
        let max_base = 31usize.saturating_sub(suffix.len());
        let base = if clean.len() > max_base { &clean[..max_base] } else { &clean };
        let cand = format!("{base}{suffix}");
        if !used.contains(&cand) {
            used.insert(cand.clone());
            return cand;
        }
        n += 1;
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Link {
    pub id: String,
    pub kind: LinkKind,
    pub active: bool,
    pub from: String,
    pub to: String,
    pub length: f64,
    #[serde(default)]
    pub auto_length_map: bool,
    #[serde(default)]
    pub saved_manual_length: Option<f64>,
    pub diameter: f64,
    pub roughness: f64,
    pub minor_loss: f64,
    pub status: String, // Open, Closed, CV
    // FAVAD / EPANET 2.3 leakage fields
    pub leakage_area: f64,
    pub leakage_expansion: f64,
    // Pump properties
    pub pump_params: String,
    // Valve properties
    pub valve_type: String,
    pub valve_setting: f64,
    #[serde(default)]
    pub valve_curve: String,
    #[serde(default)]
    pub valve_check_cavitation: bool,
    #[serde(default)]
    pub valve_min_reduce_pct: f64,
    #[serde(default = "default_prv_max_reduce_pct")]
    pub valve_max_reduce_pct: f64,
    // Internal polyline vertices
    pub vertices: Vec<(f64, f64)>,
    pub custom_attrs: BTreeMap<String, String>,
}

impl Link {
    pub fn new_pipe(id: String, from: String, to: String, length: f64) -> Self {
        Self {
            id,
            kind: LinkKind::Pipe,
            active: true,
            from,
            to,
            length: length.max(1.0),
            auto_length_map: false,
            saved_manual_length: None,
            diameter: 150.0,
            roughness: 130.0,
            minor_loss: 0.0,
            status: "Open".into(),
            leakage_area: 0.0,
            leakage_expansion: 0.0,
            pump_params: String::new(),
            valve_type: String::new(),
            valve_setting: 0.0,
            valve_curve: String::new(),
            valve_check_cavitation: false,
            valve_min_reduce_pct: 0.0,
            valve_max_reduce_pct: 70.0,
            vertices: Vec::new(),
            custom_attrs: BTreeMap::new(),
        }
    }

    pub fn new_pump(id: String, from: String, to: String) -> Self {
        Self {
            id,
            kind: LinkKind::Pump,
            active: true,
            from,
            to,
            length: 10.0,
            auto_length_map: false,
            saved_manual_length: None,
            diameter: 200.0,
            roughness: 130.0,
            minor_loss: 0.0,
            status: "Open".into(),
            leakage_area: 0.0,
            leakage_expansion: 0.0,
            pump_params: "POWER 15".into(),
            valve_type: String::new(),
            valve_setting: 0.0,
            valve_curve: String::new(),
            valve_check_cavitation: false,
            valve_min_reduce_pct: 0.0,
            valve_max_reduce_pct: 70.0,
            vertices: Vec::new(),
            custom_attrs: BTreeMap::new(),
        }
    }

    pub fn new_valve(id: String, from: String, to: String) -> Self {
        Self {
            id,
            kind: LinkKind::Valve,
            active: true,
            from,
            to,
            length: 5.0,
            auto_length_map: false,
            saved_manual_length: None,
            diameter: 150.0,
            roughness: 130.0,
            minor_loss: 0.0,
            status: "Open".into(),
            leakage_area: 0.0,
            leakage_expansion: 0.0,
            pump_params: String::new(),
            valve_type: "PRV".into(),
            valve_setting: 28.0,
            valve_curve: String::new(),
            valve_check_cavitation: false,
            valve_min_reduce_pct: 0.0,
            valve_max_reduce_pct: 70.0,
            vertices: Vec::new(),
            custom_attrs: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SimulationOptions {
    pub units: FlowUnits,
    pub headloss: String, // H-W, D-W, C-M
    pub duration: String, // e.g. "24:00" or "0:00" for steady state
    pub hydraulic_timestep: String,
    pub pattern_timestep: String,
    pub report_timestep: String,
    pub default_pattern: String,
    pub demand_model: DemandModel,
    pub pdd_min_pressure: f64,
    pub pdd_req_pressure: f64,
    pub pdd_exponent: f64,
    pub quality_type: QualityType,
    pub chemical_name: String,
    pub trace_node: String,
    pub bulk_coeff: f64,
    pub wall_coeff: f64,
    pub favad_enabled: bool,
    pub favad_pressure_exp: f64,
}

impl Default for SimulationOptions {
    fn default() -> Self {
        Self {
            units: FlowUnits::Lps,
            headloss: "H-W".into(),
            duration: "24:00".into(),
            hydraulic_timestep: "1:00".into(),
            pattern_timestep: "1:00".into(),
            report_timestep: "1:00".into(),
            default_pattern: String::new(),
            demand_model: DemandModel::Dda,
            pdd_min_pressure: 0.0,
            pdd_req_pressure: 15.0,
            pdd_exponent: 0.5,
            quality_type: QualityType::None,
            chemical_name: "Chlorine".into(),
            trace_node: String::new(),
            bulk_coeff: -0.5,
            wall_coeff: -0.1,
            favad_enabled: false,
            favad_pressure_exp: 0.5,
        }
    }
}


#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MapAnnotation {
    pub id: String,
    pub text: String,
    pub x: f64,
    pub y: f64,
    pub anchor_node_id: Option<String>,
    pub offset_x: f32,
    pub offset_y: f32,
    pub font_size: f32,
    pub bold: bool,
    pub monospace: bool,
    pub text_color: [u8; 4],
    pub show_bg: bool,
    pub bg_color: [u8; 4],
    pub show_border: bool,
    pub border_color: [u8; 4],
    pub show_leader: bool,
    pub rounding: f32,
}

impl MapAnnotation {
    pub fn new(id: String, x: f64, y: f64, anchor_node_id: Option<String>) -> Self {
        let default_text = if let Some(ref nid) = anchor_node_id {
            format!("Catatan {nid}")
        } else {
            "Label Baru".into()
        };
        Self {
            id,
            text: default_text,
            x,
            y,
            anchor_node_id,
            offset_x: 18.0_f32,
            offset_y: -26.0_f32,
            font_size: 12.0_f32,
            bold: false,
            monospace: false,
            text_color: [15, 23, 42, 255],
            show_bg: true,
            bg_color: [255, 255, 255, 235],
            show_border: true,
            border_color: [99, 102, 241, 220],
            show_leader: true,
            rounding: 6.0_f32,
        }
    }
}


#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AlarmMetric {
    Pressure,
    Velocity,
    Headloss,
    Flow,
    Head,
    Quality,
    PrvReductionPct,
}

impl AlarmMetric {
    pub fn all() -> &'static [AlarmMetric] {
        &[
            Self::Pressure,
            Self::Velocity,
            Self::Headloss,
            Self::Flow,
            Self::Head,
            Self::Quality,
            Self::PrvReductionPct,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Pressure => "Pressure (Node)",
            Self::Velocity => "Velocity (Pipe)",
            Self::Headloss => "Unit Headloss (Pipe)",
            Self::Flow => "Flow |Q| (Pipe)",
            Self::Head => "Total Head (Node)",
            Self::Quality => "Water Quality (Node)",
            Self::PrvReductionPct => "PRV Pressure Reduction (%)",
        }
    }

    pub fn unit(self, units: FlowUnits, qtype: QualityType) -> &'static str {
        match self {
            Self::Pressure => units.pressure_unit(),
            Self::Velocity => units.velocity_unit(),
            Self::Headloss => units.headloss_unit(),
            Self::Flow => units.flow_unit(),
            Self::Head => units.head_unit(),
            Self::Quality => {
                let u = qtype.unit();
                if u == "-" { "mg/L" } else { u }
            }
            Self::PrvReductionPct => "%",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AlarmRule {
    pub id: usize,
    pub name: String,
    pub metric: AlarmMetric,
    pub enabled: bool,
    pub check_min: bool,
    pub min_val: f64,
    pub check_max: bool,
    pub max_val: f64,
    #[serde(default)]
    pub is_negative_pressure: bool,
}

impl AlarmRule {
    pub fn default_rules() -> Vec<Self> {
        vec![
            Self {
                id: 1,
                name: "Negative Pressure".into(),
                metric: AlarmMetric::Pressure,
                enabled: true,
                check_min: true,
                min_val: 0.0_f64,
                check_max: false,
                max_val: 100.0_f64,
                is_negative_pressure: true,
            },
            Self::new_custom(2, AlarmMetric::Pressure),
            Self::new_custom(3, AlarmMetric::Velocity),
            Self::new_custom(4, AlarmMetric::PrvReductionPct),
        ]
    }

    pub fn new_custom(id: usize, metric: AlarmMetric) -> Self {
        match metric {
            AlarmMetric::Pressure => Self {
                id,
                name: "Pressure Range".into(),
                metric,
                enabled: false,
                check_min: true,
                min_val: 5.0_f64,
                check_max: true,
                max_val: 100.0_f64,
                is_negative_pressure: false,
            },
            AlarmMetric::Velocity => Self {
                id,
                name: "Velocity Range".into(),
                metric,
                enabled: false,
                check_min: true,
                min_val: 0.3_f64,
                check_max: true,
                max_val: 2.5_f64,
                is_negative_pressure: false,
            },
            AlarmMetric::Headloss => Self {
                id,
                name: "High Headloss".into(),
                metric,
                enabled: false,
                check_min: false,
                min_val: 0.0_f64,
                check_max: true,
                max_val: 10.0_f64,
                is_negative_pressure: false,
            },
            AlarmMetric::Flow => Self {
                id,
                name: "Pipe Flow Limit".into(),
                metric,
                enabled: false,
                check_min: false,
                min_val: 0.0_f64,
                check_max: true,
                max_val: 100.0_f64,
                is_negative_pressure: false,
            },
            AlarmMetric::Head => Self {
                id,
                name: "Hydraulic Head".into(),
                metric,
                enabled: false,
                check_min: true,
                min_val: 0.0_f64,
                check_max: true,
                max_val: 150.0_f64,
                is_negative_pressure: false,
            },
            AlarmMetric::Quality => Self {
                id,
                name: "Water Quality".into(),
                metric,
                enabled: false,
                check_min: true,
                min_val: 0.2_f64,
                check_max: true,
                max_val: 4.0_f64,
                is_negative_pressure: false,
            },
            AlarmMetric::PrvReductionPct => Self {
                id,
                name: "PRV Pressure Reduction".into(),
                metric,
                enabled: false,
                check_min: false,
                min_val: 0.0_f64,
                check_max: true,
                max_val: 70.0_f64,
                is_negative_pressure: false,
            },
        }
    }

    pub fn enforce_invariants(&mut self) {
        if self.is_negative_pressure {
            self.metric = AlarmMetric::Pressure;
            self.enabled = true;
            self.check_min = true;
            if self.min_val < 0.0_f64 {
                self.min_val = 0.0_f64;
            }
        }
        if self.metric == AlarmMetric::Pressure && self.min_val < 0.0_f64 {
            self.min_val = 0.0_f64;
        }
    }
}

#[derive(Clone, Debug)]
pub struct AlarmRuleSummary {
    pub rule_id: usize,
    pub rule_name: String,
    pub metric: AlarmMetric,
    pub is_negative_pressure: bool,
    pub count: usize,
    pub range_desc: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NetworkModel {
    pub title: String,
    pub coord_mode: CoordinateMode,
    pub crs_label: String,
    #[serde(default)]
    pub geo: GeoConfig,
    pub options: SimulationOptions,
    pub nodes: Vec<Node>,
    pub links: Vec<Link>,
    pub customers: Vec<CustomerPoint>,
    #[serde(default)]
    pub annotations: Vec<MapAnnotation>,
    #[serde(default = "AlarmRule::default_rules")]
    pub alarm_rules: Vec<AlarmRule>,
    pub allocation_rules: Vec<AllocationRule>,
    pub patterns: Vec<TimePattern>,
    pub curves: Vec<DataCurve>,
    pub controls: String,
    pub rules: String,
    pub custom_attr_defs: Vec<CustomAttributeDef>,
    pub extra_sections: Vec<(String, Vec<String>)>,
}

impl Default for NetworkModel {
    fn default() -> Self {
        let mut geo = GeoConfig::default();
        geo.projection = crate::model::projection::MapProjection::LocalXY;
        Self {
            title: "Untitled Hydraulic Network".into(),
            coord_mode: CoordinateMode::LocalXY,
            crs_label: "Local XY Grid (m)".into(),
            geo,
            options: SimulationOptions::default(),
            nodes: Vec::new(),
            links: Vec::new(),
            customers: Vec::new(),
            annotations: Vec::new(),
            alarm_rules: AlarmRule::default_rules(),
            allocation_rules: vec![
                AllocationRule {
                    name: "Rule 1 — Distribution Mains".into(),
                    max_diameter: 200.0,
                    max_distance: 35.0,
                },
                AllocationRule {
                    name: "Rule 2 — Transmission Fallback".into(),
                    max_diameter: 1000.0,
                    max_distance: 100.0,
                },
            ],
            patterns: Vec::new(),
            curves: Vec::new(),
            controls: String::new(),
            rules: String::new(),
            custom_attr_defs: vec![
                CustomAttributeDef {
                    name: "kode_aset".into(),
                    attr_type: CustomAttrType::Text,
                    default_value: String::new(),
                },
                CustomAttributeDef {
                    name: "tahun_pasang".into(),
                    attr_type: CustomAttrType::Number,
                    default_value: "2024".into(),
                },
                CustomAttributeDef {
                    name: "material".into(),
                    attr_type: CustomAttrType::Text,
                    default_value: "HDPE".into(),
                },
            ],
            extra_sections: Vec::new(),
        }
    }
}

impl NetworkModel {
    pub fn bounds(&self) -> Option<(f64, f64, f64, f64)> {
        if self.nodes.is_empty() && self.customers.is_empty() {
            return None;
        }
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_y = f64::NEG_INFINITY;

        for n in &self.nodes {
            if n.x.is_finite() && n.y.is_finite() {
                min_x = min_x.min(n.x);
                max_x = max_x.max(n.x);
                min_y = min_y.min(n.y);
                max_y = max_y.max(n.y);
            }
        }
        for l in &self.links {
            for &(vx, vy) in &l.vertices {
                if vx.is_finite() && vy.is_finite() {
                    min_x = min_x.min(vx);
                    max_x = max_x.max(vx);
                    min_y = min_y.min(vy);
                    max_y = max_y.max(vy);
                }
            }
        }
        for c in &self.customers {
            if c.x.is_finite() && c.y.is_finite() {
                min_x = min_x.min(c.x);
                max_x = max_x.max(c.x);
                min_y = min_y.min(c.y);
                max_y = max_y.max(c.y);
            }
        }
        if !min_x.is_finite() {
            return None;
        }
        Some((min_x, min_y, max_x, max_y))
    }


    fn validate_epanet_id<'a>(raw_new_id: &'a str, kind_label: &str) -> Result<&'a str, String> {
        let new_id = raw_new_id.trim();
        let valid_chars = new_id.chars().all(|c| {
            c.is_ascii()
                && !c.is_ascii_whitespace()
                && !c.is_ascii_control()
                && !matches!(c, ';' | '[' | ']' | '"')
        });
        if new_id.is_empty() || new_id.len() > 31 || !valid_chars {
            return Err(format!(
                "ID {kind_label} harus 1–31 karakter ASCII tanpa spasi, ';', '[', ']', atau '\"'."
            ));
        }
        Ok(new_id)
    }

    pub fn rename_node(&mut self, idx: usize, raw_new_id: &str) -> Result<(), String> {
        let new_id = Self::validate_epanet_id(raw_new_id, "node")?;
        let Some(node) = self.nodes.get(idx) else { return Err("Node tidak ditemukan.".into()); };
        if node.id == new_id { return Ok(()); }
        if self.nodes.iter().enumerate().any(|(i, n)| i != idx && n.id.eq_ignore_ascii_case(new_id)) {
            return Err(format!("ID node '{new_id}' sudah digunakan (EPANET bersifat case-insensitive)."));
        }
        let old_id = node.id.clone();
        self.nodes[idx].id = new_id.to_string();
        for l in &mut self.links {
            if l.from == old_id { l.from = new_id.to_string(); }
            if l.to == old_id { l.to = new_id.to_string(); }
        }
        for c in &mut self.customers {
            if c.connected_node_id.as_deref() == Some(old_id.as_str()) {
                c.connected_node_id = Some(new_id.to_string());
            }
        }
        for a in &mut self.annotations {
            if a.anchor_node_id.as_deref() == Some(old_id.as_str()) {
                a.anchor_node_id = Some(new_id.to_string());
            }
        }
        if self.options.trace_node.eq_ignore_ascii_case(&old_id) {
            self.options.trace_node = new_id.to_string();
        }
        Ok(())
    }

    pub fn rename_link(&mut self, idx: usize, raw_new_id: &str) -> Result<(), String> {
        let new_id = Self::validate_epanet_id(raw_new_id, "link")?;
        let Some(link) = self.links.get(idx) else { return Err("Link tidak ditemukan.".into()); };
        if link.id == new_id { return Ok(()); }
        if self.links.iter().enumerate().any(|(i, l)| i != idx && l.id.eq_ignore_ascii_case(new_id)) {
            return Err(format!("ID link '{new_id}' sudah digunakan (EPANET bersifat case-insensitive)."));
        }
        let old_id = link.id.clone();
        self.links[idx].id = new_id.to_string();
        for c in &mut self.customers {
            if c.connected_link_id.as_deref() == Some(old_id.as_str()) {
                c.connected_link_id = Some(new_id.to_string());
            }
        }
        Ok(())
    }

    pub fn rename_customer(&mut self, idx: usize, raw_new_id: &str) -> Result<(), String> {
        let new_id = Self::validate_epanet_id(raw_new_id, "customer")?;
        let Some(cp) = self.customers.get(idx) else { return Err("Customer tidak ditemukan.".into()); };
        if cp.id == new_id { return Ok(()); }
        if self.customers.iter().enumerate().any(|(i, c)| i != idx && c.id.eq_ignore_ascii_case(new_id)) {
            return Err(format!("ID customer '{new_id}' sudah digunakan."));
        }
        self.customers[idx].id = new_id.to_string();
        Ok(())
    }

    pub fn node_index_map(&self) -> HashMap<String, usize> {
        let mut map = HashMap::with_capacity(self.nodes.len());
        for (i, n) in self.nodes.iter().enumerate() {
            map.insert(n.id.clone(), i);
        }
        map
    }

    pub fn next_node_id(&self, prefix: &str) -> String {
        let mut n = 1usize;
        loop {
            let candidate = format!("{prefix}{n}");
            if !self.nodes.iter().any(|node| node.id.eq_ignore_ascii_case(&candidate)) {
                return candidate;
            }
            n += 1;
        }
    }

    pub fn next_link_id(&self, prefix: &str) -> String {
        let mut n = 1usize;
        loop {
            let candidate = format!("{prefix}{n}");
            if !self.links.iter().any(|link| link.id.eq_ignore_ascii_case(&candidate)) {
                return candidate;
            }
            n += 1;
        }
    }


    /// Merge another imported network (.inp / .net) into this model.
    /// Automatically prefixes colliding IDs and places the imported network beside the existing one if their bounds overlap.
    pub fn merge_network(&mut self, mut other: NetworkModel, place_beside: bool) -> (usize, usize) {
        if self.nodes.is_empty() {
            let nn = other.nodes.len();
            let nl = other.links.len();
            *self = other;
            return (nn, nl);
        }

        // Compute horizontal offset if placing beside and bounds overlap (CRS-aware minimum gap)
        let min_gap = match self.geo.projection {
            crate::model::projection::MapProjection::Wgs84LonLat => 0.0005_f64,
            _ => 40.0_f64,
        };
        let (dx, dy) = if place_beside {
            if let (Some((ax0, ay0, ax1, ay1)), Some((bx0, by0, bx1, by1))) = (self.bounds(), other.bounds()) {
                let overlaps = !(bx1 < ax0 || bx0 > ax1 || by1 < ay0 || by0 > ay1);
                if overlaps {
                    let gap = ((ax1 - ax0).abs().max(bx1 - bx0).abs() * 0.15_f64).max(min_gap);
                    let shift_x = (ax1 + gap) - bx0;
                    let shift_y = ((ay0 + ay1) - (by0 + by1)) * 0.5_f64;
                    (shift_x, shift_y)
                } else {
                    (0.0_f64, 0.0_f64)
                }
            } else {
                (0.0_f64, 0.0_f64)
            }
        } else {
            (0.0_f64, 0.0_f64)
        };

        // Case-insensitive existing ID sets for all entity collections
        let mut used_nodes: std::collections::HashSet<String> =
            self.nodes.iter().map(|n| n.id.to_ascii_lowercase()).collect();
        let mut used_links: std::collections::HashSet<String> =
            self.links.iter().map(|l| l.id.to_ascii_lowercase()).collect();
        let mut used_customers: std::collections::HashSet<String> =
            self.customers.iter().map(|c| c.id.to_ascii_lowercase()).collect();
        let mut used_patterns: std::collections::HashSet<String> =
            self.patterns.iter().map(|p| p.id.to_ascii_lowercase()).collect();
        let mut used_curves: std::collections::HashSet<String> =
            self.curves.iter().map(|c| c.id.to_ascii_lowercase()).collect();
        let mut used_annots: std::collections::HashSet<String> =
            self.annotations.iter().map(|a| a.id.to_ascii_lowercase()).collect();

        // Allocate a collision-free EPANET ID (<= 31 ASCII chars, case-insensitively unique)
        fn alloc_merged_id(
            orig: &str,
            prefix: &str,
            used_lower: &mut std::collections::HashSet<String>,
        ) -> String {
            const MAX_ID: usize = 31;
            let raw = if prefix.is_empty() {
                orig.to_string()
            } else {
                format!("{prefix}{orig}")
            };
            let mut base: String = raw.chars().take(MAX_ID).collect();
            if base.is_empty() {
                base = "ID".into();
            }
            if !used_lower.contains(&base.to_ascii_lowercase()) {
                used_lower.insert(base.to_ascii_lowercase());
                return base;
            }
            let mut idx = 2usize;
            loop {
                let suf = format!("_{idx}");
                let max_base = MAX_ID.saturating_sub(suf.len()).max(1);
                let trunc: String = base.chars().take(max_base).collect();
                let cand = format!("{trunc}{suf}");
                if !used_lower.contains(&cand.to_ascii_lowercase()) {
                    used_lower.insert(cand.to_ascii_lowercase());
                    return cand;
                }
                idx += 1;
            }
        }

        // Choose unique readable prefix if any node, link, customer, pattern, or curve collides
        let has_any_col = other.nodes.iter().any(|n| used_nodes.contains(&n.id.to_ascii_lowercase()))
            || other.links.iter().any(|l| used_links.contains(&l.id.to_ascii_lowercase()))
            || other.customers.iter().any(|c| used_customers.contains(&c.id.to_ascii_lowercase()))
            || other.patterns.iter().any(|p| used_patterns.contains(&p.id.to_ascii_lowercase()))
            || other.curves.iter().any(|c| used_curves.contains(&c.id.to_ascii_lowercase()));

        let prefix = if has_any_col {
            let mut prefix_idx = 2usize;
            loop {
                let p = format!("M{prefix_idx}_");
                let ok_nodes = other.nodes.iter().all(|n| {
                    let cand: String = format!("{p}{}", n.id).chars().take(31).collect();
                    !used_nodes.contains(&cand.to_ascii_lowercase())
                });
                let ok_links = other.links.iter().all(|l| {
                    let cand: String = format!("{p}{}", l.id).chars().take(31).collect();
                    !used_links.contains(&cand.to_ascii_lowercase())
                });
                if ok_nodes && ok_links {
                    break p;
                }
                prefix_idx += 1;
            }
        } else {
            String::new()
        };

        // Merge Patterns (case-insensitive remap if colliding or prefixed)
        let mut pat_remap: HashMap<String, String> = HashMap::new();
        for mut pat in other.patterns.drain(..) {
            let old_key = pat.id.to_ascii_lowercase();
            let needs_rename = used_patterns.contains(&old_key) || pat.id.len() > 31;
            let new_id = if needs_rename {
                let pfx = if prefix.is_empty() { "P2_" } else { prefix.as_str() };
                alloc_merged_id(&pat.id, pfx, &mut used_patterns)
            } else {
                alloc_merged_id(&pat.id, "", &mut used_patterns)
            };
            if new_id != pat.id {
                pat_remap.insert(old_key, new_id.clone());
                pat.id = new_id;
            }
            self.patterns.push(pat);
        }

        // Merge Curves (case-insensitive remap if colliding or prefixed)
        let mut curve_remap: HashMap<String, String> = HashMap::new();
        for mut cv in other.curves.drain(..) {
            let old_key = cv.id.to_ascii_lowercase();
            let needs_rename = used_curves.contains(&old_key) || cv.id.len() > 31;
            let new_id = if needs_rename {
                let pfx = if prefix.is_empty() { "C2_" } else { prefix.as_str() };
                alloc_merged_id(&cv.id, pfx, &mut used_curves)
            } else {
                alloc_merged_id(&cv.id, "", &mut used_curves)
            };
            if new_id != cv.id {
                curve_remap.insert(old_key, new_id.clone());
                cv.id = new_id;
            }
            self.curves.push(cv);
        }

        // Merge Nodes
        let mut node_remap: HashMap<String, String> = HashMap::new();
        let added_nodes = other.nodes.len();
        for mut n in other.nodes.drain(..) {
            n.x += dx;
            n.y += dy;
            let old_key = n.id.to_ascii_lowercase();
            let new_id = alloc_merged_id(&n.id, &prefix, &mut used_nodes);
            if new_id != n.id {
                node_remap.insert(old_key, new_id.clone());
                n.id = new_id;
            }
            if let Some(mapped_pat) = pat_remap.get(&n.demand_pattern.to_ascii_lowercase()) {
                n.demand_pattern = mapped_pat.clone();
            }
            if let Some(mapped_hp) = pat_remap.get(&n.head_pattern.to_ascii_lowercase()) {
                n.head_pattern = mapped_hp.clone();
            }
            if let Some(mapped_vc) = curve_remap.get(&n.vol_curve.to_ascii_lowercase()) {
                n.vol_curve = mapped_vc.clone();
            }
            self.nodes.push(n);
        }

        // Merge Links
        let mut link_remap: HashMap<String, String> = HashMap::new();
        let added_links = other.links.len();
        for mut l in other.links.drain(..) {
            let old_key = l.id.to_ascii_lowercase();
            let new_id = alloc_merged_id(&l.id, &prefix, &mut used_links);
            if new_id != l.id {
                link_remap.insert(old_key, new_id.clone());
                l.id = new_id;
            }
            if let Some(nf) = node_remap.get(&l.from.to_ascii_lowercase()) {
                l.from = nf.clone();
            }
            if let Some(nt) = node_remap.get(&l.to.to_ascii_lowercase()) {
                l.to = nt.clone();
            }
            for v in &mut l.vertices {
                v.0 += dx;
                v.1 += dy;
            }
            if let Some(mapped_vc) = curve_remap.get(&l.valve_curve.to_ascii_lowercase()) {
                l.valve_curve = mapped_vc.clone();
            }
            if l.kind == LinkKind::Pump && !l.pump_params.trim().is_empty() {
                let mut toks: Vec<String> = l.pump_params.split_whitespace().map(|s| s.to_string()).collect();
                let mut ti = 0usize;
                while ti + 1 < toks.len() {
                    if toks[ti].eq_ignore_ascii_case("HEAD") {
                        if let Some(mc) = curve_remap.get(&toks[ti + 1].to_ascii_lowercase()) {
                            toks[ti + 1] = mc.clone();
                        }
                        ti += 2;
                    } else if toks[ti].eq_ignore_ascii_case("PATTERN") {
                        if let Some(mp) = pat_remap.get(&toks[ti + 1].to_ascii_lowercase()) {
                            toks[ti + 1] = mp.clone();
                        }
                        ti += 2;
                    } else {
                        ti += 1;
                    }
                }
                l.pump_params = toks.join(" ");
            }
            self.links.push(l);
        }

        // Merge Customers
        for mut c in other.customers.drain(..) {
            c.x += dx;
            c.y += dy;
            if let Some((sx, sy)) = c.snap_point {
                c.snap_point = Some((sx + dx, sy + dy));
            }
            c.id = alloc_merged_id(&c.id, &prefix, &mut used_customers);
            if let Some(cn) = c.connected_node_id.clone() {
                if let Some(mn) = node_remap.get(&cn.to_ascii_lowercase()) {
                    c.connected_node_id = Some(mn.clone());
                }
            }
            if let Some(cl) = c.connected_link_id.clone() {
                if let Some(ml) = link_remap.get(&cl.to_ascii_lowercase()) {
                    c.connected_link_id = Some(ml.clone());
                }
            }
            if let Some(mp) = pat_remap.get(&c.pattern.to_ascii_lowercase()) {
                c.pattern = mp.clone();
            }
            self.customers.push(c);
        }

        // Merge Annotations
        for mut a in other.annotations.drain(..) {
            a.x += dx;
            a.y += dy;
            a.id = alloc_merged_id(&a.id, &prefix, &mut used_annots);
            if let Some(an) = a.anchor_node_id.clone() {
                if let Some(mn) = node_remap.get(&an.to_ascii_lowercase()) {
                    a.anchor_node_id = Some(mn.clone());
                }
            }
            self.annotations.push(a);
        }

        // Append non-empty Controls / Rules
        if !other.controls.trim().is_empty() {
            if !self.controls.trim().is_empty() {
                self.controls.push('\n');
            }
            self.controls.push_str(other.controls.trim());
        }
        if !other.rules.trim().is_empty() {
            if !self.rules.trim().is_empty() {
                self.rules.push('\n');
            }
            self.rules.push_str(other.rules.trim());
        }

        (added_nodes, added_links)
    }

    pub fn next_annotation_id(&self) -> String {
        let mut n = 1usize;
        loop {
            let candidate = format!("TXT{n}");
            if !self.annotations.iter().any(|a| a.id.eq_ignore_ascii_case(&candidate)) {
                return candidate;
            }
            n += 1;
        }
    }

    pub fn next_customer_id(&self) -> String {
        let mut n = 1usize;
        loop {
            let candidate = format!("CP{n}");
            if !self.customers.iter().any(|c| c.id.eq_ignore_ascii_case(&candidate)) {
                return candidate;
            }
            n += 1;
        }
    }

    pub fn count_by_kind(&self) -> (usize, usize, usize, usize, usize, usize, usize) {
        let mut j = 0;
        let mut r = 0;
        let mut t = 0;
        for n in &self.nodes {
            if !n.active {
                continue;
            }
            match n.kind {
                NodeKind::Junction => j += 1,
                NodeKind::Reservoir => r += 1,
                NodeKind::Tank => t += 1,
            }
        }
        let mut p = 0;
        let mut pu = 0;
        let mut v = 0;
        for l in &self.links {
            if !l.active {
                continue;
            }
            match l.kind {
                LinkKind::Pipe => p += 1,
                LinkKind::Pump => pu += 1,
                LinkKind::Valve => v += 1,
            }
        }
        let cp = self.customers.iter().filter(|c| c.active).count();
        (j, r, t, p, pu, v, cp)
    }

    /// Returns map of Junction ID -> extra demand (in project flow units) allocated from active Customer Points.
    pub fn allocated_demand_by_node(&self) -> HashMap<String, f64> {
        let mut map = HashMap::new();
        for c in &self.customers {
            if !c.active {
                continue;
            }
            if let Some(nid) = &c.connected_node_id {
                let q = self.options.units.convert_daily_demand(c.demand_per_day);
                *map.entry(nid.clone()).or_insert(0.0) += q;
            }
        }
        map
    }

    /// Project world point `(wx, wy)` onto `self.links[link_idx]` polyline.
    /// Returns `(snap_x, snap_y, frac_along_0_to_1)` where `frac` is cumulative distance ratio `[0..=1]`.
    pub fn project_point_onto_pipe(&self, link_idx: usize, wx: f64, wy: f64) -> Option<(f64, f64, f64)> {
        let link = self.links.get(link_idx)?;
        if link.kind != LinkKind::Pipe {
            return None;
        }
        let na = self.nodes.iter().find(|n| n.id == link.from)?;
        let nb = self.nodes.iter().find(|n| n.id == link.to)?;
        let mut poly: Vec<(f64, f64)> = Vec::with_capacity(link.vertices.len() + 2);
        poly.push((na.x, na.y));
        poly.extend_from_slice(&link.vertices);
        poly.push((nb.x, nb.y));

        let mut cum_s: Vec<f64> = Vec::with_capacity(poly.len());
        cum_s.push(0.0);
        for i in 1..poly.len() {
            let l = ((poly[i].0 - poly[i - 1].0).powi(2) + (poly[i].1 - poly[i - 1].1).powi(2)).sqrt();
            cum_s.push(cum_s[i - 1] + l);
        }
        let total = *cum_s.last().unwrap_or(&0.0);
        if total <= 1e-12 {
            return None;
        }

        let mut best_d2 = f64::INFINITY;
        let mut best = (wx, wy, 0.5_f64);
        for i in 0..(poly.len() - 1) {
            let (ax, ay) = poly[i];
            let (bx, by) = poly[i + 1];
            let dx = bx - ax;
            let dy = by - ay;
            let len2 = dx * dx + dy * dy;
            let t = if len2 > 1e-18 {
                (((wx - ax) * dx + (wy - ay) * dy) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let px = ax + dx * t;
            let py = ay + dy * t;
            let d2 = (wx - px).powi(2) + (wy - py).powi(2);
            if d2 < best_d2 {
                best_d2 = d2;
                let s = cum_s[i] + t * len2.sqrt();
                best = (px, py, (s / total).clamp(0.0, 1.0));
            }
        }
        Some(best)
    }

    /// Split `self.links[link_idx]` at `new_node_id` (located at `(snap_x, snap_y)`), dividing its length
    /// proportionally by cumulative distance along the polyline and preserving vertices on each side.
    /// Returns `(seg1_id, seg2_id, len1, len2)`.
    pub fn split_pipe_at_node(
        &mut self,
        link_idx: usize,
        new_node_id: &str,
        snap_x: f64,
        snap_y: f64,
    ) -> Result<(String, String, f64, f64), String> {
        let Some(orig) = self.links.get(link_idx).cloned() else {
            return Err("Indeks pipa tidak ditemukan.".into());
        };
        if orig.kind != LinkKind::Pipe {
            return Err("Hanya segmen Pipe yang dapat di-split.".into());
        }
        let na = self
            .nodes
            .iter()
            .find(|n| n.id == orig.from)
            .ok_or_else(|| "Node awal pipa tidak ditemukan.".to_string())?;
        let nb = self
            .nodes
            .iter()
            .find(|n| n.id == orig.to)
            .ok_or_else(|| "Node akhir pipa tidak ditemukan.".to_string())?;

        let mut poly: Vec<(f64, f64)> = Vec::with_capacity(orig.vertices.len() + 2);
        poly.push((na.x, na.y));
        poly.extend_from_slice(&orig.vertices);
        poly.push((nb.x, nb.y));

        let mut cum_s: Vec<f64> = Vec::with_capacity(poly.len());
        cum_s.push(0.0);
        for i in 1..poly.len() {
            let l = ((poly[i].0 - poly[i - 1].0).powi(2) + (poly[i].1 - poly[i - 1].1).powi(2)).sqrt();
            cum_s.push(cum_s[i - 1] + l);
        }
        let total = (*cum_s.last().unwrap_or(&0.0)).max(1e-12);

        let mut best_d2 = f64::INFINITY;
        let mut best_s = total * 0.5;
        for i in 0..(poly.len() - 1) {
            let (ax, ay) = poly[i];
            let (bx, by) = poly[i + 1];
            let dx = bx - ax;
            let dy = by - ay;
            let len2 = dx * dx + dy * dy;
            let t = if len2 > 1e-18 {
                (((snap_x - ax) * dx + (snap_y - ay) * dy) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let px = ax + dx * t;
            let py = ay + dy * t;
            let d2 = (snap_x - px).powi(2) + (snap_y - py).powi(2);
            if d2 < best_d2 {
                best_d2 = d2;
                best_s = cum_s[i] + t * len2.sqrt();
            }
        }

        let frac = (best_s / total).clamp(0.005, 0.995);
        let len1 = (orig.length * frac).max(0.1);
        let len2 = (orig.length * (1.0 - frac)).max(0.1);

        let mut verts1 = Vec::new();
        let mut verts2 = Vec::new();
        for vi in 1..(poly.len() - 1) {
            let sv = cum_s[vi];
            if sv < best_s - 1e-6 {
                verts1.push(poly[vi]);
            } else if sv > best_s + 1e-6 {
                verts2.push(poly[vi]);
            }
        }

        let mut used_ids: std::collections::HashSet<String> = self.links.iter().map(|l| l.id.clone()).collect();
        let seg1_id = orig.id.clone();
        let seg2_id = sanitize_epanet_id(&format!("{}_2", orig.id), "P", &mut used_ids);

        let mut seg1 = orig.clone();
        seg1.to = new_node_id.to_string();
        seg1.length = len1;
        seg1.vertices = verts1;
        seg1.saved_manual_length = None;

        let mut seg2 = orig;
        seg2.id = seg2_id.clone();
        seg2.from = new_node_id.to_string();
        seg2.length = len2;
        seg2.vertices = verts2;
        seg2.saved_manual_length = None;

        self.links[link_idx] = seg1;
        self.links.push(seg2);
        Ok((seg1_id, seg2_id, len1, len2))
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ScenarioSummary {
    pub min_pressure: f64,
    pub max_pressure: f64,
    pub max_velocity: f64,
    pub total_demand: f64,
    pub neg_pressure_nodes: usize,
    pub steps: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScenarioBranch {
    pub name: String,
    pub description: String,
    pub model: NetworkModel,
    pub last_summary: Option<ScenarioSummary>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectDocument {
    pub version: String,
    pub active_scenario: usize,
    pub scenarios: Vec<ScenarioBranch>,
}

impl ProjectDocument {
    pub fn from_model(model: NetworkModel) -> Self {
        Self {
            version: "0.3".into(),
            active_scenario: 0,
            scenarios: vec![ScenarioBranch {
                name: "Baseline".into(),
                description: "Model utama referensi".into(),
                model,
                last_summary: None,
            }],
        }
    }

    pub fn active_model(&self) -> &NetworkModel {
        let idx = self.active_scenario.min(self.scenarios.len().saturating_sub(1));
        &self.scenarios[idx].model
    }

    pub fn active_model_mut(&mut self) -> &mut NetworkModel {
        let idx = self.active_scenario.min(self.scenarios.len().saturating_sub(1));
        &mut self.scenarios[idx].model
    }
}

/// Compact, cache-friendly indexed map for per-timestep simulation results.
/// Shares a single `Arc<HashMap<String, usize>>` across all EPS timesteps so large simulations
/// avoid cloning millions of ID strings and allocating per-step hash tables.
#[derive(Clone, Debug)]
pub struct StepMap<V> {
    index: std::sync::Arc<HashMap<String, usize>>,
    values: Vec<V>,
}

impl<V> StepMap<V> {
    pub fn empty() -> Self {
        Self {
            index: std::sync::Arc::new(HashMap::new()),
            values: Vec::new(),
        }
    }

    pub fn from_shared(index: std::sync::Arc<HashMap<String, usize>>, values: Vec<V>) -> Self {
        Self { index, values }
    }

    #[allow(dead_code)]
    pub fn from_map(map: HashMap<String, V>) -> Self {
        let mut index = HashMap::with_capacity(map.len());
        let mut values = Vec::with_capacity(map.len());
        for (k, v) in map {
            let idx = values.len();
            index.insert(k, idx);
            values.push(v);
        }
        Self {
            index: std::sync::Arc::new(index),
            values,
        }
    }

    pub fn get<K: AsRef<str>>(&self, key: K) -> Option<&V> {
        let &idx = self.index.get(key.as_ref())?;
        self.values.get(idx)
    }

    #[allow(dead_code)]
    pub fn get_mut<K: AsRef<str>>(&mut self, key: K) -> Option<&mut V> {
        let &idx = self.index.get(key.as_ref())?;
        self.values.get_mut(idx)
    }

    pub fn get_index_mut(&mut self, idx: usize) -> Option<&mut V> {
        self.values.get_mut(idx)
    }

    pub fn values(&self) -> std::slice::Iter<'_, V> {
        self.values.iter()
    }
}

impl<V> std::ops::Index<&str> for StepMap<V> {
    type Output = V;

    fn index(&self, key: &str) -> &Self::Output {
        self.get(key).expect("key not found in StepMap")
    }
}

#[derive(Clone, Debug, Default)]
pub struct NodeStepResult {
    pub pressure: f64,
    pub head: f64,
    pub demand: f64,
    pub quality: f64,
    /// OWA-EPANET 2.3 PDA demand deficit (`EN_DEMANDDEFICIT`) in active flow units.
    pub demand_deficit: f64,
    /// OWA-EPANET 2.3 FAVAD node leakage outflow (`EN_LEAKAGEFLOW`) in active flow units.
    pub leakage: f64,
}

#[derive(Clone, Debug, Default)]
pub struct LinkStepResult {
    pub flow: f64,
    pub velocity: f64,
    pub headloss: f64,
    pub status: i32,
    /// OWA-EPANET 2.3 FAVAD pipe leakage rate (`EN_LINK_LEAKAGE`) in active flow units.
    pub leakage: f64,
    /// OWA-EPANET 2.3 pump instantaneous power (`EN_ENERGY`, kW for SI / hp for US).
    pub energy_kw: f64,
    /// OWA-EPANET 2.3 pump state (`EN_PUMP_STATE`: 0=XHEAD, 2=CLOSED, 3=OPEN, 5=XFLOW; -1 for non-pumps).
    pub pump_state: i32,
}

#[derive(Clone, Debug)]
pub struct SimulationStep {
    pub time_sec: i64,
    pub nodes: StepMap<NodeStepResult>,
    pub links: StepMap<LinkStepResult>,
}


pub fn headloss_formula_label(code: &str) -> &'static str {
    match code.to_uppercase().as_str() {
        "H-W" | "HW" => "H-W (Hazen-Williams)",
        "D-W" | "DW" => "D-W (Darcy-Weisbach)",
        "C-M" | "CM" => "C-M (Chezy-Manning)",
        _ => "H-W (Hazen-Williams)",
    }
}

/// Natural alphanumeric string comparator so "J9" < "J10" and "P2" < "P12".
pub fn nat_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let mut ia = a.chars().peekable();
    let mut ib = b.chars().peekable();
    loop {
        match (ia.peek().copied(), ib.peek().copied()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some(ca), Some(cb)) if ca.is_ascii_digit() && cb.is_ascii_digit() => {
                let mut na = String::new();
                while let Some(&c) = ia.peek() {
                    if c.is_ascii_digit() { na.push(c); ia.next(); } else { break; }
                }
                let mut nb = String::new();
                while let Some(&c) = ib.peek() {
                    if c.is_ascii_digit() { nb.push(c); ib.next(); } else { break; }
                }
                let ta = na.trim_start_matches('0');
                let tb = nb.trim_start_matches('0');
                let ord = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb)).then_with(|| na.len().cmp(&nb.len()));
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
            }
            (Some(ca), Some(cb)) => {
                ia.next();
                ib.next();
                let ord = ca.to_ascii_lowercase().cmp(&cb.to_ascii_lowercase()).then_with(|| ca.cmp(&cb));
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}

pub fn valve_type_label(code: &str) -> &'static str {
    match code {
        "PRV" => "PRV (Pressure Reducing)",
        "PSV" => "PSV (Pressure Sustaining)",
        "PBV" => "PBV (Pressure Breaker)",
        "FCV" => "FCV (Flow Control)",
        "TCV" => "TCV (Throttle Control)",
        "GPV" => "GPV (General Purpose)",
        _ => "PRV (Pressure Reducing)",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SimulationCompletion {
    Completed,
    Truncated,
}

#[derive(Clone, Debug)]
pub struct SimulationResults {
    pub completion: SimulationCompletion,
    pub units: FlowUnits,
    pub quality_type: QualityType,
    pub steps: Vec<SimulationStep>,
    pub warnings: Vec<String>,
    pub report_text: String,
    pub min_pressure: f64,
    pub max_pressure: f64,
    pub min_head: f64,
    pub max_head: f64,
    pub min_demand: f64,
    pub max_demand: f64,
    pub min_quality: f64,
    pub max_quality: f64,
    pub min_flow: f64,
    pub max_flow: f64,
    pub min_velocity: f64,
    pub max_velocity: f64,
    pub min_headloss: f64,
    pub max_headloss: f64,
    pub max_demand_deficit: f64,
    pub max_node_leakage: f64,
    pub max_link_leakage: f64,
    #[allow(dead_code)]
    pub max_pump_energy_kw: f64,
    pub elapsed_ms: u128,
}

impl SimulationResults {
    pub fn step(&self, idx: usize) -> Option<&SimulationStep> {
        self.steps.get(idx)
    }

    pub fn format_time(sec: i64) -> String {
        let hours = sec / 3600;
        let mins = (sec % 3600) / 60;
        format!("{hours:02}:{mins:02}")
    }

    pub fn to_summary(&self, model: &NetworkModel) -> ScenarioSummary {
        let active_junctions: Vec<&str> = model
            .nodes
            .iter()
            .filter(|n| n.active && n.kind == NodeKind::Junction)
            .map(|n| n.id.as_str())
            .collect();

        let mut neg_nodes: std::collections::HashSet<&str> = std::collections::HashSet::new();
        let mut demand_sum_across_steps = 0.0f64;

        for st in &self.steps {
            let mut step_dem = 0.0f64;
            for &nid in &active_junctions {
                if let Some(nr) = st.nodes.get(nid) {
                    if nr.demand > 0.0 {
                        step_dem += nr.demand;
                    }
                    if nr.pressure < 0.0 {
                        neg_nodes.insert(nid);
                    }
                }
            }
            demand_sum_across_steps += step_dem;
        }

        let total_dem = if self.steps.is_empty() {
            0.0
        } else {
            demand_sum_across_steps / (self.steps.len() as f64)
        };

        ScenarioSummary {
            min_pressure: self.min_pressure,
            max_pressure: self.max_pressure,
            max_velocity: self.max_velocity,
            total_demand: total_dem,
            neg_pressure_nodes: neg_nodes.len(),
            steps: self.steps.len(),
        }
    }
}


#[derive(Clone, Debug)]
pub struct SimulationError {
    pub summary: String,
    pub details: Vec<String>,
    pub raw_report: String,
}

impl SimulationResults {
    pub fn node_pressure_range(&self, node_id: &str) -> Option<(f64, f64)> {
        let mut mn = f64::INFINITY;
        let mut mx = f64::NEG_INFINITY;
        for st in &self.steps {
            if let Some(nr) = st.nodes.get(node_id) {
                mn = mn.min(nr.pressure);
                mx = mx.max(nr.pressure);
            }
        }
        if mn.is_finite() { Some((mn, mx)) } else { None }
    }

    pub fn link_max_abs_flow(&self, link_id: &str) -> Option<f64> {
        let mut mx = 0.0f64;
        let mut found = false;
        for st in &self.steps {
            if let Some(lr) = st.links.get(link_id) {
                mx = mx.max(lr.flow.abs());
                found = true;
            }
        }
        if found { Some(mx) } else { None }
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn test_sanitize_epanet_id_rules() {
        let mut used = HashSet::new();
        let a = sanitize_epanet_id("Pipa Utama; komentar [BAD]", "P", &mut used);
        assert!(!a.contains(' '));
        assert!(!a.contains(';'));
        assert!(!a.contains('['));
        assert!(a.len() <= 31);

        // Duplicate gets unique suffix and still obeys <= 31 chars
        let long_raw = "ABCDEFGHIJKLMNOPQRSTUVWXYZ_1234567890_EXTRA";
        let b1 = sanitize_epanet_id(long_raw, "J", &mut used);
        let b2 = sanitize_epanet_id(long_raw, "J", &mut used);
        assert_ne!(b1, b2);
        assert!(b1.len() <= 31);
        assert!(b2.len() <= 31);
    }

    #[test]
    fn test_to_summary_aggregates_all_eps_steps() {
        let mut model = NetworkModel::default();
        model.nodes.push(Node::new_junction("J1".into(), 0.0, 0.0));
        model.nodes.push(Node::new_junction("J2".into(), 10.0, 0.0));

        let mut step0_nodes = HashMap::new();
        step0_nodes.insert("J1".to_string(), NodeStepResult { pressure: 25.0, head: 35.0, demand: 2.0, ..Default::default() });
        step0_nodes.insert("J2".to_string(), NodeStepResult { pressure: 20.0, head: 30.0, demand: 2.0, ..Default::default() });

        let mut step1_nodes = HashMap::new();
        step1_nodes.insert("J1".to_string(), NodeStepResult { pressure: 15.0, head: 25.0, demand: 4.0, ..Default::default() });
        step1_nodes.insert("J2".to_string(), NodeStepResult { pressure: -3.5, head: 6.5, demand: 4.0, ..Default::default() });

        let res = SimulationResults {
            completion: SimulationCompletion::Completed,
            units: FlowUnits::Lps,
            quality_type: QualityType::None,
            steps: vec![
                SimulationStep { time_sec: 0, nodes: StepMap::from_map(step0_nodes), links: StepMap::empty() },
                SimulationStep { time_sec: 3600, nodes: StepMap::from_map(step1_nodes), links: StepMap::empty() },
            ],
            warnings: Vec::new(),
            report_text: String::new(),
            min_pressure: -3.5,
            max_pressure: 25.0,
            min_head: 6.5,
            max_head: 35.0,
            min_demand: 2.0,
            max_demand: 4.0,
            min_quality: 0.0,
            max_quality: 0.0,
            min_flow: 0.0,
            max_flow: 0.0,
            min_velocity: 0.0,
            max_velocity: 0.0,
            min_headloss: 0.0,
            max_headloss: 0.0,
            max_demand_deficit: 0.0,
            max_node_leakage: 0.0,
            max_link_leakage: 0.0,
            max_pump_energy_kw: 0.0,
            elapsed_ms: 1,
        };

        let summary = res.to_summary(&model);
        assert_eq!(summary.neg_pressure_nodes, 1);
        assert!((summary.total_demand - 6.0).abs() < 1e-9);
    }

    #[test]
    fn test_rename_case_insensitive_and_updates_trace_node() {
        let mut m = NetworkModel::default();
        m.nodes.push(Node::new_junction("J1".into(), 0.0, 0.0));
        m.nodes.push(Node::new_junction("J2".into(), 10.0, 0.0));
        m.options.trace_node = "J1".into();

        // Collides case-insensitively with J2
        assert!(m.rename_node(0, "j2").is_err());
        // Invalid EPANET char rejected
        assert!(m.rename_node(0, "J1[bad]").is_err());
        // Valid rename updates trace_node
        assert!(m.rename_node(0, "J_MAIN").is_ok());
        assert_eq!(m.options.trace_node, "J_MAIN");
    }

    #[test]
    fn test_merge_network_remaps_all_refs_and_respects_31_char_limit() {
        let mut base = NetworkModel::default();
        base.geo.projection = crate::model::projection::MapProjection::Wgs84LonLat;
        base.patterns.push(TimePattern { id: "PAT1".into(), multipliers: vec![1.0] });
        base.curves.push(DataCurve { id: "C1".into(), kind: CurveKind::Pump, points: vec![(0.0, 40.0)] });
        base.nodes.push(Node::new_reservoir("R_VERY_LONG_NODE_IDENTIFIER_123".into(), 110.400, -7.000));
        base.nodes.push(Node::new_junction("J1".into(), 110.401, -7.000));
        base.links.push(Link::new_pipe("P1".into(), "R_VERY_LONG_NODE_IDENTIFIER_123".into(), "J1".into(), 100.0));

        let mut other = base.clone();
        other.nodes[0].head_pattern = "PAT1".into();
        let mut tk = Node::new_tank("T1".into(), 110.402, -7.000);
        tk.vol_curve = "C1".into();
        other.nodes.push(tk);
        let mut pump = Link::new_pump("PMP1".into(), "R_VERY_LONG_NODE_IDENTIFIER_123".into(), "J1".into());
        pump.pump_params = "HEAD C1 PATTERN PAT1".into();
        other.links.push(pump);
        let mut cp = CustomerPoint::new("CP1".into(), 110.4005, -7.000, 10.0);
        cp.connected_node_id = Some("J1".into());
        cp.connected_link_id = Some("P1".into());
        cp.snap_point = Some((110.4005, -7.000));
        other.customers.push(cp);

        base.merge_network(other, true);

        // All IDs must obey EPANET <= 31 chars
        assert!(base.nodes.iter().all(|n| n.id.len() <= 31));
        assert!(base.links.iter().all(|l| l.id.len() <= 31));
        // Merged WGS84 network should NOT shift by 40 degrees
        let max_lon = base.nodes.iter().map(|n| n.x).fold(f64::NEG_INFINITY, f64::max);
        assert!(max_lon < 111.0, "WGS84 place_beside shifted too far: {max_lon}");
        // Merged pump remapped both HEAD curve and PATTERN
        let merged_pump = base.links.iter().find(|l| l.kind == LinkKind::Pump).unwrap();
        assert!(!merged_pump.pump_params.contains(" C1 ") && !merged_pump.pump_params.ends_with(" PAT1"));
        // Merged tank vol_curve remapped
        let merged_tank = base.nodes.iter().find(|n| n.kind == NodeKind::Tank).unwrap();
        assert_ne!(merged_tank.vol_curve, "C1");
        // Merged customer connected_link_id and snap_point updated
        let merged_cp = &base.customers[0];
        assert_ne!(merged_cp.connected_link_id.as_deref(), Some("P1"));
        assert!((merged_cp.snap_point.unwrap().0 - merged_cp.x).abs() < 1e-9);
    }

    #[test]
    fn test_node_relative_elevation_defaults_and_actual_elevation() {
        let mut j = Node::new_junction("J1".into(), 0.0, 0.0);
        j.elevation = 20.0;
        assert_eq!(j.relative_elevation, 0.0);
        assert!((j.actual_elevation() - 20.0).abs() < 1e-9);

        // Buried pipe (-1.5 m)
        j.relative_elevation = -1.5;
        assert!((j.actual_elevation() - 18.5).abs() < 1e-9);

        // Multi-story elevated node (+5.0 m above ground)
        j.relative_elevation = 5.0;
        assert!((j.actual_elevation() - 25.0).abs() < 1e-9);

        // Backward compatibility: JSON without `relative_elevation` deserializes as 0.0
        let mut val = serde_json::to_value(&j).unwrap();
        val.as_object_mut().unwrap().remove("relative_elevation");
        let loaded: Node = serde_json::from_value(val).unwrap();
        assert_eq!(loaded.relative_elevation, 0.0);
        assert!((loaded.actual_elevation() - 20.0).abs() < 1e-9);
    }

    #[test]
    fn test_split_pipe_at_node_proportional_length_and_vertices() {
        let mut m = NetworkModel::default();
        m.nodes.push(Node::new_junction("J1".into(), 0.0, 0.0));
        m.nodes.push(Node::new_junction("J2".into(), 200.0, 0.0));
        let mut p = Link::new_pipe("P1".into(), "J1".into(), "J2".into(), 400.0);
        p.vertices = vec![(50.0, 0.0), (150.0, 0.0)];
        m.links.push(p);

        let (sx, sy, frac) = m.project_point_onto_pipe(0, 60.0, 2.0).expect("must project onto pipe");
        assert!((sx - 60.0).abs() < 1e-6);
        assert!(sy.abs() < 1e-6);
        assert!((frac - 0.3).abs() < 1e-6);

        m.nodes.push(Node::new_junction("J_NEW".into(), sx, sy));
        let (id1, id2, l1, l2) = m.split_pipe_at_node(0, "J_NEW", sx, sy).expect("split must succeed");
        assert_eq!(id1, "P1");
        assert_eq!(id2, "P1_2");
        assert_eq!(m.links.len(), 2);
        assert!((l1 - 120.0).abs() < 1e-6, "Expected 30% of 400m = 120m, got {l1}");
        assert!((l2 - 280.0).abs() < 1e-6, "Expected 70% of 400m = 280m, got {l2}");
        assert_eq!(m.links[0].from, "J1");
        assert_eq!(m.links[0].to, "J_NEW");
        assert_eq!(m.links[0].vertices, vec![(50.0, 0.0)]);
        assert_eq!(m.links[1].from, "J_NEW");
        assert_eq!(m.links[1].to, "J2");
        assert_eq!(m.links[1].vertices, vec![(150.0, 0.0)]);
    }
}
