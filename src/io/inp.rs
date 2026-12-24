use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;

use crate::model::network::{
    CurveKind, DataCurve, DemandModel, FlowUnits, Link, LinkKind, NetworkModel, Node, NodeKind,
    QualityType, TimePattern,
};

pub fn load_inp_file(path: &str) -> Result<NetworkModel, String> {
    let content = fs::read_to_string(path).map_err(|e| format!("Gagal membaca file .inp: {e}"))?;
    parse_inp_str(&content)
}

pub fn save_inp_file(path: &str, model: &NetworkModel, for_simulation: bool) -> Result<(), String> {
    let text = export_inp_str(model, for_simulation);
    fs::write(path, text).map_err(|e| format!("Gagal menulis .inp: {e}"))?;
    if !for_simulation {
        crate::platform::commit_saved_file(path);
    }
    Ok(())
}

pub fn parse_inp_str(content: &str) -> Result<NetworkModel, String> {
    let mut model = NetworkModel::default();
    let mut section = String::new();
    let mut coords: HashMap<String, (f64, f64)> = HashMap::new();
    let mut vertices: HashMap<String, Vec<(f64, f64)>> = HashMap::new();
    let mut emitters: HashMap<String, f64> = HashMap::new();
    let mut demands_map: HashMap<String, (f64, String)> = HashMap::new();
    let mut init_qual: HashMap<String, f64> = HashMap::new();
    let mut title_lines: Vec<String> = Vec::new();
    let mut control_lines: Vec<String> = Vec::new();
    let mut rule_lines: Vec<String> = Vec::new();

    let mut pattern_map: Vec<(String, Vec<f64>)> = Vec::new();
    let mut curve_map: Vec<(String, CurveKind, Vec<(f64, f64)>)> = Vec::new();

    let mut current_extra_lines: Vec<String> = Vec::new();
    let mut current_extra_name: Option<String> = None;

    let flush_extra = |name: &mut Option<String>,
                       lines: &mut Vec<String>,
                       out: &mut Vec<(String, Vec<String>)>| {
        if let Some(sec_name) = name.take() {
            if !lines.is_empty() {
                out.push((sec_name, std::mem::take(lines)));
            }
        } else {
            lines.clear();
        }
    };

    let managed_sections: HashSet<&'static str> = [
        "[TITLE]",
        "[JUNCTIONS]",
        "[DEMANDS]",
        "[RESERVOIRS]",
        "[TANKS]",
        "[PIPES]",
        "[PUMPS]",
        "[VALVES]",
        "[EMITTERS]",
        "[QUALITY]",
        "[PATTERNS]",
        "[CURVES]",
        "[CONTROLS]",
        "[RULES]",
        "[COORDINATES]",
        "[VERTICES]",
        "[OPTIONS]",
        "[TIMES]",
        "[REPORT]",
        "[REACTIONS]",
        "[END]",
    ]
    .into_iter()
    .collect();

    let mut extra_reaction_lines: Vec<String> = Vec::new();

    let mut next_curve_hint = CurveKind::Pump;

    let parse_req_f64 = |tok: &str, line_no: usize, sec: &str, field: &str| -> Result<f64, String> {
        let v = tok.parse::<f64>().map_err(|_| {
            format!("Baris {line_no} {sec}: nilai numerik '{field}' tidak valid ('{tok}').")
        })?;
        if !v.is_finite() {
            return Err(format!("Baris {line_no} {sec}: nilai '{field}' tidak boleh NaN/Inf ('{tok}')."));
        }
        Ok(v)
    };
    let parse_opt_f64 = |tok: Option<&&str>, line_no: usize, sec: &str, field: &str| -> Result<f64, String> {
        match tok {
            None => Ok(0.0),
            Some(s) => {
                let v = s.parse::<f64>().map_err(|_| {
                    format!("Baris {line_no} {sec}: nilai numerik '{field}' tidak valid ('{s}').")
                })?;
                if !v.is_finite() {
                    return Err(format!("Baris {line_no} {sec}: nilai '{field}' tidak boleh NaN/Inf ('{s}')."));
                }
                Ok(v)
            }
        }
    };

    for (line_idx, raw_line) in content.lines().enumerate() {
        let line_no = line_idx + 1;
        let trimmed_raw = raw_line.trim();
        if trimmed_raw.starts_with(';') {
            let upper = trimmed_raw.to_uppercase();
            if section == "[CURVES]" {
                if upper.contains("PUMP") {
                    next_curve_hint = CurveKind::Pump;
                } else if upper.contains("EFFICIENCY") {
                    next_curve_hint = CurveKind::Efficiency;
                } else if upper.contains("VOLUME") {
                    next_curve_hint = CurveKind::Volume;
                } else if upper.contains("HEADLOSS") {
                    next_curve_hint = CurveKind::Headloss;
                }
            }
            continue;
        }

        let no_comment = raw_line.split(';').next().unwrap_or("").trim();
        if no_comment.is_empty() {
            continue;
        }

        if no_comment.starts_with('[') && no_comment.ends_with(']') {
            flush_extra(
                &mut current_extra_name,
                &mut current_extra_lines,
                &mut model.extra_sections,
            );
            section = no_comment.to_uppercase();
            if !managed_sections.contains(section.as_str()) {
                current_extra_name = Some(section.clone());
            }
            continue;
        }

        if current_extra_name.is_some() {
            current_extra_lines.push(raw_line.to_string());
            continue;
        }

        let cols: Vec<&str> = no_comment.split_whitespace().collect();
        match section.as_str() {
            "[TITLE]" => title_lines.push(no_comment.to_string()),
            "[DEMANDS]" if cols.len() >= 2 => {
                let nid = cols[0].to_string();
                let dem_val = parse_req_f64(cols[1], line_no, "[DEMANDS]", "Demand")?;
                let pat = cols.get(2).map(|s| (*s).to_string()).unwrap_or_default();
                let entry = demands_map.entry(nid).or_insert((0.0_f64, String::new()));
                entry.0 += dem_val;
                if entry.1.is_empty() && !pat.is_empty() {
                    entry.1 = pat;
                }
            }
            "[JUNCTIONS]" if cols.len() >= 2 => {
                let elevation = parse_req_f64(cols[1], line_no, "[JUNCTIONS]", "Elev")?;
                let base_demand = parse_opt_f64(cols.get(2), line_no, "[JUNCTIONS]", "Demand")?;
                model.nodes.push(Node {
                    id: cols[0].to_string(),
                    kind: NodeKind::Junction,
                    active: true,
                    x: f64::NAN,
                    y: f64::NAN,
                    elevation,
                    relative_elevation: 0.0,
                    auto_elev_dem: false,
                    saved_manual_elevation: None,
                    base_demand,
                    demand_pattern: cols.get(3).map(|s| (*s).to_string()).unwrap_or_default(),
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
                });
            }
            "[RESERVOIRS]" if cols.len() >= 2 => {
                let elevation = parse_req_f64(cols[1], line_no, "[RESERVOIRS]", "Head")?;
                model.nodes.push(Node {
                    id: cols[0].to_string(),
                    kind: NodeKind::Reservoir,
                    active: true,
                    x: f64::NAN,
                    y: f64::NAN,
                    elevation,
                    relative_elevation: 0.0,
                    auto_elev_dem: false,
                    saved_manual_elevation: None,
                    base_demand: 0.0,
                    demand_pattern: String::new(),
                    emitter_coeff: 0.0,
                    init_quality: 0.0,
                    init_level: 0.0,
                    min_level: 0.0,
                    max_level: 0.0,
                    tank_diameter: 0.0,
                    min_volume: 0.0,
                    head_pattern: cols.get(2).map(|s| (*s).to_string()).unwrap_or_default(),
                    vol_curve: String::new(),
                    custom_attrs: BTreeMap::new(),
                });
            }
            "[TANKS]" if cols.len() >= 6 => {
                let elevation = parse_req_f64(cols[1], line_no, "[TANKS]", "Elevation")?;
                let init_level = parse_req_f64(cols[2], line_no, "[TANKS]", "InitLevel")?;
                let min_level = parse_req_f64(cols[3], line_no, "[TANKS]", "MinLevel")?;
                let max_level = parse_req_f64(cols[4], line_no, "[TANKS]", "MaxLevel")?;
                let tank_diameter = parse_req_f64(cols[5], line_no, "[TANKS]", "Diameter")?;
                let min_volume = parse_opt_f64(cols.get(6), line_no, "[TANKS]", "MinVol")?;
                let vol_curve = cols
                    .get(7)
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty() && *s != "*")
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                if tank_diameter < 0.0 || max_level < min_level || min_volume < 0.0 {
                    return Err(format!(
                        "Baris {line_no} [TANKS]: parameter tangki '{}' di luar rentang valid (Diameter >= 0, MaxLevel >= MinLevel, MinVol >= 0).",
                        cols[0]
                    ));
                }
                // Per EPANET input3.c:272, a tank with diameter == 0 and no volume curve acts as a Reservoir
                let is_reservoir_equiv = tank_diameter == 0.0 && vol_curve.is_empty();
                model.nodes.push(Node {
                    id: cols[0].to_string(),
                    kind: if is_reservoir_equiv { NodeKind::Reservoir } else { NodeKind::Tank },
                    active: true,
                    x: f64::NAN,
                    y: f64::NAN,
                    elevation: if is_reservoir_equiv { elevation + init_level } else { elevation },
                    relative_elevation: 0.0,
                    auto_elev_dem: false,
                    saved_manual_elevation: None,
                    base_demand: 0.0,
                    demand_pattern: String::new(),
                    emitter_coeff: 0.0,
                    init_quality: 0.0,
                    init_level: if is_reservoir_equiv { 0.0 } else { init_level },
                    min_level: if is_reservoir_equiv { 0.0 } else { min_level },
                    max_level: if is_reservoir_equiv { 0.0 } else { max_level },
                    tank_diameter,
                    min_volume,
                    head_pattern: String::new(),
                    vol_curve,
                    custom_attrs: BTreeMap::new(),
                });
            }
            "[PIPES]" if cols.len() >= 6 => {
                let length = parse_req_f64(cols[3], line_no, "[PIPES]", "Length")?;
                let diameter = parse_req_f64(cols[4], line_no, "[PIPES]", "Diameter")?;
                let roughness = parse_req_f64(cols[5], line_no, "[PIPES]", "Roughness")?;
                let minor_loss = parse_opt_f64(cols.get(6), line_no, "[PIPES]", "MinorLoss")?;
                if length <= 0.0 || diameter <= 0.0 || roughness <= 0.0 || minor_loss < 0.0 {
                    return Err(format!("Baris {line_no} [PIPES]: pipa '{}' memiliki parameter tidak valid (Length/Diameter/Roughness harus > 0, MinorLoss >= 0).", cols[0]));
                }
                model.links.push(Link {
                    id: cols[0].to_string(),
                    kind: LinkKind::Pipe,
                    active: true,
                    from: cols[1].to_string(),
                    to: cols[2].to_string(),
                    length,
                    auto_length_map: false,
                    saved_manual_length: None,
                    diameter,
                    roughness,
                    minor_loss,
                    status: cols
                        .get(7)
                        .map(|s| (*s).to_string())
                        .unwrap_or_else(|| "Open".into()),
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
                });
            }
            "[PUMPS]" if cols.len() >= 3 => {
                let params = if cols.len() > 3 {
                    cols[3..].join(" ")
                } else {
                    "POWER 10".into()
                };
                model.links.push(Link {
                    id: cols[0].to_string(),
                    kind: LinkKind::Pump,
                    active: true,
                    from: cols[1].to_string(),
                    to: cols[2].to_string(),
                    length: 10.0,
                    auto_length_map: false,
                    saved_manual_length: None,
                    diameter: 200.0,
                    roughness: 130.0,
                    minor_loss: 0.0,
                    status: "Open".into(),
                    leakage_area: 0.0,
                    leakage_expansion: 0.0,
                    pump_params: params,
                    valve_type: String::new(),
                    valve_setting: 0.0,
                    valve_curve: String::new(),
                    valve_check_cavitation: false,
                    valve_min_reduce_pct: 0.0,
                    valve_max_reduce_pct: 70.0,
                    vertices: Vec::new(),
                    custom_attrs: BTreeMap::new(),
                });
            }
            "[VALVES]" if cols.len() >= 6 => {
                let diameter = parse_req_f64(cols[3], line_no, "[VALVES]", "Diameter")?;
                let vtype = cols[4].to_uppercase();
                // GPV uses a headloss curve ID string in column 5; all other valves require a numeric Setting
                let (valve_setting, valve_curve) = if vtype == "GPV" {
                    (0.0_f64, cols[5].to_string())
                } else {
                    (parse_req_f64(cols[5], line_no, "[VALVES]", "Setting")?, String::new())
                };
                let minor_loss = parse_opt_f64(cols.get(6), line_no, "[VALVES]", "MinorLoss")?;
                if diameter <= 0.0 || minor_loss < 0.0 {
                    return Err(format!("Baris {line_no} [VALVES]: valve '{}' memiliki parameter tidak valid (Diameter > 0, MinorLoss >= 0).", cols[0]));
                }
                model.links.push(Link {
                    id: cols[0].to_string(),
                    kind: LinkKind::Valve,
                    active: true,
                    from: cols[1].to_string(),
                    to: cols[2].to_string(),
                    length: 5.0,
                    auto_length_map: false,
                    saved_manual_length: None,
                    diameter,
                    roughness: 130.0,
                    minor_loss,
                    status: "Open".into(),
                    leakage_area: 0.0,
                    leakage_expansion: 0.0,
                    pump_params: String::new(),
                    valve_type: vtype.clone(),
                    valve_setting,
                    valve_curve,
                    valve_check_cavitation: false,
                    valve_min_reduce_pct: 0.0,
                    valve_max_reduce_pct: 70.0,
                    vertices: Vec::new(),
                    custom_attrs: BTreeMap::new(),
                });
            }
            "[EMITTERS]" if cols.len() >= 2 => {
                if let Ok(v) = cols[1].parse::<f64>() {
                    emitters.insert(cols[0].to_string(), v);
                }
            }
            "[QUALITY]" if cols.len() >= 2 => {
                if let Ok(v) = cols[1].parse::<f64>() {
                    init_qual.insert(cols[0].to_string(), v);
                }
            }
            "[PATTERNS]" if cols.len() >= 2 => {
                let id = cols[0].to_string();
                let vals: Vec<f64> = cols[1..].iter().filter_map(|s| s.parse::<f64>().ok()).collect();
                if let Some(existing) = pattern_map.iter_mut().find(|(pid, _)| pid == &id) {
                    existing.1.extend(vals);
                } else {
                    pattern_map.push((id, vals));
                }
            }
            "[CURVES]" if cols.len() >= 3 => {
                let id = cols[0].to_string();
                if let (Ok(x), Ok(y)) = (cols[1].parse::<f64>(), cols[2].parse::<f64>()) {
                    if !x.is_finite() || !y.is_finite() {
                        return Err(format!("Baris {line_no} {section}: koordinat tidak boleh NaN/Inf."));
                    }
                    if let Some(existing) = curve_map.iter_mut().find(|(cid, _, _)| cid == &id) {
                        existing.2.push((x, y));
                    } else {
                        curve_map.push((id, next_curve_hint, vec![(x, y)]));
                    }
                }
            }
            "[CONTROLS]" => control_lines.push(no_comment.to_string()),
            "[RULES]" => rule_lines.push(no_comment.to_string()),
            "[COORDINATES]" if cols.len() >= 3 => {
                if let (Ok(x), Ok(y)) = (cols[1].parse::<f64>(), cols[2].parse::<f64>()) {
                    if !x.is_finite() || !y.is_finite() {
                        return Err(format!("Baris {line_no} {section}: koordinat tidak boleh NaN/Inf."));
                    }
                    coords.insert(cols[0].to_string(), (x, y));
                }
            }
            "[VERTICES]" if cols.len() >= 3 => {
                if let (Ok(x), Ok(y)) = (cols[1].parse::<f64>(), cols[2].parse::<f64>()) {
                    if !x.is_finite() || !y.is_finite() {
                        return Err(format!("Baris {line_no} {section}: koordinat tidak boleh NaN/Inf."));
                    }
                    vertices.entry(cols[0].to_string()).or_default().push((x, y));
                }
            }
            "[OPTIONS]" if cols.len() >= 2 => {
                let lower = no_comment.to_lowercase();
                if lower.starts_with("units") {
                    model.options.units = FlowUnits::from_inp_str(cols[1]);
                } else if lower.starts_with("headloss") {
                    model.options.headloss = cols[1].to_uppercase();
                } else if lower.starts_with("pattern") {
                    model.options.default_pattern = cols[1].to_string();
                } else if lower.starts_with("demand model") {
                    if cols.get(2).map(|s| s.eq_ignore_ascii_case("PDA")).unwrap_or(false) {
                        model.options.demand_model = DemandModel::Pda;
                    } else {
                        model.options.demand_model = DemandModel::Dda;
                    }
                } else if lower.starts_with("minimum pressure") {
                    if let Some(v) = cols.last().and_then(|s| s.parse::<f64>().ok()) {
                        model.options.pdd_min_pressure = v;
                    }
                } else if lower.starts_with("required pressure") {
                    if let Some(v) = cols.last().and_then(|s| s.parse::<f64>().ok()) {
                        model.options.pdd_req_pressure = v;
                    }
                } else if lower.starts_with("pressure exponent") {
                    if let Some(v) = cols.last().and_then(|s| s.parse::<f64>().ok()) {
                        model.options.pdd_exponent = v;
                    }
                } else if lower.starts_with("quality") {
                    let q1 = cols[1].to_uppercase();
                    if q1 == "AGE" {
                        model.options.quality_type = QualityType::Age;
                    } else if q1 == "TRACE" {
                        model.options.quality_type = QualityType::Trace;
                        model.options.trace_node = cols.get(2).map(|s| (*s).to_string()).unwrap_or_default();
                    } else if q1 == "NONE" {
                        model.options.quality_type = QualityType::None;
                    } else {
                        model.options.quality_type = QualityType::Chemical;
                        model.options.chemical_name = cols[1].to_string();
                    }
                }
            }
            "[REACTIONS]" if !cols.is_empty() => {
                if cols.len() >= 3 && cols[0].eq_ignore_ascii_case("global") {
                    if cols[1].eq_ignore_ascii_case("bulk") {
                        model.options.bulk_coeff = parse_req_f64(cols[2], line_no, "[REACTIONS]", "global bulk")?;
                    } else if cols[1].eq_ignore_ascii_case("wall") {
                        model.options.wall_coeff = parse_req_f64(cols[2], line_no, "[REACTIONS]", "global wall")?;
                    } else {
                        extra_reaction_lines.push(raw_line.to_string());
                    }
                } else {
                    extra_reaction_lines.push(raw_line.to_string());
                }
            }
            "[TIMES]" if cols.len() >= 2 => {
                let k0 = cols[0].to_ascii_lowercase();
                if k0 == "duration" {
                    model.options.duration = cols[1..].join(" ");
                } else if cols.len() >= 3 && cols[1].eq_ignore_ascii_case("timestep") {
                    match k0.as_str() {
                        "hydraulic" => model.options.hydraulic_timestep = cols[2..].join(" "),
                        "pattern" => model.options.pattern_timestep = cols[2..].join(" "),
                        "report" => model.options.report_timestep = cols[2..].join(" "),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    flush_extra(
        &mut current_extra_name,
        &mut current_extra_lines,
        &mut model.extra_sections,
    );
    if !extra_reaction_lines.is_empty() {
        model.extra_sections.push(("[REACTIONS]".to_string(), extra_reaction_lines));
    }

    if !title_lines.is_empty() {
        model.title = title_lines.join(" — ");
    }
    model.patterns = pattern_map
        .into_iter()
        .map(|(id, multipliers)| TimePattern { id, multipliers })
        .collect();
    model.curves = curve_map
        .into_iter()
        .map(|(id, kind, points)| DataCurve { id, kind, points })
        .collect();
    model.controls = control_lines.join("\n");
    model.rules = rule_lines.join("\n");

    let effective_default_pat: Option<String> = {
        let opt_pat = model.options.default_pattern.trim();
        if !opt_pat.is_empty() {
            model
                .patterns
                .iter()
                .find(|p| p.id.eq_ignore_ascii_case(opt_pat))
                .map(|p| p.id.clone())
        } else {
            model
                .patterns
                .iter()
                .find(|p| p.id == "1")
                .map(|p| p.id.clone())
        }
    };

    let mut missing_indices = Vec::new();
    for (i, n) in model.nodes.iter_mut().enumerate() {
        if let Some((dem_sum, dem_pat)) = demands_map.get(&n.id) {
            n.base_demand = *dem_sum;
            if !dem_pat.is_empty() {
                n.demand_pattern = dem_pat.clone();
            }
        }
        if n.kind == NodeKind::Junction && n.demand_pattern.trim().is_empty() {
            if let Some(ref dp) = effective_default_pat {
                n.demand_pattern = dp.clone();
            }
        }
        if let Some(&e) = emitters.get(&n.id) {
            n.emitter_coeff = e;
        }
        if let Some(&q) = init_qual.get(&n.id) {
            n.init_quality = q;
        }
        if let Some(&(x, y)) = coords.get(&n.id) {
            n.x = x;
            n.y = y;
        } else {
            missing_indices.push(i);
        }
    }

    if !missing_indices.is_empty() {
        let cols_count = (missing_indices.len() as f64).sqrt().ceil().max(1.0) as usize;
        for (k, &idx) in missing_indices.iter().enumerate() {
            let row = k / cols_count;
            let col = k % cols_count;
            model.nodes[idx].x = (col as f64) * 120.0;
            model.nodes[idx].y = (row as f64) * 120.0;
        }
    }

    for link in &mut model.links {
        if let Some(verts) = vertices.remove(&link.id) {
            link.vertices = verts;
        }
    }

    Ok(model)
}

pub fn export_inp_str(model: &NetworkModel, for_simulation: bool) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity((model.nodes.len() + model.links.len()) * 96 + 4096);

    // Filter active topology when exporting for simulation
    let active_node_ids: HashSet<&str> = model
        .nodes
        .iter()
        .filter(|n| !for_simulation || n.active)
        .map(|n| n.id.as_str())
        .collect();

    let alloc_demand = if for_simulation {
        model.allocated_demand_by_node()
    } else {
        HashMap::new()
    };

    out.push_str("[TITLE]\n");
    for line in model.title.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            out.push_str("; ");
        }
        out.push_str(line);
        out.push('\n');
    }

    out.push_str("\n\n[JUNCTIONS]\n;ID\tElev\tDemand\tPattern\n");
    for n in model
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Junction && active_node_ids.contains(n.id.as_str()))
    {
        let extra = alloc_demand.get(&n.id).copied().unwrap_or(0.0);
        let total_dem = n.base_demand + extra;
        let actual_elev = n.actual_elevation();
        if n.demand_pattern.is_empty() {
            let _ = writeln!(out, "{}\t{:.4}\t{:.5}\t;", n.id, actual_elev, total_dem);
        } else {
            let _ = writeln!(
                out,
                "{}\t{:.4}\t{:.5}\t{}\t;",
                n.id, actual_elev, total_dem, n.demand_pattern
            );
        }
    }

    out.push_str("\n[RESERVOIRS]\n;ID\tHead\tPattern\n");
    for n in model
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Reservoir && active_node_ids.contains(n.id.as_str()))
    {
        let actual_head = n.actual_elevation();
        if n.head_pattern.is_empty() {
            let _ = writeln!(out, "{}\t{:.4}\t;", n.id, actual_head);
        } else {
            let _ = writeln!(out, "{}\t{:.4}\t{}\t;", n.id, actual_head, n.head_pattern);
        }
    }

    out.push_str("\n[TANKS]\n;ID\tElev\tInitLvl\tMinLvl\tMaxLvl\tDiam\tMinVol\n");
    for n in model
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Tank && active_node_ids.contains(n.id.as_str()))
    {
        let actual_elev = n.actual_elevation();
        if n.vol_curve.trim().is_empty() {
            let _ = writeln!(
                out,
                "{}\t{:.4}\t{:.4}\t{:.4}\t{:.4}\t{:.4}\t{:.4}\t;",
                n.id, actual_elev, n.init_level, n.min_level, n.max_level, n.tank_diameter, n.min_volume
            );
        } else {
            let _ = writeln!(
                out,
                "{}\t{:.4}\t{:.4}\t{:.4}\t{:.4}\t{:.4}\t{:.4}\t{}\t;",
                n.id, actual_elev, n.init_level, n.min_level, n.max_level, n.tank_diameter, n.min_volume, n.vol_curve.trim()
            );
        }
    }

    let link_valid = |l: &Link| -> bool {
        (!for_simulation || l.active)
            && active_node_ids.contains(l.from.as_str())
            && active_node_ids.contains(l.to.as_str())
    };

    out.push_str("\n[PIPES]\n;ID\tNode1\tNode2\tLength\tDiameter\tRoughness\tMinorLoss\tStatus\n");
    for l in model.links.iter().filter(|l| l.kind == LinkKind::Pipe && link_valid(l)) {
        let status = if l.status.is_empty() { "Open" } else { &l.status };
        let _ = writeln!(
            out,
            "{}\t{}\t{}\t{:.4}\t{:.4}\t{:.4}\t{:.4}\t{}\t;",
            l.id, l.from, l.to, l.length, l.diameter, l.roughness, l.minor_loss, status
        );
    }

    out.push_str("\n[PUMPS]\n;ID\tNode1\tNode2\tParameters\n");
    for l in model.links.iter().filter(|l| l.kind == LinkKind::Pump && link_valid(l)) {
        let params = if l.pump_params.trim().is_empty() {
            "POWER 15"
        } else {
            l.pump_params.trim()
        };
        let _ = writeln!(out, "{}\t{}\t{}\t{}\t;", l.id, l.from, l.to, params);
    }

    out.push_str("\n[VALVES]\n;ID\tNode1\tNode2\tDiameter\tType\tSetting\tMinorLoss\n");
    for l in model.links.iter().filter(|l| l.kind == LinkKind::Valve && link_valid(l)) {
        let vtype = if l.valve_type.is_empty() { "PRV" } else { &l.valve_type };
        if vtype.eq_ignore_ascii_case("GPV") && !l.valve_curve.trim().is_empty() {
            let _ = writeln!(
                out,
                "{}\t{}\t{}\t{:.4}\t{}\t{}\t{:.4}\t;",
                l.id, l.from, l.to, l.diameter, vtype, l.valve_curve.trim(), l.minor_loss
            );
        } else {
            let _ = writeln!(
                out,
                "{}\t{}\t{}\t{:.4}\t{}\t{:.4}\t{:.4}\t;",
                l.id, l.from, l.to, l.diameter, vtype, l.valve_setting, l.minor_loss
            );
        }
    }

    // Emitters / FAVAD pressure-dependent leakage approximation
    let has_emitters = model
        .nodes
        .iter()
        .any(|n| active_node_ids.contains(n.id.as_str()) && n.emitter_coeff > 0.0);
    if has_emitters {
        out.push_str("\n[EMITTERS]\n;Junction\tCoefficient\n");
        for n in model
            .nodes
            .iter()
            .filter(|n| active_node_ids.contains(n.id.as_str()) && n.emitter_coeff > 0.0)
        {
            let _ = writeln!(out, "{}\t{:.5}", n.id, n.emitter_coeff);
        }
    }

    if model.options.quality_type != QualityType::None {
        out.push_str("\n[QUALITY]\n;Node\tInitQual\n");
        for n in model
            .nodes
            .iter()
            .filter(|n| active_node_ids.contains(n.id.as_str()) && n.init_quality != 0.0)
        {
            let _ = writeln!(out, "{}\t{:.4}", n.id, n.init_quality);
        }
    }

    if !model.patterns.is_empty() {
        out.push_str("\n[PATTERNS]\n;ID\tMultipliers\n");
        for pat in &model.patterns {
            for chunk in pat.multipliers.chunks(12) {
                out.push_str(&pat.id);
                for &m in chunk {
                    let _ = write!(out, "\t{m:.3}");
                }
                out.push('\n');
            }
        }
    }

    if !model.curves.is_empty() {
        out.push_str("\n[CURVES]\n;ID\tX-Value\tY-Value\n");
        for c in &model.curves {
            let _ = writeln!(out, ";{}: {}", c.kind.label(), c.id);
            for &(x, y) in &c.points {
                let _ = writeln!(out, "{}\t{:.4}\t{:.4}", c.id, x, y);
            }
        }
    }

    if !model.controls.trim().is_empty() {
        out.push_str("\n[CONTROLS]\n");
        for line in model.controls.trim().lines() {
            if line.trim_start().starts_with('[') {
                out.push_str("; ");
            }
            out.push_str(line);
            out.push('\n');
        }
    }

    if !model.rules.trim().is_empty() {
        out.push_str("\n[RULES]\n");
        for line in model.rules.trim().lines() {
            if line.trim_start().starts_with('[') {
                out.push_str("; ");
            }
            out.push_str(line);
            out.push('\n');
        }
    }

    if model.options.quality_type == QualityType::Chemical {
        out.push_str("\n[REACTIONS]\n");
        out.push_str(&format!("Global Bulk\t{:.4}\n", model.options.bulk_coeff));
        out.push_str(&format!("Global Wall\t{:.4}\n", model.options.wall_coeff));
        for (sec, lines) in &model.extra_sections {
            if sec.trim().eq_ignore_ascii_case("[REACTIONS]") {
                for line in lines {
                    let toks: Vec<&str> = line.split(';').next().unwrap_or("").split_whitespace().collect();
                    let is_global_bw = toks.len() >= 2
                        && toks[0].eq_ignore_ascii_case("global")
                        && (toks[1].eq_ignore_ascii_case("bulk") || toks[1].eq_ignore_ascii_case("wall"));
                    if !is_global_bw {
                        out.push_str(line);
                        out.push('\n');
                    }
                }
            }
        }
    }

    for (sec, lines) in &model.extra_sections {
        if sec.trim().eq_ignore_ascii_case("[DEMANDS]") {
            continue;
        }
        if model.options.quality_type == QualityType::Chemical
            && sec.trim().eq_ignore_ascii_case("[REACTIONS]")
        {
            continue;
        }
        out.push('\n');
        out.push_str(sec);
        out.push('\n');
        for line in lines {
            out.push_str(line);
            out.push('\n');
        }
    }

    out.push_str("\n[TIMES]\n");
    out.push_str(&format!("Duration           {}\n", model.options.duration));
    out.push_str(&format!(
        "Hydraulic Timestep {}\n",
        model.options.hydraulic_timestep
    ));
    out.push_str(&format!(
        "Pattern Timestep   {}\n",
        model.options.pattern_timestep
    ));
    out.push_str(&format!("Report Timestep    {}\n", model.options.report_timestep));

    out.push_str("\n[REPORT]\nStatus             Full\nSummary            Yes\nPage               0\n");

    out.push_str("\n[OPTIONS]\n");
    out.push_str(&format!("Units              {}\n", model.options.units.inp_code()));
    out.push_str(&format!("Headloss           {}\n", model.options.headloss));
    if !model.options.default_pattern.trim().is_empty() {
        out.push_str(&format!(
            "Pattern            {}\n",
            model.options.default_pattern.trim()
        ));
    }
    match model.options.demand_model {
        DemandModel::Dda => out.push_str("Demand Model       DDA\n"),
        DemandModel::Pda => {
            out.push_str("Demand Model       PDA\n");
            out.push_str(&format!(
                "Minimum Pressure   {:.4}\n",
                model.options.pdd_min_pressure
            ));
            out.push_str(&format!(
                "Required Pressure  {:.4}\n",
                model.options.pdd_req_pressure
            ));
            out.push_str(&format!(
                "Pressure Exponent  {:.4}\n",
                model.options.pdd_exponent
            ));
        }
    }
    if model.options.favad_enabled {
        out.push_str(&format!(
            "Emitter Exponent   {:.4}\n",
            model.options.favad_pressure_exp
        ));
    }
    match model.options.quality_type {
        QualityType::None => out.push_str("Quality            NONE\n"),
        QualityType::Age => out.push_str("Quality            AGE\n"),
        QualityType::Trace => {
            let tn = if model.options.trace_node.trim().is_empty() {
                model
                    .nodes
                    .iter()
                    .find(|n| n.active && n.kind == NodeKind::Reservoir)
                    .map(|n| n.id.as_str())
                    .unwrap_or("1")
            } else {
                model.options.trace_node.trim()
            };
            out.push_str(&format!("Quality            TRACE {tn}\n"));
        }
        QualityType::Chemical => {
            let cname = if model.options.chemical_name.trim().is_empty() {
                "Chlorine"
            } else {
                model.options.chemical_name.trim()
            };
            out.push_str(&format!("Quality            {cname} mg/L\n"));
        }
    }
    out.push_str("Trials             40\nAccuracy           0.001\n");

    out.push_str("\n[COORDINATES]\n;Node\tX-Coord\tY-Coord\n");
    for n in model
        .nodes
        .iter()
        .filter(|n| active_node_ids.contains(n.id.as_str()))
    {
        let _ = writeln!(out, "{}\t{:.4}\t{:.4}", n.id, n.x, n.y);
    }

    let has_vertices = model
        .links
        .iter()
        .any(|l| link_valid(l) && !l.vertices.is_empty());
    if has_vertices {
        out.push_str("\n[VERTICES]\n;Link\tX-Coord\tY-Coord\n");
        for l in model.links.iter().filter(|l| link_valid(l)) {
            for &(vx, vy) in &l.vertices {
                let _ = writeln!(out, "{}\t{:.4}\t{:.4}", l.id, vx, vy);
            }
        }
    }

    out.push_str("\n[END]\n");
    out
}


