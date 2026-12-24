use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet, VecDeque};

use crate::model::network::{
    AlarmMetric, AlarmRule, AlarmRuleSummary, Link, LinkKind, NetworkModel, Node, NodeKind,
    SimulationResults,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewCategory {
    Alarm,
    OrphanAsset,
    Connectivity,
    NearMiss,
    Crossing,
    Attribute,
}

impl ReviewCategory {
    pub fn label(self) -> &'static str {
        match self {
            Self::Alarm => "Hydraulic Alarms",
            Self::OrphanAsset => "Orphan Assets",
            Self::Connectivity => "Connectivity Trace",
            Self::NearMiss => "Near-Misses",
            Self::Crossing => "Pipe Crossings",
            Self::Attribute => "Model Attributes",
        }
    }
}

#[derive(Clone, Debug)]
pub enum ReviewFix {
    None,
    DeleteNode(String),
    SplitPipeAtNode {
        node_id: String,
        link_id: String,
        snap_x: f64,
        snap_y: f64,
    },
    SplitCrossingPipes {
        link_a: String,
        link_b: String,
        ix: f64,
        iy: f64,
    },
    FixLinkDiameter {
        link_id: String,
        new_diameter: f64,
    },
    FixLinkLength {
        link_id: String,
        new_length: f64,
    },
    FixLinkRoughness {
        link_id: String,
        new_roughness: f64,
    },
    AllocateCustomers,
}

#[derive(Clone, Debug)]
pub struct ReviewIssue {
    pub category: ReviewCategory,
    pub alarm_rule_id: Option<usize>,
    /// All offending EPS timesteps: (step_index, time_sec, value)
    pub alarm_occurrences: Vec<(usize, i64, f64)>,
    pub alarm_unit: String,
    pub title: String,
    pub detail: String,
    pub x: f64,
    pub y: f64,
    pub node_id: Option<String>,
    pub link_id: Option<String>,
    pub fix: ReviewFix,
    pub fix_label: Option<String>,
}

/// Run automatic topology & attribute audit (respecting Active Topology).
pub fn run_network_review(model: &NetworkModel, results: Option<&SimulationResults>, near_miss_tol: f64) -> Vec<ReviewIssue> {
    let mut issues = Vec::new();
    let node_map = model.node_index_map();

    // Build adjacency of ACTIVE nodes & ACTIVE links
    let mut degree: HashMap<&str, usize> = HashMap::new();
    let mut adj: HashMap<&str, Vec<&str>> = HashMap::new();
    for n in &model.nodes {
        if n.active {
            degree.insert(n.id.as_str(), 0);
            adj.entry(n.id.as_str()).or_default();
        }
    }

    for l in &model.links {
        if !l.active {
            continue;
        }
        let a_ok = node_map
            .get(&l.from)
            .map(|&i| model.nodes[i].active)
            .unwrap_or(false);
        let b_ok = node_map
            .get(&l.to)
            .map(|&i| model.nodes[i].active)
            .unwrap_or(false);
        if a_ok && b_ok {
            *degree.entry(l.from.as_str()).or_insert(0) += 1;
            *degree.entry(l.to.as_str()).or_insert(0) += 1;
            adj.entry(l.from.as_str()).or_default().push(l.to.as_str());
            adj.entry(l.to.as_str()).or_default().push(l.from.as_str());
        } else {
            let (x, y) = node_map
                .get(&l.from)
                .or_else(|| node_map.get(&l.to))
                .map(|&i| (model.nodes[i].x, model.nodes[i].y))
                .unwrap_or((0.0, 0.0));
            issues.push(ReviewIssue {
                category: ReviewCategory::OrphanAsset,
                alarm_rule_id: None,
                alarm_occurrences: Vec::new(),
                alarm_unit: String::new(),
                title: format!("Link {} ujung terputus/non-aktif", l.id),
                detail: format!("Salah satu node ujung ({} atau {}) tidak aktif atau tidak ditemukan.", l.from, l.to),
                x,
                y,
                node_id: None,
                link_id: Some(l.id.clone()),
                fix: ReviewFix::None,
                fix_label: None,
            });
        }
    }

    // 1. Orphan nodes (degree == 0)
    for n in &model.nodes {
        if !n.active {
            continue;
        }
        if *degree.get(n.id.as_str()).unwrap_or(&0) == 0 {
            issues.push(ReviewIssue {
                category: ReviewCategory::OrphanAsset,
                alarm_rule_id: None,
                alarm_occurrences: Vec::new(),
                alarm_unit: String::new(),
                title: format!("Orphan {} '{}'", n.kind.label(), n.id),
                detail: "Node aktif ini tidak terhubung ke pipa/pompa/katup mana pun.".into(),
                x: n.x,
                y: n.y,
                node_id: Some(n.id.clone()),
                link_id: None,
                fix: ReviewFix::DeleteNode(n.id.clone()),
                fix_label: Some("Hapus node orphan".into()),
            });
        }
    }

    // 2. Connectivity trace from all active Reservoirs & Tanks
    let mut visited: HashSet<&str> = HashSet::new();
    let mut queue: VecDeque<&str> = VecDeque::new();
    let mut source_count = 0usize;
    for n in &model.nodes {
        if n.active && matches!(n.kind, NodeKind::Reservoir | NodeKind::Tank) {
            source_count += 1;
            visited.insert(n.id.as_str());
            queue.push_back(n.id.as_str());
        }
    }
    while let Some(u) = queue.pop_front() {
        if let Some(nbrs) = adj.get(u) {
            for &v in nbrs {
                if visited.insert(v) {
                    queue.push_back(v);
                }
            }
        }
    }

    if source_count == 0 && !model.nodes.is_empty() {
        let n0 = &model.nodes[0];
        issues.push(ReviewIssue {
            category: ReviewCategory::Connectivity,
                alarm_rule_id: None,
                alarm_occurrences: Vec::new(),
                alarm_unit: String::new(),
            title: "Tidak ada sumber air aktif (Reservoir/Tank)".into(),
            detail: "EPANET memerlukan minimal satu Reservoir atau Tank aktif sebagai referensi energi.".into(),
            x: n0.x,
            y: n0.y,
            node_id: None,
            link_id: None,
            fix: ReviewFix::None,
            fix_label: None,
        });
    } else {
        for n in &model.nodes {
            if !n.active {
                continue;
            }
            if *degree.get(n.id.as_str()).unwrap_or(&0) > 0 && !visited.contains(n.id.as_str()) {
                issues.push(ReviewIssue {
                    category: ReviewCategory::Connectivity,
                alarm_rule_id: None,
                alarm_occurrences: Vec::new(),
                alarm_unit: String::new(),
                    title: format!("Terisolasi dari sumber: {}", n.id),
                    detail: "Node ini terhubung ke link, tetapi tidak memiliki jalur ke Reservoir/Tank aktif.".into(),
                    x: n.x,
                    y: n.y,
                    node_id: Some(n.id.clone()),
                    link_id: None,
                    fix: ReviewFix::None,
                    fix_label: None,
                });
            }
        }
    }

    // 3. Near-misses (CRS-aware ground distance + full pipe polylines + spatial grid index)
    let is_si = model.options.units.is_si();
    let len_unit = model.options.units.length_unit();
    let tol_unit = near_miss_tol.max(0.01_f64);
    let tol_m = if is_si { tol_unit } else { tol_unit / 3.280_839_895_f64 };

    // Convert ground tolerance (meters) into a conservative world-coordinate bounding margin
    let world_tol = match model.geo.projection {
        crate::model::projection::MapProjection::Wgs84LonLat => {
            let mid_lat = model
                .bounds()
                .map(|(_, y0, _, y1)| ((y0 + y1) * 0.5_f64).to_radians().cos().abs().max(0.15_f64))
                .unwrap_or(1.0_f64);
            (tol_m / (111_139.0_f64 * mid_lat)) * 1.35_f64
        }
        crate::model::projection::MapProjection::WebMercator3857 => tol_m * 2.0_f64,
        crate::model::projection::MapProjection::Utm { .. } => tol_m * 1.15_f64,
        crate::model::projection::MapProjection::LocalXY => {
            (tol_m / model.geo.meters_per_unit.max(1e-4_f64)) * 1.15_f64
        }
    };

    struct PipeSegRef {
        link_idx: usize,
        ax: f64,
        ay: f64,
        bx: f64,
        by: f64,
        is_first: bool,
        is_last: bool,
    }

    let mut pipe_segs: Vec<PipeSegRef> = Vec::with_capacity(model.links.len());
    for (lidx, l) in model.links.iter().enumerate() {
        if !l.active || l.kind != LinkKind::Pipe {
            continue;
        }
        let (Some(&ai), Some(&bi)) = (node_map.get(&l.from), node_map.get(&l.to)) else {
            continue;
        };
        let (na, nb) = (&model.nodes[ai], &model.nodes[bi]);
        if !na.active || !nb.active || !na.x.is_finite() || !na.y.is_finite() || !nb.x.is_finite() || !nb.y.is_finite() {
            continue;
        }
        let mut pts = Vec::with_capacity(l.vertices.len() + 2);
        pts.push((na.x, na.y));
        pts.extend_from_slice(&l.vertices);
        pts.push((nb.x, nb.y));
        let last_seg = pts.len().saturating_sub(2);
        for (si, w) in pts.windows(2).enumerate() {
            if w[0].0.is_finite() && w[0].1.is_finite() && w[1].0.is_finite() && w[1].1.is_finite() {
                pipe_segs.push(PipeSegRef {
                    link_idx: lidx,
                    ax: w[0].0,
                    ay: w[0].1,
                    bx: w[1].0,
                    by: w[1].1,
                    is_first: si == 0,
                    is_last: si == last_seg,
                });
            }
        }
    }

    // Adaptive spatial hash grid cell size so lookup is O(1) per node without huge cell fan-out
    let net_span = model
        .bounds()
        .map(|(x0, y0, x1, y1)| (x1 - x0).abs().max((y1 - y0).abs()))
        .unwrap_or(1000.0_f64)
        .max(1e-6_f64);
    let cell_size = (net_span / 48.0_f64).max(world_tol * 2.0_f64).max(1e-6_f64);
    let mut seg_grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (sidx, seg) in pipe_segs.iter().enumerate() {
        let min_cx = ((seg.ax.min(seg.bx) - world_tol) / cell_size).floor() as i64;
        let max_cx = ((seg.ax.max(seg.bx) + world_tol) / cell_size).floor() as i64;
        let min_cy = ((seg.ay.min(seg.by) - world_tol) / cell_size).floor() as i64;
        let max_cy = ((seg.ay.max(seg.by) + world_tol) / cell_size).floor() as i64;
        // Guard against pathological segments spanning too many cells
        if (max_cx - min_cx).saturating_add(1).saturating_mul((max_cy - min_cy).saturating_add(1)) <= 256 {
            for cx in min_cx..=max_cx {
                for cy in min_cy..=max_cy {
                    seg_grid.entry((cx, cy)).or_default().push(sidx);
                }
            }
        } else {
            seg_grid.entry((i64::MIN, i64::MIN)).or_default().push(sidx);
        }
    }

    let overflow_segs = seg_grid.get(&(i64::MIN, i64::MIN));
    for n in &model.nodes {
        if !n.active || !n.x.is_finite() || !n.y.is_finite() {
            continue;
        }
        let cx = (n.x / cell_size).floor() as i64;
        let cy = (n.y / cell_size).floor() as i64;
        let mut best_hit: Option<(usize, f64, f64, f64)> = None; // (link_idx, dist_unit, sx, sy)

        let cell_iter = seg_grid
            .get(&(cx, cy))
            .into_iter()
            .flat_map(|v| v.iter())
            .chain(overflow_segs.into_iter().flat_map(|v| v.iter()));

        for &sidx in cell_iter {
            let seg = &pipe_segs[sidx];
            let l = &model.links[seg.link_idx];
            if l.from == n.id || l.to == n.id {
                continue;
            }
            // Fast AABB reject in world space
            if n.x < seg.ax.min(seg.bx) - world_tol
                || n.x > seg.ax.max(seg.bx) + world_tol
                || n.y < seg.ay.min(seg.by) - world_tol
                || n.y > seg.ay.max(seg.by) + world_tol
            {
                continue;
            }
            let (_, sx, sy, t) = point_to_segment_projection(n.x, n.y, seg.ax, seg.ay, seg.bx, seg.by);
            if (seg.is_first && t <= 0.02_f64) || (seg.is_last && t >= 0.98_f64) {
                continue;
            }
            let dist_m = model.geo.distance_meters(n.x, n.y, sx, sy);
            if !dist_m.is_finite() {
                continue;
            }
            let dist_u = if is_si { dist_m } else { dist_m * 3.280_839_895_f64 };
            if dist_u <= tol_unit {
                if best_hit.map(|(_, bd, _, _)| dist_u < bd).unwrap_or(true) {
                    best_hit = Some((seg.link_idx, dist_u, sx, sy));
                }
            }
        }

        if let Some((lidx, dist_u, sx, sy)) = best_hit {
            let l = &model.links[lidx];
            issues.push(ReviewIssue {
                category: ReviewCategory::NearMiss,
                alarm_rule_id: None,
                alarm_occurrences: Vec::new(),
                alarm_unit: String::new(),
                title: format!("Near-miss: {} dekat pipa {} ({:.2} {})", n.id, l.id, dist_u, len_unit),
                detail: format!(
                    "Node {} meleset {:.2} {} dari pipa {}. Split pipa untuk menyambungkannya.",
                    n.id, dist_u, len_unit, l.id
                ),
                x: n.x,
                y: n.y,
                node_id: Some(n.id.clone()),
                link_id: Some(l.id.clone()),
                fix: ReviewFix::SplitPipeAtNode {
                    node_id: n.id.clone(),
                    link_id: l.id.clone(),
                    snap_x: sx,
                    snap_y: sy,
                },
                fix_label: Some(format!("Split pipa {} & sambung ke {}", l.id, n.id)),
            });
        }
    }

    // 4. Pipe crossings without shared junction (full pipe polylines + spatial grid index; cap at 50)
    let mut crossing_count = 0usize;
    let mut reported_crossing_pairs: HashSet<(usize, usize)> = HashSet::new();
    let mut crossing_cell_seen: HashSet<usize> = HashSet::new();
    'outer: for (sidx_a, seg_a) in pipe_segs.iter().enumerate() {
        let la = &model.links[seg_a.link_idx];
        let a_min_x = seg_a.ax.min(seg_a.bx);
        let a_max_x = seg_a.ax.max(seg_a.bx);
        let a_min_y = seg_a.ay.min(seg_a.by);
        let a_max_y = seg_a.ay.max(seg_a.by);

        let min_cx = ((a_min_x - world_tol) / cell_size).floor() as i64;
        let max_cx = ((a_max_x + world_tol) / cell_size).floor() as i64;
        let min_cy = ((a_min_y - world_tol) / cell_size).floor() as i64;
        let max_cy = ((a_max_y + world_tol) / cell_size).floor() as i64;

        let span_ok = (max_cx - min_cx)
            .saturating_add(1)
            .saturating_mul((max_cy - min_cy).saturating_add(1))
            <= 256;

        crossing_cell_seen.clear();
        let mut candidates: Vec<usize> = Vec::new();
        if span_ok {
            for cx in min_cx..=max_cx {
                for cy in min_cy..=max_cy {
                    if let Some(bucket) = seg_grid.get(&(cx, cy)) {
                        for &sidx_b in bucket {
                            if sidx_b > sidx_a && crossing_cell_seen.insert(sidx_b) {
                                candidates.push(sidx_b);
                            }
                        }
                    }
                }
            }
            if let Some(ov) = overflow_segs {
                for &sidx_b in ov {
                    if sidx_b > sidx_a && crossing_cell_seen.insert(sidx_b) {
                        candidates.push(sidx_b);
                    }
                }
            }
        } else {
            // Pathological huge segment: compare against all subsequent segments directly
            candidates.extend((sidx_a + 1)..pipe_segs.len());
        }

        for sidx_b in candidates {
            let seg_b = &pipe_segs[sidx_b];
            if seg_a.link_idx == seg_b.link_idx {
                continue;
            }
            let pair_key = (
                seg_a.link_idx.min(seg_b.link_idx),
                seg_a.link_idx.max(seg_b.link_idx),
            );
            if reported_crossing_pairs.contains(&pair_key) {
                continue;
            }
            let lb = &model.links[seg_b.link_idx];
            if la.from == lb.from || la.from == lb.to || la.to == lb.from || la.to == lb.to {
                continue;
            }
            // Fast AABB reject
            if a_max_x < seg_b.ax.min(seg_b.bx)
                || a_min_x > seg_b.ax.max(seg_b.bx)
                || a_max_y < seg_b.ay.min(seg_b.by)
                || a_min_y > seg_b.ay.max(seg_b.by)
            {
                continue;
            }
            let t_min = if seg_a.is_first { 0.02 } else { 0.001 };
            let t_max = if seg_a.is_last { 0.98 } else { 0.999 };
            let u_min = if seg_b.is_first { 0.02 } else { 0.001 };
            let u_max = if seg_b.is_last { 0.98 } else { 0.999 };
            if let Some((ix, iy)) = segment_proper_intersection_bounds(
                seg_a.ax, seg_a.ay, seg_a.bx, seg_a.by,
                seg_b.ax, seg_b.ay, seg_b.bx, seg_b.by,
                t_min, t_max, u_min, u_max,
            ) {
                reported_crossing_pairs.insert(pair_key);
                issues.push(ReviewIssue {
                    category: ReviewCategory::Crossing,
                    alarm_rule_id: None,
                    alarm_occurrences: Vec::new(),
                    alarm_unit: String::new(),
                    title: format!("Crossing: {} x {}", la.id, lb.id),
                    detail: "Dua pipa bersilangan tanpa junction penghubung.".into(),
                    x: ix,
                    y: iy,
                    node_id: None,
                    link_id: Some(la.id.clone()),
                    fix: ReviewFix::SplitCrossingPipes {
                        link_a: la.id.clone(),
                        link_b: lb.id.clone(),
                        ix,
                        iy,
                    },
                    fix_label: Some("Buat Junction & split kedua pipa".into()),
                });
                crossing_count += 1;
                if crossing_count >= 50 {
                    break 'outer;
                }
            }
        }
    }

    // 5. Model attributes (zero/invalid diameter, length, roughness, unallocated customers)
    for l in &model.links {
        if !l.active {
            continue;
        }
        let (mx, my) = link_midpoint_world(model, &node_map, l);
        if l.kind == LinkKind::Pipe {
            if l.diameter <= 0.0 {
                issues.push(ReviewIssue {
                    category: ReviewCategory::Attribute,
                alarm_rule_id: None,
                alarm_occurrences: Vec::new(),
                alarm_unit: String::new(),
                    title: format!("Diameter 0 pada pipa {}", l.id),
                    detail: "Diameter pipa harus lebih besar dari 0.".into(),
                    x: mx,
                    y: my,
                    node_id: None,
                    link_id: Some(l.id.clone()),
                    fix: ReviewFix::FixLinkDiameter {
                        link_id: l.id.clone(),
                        new_diameter: 150.0,
                    },
                    fix_label: Some("Set diameter ke 150".into()),
                });
            }
            if l.length <= 0.0 {
                let geom_len = link_geom_length(model, &node_map, l).max(10.0);
                issues.push(ReviewIssue {
                    category: ReviewCategory::Attribute,
                alarm_rule_id: None,
                alarm_occurrences: Vec::new(),
                alarm_unit: String::new(),
                    title: format!("Length 0 pada pipa {}", l.id),
                    detail: "Panjang pipa harus lebih besar dari 0.".into(),
                    x: mx,
                    y: my,
                    node_id: None,
                    link_id: Some(l.id.clone()),
                    fix: ReviewFix::FixLinkLength {
                        link_id: l.id.clone(),
                        new_length: geom_len,
                    },
                    fix_label: Some(format!("Isi panjang dari geometri ({geom_len:.1})")),
                });
            }
            if l.roughness <= 0.0 {
                issues.push(ReviewIssue {
                    category: ReviewCategory::Attribute,
                alarm_rule_id: None,
                alarm_occurrences: Vec::new(),
                alarm_unit: String::new(),
                    title: format!("Roughness 0 pada pipa {}", l.id),
                    detail: "Koefisien kekasaran pipa tidak boleh nol atau negatif.".into(),
                    x: mx,
                    y: my,
                    node_id: None,
                    link_id: Some(l.id.clone()),
                    fix: ReviewFix::FixLinkRoughness {
                        link_id: l.id.clone(),
                        new_roughness: 130.0,
                    },
                    fix_label: Some("Set roughness C = 130".into()),
                });
            }
        }
    }

    let unallocated: Vec<&crate::model::network::CustomerPoint> = model
        .customers
        .iter()
        .filter(|c| c.active && c.connected_node_id.is_none())
        .collect();
    if !unallocated.is_empty() {
        let c0 = unallocated[0];
        issues.push(ReviewIssue {
            category: ReviewCategory::Attribute,
                alarm_rule_id: None,
                alarm_occurrences: Vec::new(),
                alarm_unit: String::new(),
            title: format!("{} Customer Point belum teralokasi", unallocated.len()),
            detail: "Titik pelanggan aktif belum terhubung ke pipa/junction sehingga demand-nya belum masuk simulasi.".into(),
            x: c0.x,
            y: c0.y,
            node_id: None,
            link_id: None,
            fix: ReviewFix::AllocateCustomers,
            fix_label: Some("Jalankan Auto-Allocation sekarang".into()),
        });
    }

    if let Some(res) = results {
        let (alarm_issues, _) = evaluate_hydraulic_alarms(model, res);
        issues.extend(alarm_issues);
    }

    issues
}

pub fn evaluate_hydraulic_alarms(
    model: &NetworkModel,
    results: &SimulationResults,
) -> (Vec<ReviewIssue>, Vec<AlarmRuleSummary>) {
    let mut issues = Vec::new();
    let mut summaries = Vec::new();
    let units = results.units;
    let node_map = model.node_index_map();

    let rules: Vec<AlarmRule> = if model.alarm_rules.is_empty() {
        AlarmRule::default_rules()
    } else {
        model.alarm_rules.clone()
    };

    for mut rule in rules {
        rule.enforce_invariants();
        if !rule.enabled && !rule.is_negative_pressure {
            continue;
        }
        let unit_str = rule.metric.unit(units, results.quality_type);
        let range_desc = match (rule.check_min, rule.check_max) {
            (true, true) => format!("[{:.2} .. {:.2} {unit_str}]", rule.min_val, rule.max_val),
            (true, false) => format!("< {:.2} {unit_str}", rule.min_val),
            (false, true) => format!("> {:.2} {unit_str}", rule.max_val),
            (false, false) => "No bounds".into(),
        };

        let mut hit_count = 0usize;

        match rule.metric {
            AlarmMetric::Pressure | AlarmMetric::Head | AlarmMetric::Quality => {
                for n in &model.nodes {
                    if !n.active { continue; }
                    if rule.metric == AlarmMetric::Pressure && n.kind != NodeKind::Junction { continue; }
                    let mut low_hits: Vec<(usize, i64, f64)> = Vec::new();
                    let mut high_hits: Vec<(usize, i64, f64)> = Vec::new();

                    for (step_idx, st) in results.steps.iter().enumerate() {
                        if let Some(nr) = st.nodes.get(&n.id) {
                            let val = match rule.metric {
                                AlarmMetric::Pressure => nr.pressure,
                                AlarmMetric::Head => nr.head,
                                AlarmMetric::Quality => nr.quality,
                                _ => 0.0_f64,
                            };
                            if rule.check_min && val < rule.min_val {
                                low_hits.push((step_idx, st.time_sec, val));
                            }
                            if rule.check_max && val > rule.max_val {
                                high_hits.push((step_idx, st.time_sec, val));
                            }
                        }
                    }

                    if let Some(&(_, worst_t, worst_val)) =
                        low_hits.iter().min_by(|a, b| a.2.total_cmp(&b.2))
                    {
                        hit_count += 1;
                        let count_tag = if low_hits.len() > 1 {
                            format!(" [{}x]", low_hits.len())
                        } else {
                            String::new()
                        };
                        let times_list = format_occurrence_times(&low_hits);
                        issues.push(ReviewIssue {
                            category: ReviewCategory::Alarm,
                            alarm_rule_id: Some(rule.id),
                            alarm_occurrences: low_hits,
                            alarm_unit: unit_str.to_string(),
                            title: format!(
                                "[{}] {}: {:.2} {} (< {:.2}){}",
                                rule.name, n.id, worst_val, unit_str, rule.min_val, count_tag
                            ),
                            detail: format!(
                                "Node {} di bawah min {:.2} {} (terendah {:.2} {} @ {}). Terjadi jam: {}",
                                n.id,
                                rule.min_val,
                                unit_str,
                                worst_val,
                                unit_str,
                                SimulationResults::format_time(worst_t),
                                times_list
                            ),
                            x: n.x,
                            y: n.y,
                            node_id: Some(n.id.clone()),
                            link_id: None,
                            fix: ReviewFix::None,
                            fix_label: None,
                        });
                    }

                    if let Some(&(_, worst_t, worst_val)) =
                        high_hits.iter().max_by(|a, b| a.2.total_cmp(&b.2))
                    {
                        hit_count += 1;
                        let count_tag = if high_hits.len() > 1 {
                            format!(" [{}x]", high_hits.len())
                        } else {
                            String::new()
                        };
                        let times_list = format_occurrence_times(&high_hits);
                        issues.push(ReviewIssue {
                            category: ReviewCategory::Alarm,
                            alarm_rule_id: Some(rule.id),
                            alarm_occurrences: high_hits,
                            alarm_unit: unit_str.to_string(),
                            title: format!(
                                "[{}] {}: {:.2} {} (> {:.2}){}",
                                rule.name, n.id, worst_val, unit_str, rule.max_val, count_tag
                            ),
                            detail: format!(
                                "Node {} melebihi max {:.2} {} (tertinggi {:.2} {} @ {}). Terjadi jam: {}",
                                n.id,
                                rule.max_val,
                                unit_str,
                                worst_val,
                                unit_str,
                                SimulationResults::format_time(worst_t),
                                times_list
                            ),
                            x: n.x,
                            y: n.y,
                            node_id: Some(n.id.clone()),
                            link_id: None,
                            fix: ReviewFix::None,
                            fix_label: None,
                        });
                    }
                }
            }
            AlarmMetric::PrvReductionPct => {
                for l in &model.links {
                    if !l.active
                        || l.kind != LinkKind::Valve
                        || !l.valve_type.eq_ignore_ascii_case("PRV")
                    {
                        continue;
                    }
                    let Some(&ai) = node_map.get(&l.from) else { continue };
                    let Some(&bi) = node_map.get(&l.to) else { continue };
                    let mx = (model.nodes[ai].x + model.nodes[bi].x) * 0.5;
                    let my = (model.nodes[ai].y + model.nodes[bi].y) * 0.5;

                    let mut low_hits: Vec<(usize, i64, f64)> = Vec::new();
                    let mut high_hits: Vec<(usize, i64, f64)> = Vec::new();

                    for (si, step) in results.steps.iter().enumerate() {
                        if let (Some(na), Some(nb)) = (step.nodes.get(&l.from), step.nodes.get(&l.to)) {
                            if na.pressure > 0.1_f64 {
                                let red_pct = ((na.pressure - nb.pressure) / na.pressure) * 100.0_f64;
                                if rule.check_min && red_pct < rule.min_val {
                                    low_hits.push((si, step.time_sec, red_pct));
                                }
                                if rule.check_max && red_pct > rule.max_val {
                                    high_hits.push((si, step.time_sec, red_pct));
                                }
                            }
                        }
                    }

                    if !low_hits.is_empty() {
                        hit_count += 1;
                        let Some(&(_, worst_t, worst_val)) = low_hits.iter().min_by(|a, b| a.2.total_cmp(&b.2)) else { continue; };
                        let count_tag = if low_hits.len() > 1 { format!(" [{}x]", low_hits.len()) } else { String::new() };
                        let times_list = format_occurrence_times(&low_hits);
                        issues.push(ReviewIssue {
                            category: ReviewCategory::Alarm,
                            alarm_rule_id: Some(rule.id),
                            alarm_occurrences: low_hits,
                            alarm_unit: "%".into(),
                            title: format!("[{}] {}: {:.1}% (< {:.1}%){}", rule.name, l.id, worst_val, rule.min_val, count_tag),
                            detail: format!(
                                "PRV {} reduksi tekanan {:.1}% @ {} di bawah batas min {:.1}%. Terjadi jam: {}",
                                l.id, worst_val, SimulationResults::format_time(worst_t), rule.min_val, times_list
                            ),
                            x: mx,
                            y: my,
                            node_id: None,
                            link_id: Some(l.id.clone()),
                            fix: ReviewFix::None,
                            fix_label: None,
                        });
                    }
                    if !high_hits.is_empty() {
                        hit_count += 1;
                        let Some(&(_, worst_t, worst_val)) = high_hits.iter().max_by(|a, b| a.2.total_cmp(&b.2)) else { continue; };
                        let count_tag = if high_hits.len() > 1 { format!(" [{}x]", high_hits.len()) } else { String::new() };
                        let times_list = format_occurrence_times(&high_hits);
                        issues.push(ReviewIssue {
                            category: ReviewCategory::Alarm,
                            alarm_rule_id: Some(rule.id),
                            alarm_occurrences: high_hits,
                            alarm_unit: "%".into(),
                            title: format!("[{}] {}: {:.1}% (> {:.1}%){}", rule.name, l.id, worst_val, rule.max_val, count_tag),
                            detail: format!(
                                "PRV High Pressure Reduction Warning: {} menurunkan tekanan {:.1}% @ {} melebihi batas maks {:.1}% (evaluasi kavitasi fisik sesuai kurva valve). Terjadi jam: {}",
                                l.id, worst_val, SimulationResults::format_time(worst_t), rule.max_val, times_list
                            ),
                            x: mx,
                            y: my,
                            node_id: None,
                            link_id: Some(l.id.clone()),
                            fix: ReviewFix::None,
                            fix_label: None,
                        });
                    }
                }
            }
            AlarmMetric::Velocity | AlarmMetric::Headloss | AlarmMetric::Flow => {
                for l in &model.links {
                    if !l.active || l.kind != LinkKind::Pipe { continue; }
                    let mut low_hits: Vec<(usize, i64, f64)> = Vec::new();
                    let mut high_hits: Vec<(usize, i64, f64)> = Vec::new();

                    for (step_idx, st) in results.steps.iter().enumerate() {
                        if let Some(lr) = st.links.get(&l.id) {
                            let val = match rule.metric {
                                AlarmMetric::Velocity => lr.velocity.abs(),
                                AlarmMetric::Headloss => lr.headloss.abs(),
                                AlarmMetric::Flow => lr.flow.abs(),
                                _ => 0.0_f64,
                            };
                            if rule.check_min && val < rule.min_val {
                                low_hits.push((step_idx, st.time_sec, val));
                            }
                            if rule.check_max && val > rule.max_val {
                                high_hits.push((step_idx, st.time_sec, val));
                            }
                        }
                    }

                    let (mx, my) = link_midpoint_world(model, &node_map, l);
                    if let Some(&(_, worst_t, worst_val)) =
                        low_hits.iter().min_by(|a, b| a.2.total_cmp(&b.2))
                    {
                        hit_count += 1;
                        let count_tag = if low_hits.len() > 1 {
                            format!(" [{}x]", low_hits.len())
                        } else {
                            String::new()
                        };
                        let times_list = format_occurrence_times(&low_hits);
                        issues.push(ReviewIssue {
                            category: ReviewCategory::Alarm,
                            alarm_rule_id: Some(rule.id),
                            alarm_occurrences: low_hits,
                            alarm_unit: unit_str.to_string(),
                            title: format!(
                                "[{}] {}: {:.2} {} (< {:.2}){}",
                                rule.name, l.id, worst_val, unit_str, rule.min_val, count_tag
                            ),
                            detail: format!(
                                "Pipa {} di bawah min {:.2} {} (terendah {:.2} {} @ {}). Terjadi jam: {}",
                                l.id,
                                rule.min_val,
                                unit_str,
                                worst_val,
                                unit_str,
                                SimulationResults::format_time(worst_t),
                                times_list
                            ),
                            x: mx,
                            y: my,
                            node_id: None,
                            link_id: Some(l.id.clone()),
                            fix: ReviewFix::None,
                            fix_label: None,
                        });
                    }

                    if let Some(&(_, worst_t, worst_val)) =
                        high_hits.iter().max_by(|a, b| a.2.total_cmp(&b.2))
                    {
                        hit_count += 1;
                        let count_tag = if high_hits.len() > 1 {
                            format!(" [{}x]", high_hits.len())
                        } else {
                            String::new()
                        };
                        let times_list = format_occurrence_times(&high_hits);
                        issues.push(ReviewIssue {
                            category: ReviewCategory::Alarm,
                            alarm_rule_id: Some(rule.id),
                            alarm_occurrences: high_hits,
                            alarm_unit: unit_str.to_string(),
                            title: format!(
                                "[{}] {}: {:.2} {} (> {:.2}){}",
                                rule.name, l.id, worst_val, unit_str, rule.max_val, count_tag
                            ),
                            detail: format!(
                                "Pipa {} melebihi max {:.2} {} (tertinggi {:.2} {} @ {}). Terjadi jam: {}",
                                l.id,
                                rule.max_val,
                                unit_str,
                                worst_val,
                                unit_str,
                                SimulationResults::format_time(worst_t),
                                times_list
                            ),
                            x: mx,
                            y: my,
                            node_id: None,
                            link_id: Some(l.id.clone()),
                            fix: ReviewFix::None,
                            fix_label: None,
                        });
                    }
                }
            }
        }

        summaries.push(AlarmRuleSummary {
            rule_id: rule.id,
            rule_name: rule.name,
            metric: rule.metric,
            is_negative_pressure: rule.is_negative_pressure,
            count: hit_count,
            range_desc,
        });
    }

    (issues, summaries)
}