/// Import an official EPANET `.pat` pattern file.
/// Format:
///   Line 1: "EPANET Pattern Data" (optional header)
///   Line 2: optional comment/description
///   Following lines: whitespace-separated numeric multipliers (1..6 per line)
pub fn import_pat_file(path: &str) -> Result<TimePattern, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("Gagal membaca file .pat: {e}"))?;
    let stem = std::path::Path::new(path)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "PAT1".into());

    let mut mults = Vec::new();
    for line in text.lines() {
        let trimmed = line.split(';').next().unwrap_or("").trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.to_uppercase().starts_with("EPANET PATTERN") {
            continue;
        }
        // Check if every token on this line parses as f64; if not, treat as comment/header line
        let nums: Vec<f64> = trimmed
            .split_whitespace()
            .filter_map(|tok| tok.replace(',', ".").parse::<f64>().ok())
            .collect();
        let tok_count = trimmed.split_whitespace().count();
        if !nums.is_empty() && nums.len() == tok_count {
            mults.extend(nums);
        }
    }

    if mults.is_empty() {
        return Err("File .pat tidak berisi angka multiplier yang valid.".into());
    }

    let clean_id: String = stem
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(24)
        .collect();
    let id = if clean_id.is_empty() { "PAT_IMP".into() } else { clean_id };

    Ok(TimePattern { id, multipliers: mults })
}