fn format_occurrence_times(hits: &[(usize, i64, f64)]) -> String {
    let max_shown = 25usize;
    let mut parts: Vec<String> = hits
        .iter()
        .take(max_shown)
        .map(|&(_, tsec, _)| SimulationResults::format_time(tsec))
        .collect();
    if hits.len() > max_shown {
        parts.push(format!("(+{} lainnya)", hits.len() - max_shown));
    }
    parts.join(", ")
}

/// Apply an automatic fix from Network Review and return a short feedback message.
pub fn apply_review_fix(model: &mut NetworkModel, fix: &ReviewFix) -> Option<String> {
    match fix {
        ReviewFix::None => None,
        ReviewFix::DeleteNode(nid) => {
            if let Some(pos) = model.nodes.iter().position(|n| &n.id == nid) {
                model.nodes.remove(pos);
                model.links.retain(|l| l.from != *nid && l.to != *nid);
                return Some(format!("Node orphan {nid} dihapus."));
            }
            None
        }
        ReviewFix::SplitPipeAtNode {
            node_id,
            link_id,
            snap_x,
            snap_y,
        } => {
            if let Some(ni) = model.nodes.iter().position(|n| &n.id == node_id) {
                model.nodes[ni].x = *snap_x;
                model.nodes[ni].y = *snap_y;
            }
            if let Some(li) = model.links.iter().position(|l| &l.id == link_id) {
                let orig = model.links.remove(li);
                let node_map = model.node_index_map();
                let is_si = model.options.units.is_si();

                let (seg1_verts, seg2_verts, poly1, poly2, d1, d2) =
                    if let (Some(&ia), Some(&ib)) =
                        (node_map.get(&orig.from), node_map.get(&orig.to))
                    {
                        let a = (model.nodes[ia].x, model.nodes[ia].y);
                        let b = (model.nodes[ib].x, model.nodes[ib].y);
                        let mut pts = Vec::with_capacity(orig.vertices.len() + 2);
                        pts.push(a);
                        pts.extend_from_slice(&orig.vertices);
                        pts.push(b);

                        // Locate closest polyline segment to the snap point
                        let mut best_seg = 0usize;
                        let mut best_dist = f64::INFINITY;
                        for (si, w) in pts.windows(2).enumerate() {
                            let (_, sx, sy, _) = point_to_segment_projection(
                                *snap_x, *snap_y, w[0].0, w[0].1, w[1].0, w[1].1,
                            );
                            let dm = model.geo.distance_meters(*snap_x, *snap_y, sx, sy);
                            if dm < best_dist {
                                best_dist = dm;
                                best_seg = si;
                            }
                        }

                        let split_pt = (*snap_x, *snap_y);
                        let not_same = |v: &(f64, f64)| -> bool {
                            (v.0 - split_pt.0).hypot(v.1 - split_pt.1) > 1e-9
                        };
                        let v1: Vec<(f64, f64)> = pts[1..=best_seg]
                            .iter()
                            .copied()
                            .filter(|v| not_same(v))
                            .collect();
                        let v2: Vec<(f64, f64)> = pts[(best_seg + 1)..(pts.len() - 1)]
                            .iter()
                            .copied()
                            .filter(|v| not_same(v))
                            .collect();

                        let mut p1 = Vec::with_capacity(v1.len() + 2);
                        p1.push(a);
                        p1.extend_from_slice(&v1);
                        p1.push(split_pt);

                        let mut p2 = Vec::with_capacity(v2.len() + 2);
                        p2.push(split_pt);
                        p2.extend_from_slice(&v2);
                        p2.push(b);

                        let l1 = model.geo.polyline_length_in_units(&p1, is_si);
                        let l2 = model.geo.polyline_length_in_units(&p2, is_si);
                        let tot = (l1 + l2).max(1e-6);
                        let len1 = (orig.length * l1 / tot).max(1.0);
                        let len2 = (orig.length * l2 / tot).max(1.0);
                        (v1, v2, Some(p1), Some(p2), len1, len2)
                    } else {
                        (
                            Vec::new(),
                            Vec::new(),
                            None,
                            None,
                            (orig.length * 0.5).max(1.0),
                            (orig.length * 0.5).max(1.0),
                        )
                    };

                let mut seg1 = orig.clone();
                seg1.to = node_id.clone();
                seg1.length = d1;
                seg1.vertices = seg1_verts;

                let mut seg2 = orig;
                seg2.id = model.next_link_id("P");
                seg2.from = node_id.clone();
                seg2.length = d2;
                seg2.vertices = seg2_verts;

                let seg1_id = seg1.id.clone();
                let new_id = seg2.id.clone();

                // Re-assign customers that were snapped to the split link to the closer half
                if let (Some(p1), Some(p2)) = (poly1.as_deref(), poly2.as_deref()) {
                    let min_dist_to_poly = |cx: f64, cy: f64, poly: &[(f64, f64)]| -> f64 {
                        poly.windows(2)
                            .map(|w| {
                                let (_, sx, sy, _) = point_to_segment_projection(
                                    cx, cy, w[0].0, w[0].1, w[1].0, w[1].1,
                                );
                                model.geo.distance_meters(cx, cy, sx, sy)
                            })
                            .fold(f64::INFINITY, f64::min)
                    };
                    for cp in &mut model.customers {
                        if cp.connected_link_id.as_deref() == Some(link_id.as_str()) {
                            let d_p1 = min_dist_to_poly(cp.x, cp.y, p1);
                            let d_p2 = min_dist_to_poly(cp.x, cp.y, p2);
                            cp.connected_link_id = Some(if d_p1 <= d_p2 {
                                seg1_id.clone()
                            } else {
                                new_id.clone()
                            });
                        }
                    }
                }

                model.links.push(seg1);
                model.links.push(seg2);
                return Some(format!(
                    "Pipa {link_id} di-split melalui {node_id} (segmen baru {new_id})."
                ));
            }
            None
        }
        ReviewFix::SplitCrossingPipes {
            link_a,
            link_b,
            ix,
            iy,
        } => {
            let new_j = model.next_node_id("J");
            // Estimate ground & relative elevation as average of endpoints
            let (elev, rel_elev) = {
                let node_map = model.node_index_map();
                let mut sum = 0.0;
                let mut sum_rel = 0.0;
                let mut cnt = 0.0;
                for lid in [link_a, link_b] {
                    if let Some(l) = model.links.iter().find(|x| &x.id == lid) {
                        for nid in [&l.from, &l.to] {
                            if let Some(&idx) = node_map.get(nid) {
                                sum += model.nodes[idx].elevation;
                                sum_rel += model.nodes[idx].relative_elevation;
                                cnt += 1.0;
                            }
                        }
                    }
                }
                if cnt > 0.0 {
                    (sum / cnt, sum_rel / cnt)
                } else {
                    (15.0, 0.0)
                }
            };
            let mut jnode = Node::new_junction(new_j.clone(), *ix, *iy);
            jnode.elevation = elev;
            jnode.relative_elevation = rel_elev;
            jnode.base_demand = 0.0;
            model.nodes.push(jnode);

            for lid in [link_a.clone(), link_b.clone()] {
                let _ = apply_review_fix(
                    model,
                    &ReviewFix::SplitPipeAtNode {
                        node_id: new_j.clone(),
                        link_id: lid,
                        snap_x: *ix,
                        snap_y: *iy,
                    },
                );
            }
            Some(format!(
                "Junction {new_j} dibuat pada persilangan {link_a} & {link_b}."
            ))
        }
        ReviewFix::FixLinkDiameter {
            link_id,
            new_diameter,
        } => {
            if let Some(l) = model.links.iter_mut().find(|l| &l.id == link_id) {
                l.diameter = *new_diameter;
                return Some(format!("Diameter {link_id} diatur ke {new_diameter:.0}."));
            }
            None
        }
        ReviewFix::FixLinkLength {
            link_id,
            new_length,
        } => {
            if let Some(l) = model.links.iter_mut().find(|l| &l.id == link_id) {
                l.length = *new_length;
                return Some(format!("Panjang {link_id} diatur ke {new_length:.1}."));
            }
            None
        }
        ReviewFix::FixLinkRoughness {
            link_id,
            new_roughness,
        } => {
            if let Some(l) = model.links.iter_mut().find(|l| &l.id == link_id) {
                l.roughness = *new_roughness;
                return Some(format!("Roughness {link_id} diatur ke {new_roughness:.1}."));
            }
            None
        }
        ReviewFix::AllocateCustomers => {
            let count = allocate_customer_points(model);
            Some(format!("{count} Customer Point berhasil dialokasikan."))
        }
    }
}

/// Automatically allocate active Customer Points to active pipes following ordered Allocation Rules.
/// Returns the number of allocated points.
pub fn allocate_customer_points(model: &mut NetworkModel) -> usize {
    let node_map = model.node_index_map();
    let rules = model.allocation_rules.clone();

    // Precollect active pipes with valid active endpoints
    struct PipeGeom {
        id: String,
        from: String,
        to: String,
        diameter: f64,
        pts: Vec<(f64, f64)>,
        from_xy: (f64, f64),
        to_xy: (f64, f64),
        from_is_junc: bool,
        to_is_junc: bool,
    }

    let mut pipes = Vec::new();
    for l in &model.links {
        if !l.active || l.kind != LinkKind::Pipe {
            continue;
        }
        let (Some(&ia), Some(&ib)) = (node_map.get(&l.from), node_map.get(&l.to)) else {
            continue;
        };
        let na = &model.nodes[ia];
        let nb = &model.nodes[ib];
        if !na.active || !nb.active {
            continue;
        }
        let mut pts = Vec::with_capacity(l.vertices.len() + 2);
        pts.push((na.x, na.y));
        pts.extend_from_slice(&l.vertices);
        pts.push((nb.x, nb.y));
        pipes.push(PipeGeom {
            id: l.id.clone(),
            from: l.from.clone(),
            to: l.to.clone(),
            diameter: l.diameter,
            pts,
            from_xy: (na.x, na.y),
            to_xy: (nb.x, nb.y),
            from_is_junc: na.kind == NodeKind::Junction,
            to_is_junc: nb.kind == NodeKind::Junction,
        });
    }

    let is_si = model.options.units.is_si();
    let geo = model.geo;

    let mut allocated = 0usize;
    for cp in &mut model.customers {
        if !cp.active {
            cp.connected_link_id = None;
            cp.connected_node_id = None;
            cp.snap_point = None;
            continue;
        }

        let mut matched: Option<(String, String, (f64, f64))> = None;
        for rule in &rules {
            let max_dist_m = if is_si {
                rule.max_distance
            } else {
                rule.max_distance / 3.280_839_895_f64
            };
            let mut best_dist_m = f64::INFINITY;
            let mut best_hit: Option<(String, String, (f64, f64))> = None;

            for pipe in &pipes {
                if pipe.diameter > rule.max_diameter {
                    continue;
                }
                for seg in pipe.pts.windows(2) {
                    let (_, sx, sy, _) = point_to_segment_projection_crs(
                        cp.x, cp.y, seg[0].0, seg[0].1, seg[1].0, seg[1].1, &geo,
                    );
                    let dist_m = geo.distance_meters(cp.x, cp.y, sx, sy);
                    if dist_m <= max_dist_m && dist_m < best_dist_m {
                        let d_from = geo.distance_meters(sx, sy, pipe.from_xy.0, pipe.from_xy.1);
                        let d_to = geo.distance_meters(sx, sy, pipe.to_xy.0, pipe.to_xy.1);
                        let target_node = if pipe.from_is_junc && !pipe.to_is_junc {
                            pipe.from.clone()
                        } else if pipe.to_is_junc && !pipe.from_is_junc {
                            pipe.to.clone()
                        } else if d_from <= d_to {
                            pipe.from.clone()
                        } else {
                            pipe.to.clone()
                        };
                        best_dist_m = dist_m;
                        best_hit = Some((pipe.id.clone(), target_node, (sx, sy)));
                    }
                }
            }

            if best_hit.is_some() {
                matched = best_hit;
                break;
            }
        }

        if let Some((lid, nid, sp)) = matched {
            cp.connected_link_id = Some(lid);
            cp.connected_node_id = Some(nid);
            cp.snap_point = Some(sp);
            allocated += 1;
        } else {
            cp.connected_link_id = None;
            cp.connected_node_id = None;
            cp.snap_point = None;
        }
    }

    allocated
}

// ---------------------------------------------------------------------------
// HGL Profile (Smart Trunk-Main Dijkstra Path + EPS Min/Max Head Band)
// ---------------------------------------------------------------------------
#[derive(Clone, Debug)]
pub struct HglStation {
    pub node_id: String,
    pub node_kind: NodeKind,
    pub distance: f64,
    pub elevation: f64,
    pub hgl: Option<f64>,
    pub hgl_min: Option<f64>,
    pub hgl_max: Option<f64>,
    pub egl: Option<f64>,
    pub egl_min: Option<f64>,
    pub egl_max: Option<f64>,
    pub velocity: Option<f64>,
    pub velocity_head: Option<f64>,
    pub pressure: Option<f64>,
    pub incoming_link_id: Option<String>,
    pub incoming_link_kind: Option<LinkKind>,
}

#[derive(Clone, Debug, Default)]
pub struct HglProfileData {
    pub stations: Vec<HglStation>,
    pub path_link_ids: Vec<String>,
    pub total_length: f64,
}

#[derive(Clone, Copy)]
struct HeapState {
    cost: f64,
    node: usize,
}

impl PartialEq for HeapState {
    fn eq(&self, other: &Self) -> bool {
        self.cost.to_bits() == other.cost.to_bits() && self.node == other.node
    }
}
impl Eq for HeapState {}
impl PartialOrd for HeapState {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for HeapState {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .cost
            .total_cmp(&self.cost)
            .then_with(|| self.node.cmp(&other.node))
    }
}