/// Export a TimePattern to official EPANET `.pat` format (6 multipliers per line).
pub fn export_pat_file(path: &str, pat: &TimePattern) -> Result<(), String> {
    let mut out = String::new();
    out.push_str("EPANET Pattern Data\r\n");
    out.push_str(&format!("Pattern {}\r\n", pat.id));
    for chunk in pat.multipliers.chunks(6) {
        let row: Vec<String> = chunk.iter().map(|v| format!("{v:.4}")).collect();
        out.push_str(&row.join(" "));
        out.push_str("\r\n");
    }
    fs::write(path, out).map_err(|e| format!("Gagal menyimpan file .pat: {e}"))?;
    crate::platform::commit_saved_file(path);
    Ok(())
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_inp_rejects_nan_and_inf() {
        let bad_nan = "[JUNCTIONS]\nJ1 NaN 1.0\n";
        assert!(parse_inp_str(bad_nan).is_err());

        let bad_inf = "[JUNCTIONS]\nJ1 10.0\nJ2 10.0\n[PIPES]\nP1 J1 J2 inf 150 130 0 Open\n";
        assert!(parse_inp_str(bad_inf).is_err());

        let bad_zero_diam = "[JUNCTIONS]\nJ1 10.0\nJ2 10.0\n[PIPES]\nP1 J1 J2 100 0 130 0 Open\n";
        assert!(parse_inp_str(bad_zero_diam).is_err());
    }

    #[test]
    fn test_inp_demands_section_and_title_escape() {
        let sample = "[TITLE]\nTest\n[INJECTED]\n[JUNCTIONS]\nJ1 15.0 0.0\n[DEMANDS]\nJ1 2.5 PAT1\n";
        let m = parse_inp_str(sample).expect("valid INP should parse");
        let j1 = m.nodes.iter().find(|n| n.id == "J1").expect("J1 missing");
        assert!((j1.base_demand - 2.5).abs() < 1e-9);
        assert_eq!(j1.demand_pattern, "PAT1");

        let mut m2 = m.clone();
        m2.title = "My Net\n[PIPES]\nfake".into();
        let exported = export_inp_str(&m2, false);
        assert!(exported.contains("; [PIPES]"));
    }

    #[test]
    fn test_tank_zero_diameter_and_gpv_curve_roundtrip() {
        let inp = "[TANKS]
T_RES 50.0 5.0 0.0 10.0 0.0 0.0
T_VOL 50.0 5.0 0.0 10.0 0.0 0.0 VCURVE1
[JUNCTIONS]
J1 10.0 1.0
[VALVES]
V_GPV T_VOL J1 150 GPV HL_CURVE1 0.0
";
        let m = parse_inp_str(inp).expect("valid tank diam=0 and GPV curve must parse");
        let tres = m.nodes.iter().find(|n| n.id == "T_RES").unwrap();
        assert_eq!(tres.kind, NodeKind::Reservoir);
        let tvol = m.nodes.iter().find(|n| n.id == "T_VOL").unwrap();
        assert_eq!(tvol.kind, NodeKind::Tank);
        assert_eq!(tvol.vol_curve, "VCURVE1");
        let vgpv = m.links.iter().find(|l| l.id == "V_GPV").unwrap();
        assert_eq!(vgpv.valve_curve, "HL_CURVE1");
        let exported = export_inp_str(&m, false);
        assert!(exported.contains("VCURVE1"));
        assert!(exported.contains("HL_CURVE1"));
    }

    #[test]
    fn test_default_pattern_propagated_to_junctions() {
        let inp = "[JUNCTIONS]
J1 10.0 2.0
[PATTERNS]
P_DEF 1.0 1.2 0.8
[OPTIONS]
Pattern P_DEF
";
        let m = parse_inp_str(inp).expect("should parse");
        let j1 = m.nodes.iter().find(|n| n.id == "J1").unwrap();
        assert_eq!(j1.demand_pattern, "P_DEF");
    }

    #[test]
    fn test_times_with_units_and_reactions_no_duplication() {
        let inp = "[JUNCTIONS]
J1 10.0 2.0
[OPTIONS]
Quality Chlorine mg/L
[REACTIONS]
Global Bulk -0.75
Global Wall -0.25
Order Bulk 1
[TIMES]
Duration 24 HRS
Hydraulic Timestep 15 MIN
Pattern Timestep 2 HRS
Report Timestep 30 MIN
";
        let m = parse_inp_str(inp).expect("should parse TIMES with units and REACTIONS");
        assert_eq!(m.options.duration, "24 HRS");
        assert_eq!(m.options.hydraulic_timestep, "15 MIN");
        assert_eq!(m.options.pattern_timestep, "2 HRS");
        assert_eq!(m.options.report_timestep, "30 MIN");
        assert!((m.options.bulk_coeff - (-0.75)).abs() < 1e-9);
        assert!((m.options.wall_coeff - (-0.25)).abs() < 1e-9);

        let exported = export_inp_str(&m, false);
        assert_eq!(exported.matches("[REACTIONS]").count(), 1);
        assert!(exported.contains("Order Bulk 1"));
        assert!(exported.contains("Duration           24 HRS"));
        assert!(exported.contains("Hydraulic Timestep 15 MIN"));
    }
}