/// Build an HGL profile passing through ordered waypoints (node indices).
/// When simulation results exist, prefers high-flow trunk mains!
pub fn build_hgl_profile(
    model: &NetworkModel,
    results: Option<&SimulationResults>,
    current_step: usize,
    waypoints: &[usize],
) -> Option<HglProfileData> {
    if waypoints.len() < 2 {
        return None;
    }

    let node_map = model.node_index_map();
    let step = results.and_then(|r| r.step(current_step));

    // Build active adjacency: node_idx -> Vec<(neighbor_idx, link_idx, weight)>
    let mut adj: Vec<Vec<(usize, usize, f64)>> = vec![Vec::new(); model.nodes.len()];
    for (lidx, l) in model.links.iter().enumerate() {
        if !l.active {
            continue;
        }
        let (Some(&ia), Some(&ib)) = (node_map.get(&l.from), node_map.get(&l.to)) else {
            continue;
        };
        if !model.nodes[ia].active || !model.nodes[ib].active {
            continue;
        }

        let base_len = l.length.max(1.0);
        // Smart trunk-main weighting: pipes with larger flow get lower effective traversal cost
        let weight = if let Some(lr) = step.and_then(|s| s.links.get(&l.id)) {
            let flow_bonus = 1.0 + lr.flow.abs() * 2.5;
            base_len / flow_bonus
        } else {
            // Prefer larger diameter mains when not simulated yet
            let diam_bonus = (l.diameter / 100.0).max(0.5);
            base_len / diam_bonus
        };

        adj[ia].push((ib, lidx, weight));
        adj[ib].push((ia, lidx, weight));
    }

    // Stitch shortest paths between consecutive waypoints
    let mut full_nodes: Vec<usize> = Vec::new();
    let mut full_links: Vec<usize> = Vec::new();

    for pair in waypoints.windows(2) {
        let start = pair[0];
        let goal = pair[1];
        if start == goal {
            continue;
        }
        let (seg_nodes, seg_links) = dijkstra_path(&adj, start, goal)?;
        if full_nodes.is_empty() {
            full_nodes.extend(seg_nodes);
        } else {
            full_nodes.extend(seg_nodes.into_iter().skip(1));
        }
        full_links.extend(seg_links);
    }

    if full_nodes.len() < 2 {
        return None;
    }

    let mut stations = Vec::with_capacity(full_nodes.len());
    let mut path_link_ids = Vec::with_capacity(full_links.len());
    let mut cum_dist = 0.0f64;

    let gravity = if results.map(|r| r.units).unwrap_or(model.options.units).is_si() {
        9.80665_f64
    } else {
        32.174_f64
    };

    let station_vel_at = |st: &crate::model::network::SimulationStep, k: usize, kind: NodeKind| -> f64 {
        if matches!(kind, NodeKind::Reservoir | NodeKind::Tank) {
            return 0.0_f64;
        }
        let mut sum = 0.0_f64;
        let mut cnt = 0.0_f64;
        if k > 0 {
            let lid = &model.links[full_links[k - 1]].id;
            if let Some(lr) = st.links.get(lid) {
                sum += lr.velocity.abs();
                cnt += 1.0_f64;
            }
        }
        if k < full_links.len() {
            let lid = &model.links[full_links[k]].id;
            if let Some(lr) = st.links.get(lid) {
                sum += lr.velocity.abs();
                cnt += 1.0_f64;
            }
        }
        if cnt > 0.0_f64 { sum / cnt } else { 0.0_f64 }
    };

    for (k, &nidx) in full_nodes.iter().enumerate() {
        let node = &model.nodes[nidx];
        let (inc_id, inc_kind) = if k > 0 {
            let link = &model.links[full_links[k - 1]];
            let seg_len = match link.kind {
                LinkKind::Pipe => link.length.max(1.0),
                LinkKind::Pump | LinkKind::Valve => 2.0,
            };
            cum_dist += seg_len;
            path_link_ids.push(link.id.clone());
            (Some(link.id.clone()), Some(link.kind))
        } else {
            (None, None)
        };

        let cur_res = step.and_then(|s| s.nodes.get(&node.id));
        let cur_vel = step.map(|s| station_vel_at(s, k, node.kind));
        let cur_vh = cur_vel.map(|v| (v * v) / (2.0_f64 * gravity));
        let cur_egl = match (cur_res, cur_vh) {
            (Some(r), Some(vh)) => Some(r.head + vh),
            _ => None,
        };

        let (hgl_min, hgl_max, egl_min, egl_max) = if let Some(res) = results {
            let mut h_mn = f64::INFINITY;
            let mut h_mx = f64::NEG_INFINITY;
            let mut e_mn = f64::INFINITY;
            let mut e_mx = f64::NEG_INFINITY;
            for st in &res.steps {
                if let Some(nr) = st.nodes.get(&node.id) {
                    let v = station_vel_at(st, k, node.kind);
                    let e = nr.head + (v * v) / (2.0_f64 * gravity);
                    h_mn = h_mn.min(nr.head);
                    h_mx = h_mx.max(nr.head);
                    e_mn = e_mn.min(e);
                    e_mx = e_mx.max(e);
                }
            }
            if h_mn.is_finite() {
                (Some(h_mn), Some(h_mx), Some(e_mn), Some(e_mx))
            } else {
                (None, None, None, None)
            }
        } else {
            (None, None, None, None)
        };

        stations.push(HglStation {
            node_id: node.id.clone(),
            node_kind: node.kind,
            distance: cum_dist,
            elevation: node.actual_elevation(),
            hgl: cur_res.map(|r| r.head),
            hgl_min,
            hgl_max,
            egl: cur_egl,
            egl_min,
            egl_max,
            velocity: cur_vel,
            velocity_head: cur_vh,
            pressure: cur_res.map(|r| r.pressure),
            incoming_link_id: inc_id,
            incoming_link_kind: inc_kind,
        });
    }

    Some(HglProfileData {
        stations,
        path_link_ids,
        total_length: cum_dist,
    })
}

fn dijkstra_path(
    adj: &[Vec<(usize, usize, f64)>],
    start: usize,
    goal: usize,
) -> Option<(Vec<usize>, Vec<usize>)> {
    let n = adj.len();
    if start >= n || goal >= n {
        return None;
    }
    let mut dist = vec![f64::INFINITY; n];
    let mut prev_node: Vec<Option<usize>> = vec![None; n];
    let mut prev_link: Vec<Option<usize>> = vec![None; n];
    let mut heap = BinaryHeap::new();

    dist[start] = 0.0;
    heap.push(HeapState {
        cost: 0.0,
        node: start,
    });

    while let Some(HeapState { cost, node }) = heap.pop() {
        if node == goal {
            break;
        }
        if cost > dist[node] {
            continue;
        }
        for &(next, lidx, w) in &adj[node] {
            let nc = cost + w;
            if nc < dist[next] {
                dist[next] = nc;
                prev_node[next] = Some(node);
                prev_link[next] = Some(lidx);
                heap.push(HeapState {
                    cost: nc,
                    node: next,
                });
            }
        }
    }

    if !dist[goal].is_finite() {
        return None;
    }

    let mut nodes = Vec::new();
    let mut links = Vec::new();
    let mut cur = goal;
    nodes.push(cur);
    while let Some(p) = prev_node[cur] {
        let lidx = prev_link[cur]?;
        links.push(lidx);
        nodes.push(p);
        cur = p;
    }
    nodes.reverse();
    links.reverse();
    Some((nodes, links))
}

// ---------------------------------------------------------------------------
// Upstream-to-Downstream Hydraulic Network Trace
// ---------------------------------------------------------------------------
#[derive(Clone, Debug, Default)]
pub struct NetworkTraceResult {
    pub origin_label: String,
    pub origin_node: Option<usize>,
    pub origin_link: Option<usize>,
    pub upstream_nodes: Vec<usize>,
    pub upstream_links: Vec<usize>,
    pub downstream_nodes: Vec<usize>,
    pub downstream_links: Vec<usize>,
    pub source_ids: Vec<String>,
    pub total_length: f64,
}

fn build_directed_flow_graph(
    model: &NetworkModel,
    results: Option<&SimulationResults>,
    current_step: usize,
) -> (Vec<Vec<(usize, usize)>>, Vec<Vec<(usize, usize)>>) {
    let n_count = model.nodes.len();
    let mut out_adj: Vec<Vec<(usize, usize)>> = vec![Vec::new(); n_count];
    let mut in_adj: Vec<Vec<(usize, usize)>> = vec![Vec::new(); n_count];
    let node_map: HashMap<&str, usize> = model
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id.as_str(), i))
        .collect();
    let step = results.and_then(|r| r.step(current_step));

    // Precompute topological distance from Reservoirs/Tanks as fallback when flow == 0 or unsimulated
    let mut undir: Vec<Vec<usize>> = vec![Vec::new(); n_count];
    for l in &model.links {
        if !l.active {
            continue;
        }
        let (Some(&ia), Some(&ib)) = (node_map.get(l.from.as_str()), node_map.get(l.to.as_str())) else {
            continue;
        };
        if !model.nodes[ia].active || !model.nodes[ib].active {
            continue;
        }
        undir[ia].push(ib);
        undir[ib].push(ia);
    }
    let mut topo_dist = vec![usize::MAX; n_count];
    let mut q = std::collections::VecDeque::new();
    for (i, n) in model.nodes.iter().enumerate() {
        if n.active && matches!(n.kind, NodeKind::Reservoir | NodeKind::Tank) {
            topo_dist[i] = 0;
            q.push_back(i);
        }
    }
    while let Some(u) = q.pop_front() {
        for &v in &undir[u] {
            if topo_dist[v] == usize::MAX {
                topo_dist[v] = topo_dist[u] + 1;
                q.push_back(v);
            }
        }
    }

    for (lidx, l) in model.links.iter().enumerate() {
        if !l.active {
            continue;
        }
        let (Some(&ia), Some(&ib)) = (node_map.get(l.from.as_str()), node_map.get(l.to.as_str())) else {
            continue;
        };
        if !model.nodes[ia].active || !model.nodes[ib].active {
            continue;
        }
        let flow = step.and_then(|s| s.links.get(&l.id)).map(|lr| lr.flow);
        if let Some(qv) = flow {
            if qv.abs() > 1e-6_f64 {
                if qv > 0.0_f64 {
                    out_adj[ia].push((ib, lidx));
                    in_adj[ib].push((ia, lidx));
                } else {
                    out_adj[ib].push((ia, lidx));
                    in_adj[ia].push((ib, lidx));
                }
                continue;
            }
        }
        // Fallback: orient away from closest Reservoir/Tank (or from -> to if equal)
        if topo_dist[ia] < topo_dist[ib] {
            out_adj[ia].push((ib, lidx));
            in_adj[ib].push((ia, lidx));
        } else if topo_dist[ib] < topo_dist[ia] {
            out_adj[ib].push((ia, lidx));
            in_adj[ia].push((ib, lidx));
        } else {
            out_adj[ia].push((ib, lidx));
            in_adj[ib].push((ia, lidx));
        }
    }
    (out_adj, in_adj)
}

fn run_trace_bfs(
    model: &NetworkModel,
    out_adj: &[Vec<(usize, usize)>],
    in_adj: &[Vec<(usize, usize)>],
    up_start: usize,
    dn_start: usize,
    origin_label: String,
    origin_node: Option<usize>,
    origin_link: Option<usize>,
) -> NetworkTraceResult {
    let n_count = model.nodes.len();
    let mut up_vis = vec![false; n_count];
    let mut up_nodes = Vec::new();
    let mut up_links_set = HashSet::new();
    let mut source_ids = Vec::new();

    if up_start < n_count {
        let mut q = std::collections::VecDeque::new();
        up_vis[up_start] = true;
        up_nodes.push(up_start);
        if matches!(model.nodes[up_start].kind, NodeKind::Reservoir | NodeKind::Tank) {
            source_ids.push(model.nodes[up_start].id.clone());
        } else {
            q.push_back(up_start);
        }
        while let Some(u) = q.pop_front() {
            for &(prev, lidx) in &in_adj[u] {
                up_links_set.insert(lidx);
                if !up_vis[prev] {
                    up_vis[prev] = true;
                    up_nodes.push(prev);
                    if matches!(model.nodes[prev].kind, NodeKind::Reservoir | NodeKind::Tank) {
                        source_ids.push(model.nodes[prev].id.clone());
                        // Stop upstream expansion at Reservoir / Tank boundary
                    } else {
                        q.push_back(prev);
                    }
                }
            }
        }
    }

    let mut dn_vis = vec![false; n_count];
    let mut dn_nodes = Vec::new();
    let mut dn_links_set = HashSet::new();
    if dn_start < n_count {
        let mut q = std::collections::VecDeque::new();
        dn_vis[dn_start] = true;
        dn_nodes.push(dn_start);
        q.push_back(dn_start);
        while let Some(u) = q.pop_front() {
            for &(next, lidx) in &out_adj[u] {
                dn_links_set.insert(lidx);
                if !dn_vis[next] {
                    dn_vis[next] = true;
                    dn_nodes.push(next);
                    q.push_back(next);
                }
            }
        }
    }

    if let Some(ol) = origin_link {
        up_links_set.insert(ol);
        dn_links_set.insert(ol);
    }

    let mut all_links = HashSet::new();
    let mut up_links: Vec<usize> = up_links_set.into_iter().collect();
    let mut dn_links: Vec<usize> = dn_links_set.into_iter().collect();
    up_links.sort_unstable();
    dn_links.sort_unstable();
    for &li in &up_links {
        all_links.insert(li);
    }
    for &li in &dn_links {
        all_links.insert(li);
    }
    let total_length: f64 = all_links
        .iter()
        .filter_map(|&li| model.links.get(li))
        .filter(|l| l.kind == LinkKind::Pipe)
        .map(|l| l.length.max(0.0))
        .sum();
    source_ids.sort();
    source_ids.dedup();

    NetworkTraceResult {
        origin_label,
        origin_node,
        origin_link,
        upstream_nodes: up_nodes,
        upstream_links: up_links,
        downstream_nodes: dn_nodes,
        downstream_links: dn_links,
        source_ids,
        total_length,
    }
}

pub fn trace_network_from_node(
    model: &NetworkModel,
    results: Option<&SimulationResults>,
    current_step: usize,
    start_nidx: usize,
) -> Option<NetworkTraceResult> {
    let node = model.nodes.get(start_nidx)?;
    let (out_adj, in_adj) = build_directed_flow_graph(model, results, current_step);
    Some(run_trace_bfs(
        model,
        &out_adj,
        &in_adj,
        start_nidx,
        start_nidx,
        node.id.clone(),
        Some(start_nidx),
        None,
    ))
}

pub fn trace_network_from_link(
    model: &NetworkModel,
    results: Option<&SimulationResults>,
    current_step: usize,
    start_lidx: usize,
) -> Option<NetworkTraceResult> {
    let link = model.links.get(start_lidx)?;
    let ia = model.nodes.iter().position(|n| n.id == link.from)?;
    let ib = model.nodes.iter().position(|n| n.id == link.to)?;
    let (out_adj, in_adj) = build_directed_flow_graph(model, results, current_step);
    let step = results.and_then(|r| r.step(current_step));
    let flow = step.and_then(|s| s.links.get(&link.id)).map(|lr| lr.flow).unwrap_or(1.0);
    let (up_n, dn_n) = if flow < -1e-6_f64 { (ib, ia) } else { (ia, ib) };
    Some(run_trace_bfs(
        model,
        &out_adj,
        &in_adj,
        up_n,
        dn_n,
        link.id.clone(),
        None,
        Some(start_lidx),
    ))
}

// ---------------------------------------------------------------------------
// Hydraulic Zones (Reservoir Zone, Tank Zone, Valve Zone)
// ---------------------------------------------------------------------------
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ZoneKind {
    Reservoir,
    Tank,
    Valve,
}

impl ZoneKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Reservoir => "Reservoir Zone",
            Self::Tank => "Tank Zone",
            Self::Valve => "Valve Zone",
        }
    }
}

#[derive(Clone, Debug)]
pub struct HydraulicZone {
    pub id: String,
    pub kind: ZoneKind,
    pub source_id: String,
    pub name: String,
    pub color: [u8; 3],
    pub visible: bool,
    pub node_indices: Vec<usize>,
    pub link_indices: Vec<usize>,
    pub customer_indices: Vec<usize>,
    pub hull_world: Vec<(f64, f64)>,
    pub centroid_world: (f64, f64),
    pub total_pipe_length: f64,
    pub pipe_segment_count: usize,
    pub min_elevation: f64,
    pub max_elevation: f64,
    pub min_pressure_all: f64,
    pub max_pressure_all: f64,
    pub min_flow_all: f64,
    pub max_flow_all: f64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ZoneStepMetrics {
    pub p_min: Option<f64>,
    pub p_avg: Option<f64>,
    pub p_max: Option<f64>,
    pub q_total_demand: f64,
    pub q_min_flow: Option<f64>,
    pub q_max_flow: Option<f64>,
}

const ZONE_PALETTE_RES: [[u8; 3]; 6] = [
    [37, 99, 235],   // Royal Blue
    [14, 165, 233],  // Sky Blue
    [79, 70, 229],   // Indigo
    [6, 182, 212],   // Cyan
    [59, 130, 246],  // Blue
    [29, 78, 216],   // Deep Blue
];

const ZONE_PALETTE_TANK: [[u8; 3]; 6] = [
    [16, 185, 129],  // Emerald
    [20, 184, 166],  // Teal
    [34, 197, 94],   // Green
    [132, 204, 22],  // Lime
    [5, 150, 105],   // Deep Emerald
    [13, 148, 136],  // Deep Teal
];

const ZONE_PALETTE_VALVE: [[u8; 3]; 6] = [
    [245, 158, 11],  // Amber
    [239, 68, 68],   // Coral Red
    [168, 85, 247],  // Violet
    [236, 72, 153],  // Rose
    [249, 115, 22],  // Orange
    [217, 70, 239],  // Fuchsia
];

fn cross2d(o: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
}

/// Computes a smoothly padded convex hull around world points so zones render as clean GIS polygons.
fn build_padded_zone_hull(pts: &[(f64, f64)], pad_world: f64) -> (Vec<(f64, f64)>, (f64, f64)) {
    if pts.is_empty() {
        return (Vec::new(), (0.0, 0.0));
    }
    let mut clean: Vec<(f64, f64)> = pts
        .iter()
        .copied()
        .filter(|(x, y)| x.is_finite() && y.is_finite())
        .collect();
    if clean.is_empty() {
        return (Vec::new(), (0.0, 0.0));
    }
    clean.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    clean.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9);

    let (cx, cy) = {
        let n = clean.len() as f64;
        let sx: f64 = clean.iter().map(|p| p.0).sum();
        let sy: f64 = clean.iter().map(|p| p.1).sum();
        (sx / n, sy / n)
    };

    if clean.len() == 1 {
        let r = pad_world.max(1e-5);
        let poly = (0..12)
            .map(|i| {
                let a = (i as f64) * std::f64::consts::TAU / 12.0;
                (cx + r * a.cos(), cy + r * a.sin())
            })
            .collect();
        return (poly, (cx, cy));
    }

    if clean.len() == 2 {
        let (a, b) = (clean[0], clean[1]);
        let dx = b.0 - a.0;
        let dy = b.1 - a.1;
        let len = dx.hypot(dy).max(1e-9);
        let nx = -dy / len * pad_world;
        let ny = dx / len * pad_world;
        let tx = dx / len * pad_world;
        let ty = dy / len * pad_world;
        let poly = vec![
            (a.0 - tx + nx, a.1 - ty + ny),
            (b.0 + tx + nx, b.1 + ty + ny),
            (b.0 + tx - nx, b.1 + ty - ny),
            (a.0 - tx - nx, a.1 - ty - ny),
        ];
        return (poly, (cx, cy));
    }

    // Andrew's monotone chain convex hull
    let mut lower: Vec<(f64, f64)> = Vec::with_capacity(clean.len());
    for &p in &clean {
        while lower.len() >= 2 && cross2d(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<(f64, f64)> = Vec::with_capacity(clean.len());
    for &p in clean.iter().rev() {
        while upper.len() >= 2 && cross2d(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);

    if lower.len() < 3 {
        let r = pad_world.max(1e-5);
        let poly = (0..10)
            .map(|i| {
                let a = (i as f64) * std::f64::consts::TAU / 10.0;
                (cx + r * a.cos(), cy + r * a.sin())
            })
            .collect();
        return (poly, (cx, cy));
    }

    // Outward radial padding from hull centroid
    let h_cx = lower.iter().map(|p| p.0).sum::<f64>() / lower.len() as f64;
    let h_cy = lower.iter().map(|p| p.1).sum::<f64>() / lower.len() as f64;
    let padded: Vec<(f64, f64)> = lower
        .into_iter()
        .map(|(x, y)| {
            let dx = x - h_cx;
            let dy = y - h_cy;
            let d = dx.hypot(dy).max(1e-9);
            (x + (dx / d) * pad_world, y + (dy / d) * pad_world)
        })
        .collect();
    (padded, (h_cx, h_cy))
}

pub fn point_in_polygon(x: f64, y: f64, poly: &[(f64, f64)]) -> bool {
    if poly.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (xi, yi) = poly[i];
        let (xj, yj) = poly[j];
        let intersect = ((yi > y) != (yj > y))
            && (x < (xj - xi) * (y - yi) / ((yj - yi) + 1e-18) + xi);
        if intersect {
            inside = !inside;
        }
        j = i;
    }
    inside
}

pub fn polygon_area(poly: &[(f64, f64)]) -> f64 {
    if poly.len() < 3 {
        return 0.0;
    }
    let mut area = 0.0_f64;
    for i in 0..poly.len() {
        let (x0, y0) = poly[i];
        let (x1, y1) = poly[(i + 1) % poly.len()];
        area += x0 * y1 - x1 * y0;
    }
    area.abs() * 0.5_f64
}

pub fn compute_hydraulic_zones(model: &NetworkModel, results: &SimulationResults) -> Vec<HydraulicZone> {
    let n_count = model.nodes.len();
    if n_count == 0 {
        return Vec::new();
    }
    let node_map: HashMap<&str, usize> = model
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id.as_str(), i))
        .collect();

    // Determine dominant flow direction per link across all simulation steps
    let mut out_adj: Vec<Vec<(usize, usize)>> = vec![Vec::new(); n_count];
    let mut link_dom_dir: Vec<(usize, usize)> = vec![(0, 0); model.links.len()];
    let mut valve_node_set: HashSet<usize> = HashSet::new();

    for (lidx, l) in model.links.iter().enumerate() {
        if !l.active {
            continue;
        }
        let (Some(&ia), Some(&ib)) = (node_map.get(l.from.as_str()), node_map.get(l.to.as_str())) else {
            continue;
        };
        if !model.nodes[ia].active || !model.nodes[ib].active {
            continue;
        }
        let mut sum_q = 0.0_f64;
        for st in &results.steps {
            if let Some(lr) = st.links.get(&l.id) {
                sum_q += lr.flow;
            }
        }
        let (src_n, dst_n) = if sum_q < -1e-6_f64 { (ib, ia) } else { (ia, ib) };
        link_dom_dir[lidx] = (src_n, dst_n);
        out_adj[src_n].push((dst_n, lidx));
        if l.kind == LinkKind::Valve {
            valve_node_set.insert(dst_n);
        }
    }

    let pad_world = model
        .bounds()
        .map(|(x0, y0, x1, y1)| ((x1 - x0).hypot(y1 - y0) * 0.022_f64).max(1e-5))
        .unwrap_or(15.0_f64);

    // Map node_id -> customer indices for O(1) customer counting
    let mut node_customers: HashMap<&str, Vec<usize>> = HashMap::new();
    for (ci, c) in model.customers.iter().enumerate() {
        if c.active {
            if let Some(nid) = c.connected_node_id.as_deref() {
                node_customers.entry(nid).or_default().push(ci);
            }
        }
    }

    let build_zone = |id: String,
                      kind: ZoneKind,
                      source_id: String,
                      name: String,
                      color: [u8; 3],
                      nodes_vec: Vec<usize>,
                      links_vec: Vec<usize>|
     -> HydraulicZone {
        let mut custs = Vec::new();
        let mut pts = Vec::with_capacity(nodes_vec.len() + links_vec.len() * 2);
        let mut min_elev = f64::INFINITY;
        let mut max_elev = f64::NEG_INFINITY;
        for &ni in &nodes_vec {
            let n = &model.nodes[ni];
            pts.push((n.x, n.y));
            min_elev = min_elev.min(n.actual_elevation());
            max_elev = max_elev.max(n.actual_elevation());
            if let Some(cs) = node_customers.get(n.id.as_str()) {
                custs.extend_from_slice(cs);
            }
        }
        custs.sort_unstable();
        custs.dedup();

        let mut total_pipe_length = 0.0_f64;
        let mut pipe_segment_count = 0usize;
        for &li in &links_vec {
            let l = &model.links[li];
            for &(vx, vy) in &l.vertices {
                pts.push((vx, vy));
            }
            if l.kind == LinkKind::Pipe {
                total_pipe_length += l.length.max(0.0);
                pipe_segment_count += 1;
            }
        }

        let mut min_p = f64::INFINITY;
        let mut max_p = f64::NEG_INFINITY;
        let mut min_q = f64::INFINITY;
        let mut max_q = f64::NEG_INFINITY;
        for st in &results.steps {
            for &ni in &nodes_vec {
                if let Some(nr) = st.nodes.get(&model.nodes[ni].id) {
                    if nr.pressure.is_finite() {
                        min_p = min_p.min(nr.pressure);
                        max_p = max_p.max(nr.pressure);
                    }
                }
            }
            for &li in &links_vec {
                if let Some(lr) = st.links.get(&model.links[li].id) {
                    let q = lr.flow.abs();
                    if q.is_finite() {
                        min_q = min_q.min(q);
                        max_q = max_q.max(q);
                    }
                }
            }
        }

        let (hull_world, centroid_world) = build_padded_zone_hull(&pts, pad_world);
        HydraulicZone {
            id,
            kind,
            source_id,
            name,
            color,
            visible: true,
            node_indices: nodes_vec,
            link_indices: links_vec,
            customer_indices: custs,
            hull_world,
            centroid_world,
            total_pipe_length,
            pipe_segment_count,
            min_elevation: if min_elev.is_finite() { min_elev } else { 0.0 },
            max_elevation: if max_elev.is_finite() { max_elev } else { 0.0 },
            min_pressure_all: if min_p.is_finite() { min_p } else { 0.0 },
            max_pressure_all: if max_p.is_finite() { max_p } else { 0.0 },
            min_flow_all: if min_q.is_finite() { min_q } else { 0.0 },
            max_flow_all: if max_q.is_finite() { max_q } else { 0.0 },
        }
    };

    let mut zones = Vec::new();

    // 1. Reservoir Zones
    let mut res_ci = 0usize;
    for (start_ni, n) in model.nodes.iter().enumerate() {
        if !n.active || n.kind != NodeKind::Reservoir {
            continue;
        }
        let mut vis = vec![false; n_count];
        let mut z_nodes = Vec::new();
        let mut z_links = HashSet::new();
        let mut q = std::collections::VecDeque::new();
        vis[start_ni] = true;
        z_nodes.push(start_ni);
        q.push_back(start_ni);
        while let Some(u) = q.pop_front() {
            for &(v, li) in &out_adj[u] {
                if model.nodes[v].kind == NodeKind::Reservoir && v != start_ni {
                    continue;
                }
                z_links.insert(li);
                if !vis[v] {
                    vis[v] = true;
                    z_nodes.push(v);
                    q.push_back(v);
                }
            }
        }
        let mut lv: Vec<usize> = z_links.into_iter().collect();
        lv.sort_unstable();
        let col = ZONE_PALETTE_RES[res_ci % ZONE_PALETTE_RES.len()];
        res_ci += 1;
        zones.push(build_zone(
            format!("RES_{}", n.id),
            ZoneKind::Reservoir,
            n.id.clone(),
            format!("Reservoir Zone · {}", n.id),
            col,
            z_nodes,
            lv,
        ));
    }

    // 2. Tank Zones
    let mut tank_ci = 0usize;
    for (start_ni, n) in model.nodes.iter().enumerate() {
        if !n.active || n.kind != NodeKind::Tank {
            continue;
        }
        let mut vis = vec![false; n_count];
        let mut z_nodes = Vec::new();
        let mut z_links = HashSet::new();
        let mut q = std::collections::VecDeque::new();
        vis[start_ni] = true;
        z_nodes.push(start_ni);
        q.push_back(start_ni);
        while let Some(u) = q.pop_front() {
            for &(v, li) in &out_adj[u] {
                if v != start_ni && matches!(model.nodes[v].kind, NodeKind::Reservoir | NodeKind::Tank) {
                    continue;
                }
                z_links.insert(li);
                if !vis[v] {
                    vis[v] = true;
                    z_nodes.push(v);
                    q.push_back(v);
                }
            }
        }
        let mut lv: Vec<usize> = z_links.into_iter().collect();
        lv.sort_unstable();
        let col = ZONE_PALETTE_TANK[tank_ci % ZONE_PALETTE_TANK.len()];
        tank_ci += 1;
        zones.push(build_zone(
            format!("TANK_{}", n.id),
            ZoneKind::Tank,
            n.id.clone(),
            format!("Tank Zone · {}", n.id),
            col,
            z_nodes,
            lv,
        ));
    }

    // 3. Valve Zones (downstream controlled DMA/PRV zone from each active Valve)
    let mut valve_ci = 0usize;
    for (lidx, l) in model.links.iter().enumerate() {
        if !l.active || l.kind != LinkKind::Valve {
            continue;
        }
        let (_src_n, start_ni) = link_dom_dir[lidx];
        if start_ni >= n_count {
            continue;
        }
        let mut vis = vec![false; n_count];
        let mut z_nodes = Vec::new();
        let mut z_links = HashSet::new();
        z_links.insert(lidx);
        let mut q = std::collections::VecDeque::new();
        vis[start_ni] = true;
        z_nodes.push(start_ni);
        q.push_back(start_ni);
        while let Some(u) = q.pop_front() {
            for &(v, li) in &out_adj[u] {
                // Allow cascaded / series Valves (e.g. stacked PRVs on steep hills) to overlap cleanly;
                // only stop at Reservoir / Tank boundaries!
                if matches!(model.nodes[v].kind, NodeKind::Reservoir | NodeKind::Tank) {
                    continue;
                }
                z_links.insert(li);
                if !vis[v] {
                    vis[v] = true;
                    z_nodes.push(v);
                    q.push_back(v);
                }
            }
        }
        let mut lv: Vec<usize> = z_links.into_iter().collect();
        lv.sort_unstable();
        let col = ZONE_PALETTE_VALVE[valve_ci % ZONE_PALETTE_VALVE.len()];
        valve_ci += 1;
        let vt = if l.valve_type.is_empty() { "Valve" } else { l.valve_type.as_str() };
        zones.push(build_zone(
            format!("VALVE_{}", l.id),
            ZoneKind::Valve,
            l.id.clone(),
            format!("Valve Zone · {} ({})", l.id, vt),
            col,
            z_nodes,
            lv,
        ));
    }

    zones
}

pub fn zone_step_metrics(
    zone: &HydraulicZone,
    model: &NetworkModel,
    results: Option<&SimulationResults>,
    current_step: usize,
) -> ZoneStepMetrics {
    let mut m = ZoneStepMetrics::default();
    let Some(st) = results.and_then(|r| r.step(current_step)) else {
        return m;
    };
    let mut p_min = f64::INFINITY;
    let mut p_max = f64::NEG_INFINITY;
    let mut p_sum = 0.0_f64;
    let mut p_cnt = 0usize;
    for &ni in &zone.node_indices {
        if let Some(n) = model.nodes.get(ni) {
            if let Some(nr) = st.nodes.get(&n.id) {
                if nr.pressure.is_finite() {
                    p_min = p_min.min(nr.pressure);
                    p_max = p_max.max(nr.pressure);
                    p_sum += nr.pressure;
                    p_cnt += 1;
                }
                if n.kind == NodeKind::Junction && nr.demand.is_finite() && nr.demand > 0.0 {
                    m.q_total_demand += nr.demand;
                }
            }
        }
    }
    if p_cnt > 0 {
        m.p_min = Some(p_min);
        m.p_avg = Some(p_sum / p_cnt as f64);
        m.p_max = Some(p_max);
    }
    let mut q_min = f64::INFINITY;
    let mut q_max = f64::NEG_INFINITY;
    for &li in &zone.link_indices {
        if let Some(l) = model.links.get(li) {
            if let Some(lr) = st.links.get(&l.id) {
                let q = lr.flow.abs();
                if q.is_finite() {
                    q_min = q_min.min(q);
                    q_max = q_max.max(q);
                }
            }
        }
    }
    if q_min.is_finite() {
        m.q_min_flow = Some(q_min);
        m.q_max_flow = Some(q_max);
    }
    m
}

// ---------------------------------------------------------------------------
// Geometry Helpers
// ---------------------------------------------------------------------------
pub fn point_to_segment_projection(
    px: f64,
    py: f64,
    ax: f64,
    ay: f64,
    bx: f64,
    by: f64,
) -> (f64, f64, f64, f64) {
    let dx = bx - ax;
    let dy = by - ay;
    let len_sq = dx * dx + dy * dy;
    let t = if len_sq < 1e-12 {
        0.0
    } else {
        ((px - ax) * dx + (py - ay) * dy) / len_sq
    }
    .clamp(0.0, 1.0);
    let sx = ax + t * dx;
    let sy = ay + t * dy;
    let dist = ((px - sx).powi(2) + (py - sy).powi(2)).sqrt();
    (dist, sx, sy, t)
}

fn point_to_segment_projection_crs(
    px: f64,
    py: f64,
    ax: f64,
    ay: f64,
    bx: f64,
    by: f64,
    geo: &crate::model::projection::GeoConfig,
) -> (f64, f64, f64, f64) {
    if matches!(geo.projection, crate::model::projection::MapProjection::Wgs84LonLat) {
        let cos_lat = ((ay + by) * 0.5_f64).to_radians().cos().abs().max(1e-4_f64);
        let dx = (bx - ax) * cos_lat;
        let dy = by - ay;
        let len_sq = dx * dx + dy * dy;
        let t = if len_sq < 1e-18 {
            0.0
        } else {
            (((px - ax) * cos_lat * dx + (py - ay) * dy) / len_sq).clamp(0.0, 1.0)
        };
        let sx = ax + t * (bx - ax);
        let sy = ay + t * (by - ay);
        let dist_m = geo.distance_meters(px, py, sx, sy);
        (dist_m, sx, sy, t)
    } else {
        point_to_segment_projection(px, py, ax, ay, bx, by)
    }
}

fn segment_proper_intersection_bounds(
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
    x3: f64,
    y3: f64,
    x4: f64,
    y4: f64,
    t_min: f64,
    t_max: f64,
    u_min: f64,
    u_max: f64,
) -> Option<(f64, f64)> {
    let denom = (x1 - x2) * (y3 - y4) - (y1 - y2) * (x3 - x4);
    if denom.abs() < 1e-12 {
        return None;
    }
    let t = ((x1 - x3) * (y3 - y4) - (y1 - y3) * (x3 - x4)) / denom;
    let u = -((x1 - x2) * (y1 - y3) - (y1 - y2) * (x1 - x3)) / denom;
    if t > t_min && t < t_max && u > u_min && u < u_max {
        Some((x1 + t * (x2 - x1), y1 + t * (y2 - y1)))
    } else {
        None
    }
}

fn link_midpoint_world(model: &NetworkModel, node_map: &HashMap<String, usize>, l: &Link) -> (f64, f64) {
    if let (Some(&a), Some(&b)) = (node_map.get(&l.from), node_map.get(&l.to)) {
        if !l.vertices.is_empty() {
            return l.vertices[l.vertices.len() / 2];
        }
        (
            (model.nodes[a].x + model.nodes[b].x) * 0.5,
            (model.nodes[a].y + model.nodes[b].y) * 0.5,
        )
    } else {
        (0.0, 0.0)
    }
}

fn link_geom_length(model: &NetworkModel, node_map: &HashMap<String, usize>, l: &Link) -> f64 {
    if let (Some(&a), Some(&b)) = (node_map.get(&l.from), node_map.get(&l.to)) {
        let mut pts = Vec::with_capacity(l.vertices.len() + 2);
        pts.push((model.nodes[a].x, model.nodes[a].y));
        pts.extend_from_slice(&l.vertices);
        pts.push((model.nodes[b].x, model.nodes[b].y));
        model.geo.polyline_length_in_units(&pts, model.options.units.is_si())
    } else {
        100.0
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::network::{Link, NetworkModel, Node};
    use crate::model::projection::MapProjection;

    #[test]
    fn test_near_miss_epsg4326_no_false_positive_far_pipe() {
        let mut m = NetworkModel::default();
        m.geo.projection = MapProjection::Wgs84LonLat;
        // Pipe P1 along lat=-7.0000 from lon=110.4000 to 110.4100 (~1.1 km)
        m.nodes.push(Node::new_reservoir("R1".into(), 110.4000, -7.0000));
        m.nodes.push(Node::new_junction("J1".into(), 110.4100, -7.0000));
        m.links.push(Link::new_pipe("P1".into(), "R1".into(), "J1".into(), 1100.0));

        // Node J_FAR is ~300 m North of P1 (~0.0027 deg) — MUST NOT trigger 0.5 m near-miss!
        m.nodes.push(Node::new_junction("J_FAR".into(), 110.4050, -6.9973));
        m.links.push(Link::new_pipe("P_FAR".into(), "R1".into(), "J_FAR".into(), 600.0));

        let issues = run_network_review(&m, None, 0.5);
        assert!(
            !issues.iter().any(|i| i.category == ReviewCategory::NearMiss),
            "Pipe 300 m away in EPSG:4326 must not trigger near-miss: {:?}",
            issues
        );

        // Node J_CLOSE is ~0.22 m North of P1 (~0.000002 deg) — MUST trigger 0.5 m near-miss!
        m.nodes.push(Node::new_junction("J_CLOSE".into(), 110.4050, -6.999998));
        let issues2 = run_network_review(&m, None, 0.5);
        assert!(
            issues2.iter().any(|i| i.category == ReviewCategory::NearMiss && i.node_id.as_deref() == Some("J_CLOSE")),
            "Node 0.22 m from pipe should trigger near-miss"
        );
    }

    #[test]
    fn test_crossing_skips_inactive_endpoints() {
        let mut m = NetworkModel::default();
        m.geo.projection = MapProjection::LocalXY;
        m.nodes.push(Node::new_reservoir("R1".into(), 0.0, 0.0));
        m.nodes.push(Node::new_junction("J1".into(), 100.0, 100.0));
        let mut j2 = Node::new_junction("J2".into(), 0.0, 100.0);
        j2.active = false; // Inactive endpoint!
        m.nodes.push(j2);
        m.nodes.push(Node::new_junction("J3".into(), 100.0, 0.0));
        m.links.push(Link::new_pipe("P1".into(), "R1".into(), "J1".into(), 141.0));
        m.links.push(Link::new_pipe("P2".into(), "J2".into(), "J3".into(), 141.0));

        let issues = run_network_review(&m, None, 0.5);
        assert!(!issues.iter().any(|i| i.category == ReviewCategory::Crossing));
    }

    #[test]
    fn test_polyline_crossing_detection_and_vertex_preserving_split() {
        let mut m = NetworkModel::default();
        m.geo.projection = MapProjection::LocalXY;
        // P1 bends upward via vertex (50, 100), so its straight chord (0,0)-(100,0) does NOT cross P2 (0,60)-(100,60),
        // but its actual polyline DOES cross P2!
        m.nodes.push(Node::new_reservoir("R1".into(), 0.0, 0.0));
        m.nodes.push(Node::new_junction("J1".into(), 100.0, 0.0));
        let mut p1 = Link::new_pipe("P1".into(), "R1".into(), "J1".into(), 223.6);
        p1.vertices = vec![(50.0, 100.0)];
        m.links.push(p1);

        m.nodes.push(Node::new_junction("J2".into(), 0.0, 60.0));
        m.nodes.push(Node::new_junction("J3".into(), 100.0, 60.0));
        m.links.push(Link::new_pipe("P2".into(), "J2".into(), "J3".into(), 100.0));

        let issues = run_network_review(&m, None, 0.5);
        assert!(
            issues.iter().any(|i| i.category == ReviewCategory::Crossing),
            "Polyline bend crossing must be detected"
        );

        // Add a customer snapped to P1 near the second half (80, 40) and split P1 at (25, 50)
        let mut cp = crate::model::network::CustomerPoint::new("CP1".into(), 80.0, 40.0, 10.0);
        cp.connected_link_id = Some("P1".into());
        m.customers.push(cp);

        m.nodes.push(Node::new_junction("JS".into(), 25.0, 50.0));
        let msg = apply_review_fix(
            &mut m,
            &ReviewFix::SplitPipeAtNode {
                node_id: "JS".into(),
                link_id: "P1".into(),
                snap_x: 25.0,
                snap_y: 50.0,
            },
        );
        assert!(msg.is_some());
        let seg1 = m.links.iter().find(|l| l.id == "P1").unwrap();
        let seg2 = m.links.iter().find(|l| l.from == "JS" && l.to == "J1").unwrap();
        assert!(seg1.vertices.is_empty(), "first half has no bend vertex before (25,50)");
        assert_eq!(seg2.vertices, vec![(50.0, 100.0)], "second half must preserve bend vertex");
        assert_eq!(
            m.customers[0].connected_link_id.as_deref(),
            Some(seg2.id.as_str()),
            "customer near second half must be re-assigned to seg2"
        );
    }

    #[test]
    fn test_allocate_customer_points_crs_aware_wgs84() {
        let mut m = NetworkModel::default();
        m.geo.projection = MapProjection::Wgs84LonLat;
        // Pipe along lat=-7.0000 from lon=110.4000 to 110.4020 (~220 m)
        m.nodes.push(Node::new_reservoir("R1".into(), 110.4000, -7.0000));
        m.nodes.push(Node::new_junction("J1".into(), 110.4020, -7.0000));
        let mut p1 = Link::new_pipe("P1".into(), "R1".into(), "J1".into(), 220.0);
        p1.diameter = 150.0;
        m.links.push(p1);

        // CP_NEAR is ~11 m North (~0.0001 deg) -> should match Rule 1 (35 m)
        m.customers.push(crate::model::network::CustomerPoint::new("CP_NEAR".into(), 110.4010, -6.9999, 5.0));
        // CP_FAR is ~500 m North (~0.0045 deg) -> MUST NOT match Rule 1 (35 m) or Rule 2 (100 m)
        m.customers.push(crate::model::network::CustomerPoint::new("CP_FAR".into(), 110.4010, -6.9955, 5.0));

        let count = allocate_customer_points(&mut m);
        assert_eq!(count, 1);
        assert_eq!(m.customers[0].connected_link_id.as_deref(), Some("P1"));
        assert!(m.customers[1].connected_link_id.is_none());
    }

    #[test]
    fn test_split_crossing_pipes_interpolates_relative_elevation() {
        let mut m = NetworkModel::default();
        let mut j1 = Node::new_junction("J1".into(), 0.0, 50.0);
        j1.elevation = 10.0;
        j1.relative_elevation = -2.0;
        let mut j2 = Node::new_junction("J2".into(), 100.0, 50.0);
        j2.elevation = 20.0;
        j2.relative_elevation = -2.0;
        let mut j3 = Node::new_junction("J3".into(), 50.0, 0.0);
        j3.elevation = 10.0;
        j3.relative_elevation = -4.0;
        let mut j4 = Node::new_junction("J4".into(), 50.0, 100.0);
        j4.elevation = 20.0;
        j4.relative_elevation = -4.0;
        m.nodes.extend([j1, j2, j3, j4]);
        m.links.push(Link::new_pipe("P1".into(), "J1".into(), "J2".into(), 100.0));
        m.links.push(Link::new_pipe("P2".into(), "J3".into(), "J4".into(), 100.0));

        let msg = apply_review_fix(
            &mut m,
            &ReviewFix::SplitCrossingPipes {
                link_a: "P1".into(),
                link_b: "P2".into(),
                ix: 50.0,
                iy: 50.0,
            },
        );
        assert!(msg.is_some());
        let created = m.nodes.last().expect("new crossing junction must exist");
        assert!((created.elevation - 15.0).abs() < 1e-6);
        assert!((created.relative_elevation - (-3.0)).abs() < 1e-6);
    }

    #[test]
    fn test_trace_upstream_stops_at_tank_and_traces_farthest_downstream() {
        let mut m = NetworkModel::default();
        m.nodes.push(Node::new_reservoir("R1".into(), 0.0, 0.0));
        m.nodes.push(Node::new_tank("T1".into(), 100.0, 0.0));
        m.nodes.push(Node::new_junction("J1".into(), 200.0, 0.0));
        m.nodes.push(Node::new_junction("J2".into(), 300.0, 0.0));
        m.nodes.push(Node::new_junction("J3".into(), 400.0, 0.0));
        m.links.push(Link::new_pipe("P1".into(), "R1".into(), "T1".into(), 100.0));
        m.links.push(Link::new_pipe("P2".into(), "T1".into(), "J1".into(), 100.0));
        m.links.push(Link::new_pipe("P3".into(), "J1".into(), "J2".into(), 100.0));
        m.links.push(Link::new_pipe("P4".into(), "J2".into(), "J3".into(), 100.0));

        // Trace from J1 (index 2): upstream should stop at T1 (index 1) and NOT cross into R1 (index 0);
        // downstream should reach J2 (index 3) and J3 (index 4).
        let tr = trace_network_from_node(&m, None, 0, 2).expect("trace must succeed");
        assert!(tr.upstream_nodes.contains(&1), "must include Tank T1");
        assert!(!tr.upstream_nodes.contains(&0), "must stop at Tank boundary and not cross into R1");
        assert_eq!(tr.source_ids, vec!["T1".to_string()]);
        assert!(tr.downstream_nodes.contains(&3) && tr.downstream_nodes.contains(&4));
    }

    #[test]
    fn test_compute_hydraulic_zones_creates_res_tank_valve_zones() {
        let mut m = crate::model::sample::demo_network();
        let tmp_inp = std::env::temp_dir().join("waterust_zone_test.inp");
        let inp_str = crate::io::inp::export_inp_str(&m, true);
        std::fs::write(&tmp_inp, inp_str).expect("write tmp inp");
        // Run official OWA-EPANET 2.3 solver on demo network
        let res = crate::engine::solver::run_inp_simulation(
            &tmp_inp.to_string_lossy(),
            m.options.quality_type,
        )
        .expect("demo network must simulate");
        let _ = std::fs::remove_file(&tmp_inp);
        let zones = compute_hydraulic_zones(&m, &res);
        assert!(zones.iter().any(|z| z.kind == ZoneKind::Reservoir), "demo must have Reservoir Zone");
        assert!(zones.iter().any(|z| z.kind == ZoneKind::Tank), "demo must have Tank Zone");
        for z in &zones {
            assert!(!z.node_indices.is_empty());
            assert!(z.hull_world.len() >= 3);
        }
        // Also test Valve Zone when a PRV is present
        if let Some(p) = m.links.iter_mut().find(|l| l.kind == LinkKind::Pipe) {
            p.kind = LinkKind::Valve;
            p.valve_type = "PRV".into();
            p.valve_setting = 20.0;
        }
        let zones2 = compute_hydraulic_zones(&m, &res);
        assert!(zones2.iter().any(|z| z.kind == ZoneKind::Valve), "network with PRV must produce Valve Zone");
    }
}
