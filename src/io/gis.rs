use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Cursor, Read};

use rusqlite::{types::ValueRef, Connection, OpenFlags};
use serde_json::{json, Value};

use crate::model::network::{
    sanitize_epanet_id, CustomAttrType, CustomAttributeDef, CustomerPoint, Link, NetworkModel,
    Node, SimulationResults,
};

#[derive(Clone, Debug)]
pub enum RawGeometry {
    Point(f64, f64, Option<f64>),
    LineString(Vec<(f64, f64)>),
}

#[derive(Clone, Debug)]
pub struct RawFeature {
    pub layer: String,
    pub name: String,
    pub geom: RawGeometry,
    pub props: BTreeMap<String, String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerRole {
    Pipe,
    Junction,
    Reservoir,
    Tank,
    Customer,
    Ignore,
}

impl LayerRole {
    pub fn all() -> &'static [LayerRole] {
        &[
            Self::Pipe,
            Self::Junction,
            Self::Reservoir,
            Self::Tank,
            Self::Customer,
            Self::Ignore,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Pipe => "Pipe (Pipa)",
            Self::Junction => "Junction",
            Self::Reservoir => "Reservoir",
            Self::Tank => "Tank",
            Self::Customer => "Customer Point",
            Self::Ignore => "Ignore (Abaikan)",
        }
    }
}

#[derive(Clone, Debug)]
pub struct LayerImportRule {
    pub layer_name: String,
    pub line_count: usize,
    pub point_count: usize,
    pub role: LayerRole,
    pub confidence_note: String,
    pub detected_diameter: f64,
    pub detected_roughness: f64,
    pub detected_material: String,
}

#[derive(Clone, Debug)]
pub struct GisPreview {
    pub path: String,
    pub format_label: String,
    pub feature_count: usize,
    pub line_count: usize,
    pub point_count: usize,
    pub property_keys: Vec<String>,
    pub features: Vec<RawFeature>,
    pub layer_rules: Vec<LayerImportRule>,
    pub csv_headers: Vec<String>,
    pub csv_rows: Vec<Vec<String>>,
}

#[derive(Clone, Debug)]
pub struct GisMapping {
    pub id_field: String,
    pub diameter_field: String,
    pub roughness_field: String,
    pub elevation_field: String,
    pub demand_field: String,
    pub x_field: String,
    pub y_field: String,
    pub custom_fields: Vec<String>,
    pub snap_tolerance: f64,
    pub default_diameter: f64,
    pub default_roughness: f64,
    pub import_as_customers: bool,
    pub use_auto_layer_rules: bool,
}

impl Default for GisMapping {
    fn default() -> Self {
        Self {
            id_field: String::new(),
            diameter_field: String::new(),
            roughness_field: String::new(),
            elevation_field: String::new(),
            demand_field: String::new(),
            x_field: String::new(),
            y_field: String::new(),
            custom_fields: Vec::new(),
            snap_tolerance: 0.5,
            default_diameter: 150.0,
            default_roughness: 130.0,
            import_as_customers: false,
            use_auto_layer_rules: true,
        }
    }
}

pub fn inspect_gis_file(path: &str) -> Result<GisPreview, String> {
    let lower = path.to_lowercase();
    if lower.ends_with(".csv") || lower.ends_with(".tsv") {
        return inspect_csv(path, lower.ends_with(".tsv"));
    }
    if lower.ends_with(".kml") {
        let text = fs::read_to_string(path).map_err(|e| format!("Gagal membaca KML: {e}"))?;
        let feats = parse_kml_str(&text)?;
        return Ok(build_preview(path, "KML", feats));
    }
    if lower.ends_with(".kmz") {
        let bytes = fs::read(path).map_err(|e| format!("Gagal membaca KMZ: {e}"))?;
        let text = extract_kml_from_kmz(&bytes)?;
        let feats = parse_kml_str(&text)?;
        return Ok(build_preview(path, "KMZ", feats));
    }
    if lower.ends_with(".gpkg") {
        let feats = parse_geopackage(path)?;
        return Ok(build_preview(path, "GeoPackage (GPKG)", feats));
    }
    if lower.ends_with(".dxf") {
        let text = fs::read_to_string(path).map_err(|e| format!("Gagal membaca DXF: {e}"))?;
        let feats = parse_dxf_str(&text)?;
        return Ok(build_preview(path, "AutoCAD DXF", feats));
    }

    let text = fs::read_to_string(path).map_err(|e| format!("Gagal membaca GeoJSON: {e}"))?;
    let feats = parse_geojson_str(&text)?;
    Ok(build_preview(path, "GeoJSON", feats))
}

fn build_preview(path: &str, format_label: &str, features: Vec<RawFeature>) -> GisPreview {
    let mut keys = BTreeSet::new();
    let mut line_count = 0usize;
    let mut point_count = 0usize;

    let mut layer_stats: BTreeMap<String, (usize, usize, Vec<String>)> = BTreeMap::new();
    for f in &features {
        let entry = layer_stats
            .entry(f.layer.clone())
            .or_insert_with(|| (0, 0, Vec::new()));
        match &f.geom {
            RawGeometry::LineString(_) => {
                line_count += 1;
                entry.0 += 1;
            }
            RawGeometry::Point(_, _, _) => {
                point_count += 1;
                entry.1 += 1;
            }
        }
        if !f.name.is_empty() && entry.2.len() < 12 {
            entry.2.push(f.name.clone());
        }
        for k in f.props.keys() {
            keys.insert(k.clone());
        }
    }

    let mut layer_rules = Vec::new();
    for (lname, (lc, pc, sample_names)) in layer_stats {
        layer_rules.push(auto_classify_layer(&lname, lc, pc, &sample_names));
    }

    if line_count > 0 && !layer_rules.iter().any(|r| r.role == LayerRole::Pipe) {
        if let Some(best) = layer_rules.iter_mut().max_by_key(|r| r.line_count) {
            if best.line_count > 0 {
                best.role = LayerRole::Pipe;
                best.confidence_note = "Auto (layer garis terbanyak)".into();
            }
        }
    }

    GisPreview {
        path: path.to_string(),
        format_label: format_label.to_string(),
        feature_count: features.len(),
        line_count,
        point_count,
        property_keys: keys.into_iter().collect(),
        features,
        layer_rules,
        csv_headers: Vec::new(),
        csv_rows: Vec::new(),
    }
}

fn auto_classify_layer(
    layer_name: &str,
    line_count: usize,
    point_count: usize,
    sample_names: &[String],
) -> LayerImportRule {
    let lower = layer_name.to_lowercase();
    let combined = format!("{} {}", lower, sample_names.join(" ").to_lowercase());

    let ignore_kw = [
        "jalan", "road", "street", "bangunan", "building", "rumah", "kontur", "contour",
        "teks", "text", "label", "dim", "batas", "boundary", "persil", "parcel",
        "arsir", "hatch", "sungai", "river", "drain", "etiket", "frame", "kop", "grid",
        "pohon", "tree", "annotation", "defpoints",
    ];
    let pipe_kw = [
        "pipa", "pipe", "distribusi", "distribution", "transmisi", "transmission",
        "main", "trunk", "lateral", "retikulasi", "jaringan", "air_bersih", "air bersih",
        "spam", "pdam", "water", "hdpe", "pvc", "dci", "gi", "steel", "acp", "dn",
        "tersier", "sekunder", "primer", "header", "conduit",
    ];
    let customer_kw = ["pelanggan", "customer", "sr", "sambungan", "meter", "billing", "house"];
    let reservoir_kw = ["reservoir", "ipa", "wtp", "intake", "sumber", "mata_air", "broncap"];
    let tank_kw = ["tank", "tangki", "menara", "tower", "ground_tank", "reservoar"];
    let node_kw = ["node", "junction", "simpul", "titik", "hydrant", "hidran", "valve", "katup"];

    let (det_mat, det_rough) = detect_material_and_roughness(&combined);
    let det_diam = detect_diameter_mm(&lower)
        .or_else(|| sample_names.iter().find_map(|s| detect_diameter_mm(&s.to_lowercase())))
        .unwrap_or(150.0);

    let (role, note) = if customer_kw.iter().any(|k| lower.contains(k)) && point_count >= line_count {
        (LayerRole::Customer, "Auto: Customer / SR".into())
    } else if reservoir_kw.iter().any(|k| lower.contains(k)) && point_count >= line_count {
        (LayerRole::Reservoir, "Auto: Sumber / IPA".into())
    } else if tank_kw.iter().any(|k| lower.contains(k)) && point_count >= line_count {
        (LayerRole::Tank, "Auto: Tank / Menara".into())
    } else if ignore_kw.iter().any(|k| lower.contains(k)) {
        (LayerRole::Ignore, "Auto-skip (non-pipa)".into())
    } else if pipe_kw.iter().any(|k| combined.contains(k)) && line_count > 0 {
        let mut msg = "Auto: Pipa".to_string();
        if det_diam != 150.0 || lower.contains("150") {
            msg.push_str(&format!(" DN{det_diam:.0}"));
        }
        if !det_mat.is_empty() {
            msg.push_str(&format!(" ({det_mat})"));
        }
        (LayerRole::Pipe, msg)
    } else if node_kw.iter().any(|k| lower.contains(k)) && point_count > 0 {
        (LayerRole::Junction, "Auto: Junction / Node".into())
    } else if line_count > 0 && line_count >= point_count {
        (LayerRole::Pipe, "Auto: Geometri Garis -> Pipa".into())
    } else if point_count > 0 {
        (LayerRole::Junction, "Auto: Geometri Titik -> Junction".into())
    } else {
        (LayerRole::Ignore, "Kosong".into())
    };

    LayerImportRule {
        layer_name: layer_name.to_string(),
        line_count,
        point_count,
        role,
        confidence_note: note,
        detected_diameter: det_diam,
        detected_roughness: det_rough,
        detected_material: det_mat,
    }
}

pub fn detect_diameter_mm(text: &str) -> Option<f64> {
    let lower = text.to_lowercase();
    let std_mm: &[f64] = &[
        20.0, 25.0, 32.0, 40.0, 50.0, 63.0, 75.0, 90.0, 100.0, 110.0, 125.0, 150.0, 160.0,
        200.0, 225.0, 250.0, 300.0, 315.0, 350.0, 400.0, 450.0, 500.0, 600.0, 700.0, 800.0,
        900.0, 1000.0, 1200.0,
    ];

    let chars: Vec<char> = lower.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            let num_str: String = chars[start..i].iter().collect();
            if let Ok(val) = num_str.parse::<f64>() {
                let prefix: String = chars[start.saturating_sub(3)..start].iter().collect();
                let suffix: String = chars[i..chars.len().min(i + 4)].iter().collect();
                if suffix.starts_with('"') || suffix.starts_with("in") || suffix.starts_with(" in") {
                    if (0.5..=48.0).contains(&val) {
                        return Some((val * 25.4).round());
                    }
                }
                let has_diam_cue = prefix.contains("dn")
                    || prefix.contains('d')
                    || prefix.contains('ø')
                    || prefix.contains('o')
                    || suffix.starts_with("mm")
                    || suffix.starts_with(" mm");
                if has_diam_cue && (15.0..=2000.0).contains(&val) {
                    return Some(val);
                }
                if std_mm.iter().any(|&s| (s - val).abs() < 0.01) {
                    return Some(val);
                }
            }
        } else {
            i += 1;
        }
    }
    None
}

fn detect_material_and_roughness(text: &str) -> (String, f64) {
    if text.contains("hdpe") || text.contains("pe100") || text.contains("pe80") {
        ("HDPE".into(), 140.0)
    } else if text.contains("pvc") || text.contains("upvc") {
        ("PVC".into(), 140.0)
    } else if text.contains("dci") || text.contains("ductile") {
        ("DCI".into(), 130.0)
    } else if text.contains("steel") || text.contains("baja") {
        ("Steel".into(), 120.0)
    } else if text.contains("gip") || text.contains("galvan") || text.contains(" gi") || text.contains("_gi") {
        ("GI".into(), 120.0)
    } else if text.contains("acp") || text.contains("asbes") {
        ("ACP".into(), 110.0)
    } else if text.contains("ci") || text.contains("cast") {
        ("CastIron".into(), 100.0)
    } else {
        (String::new(), 130.0)
    }
}

fn inspect_csv(path: &str, is_tsv: bool) -> Result<GisPreview, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("Gagal baca CSV: {e}"))?;
    let delim = if is_tsv { '\t' } else { ',' };
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let header_line = lines.next().ok_or_else(|| "File CSV kosong".to_string())?;
    let headers: Vec<String> = split_csv_line(header_line.trim_start_matches('\u{feff}'), delim);
    let mut rows = Vec::new();
    for l in lines {
        rows.push(split_csv_line(l, delim));
    }
    Ok(GisPreview {
        path: path.to_string(),
        format_label: if is_tsv { "TSV" } else { "CSV" }.into(),
        feature_count: rows.len(),
        line_count: 0,
        point_count: rows.len(),
        property_keys: headers.clone(),
        features: Vec::new(),
        layer_rules: Vec::new(),
        csv_headers: headers,
        csv_rows: rows,
    })
}

pub fn auto_guess_mapping(preview: &GisPreview) -> GisMapping {
    let mut m = GisMapping::default();
    let find_key = |candidates: &[&str]| -> String {
        for k in &preview.property_keys {
            let kl = k.to_lowercase();
            if candidates.iter().any(|c| kl == *c || kl.contains(c)) {
                return k.clone();
            }
        }
        String::new()
    };

    m.id_field = find_key(&["id", "name", "label", "kode", "pipe_id", "node_id"]);
    m.diameter_field = find_key(&["diameter", "diam", "dn", "size", "ukuran"]);
    m.roughness_field = find_key(&["roughness", "rough", "c_hw", "hazen"]);
    m.elevation_field = find_key(&["elevation", "elev", "z", "alt"]);
    m.demand_field = find_key(&["demand", "konsumsi", "pakai", "usage", "q_day", "billing"]);
    m.x_field = find_key(&["x", "lon", "lng", "easting"]);
    m.y_field = find_key(&["y", "lat", "northing"]);
    m.import_as_customers = preview.line_count == 0 && !m.demand_field.is_empty();
    m
}

fn parse_geojson_str(text: &str) -> Result<Vec<RawFeature>, String> {
    let val: Value = serde_json::from_str(text).map_err(|e| format!("Gagal parse GeoJSON: {e}"))?;
    let features = val
        .get("features")
        .and_then(|f| f.as_array())
        .ok_or_else(|| "GeoJSON tidak memiliki array 'features'".to_string())?;
    let default_layer = val
        .get("name")
        .and_then(|n| n.as_str())
        .unwrap_or("GeoJSON_Layer")
        .to_string();

    let mut out = Vec::new();
    for feat in features {
        let Some(geom) = feat.get("geometry") else { continue };
        let gtype = geom.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let mut props = BTreeMap::new();
        if let Some(obj) = feat.get("properties").and_then(|p| p.as_object()) {
            for (k, v) in obj {
                let s = match v {
                    Value::String(s) => s.clone(),
                    Value::Number(n) => n.to_string(),
                    Value::Bool(b) => b.to_string(),
                    _ => String::new(),
                };
                if !s.is_empty() {
                    props.insert(k.clone(), s);
                }
            }
        }
        let layer = props
            .get("layer")
            .or_else(|| props.get("Layer"))
            .or_else(|| props.get("LAYER"))
            .cloned()
            .unwrap_or_else(|| default_layer.clone());
        let name = props
            .get("name")
            .or_else(|| props.get("Name"))
            .or_else(|| props.get("id"))
            .cloned()
            .unwrap_or_default();

        match gtype {
            "Point" => {
                if let Some(a) = geom.get("coordinates").and_then(|c| c.as_array()) {
                    if a.len() >= 2 {
                        out.push(RawFeature {
                            layer,
                            name,
                            geom: RawGeometry::Point(
                                a[0].as_f64().unwrap_or(0.0),
                                a[1].as_f64().unwrap_or(0.0),
                                a.get(2).and_then(|v| v.as_f64()),
                            ),
                            props,
                        });
                    }
                }
            }
            "LineString" => {
                if let Some(coords) = geom.get("coordinates").and_then(|c| c.as_array()) {
                    let pts = parse_json_coord_array(coords);
                    if pts.len() >= 2 {
                        out.push(RawFeature {
                            layer,
                            name,
                            geom: RawGeometry::LineString(pts),
                            props,
                        });
                    }
                }
            }
            "MultiLineString" => {
                if let Some(lines) = geom.get("coordinates").and_then(|c| c.as_array()) {
                    for line in lines {
                        if let Some(coords) = line.as_array() {
                            let pts = parse_json_coord_array(coords);
                            if pts.len() >= 2 {
                                out.push(RawFeature {
                                    layer: layer.clone(),
                                    name: name.clone(),
                                    geom: RawGeometry::LineString(pts),
                                    props: props.clone(),
                                });
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

fn parse_json_coord_array(coords: &[Value]) -> Vec<(f64, f64)> {
    coords
        .iter()
        .filter_map(|c| {
            let a = c.as_array()?;
            if a.len() >= 2 {
                Some((a[0].as_f64()?, a[1].as_f64()?))
            } else {
                None
            }
        })
        .collect()
}

fn extract_kml_from_kmz(bytes: &[u8]) -> Result<String, String> {
    let cursor = Cursor::new(bytes);
    let mut archive = zip::ZipArchive::new(cursor).map_err(|e| format!("Gagal membuka arsip KMZ: {e}"))?;
    for i in 0..archive.len() {
        let file = archive.by_index(i).map_err(|e| e.to_string())?;
        if file.name().to_lowercase().ends_with(".kml") {
            const MAX_KMZ_KML_BYTES: u64 = 64 * 1024 * 1024;
            let mut text = String::new();
            file.take(MAX_KMZ_KML_BYTES + 1)
                .read_to_string(&mut text)
                .map_err(|e| format!("Gagal baca KML dalam KMZ: {e}"))?;
            if (text.len() as u64) > MAX_KMZ_KML_BYTES {
                return Err("File KML di dalam KMZ melebihi batas aman 64 MB.".into());
            }
            return Ok(text);
        }
    }
    Err("Tidak ditemukan file .kml di dalam arsip KMZ".into())
}

fn parse_kml_str(xml: &str) -> Result<Vec<RawFeature>, String> {
    let doc = roxmltree::Document::parse(xml).map_err(|e| format!("Gagal parse XML KML: {e}"))?;
    let mut out = Vec::new();
    walk_kml_node(doc.root(), "KML_Root", &mut out);
    Ok(out)
}

fn walk_kml_node(node: roxmltree::Node<'_, '_>, current_folder: &str, out: &mut Vec<RawFeature>) {
    let tag = node.tag_name().name();
    if tag.eq_ignore_ascii_case("Folder") || tag.eq_ignore_ascii_case("Document") {
        let fname = node
            .children()
            .find(|c| c.tag_name().name().eq_ignore_ascii_case("name"))
            .and_then(|c| c.text())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| current_folder.to_string());
        for ch in node.children() {
            walk_kml_node(ch, &fname, out);
        }
        return;
    }

    if tag.eq_ignore_ascii_case("Placemark") {
        let name = node
            .children()
            .find(|c| c.tag_name().name().eq_ignore_ascii_case("name"))
            .and_then(|c| c.text())
            .map(|s| s.trim().to_string())
            .unwrap_or_default();

        let mut props = BTreeMap::new();
        props.insert("layer".into(), current_folder.to_string());
        if !name.is_empty() {
            props.insert("name".into(), name.clone());
        }
        for desc in node.descendants() {
            let dt = desc.tag_name().name();
            if dt.eq_ignore_ascii_case("SimpleData") {
                if let (Some(k), Some(v)) = (desc.attribute("name"), desc.text()) {
                    props.insert(k.to_string(), v.trim().to_string());
                }
            } else if dt.eq_ignore_ascii_case("Data") {
                if let Some(k) = desc.attribute("name") {
                    if let Some(v) = desc
                        .children()
                        .find(|c| c.tag_name().name().eq_ignore_ascii_case("value"))
                        .and_then(|c| c.text())
                    {
                        props.insert(k.to_string(), v.trim().to_string());
                    }
                }
            }
        }

        for desc in node.descendants() {
            let dt = desc.tag_name().name();
            if dt.eq_ignore_ascii_case("LineString") {
                if let Some(txt) = desc
                    .descendants()
                    .find(|c| c.tag_name().name().eq_ignore_ascii_case("coordinates"))
                    .and_then(|c| c.text())
                {
                    let pts = parse_kml_coordinates(txt);
                    if pts.len() >= 2 {
                        out.push(RawFeature {
                            layer: current_folder.to_string(),
                            name: name.clone(),
                            geom: RawGeometry::LineString(pts.into_iter().map(|(x, y, _)| (x, y)).collect()),
                            props: props.clone(),
                        });
                    }
                }
            } else if dt.eq_ignore_ascii_case("Point") {
                if let Some(txt) = desc
                    .descendants()
                    .find(|c| c.tag_name().name().eq_ignore_ascii_case("coordinates"))
                    .and_then(|c| c.text())
                {
                    let pts = parse_kml_coordinates(txt);
                    if let Some((x, y, z)) = pts.first().copied() {
                        out.push(RawFeature {
                            layer: current_folder.to_string(),
                            name: name.clone(),
                            geom: RawGeometry::Point(x, y, z),
                            props: props.clone(),
                        });
                    }
                }
            }
        }
        return;
    }

    for ch in node.children() {
        walk_kml_node(ch, current_folder, out);
    }
}

fn parse_kml_coordinates(text: &str) -> Vec<(f64, f64, Option<f64>)> {
    let mut pts = Vec::new();
    for tok in text.split_whitespace() {
        let parts: Vec<&str> = tok.split(',').collect();
        if parts.len() >= 2 {
            if let (Ok(lon), Ok(lat)) = (parts[0].parse::<f64>(), parts[1].parse::<f64>()) {
                let z = parts.get(2).and_then(|s| s.parse::<f64>().ok());
                pts.push((lon, lat, z));
            }
        }
    }
    pts
}

fn parse_dxf_str(text: &str) -> Result<Vec<RawFeature>, String> {
    let raw_lines: Vec<&str> = text.lines().collect();
    let mut pairs: Vec<(i32, &str)> = Vec::with_capacity(raw_lines.len() / 2);
    let mut idx = 0usize;
    while idx + 1 < raw_lines.len() {
        if let Ok(code) = raw_lines[idx].trim().parse::<i32>() {
            pairs.push((code, raw_lines[idx + 1].trim()));
            idx += 2;
        } else {
            idx += 1;
        }
    }

    let mut i = 0usize;
    let mut in_entities = false;
    while i < pairs.len() {
        if pairs[i].0 == 0 && pairs[i].1.eq_ignore_ascii_case("SECTION") {
            if i + 1 < pairs.len() && pairs[i + 1].0 == 2 && pairs[i + 1].1.eq_ignore_ascii_case("ENTITIES") {
                in_entities = true;
                i += 2;
                break;
            }
        }
        i += 1;
    }
    if !in_entities {
        i = 0;
    }

    let mut out = Vec::new();
    while i < pairs.len() {
        if pairs[i].0 == 0 && pairs[i].1.eq_ignore_ascii_case("ENDSEC") {
            break;
        }
        if pairs[i].0 != 0 {
            i += 1;
            continue;
        }

        let etype = pairs[i].1.to_uppercase();
        i += 1;
        let start = i;
        while i < pairs.len() && pairs[i].0 != 0 {
            i += 1;
        }
        let body = &pairs[start..i];

        let mut layer = "0".to_string();
        let mut block_name = String::new();
        for &(c, v) in body {
            if c == 8 {
                layer = v.to_string();
            } else if c == 2 {
                block_name = v.to_string();
            }
        }

        let mut base_props = BTreeMap::new();
        base_props.insert("layer".into(), layer.clone());
        base_props.insert("dxf_entity".into(), etype.clone());

        match etype.as_str() {
            "LINE" => {
                let (mut x1, mut y1, mut x2, mut y2) = (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
                for &(c, v) in body {
                    match c {
                        10 => x1 = v.parse::<f64>().unwrap_or(0.0_f64),
                        20 => y1 = v.parse::<f64>().unwrap_or(0.0_f64),
                        11 => x2 = v.parse::<f64>().unwrap_or(0.0_f64),
                        21 => y2 = v.parse::<f64>().unwrap_or(0.0_f64),
                        _ => {}
                    }
                }
                if ((x2 - x1).powi(2) + (y2 - y1).powi(2)).sqrt() > 1e-6_f64 {
                    out.push(RawFeature {
                        layer,
                        name: String::new(),
                        geom: RawGeometry::LineString(vec![(x1, y1), (x2, y2)]),
                        props: base_props,
                    });
                }
            }
            "LWPOLYLINE" => {
                let mut pts: Vec<(f64, f64)> = Vec::new();
                let mut cur_x: Option<f64> = None;
                let mut closed = false;
                for &(c, v) in body {
                    match c {
                        70 => closed = (v.parse::<i32>().unwrap_or(0) & 1) != 0,
                        10 => {
                            if let Ok(x) = v.parse::<f64>() {
                                cur_x = Some(x);
                            }
                        }
                        20 => {
                            if let (Some(x), Ok(y)) = (cur_x.take(), v.parse::<f64>()) {
                                pts.push((x, y));
                            }
                        }
                        _ => {}
                    }
                }
                if closed && pts.len() >= 3 {
                    pts.push(pts[0]);
                }
                if pts.len() >= 2 {
                    out.push(RawFeature {
                        layer,
                        name: String::new(),
                        geom: RawGeometry::LineString(pts),
                        props: base_props,
                    });
                }
            }
            "POLYLINE" => {
                let mut pts: Vec<(f64, f64)> = Vec::new();
                while i < pairs.len() {
                    if pairs[i].0 == 0 && pairs[i].1.eq_ignore_ascii_case("SEQEND") {
                        i += 1;
                        while i < pairs.len() && pairs[i].0 != 0 {
                            i += 1;
                        }
                        break;
                    }
                    if pairs[i].0 == 0 && pairs[i].1.eq_ignore_ascii_case("VERTEX") {
                        i += 1;
                        let (mut vx, mut vy) = (0.0_f64, 0.0_f64);
                        let mut has_xy = false;
                        while i < pairs.len() && pairs[i].0 != 0 {
                            match pairs[i].0 {
                                10 => {
                                    vx = pairs[i].1.parse::<f64>().unwrap_or(0.0_f64);
                                    has_xy = true;
                                }
                                20 => vy = pairs[i].1.parse::<f64>().unwrap_or(0.0_f64),
                                _ => {}
                            }
                            i += 1;
                        }
                        if has_xy {
                            pts.push((vx, vy));
                        }
                    } else {
                        break;
                    }
                }
                if pts.len() >= 2 {
                    out.push(RawFeature {
                        layer,
                        name: String::new(),
                        geom: RawGeometry::LineString(pts),
                        props: base_props,
                    });
                }
            }
            "POINT" | "CIRCLE" | "INSERT" => {
                let (mut x, mut y, mut z): (f64, f64, Option<f64>) = (0.0_f64, 0.0_f64, None);
                for &(c, v) in body {
                    match c {
                        10 => x = v.parse::<f64>().unwrap_or(0.0_f64),
                        20 => y = v.parse::<f64>().unwrap_or(0.0_f64),
                        30 => z = v.parse::<f64>().ok(),
                        _ => {}
                    }
                }
                if !block_name.is_empty() {
                    base_props.insert("block".into(), block_name.clone());
                }
                out.push(RawFeature {
                    layer,
                    name: block_name,
                    geom: RawGeometry::Point(x, y, z),
                    props: base_props,
                });
            }
            _ => {}
        }
    }

    if out.is_empty() {
        return Err("Tidak ditemukan entitas LINE/LWPOLYLINE/POLYLINE/POINT pada file DXF (pastikan ASCII DXF, bukan Binary DXF).".into());
    }
    Ok(out)
}

fn parse_geopackage(path: &str) -> Result<Vec<RawFeature>, String> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| format!("Gagal membuka GeoPackage (.gpkg): {e}"))?;

    let mut tables: Vec<(String, String)> = Vec::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT c.table_name, g.column_name
                 FROM gpkg_contents c
                 JOIN gpkg_geometry_columns g ON c.table_name = g.table_name
                 WHERE c.data_type = 'features'",
            )
            .map_err(|e| format!("Tabel metadata gpkg_contents tidak ditemukan: {e}"))?;
        let mut rows = stmt.query([]).map_err(|e| e.to_string())?;
        while let Some(row) = rows.next().map_err(|e| e.to_string())? {
            let tname: String = row.get(0).map_err(|e| e.to_string())?;
            let gcol: String = row.get(1).map_err(|e| e.to_string())?;
            tables.push((tname, gcol));
        }
    }

    let mut out = Vec::new();
    for (tname, gcol) in tables {
        let safe_table = tname.replace('"', "\"\"");
        let mut col_names: Vec<String> = Vec::new();
        {
            let mut ps = conn
                .prepare(&format!("PRAGMA table_info(\"{safe_table}\")"))
                .map_err(|e| e.to_string())?;
            let mut prows = ps.query([]).map_err(|e| e.to_string())?;
            while let Some(r) = prows.next().map_err(|e| e.to_string())? {
                col_names.push(r.get::<_, String>(1).map_err(|e| e.to_string())?);
            }
        }
        let Some(geom_idx) = col_names.iter().position(|c| c.eq_ignore_ascii_case(&gcol)) else {
            continue;
        };

        let mut stmt = conn
            .prepare(&format!("SELECT * FROM \"{safe_table}\""))
            .map_err(|e| e.to_string())?;
        let mut rows = stmt.query([]).map_err(|e| e.to_string())?;
        while let Some(row) = rows.next().map_err(|e| e.to_string())? {
            let geom_blob = match row.get_ref(geom_idx) {
                Ok(ValueRef::Blob(b)) => b,
                _ => continue,
            };
            let geoms = decode_gpkg_binary_geometry(geom_blob);
            if geoms.is_empty() {
                continue;
            }
            let mut props = BTreeMap::new();
            props.insert("layer".into(), tname.clone());
            for (ci, cname) in col_names.iter().enumerate() {
                if ci == geom_idx {
                    continue;
                }
                let val_str = match row.get_ref(ci) {
                    Ok(ValueRef::Integer(v)) => v.to_string(),
                    Ok(ValueRef::Real(v)) => format!("{v}"),
                    Ok(ValueRef::Text(b)) => String::from_utf8_lossy(b).into_owned(),
                    _ => String::new(),
                };
                if !val_str.is_empty() {
                    props.insert(cname.clone(), val_str);
                }
            }
            let name = props
                .get("name")
                .or_else(|| props.get("id"))
                .or_else(|| props.get("label"))
                .cloned()
                .unwrap_or_default();

            for g in geoms {
                out.push(RawFeature {
                    layer: tname.clone(),
                    name: name.clone(),
                    geom: g,
                    props: props.clone(),
                });
            }
        }
    }

    if out.is_empty() {
        return Err("GeoPackage tidak memiliki fitur Point/LineString yang terbaca.".into());
    }
    Ok(out)
}

fn decode_gpkg_binary_geometry(blob: &[u8]) -> Vec<RawGeometry> {
    if blob.len() < 8 || &blob[0..2] != b"GP" {
        return Vec::new();
    }
    let flags = blob[3];
    if ((flags >> 4) & 1) != 0 {
        return Vec::new();
    }
    let env_bytes = match (flags >> 1) & 0x07 {
        0 => 0usize,
        1 => 32usize,
        2 | 3 => 48usize,
        4 => 64usize,
        _ => return Vec::new(),
    };
    let wkb_start = 8 + env_bytes;
    if wkb_start >= blob.len() {
        return Vec::new();
    }
    let mut off = wkb_start;
    let mut out = Vec::new();
    parse_wkb(blob, &mut off, &mut out);
    out
}

fn parse_wkb(buf: &[u8], off: &mut usize, out: &mut Vec<RawGeometry>) {
    if *off + 5 > buf.len() {
        return;
    }
    let le = buf[*off] == 1;
    *off += 1;
    let raw_type = read_u32_buf(buf, off, le).unwrap_or(0);

    let has_ewkb_z = (raw_type & 0x8000_0000) != 0;
    let has_ewkb_m = (raw_type & 0x4000_0000) != 0;
    if (raw_type & 0x2000_0000) != 0 {
        let _ = read_u32_buf(buf, off, le);
    }

    let masked = raw_type & 0x0FFF_FFFF;
    let iso_dim = masked / 1000;
    let gtype = masked % 1000;
    let has_z = has_ewkb_z || iso_dim == 1 || iso_dim == 3;
    let has_m = has_ewkb_m || iso_dim == 2 || iso_dim == 3;

    match gtype {
        1 => {
            let (Some(x), Some(y)) = (read_f64_buf(buf, off, le), read_f64_buf(buf, off, le)) else { return };
            let z = if has_z { read_f64_buf(buf, off, le) } else { None };
            if has_m {
                let _ = read_f64_buf(buf, off, le);
            }
            out.push(RawGeometry::Point(x, y, z));
        }
        2 => {
            let n = read_u32_buf(buf, off, le).unwrap_or(0) as usize;
            let mut pts = Vec::with_capacity(n.min(100_000));
            for _ in 0..n {
                let (Some(x), Some(y)) = (read_f64_buf(buf, off, le), read_f64_buf(buf, off, le)) else { break };
                if has_z {
                    let _ = read_f64_buf(buf, off, le);
                }
                if has_m {
                    let _ = read_f64_buf(buf, off, le);
                }
                pts.push((x, y));
            }
            if pts.len() >= 2 {
                out.push(RawGeometry::LineString(pts));
            }
        }
        4 | 5 | 7 => {
            let n = read_u32_buf(buf, off, le).unwrap_or(0) as usize;
            for _ in 0..n.min(50_000) {
                parse_wkb(buf, off, out);
            }
        }
        _ => {}
    }
}

fn read_u32_buf(buf: &[u8], off: &mut usize, le: bool) -> Option<u32> {
    let s = buf.get(*off..*off + 4)?;
    *off += 4;
    let arr: [u8; 4] = s.try_into().ok()?;
    Some(if le { u32::from_le_bytes(arr) } else { u32::from_be_bytes(arr) })
}

fn read_f64_buf(buf: &[u8], off: &mut usize, le: bool) -> Option<f64> {
    let s = buf.get(*off..*off + 8)?;
    *off += 8;
    let arr: [u8; 8] = s.try_into().ok()?;
    Some(if le { f64::from_le_bytes(arr) } else { f64::from_be_bytes(arr) })
}

pub fn execute_gis_import(
    model: &mut NetworkModel,
    preview: &GisPreview,
    mapping: &GisMapping,
    replace_existing: bool,
) -> Result<String, String> {
    for cf in &mapping.custom_fields {
        if !model.custom_attr_defs.iter().any(|d| d.name == *cf) {
            model.custom_attr_defs.push(CustomAttributeDef {
                name: cf.clone(),
                attr_type: CustomAttrType::Text,
                default_value: String::new(),
            });
        }
    }

    if preview.features.is_empty() && !preview.csv_rows.is_empty() {
        return import_csv_rows(model, preview, mapping, replace_existing);
    }

    if replace_existing && !mapping.import_as_customers {
        model.nodes.clear();
        model.links.clear();
    }

    let rule_map: BTreeMap<&str, &LayerImportRule> = preview
        .layer_rules
        .iter()
        .map(|r| (r.layer_name.as_str(), r))
        .collect();

    // Detect whether imported feature coordinates are in WGS84 lon/lat degrees so `snap_tolerance` (in meters)
    // is converted accurately to world units instead of treating 0.5 m as 0.5 degrees (~55 km)!
    let is_wgs84 = detect_preview_is_wgs84(preview);
    let tol_meters = mapping.snap_tolerance.max(1e-4);
    let tol = if is_wgs84 {
        (tol_meters / 111_139.0_f64).max(1e-9_f64)
    } else {
        tol_meters
    };
    let start_link_idx = model.links.len();
    let mut added_nodes = 0usize;
    let mut added_links = 0usize;
    let mut added_customers = 0usize;
    let mut used_node_ids: std::collections::HashSet<String> = model.nodes.iter().map(|n| n.id.clone()).collect();
    let mut used_link_ids: std::collections::HashSet<String> = model.links.iter().map(|l| l.id.clone()).collect();
    let mut used_cust_ids: std::collections::HashSet<String> = model.customers.iter().map(|c| c.id.clone()).collect();

    for feat in &preview.features {
        let rule = rule_map.get(feat.layer.as_str()).copied();
        let role = if mapping.import_as_customers {
            LayerRole::Customer
        } else if mapping.use_auto_layer_rules {
            rule.map(|r| r.role).unwrap_or(LayerRole::Pipe)
        } else {
            match feat.geom {
                RawGeometry::LineString(_) => LayerRole::Pipe,
                RawGeometry::Point(_, _, _) => LayerRole::Junction,
            }
        };

        if role == LayerRole::Ignore {
            continue;
        }

        let get_str = |key: &str| -> Option<String> {
            if key.is_empty() { None } else { feat.props.get(key).cloned().filter(|s| !s.is_empty()) }
        };
        let get_f64 = |key: &str| -> Option<f64> {
            get_str(key).and_then(|s| s.trim().replace(',', ".").parse::<f64>().ok())
        };

        let mut custom = BTreeMap::new();
        for cf in &mapping.custom_fields {
            if let Some(v) = feat.props.get(cf) {
                custom.insert(cf.clone(), v.clone());
            }
        }
        if let Some(r) = rule {
            if !r.detected_material.is_empty() && !custom.contains_key("material") {
                custom.insert("material".into(), r.detected_material.clone());
            }
        }

        match (&feat.geom, role) {
            (RawGeometry::Point(x, y, _), LayerRole::Customer) => {
                let raw_id = get_str(&mapping.id_field)
                    .or_else(|| if feat.name.is_empty() { None } else { Some(feat.name.clone()) })
                    .unwrap_or_else(|| model.next_customer_id());
                let id = sanitize_epanet_id(&raw_id, "C", &mut used_cust_ids);
                let dem = get_f64(&mapping.demand_field).unwrap_or(15_000.0);
                let mut cp = CustomerPoint::new(id, *x, *y, dem);
                cp.custom_attrs = custom;
                model.customers.push(cp);
                added_customers += 1;
            }
            (RawGeometry::Point(x, y, z), LayerRole::Junction | LayerRole::Reservoir | LayerRole::Tank) => {
                let prefix = match role {
                    LayerRole::Reservoir => "R",
                    LayerRole::Tank => "T",
                    _ => "J",
                };
                let raw_id = get_str(&mapping.id_field)
                    .or_else(|| if feat.name.is_empty() { None } else { Some(feat.name.clone()) })
                    .unwrap_or_else(|| model.next_node_id(prefix));
                let id = sanitize_epanet_id(&raw_id, prefix, &mut used_node_ids);
                let mut node = match role {
                    LayerRole::Reservoir => Node::new_reservoir(id, *x, *y),
                    LayerRole::Tank => Node::new_tank(id, *x, *y),
                    _ => Node::new_junction(id, *x, *y),
                };
                if let Some(e) = get_f64(&mapping.elevation_field).or(*z) {
                    node.elevation = e;
                }
                if let Some(d) = get_f64(&mapping.demand_field) {
                    node.base_demand = d;
                }
                node.custom_attrs = custom;
                model.nodes.push(node);
                added_nodes += 1;
            }
            (RawGeometry::LineString(pts), LayerRole::Pipe) => {
                if pts.len() < 2 {
                    continue;
                }
                let first = pts[0];
                let Some(&last) = pts.last() else { continue };
                let elev_hint = get_f64(&mapping.elevation_field);

                let from_id = snap_or_create_node(model, first.0, first.1, tol, elev_hint, &mut added_nodes, &mut used_node_ids);
                let to_id = snap_or_create_node(model, last.0, last.1, tol, elev_hint, &mut added_nodes, &mut used_node_ids);
                if from_id == to_id {
                    continue;
                }

                let mut length = 0.0;
                if is_wgs84 {
                    for w in pts.windows(2) {
                        let mid_lat = ((w[0].1 + w[1].1) * 0.5_f64).to_radians();
                        let dx_m = (w[1].0 - w[0].0) * 111_320.0_f64 * mid_lat.cos();
                        let dy_m = (w[1].1 - w[0].1) * 110_574.0_f64;
                        length += (dx_m * dx_m + dy_m * dy_m).sqrt();
                    }
                } else {
                    for w in pts.windows(2) {
                        length += ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt();
                    }
                }

                let raw_lid = get_str(&mapping.id_field).unwrap_or_else(|| model.next_link_id("P"));
                let lid = sanitize_epanet_id(&raw_lid, "P", &mut used_link_ids);

                let diam = get_f64(&mapping.diameter_field)
                    .or_else(|| detect_diameter_mm(&feat.name))
                    .or_else(|| rule.map(|r| r.detected_diameter))
                    .unwrap_or(mapping.default_diameter);
                let rough = get_f64(&mapping.roughness_field)
                    .or_else(|| rule.map(|r| r.detected_roughness))
                    .unwrap_or(mapping.default_roughness);

                let mut link = Link::new_pipe(lid, from_id, to_id, length.max(1.0));
                link.diameter = diam.max(10.0);
                link.roughness = rough.max(0.001);
                if pts.len() > 2 {
                    link.vertices = pts[1..pts.len() - 1].to_vec();
                }
                link.custom_attrs = custom;
                model.links.push(link);
                added_links += 1;
            }
            _ => {}
        }
    }

    let split_extra = split_pipes_at_intermediate_nodes(model, start_link_idx, tol, &mut used_link_ids);
    added_links += split_extra;

    if let Some((x0, y0, x1, y1)) = model.bounds() {
        model.geo.auto_detect_from_bounds(x0, y0, x1, y1);
    }

    let split_note = if split_extra > 0 {
        format!(" (+{split_extra} segmen split di node)")
    } else {
        String::new()
    };
    Ok(format!(
        "Impor {} selesai: +{added_nodes} node, +{added_links} pipa{split_note}, +{added_customers} customer.",
        preview.format_label
    ))
}

/// Split newly imported continuous pipes wherever they pass through (within `tol`) any intermediate node.
fn split_pipes_at_intermediate_nodes(
    model: &mut NetworkModel,
    start_link_idx: usize,
    tol: f64,
    used_link_ids: &mut std::collections::HashSet<String>,
) -> usize {
    if start_link_idx >= model.links.len() || model.nodes.len() < 3 {
        return 0;
    }
    let node_coords: Vec<(String, f64, f64)> = model
        .nodes
        .iter()
        .filter(|n| n.active && n.x.is_finite() && n.y.is_finite())
        .map(|n| (n.id.clone(), n.x, n.y))
        .collect();
    let node_pos: std::collections::HashMap<&str, (f64, f64)> = node_coords
        .iter()
        .map(|(id, x, y)| (id.as_str(), (*x, *y)))
        .collect();

    let mut extra_links_created = 0usize;
    let mut rebuilt_tail: Vec<Link> = Vec::with_capacity(model.links.len() - start_link_idx);

    for link in model.links.drain(start_link_idx..) {
        if link.kind != crate::model::network::LinkKind::Pipe {
            rebuilt_tail.push(link);
            continue;
        }
        let (Some(&p_from), Some(&p_to)) = (node_pos.get(link.from.as_str()), node_pos.get(link.to.as_str())) else {
            rebuilt_tail.push(link);
            continue;
        };

        let mut poly: Vec<(f64, f64)> = Vec::with_capacity(link.vertices.len() + 2);
        poly.push(p_from);
        poly.extend_from_slice(&link.vertices);
        poly.push(p_to);

        // Cumulative distance at each vertex of `poly`
        let mut cum_s: Vec<f64> = Vec::with_capacity(poly.len());
        cum_s.push(0.0);
        let (mut min_x, mut max_x) = (p_from.0, p_from.0);
        let (mut min_y, mut max_y) = (p_from.1, p_from.1);
        for i in 1..poly.len() {
            let (ax, ay) = poly[i - 1];
            let (bx, by) = poly[i];
            min_x = min_x.min(bx);
            max_x = max_x.max(bx);
            min_y = min_y.min(by);
            max_y = max_y.max(by);
            let seg_l = ((bx - ax).powi(2) + (by - ay).powi(2)).sqrt();
            cum_s.push(cum_s[i - 1] + seg_l);
        }
        let total_geo = *cum_s.last().unwrap_or(&0.0);
        if total_geo <= tol * 2.0 {
            rebuilt_tail.push(link);
            continue;
        }

        // Find all interior nodes lying within `tol` of the pipe polyline
        let mut hits: Vec<(f64, String)> = Vec::new();
        for (nid, nx, ny) in &node_coords {
            if nid == &link.from || nid == &link.to {
                continue;
            }
            if *nx < min_x - tol || *nx > max_x + tol || *ny < min_y - tol || *ny > max_y + tol {
                continue;
            }
            let mut best_d2 = tol * tol;
            let mut best_s: Option<f64> = None;
            for i in 0..(poly.len() - 1) {
                let (ax, ay) = poly[i];
                let (bx, by) = poly[i + 1];
                let dx = bx - ax;
                let dy = by - ay;
                let len2 = dx * dx + dy * dy;
                let t = if len2 > 1e-18 {
                    (((nx - ax) * dx + (ny - ay) * dy) / len2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let px = ax + dx * t;
                let py = ay + dy * t;
                let d2 = (nx - px).powi(2) + (ny - py).powi(2);
                if d2 <= best_d2 {
                    best_d2 = d2;
                    best_s = Some(cum_s[i] + t * len2.sqrt());
                }
            }
            if let Some(s) = best_s {
                if s > tol && s < total_geo - tol {
                    hits.push((s, nid.clone()));
                }
            }
        }

        if hits.is_empty() {
            rebuilt_tail.push(link);
            continue;
        }

        hits.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Deduplicate nodes that project to nearly the exact same station along the pipe
        let mut dedup: Vec<(f64, String)> = Vec::with_capacity(hits.len());
        for (s, nid) in hits {
            if dedup.last().map(|(ps, _)| (s - ps).abs() > tol * 0.5).unwrap_or(true) {
                dedup.push((s, nid));
            }
        }
        if dedup.is_empty() {
            rebuilt_tail.push(link);
            continue;
        }

        let base_id = link.id.clone();
        let mut chain: Vec<(f64, String)> = Vec::with_capacity(dedup.len() + 2);
        chain.push((0.0, link.from.clone()));
        chain.extend(dedup);
        chain.push((total_geo, link.to.clone()));

        let n_segs = chain.len() - 1;
        extra_links_created += n_segs - 1;

        for seg_idx in 0..n_segs {
            let (s0, ref id0) = chain[seg_idx];
            let (s1, ref id1) = chain[seg_idx + 1];
            let frac = ((s1 - s0) / total_geo).clamp(1e-6, 1.0);
            let seg_len = (link.length * frac).max(0.5);
            let seg_id = if seg_idx == 0 {
                base_id.clone()
            } else {
                sanitize_epanet_id(&format!("{base_id}_{}", seg_idx + 1), "P", used_link_ids)
            };
            // Keep original interior vertices strictly inside (s0, s1)
            let mut seg_verts: Vec<(f64, f64)> = Vec::new();
            for vi in 1..(poly.len() - 1) {
                let sv = cum_s[vi];
                if sv > s0 + 1e-6 && sv < s1 - 1e-6 {
                    seg_verts.push(poly[vi]);
                }
            }
            let mut sub = link.clone();
            sub.id = seg_id;
            sub.from = id0.clone();
            sub.to = id1.clone();
            sub.length = seg_len;
            sub.vertices = seg_verts;
            rebuilt_tail.push(sub);
        }
    }

    model.links.extend(rebuilt_tail);
    extra_links_created
}

fn detect_preview_is_wgs84(preview: &GisPreview) -> bool {
    if preview.format_label.eq_ignore_ascii_case("KML") || preview.format_label.eq_ignore_ascii_case("KMZ") {
        return true;
    }
    let (mut min_x, mut max_x) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut min_y, mut max_y) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut count = 0usize;
    for f in &preview.features {
        match &f.geom {
            RawGeometry::Point(x, y, _) => {
                if x.is_finite() && y.is_finite() {
                    min_x = min_x.min(*x);
                    max_x = max_x.max(*x);
                    min_y = min_y.min(*y);
                    max_y = max_y.max(*y);
                    count += 1;
                }
            }
            RawGeometry::LineString(pts) => {
                for &(x, y) in pts {
                    if x.is_finite() && y.is_finite() {
                        min_x = min_x.min(x);
                        max_x = max_x.max(x);
                        min_y = min_y.min(y);
                        max_y = max_y.max(y);
                        count += 1;
                    }
                }
            }
        }
    }
    if count == 0 {
        return false;
    }
    let in_lonlat = min_x >= -180.0 && max_x <= 180.0 && min_y >= -90.0 && max_y <= 90.0;
    if !in_lonlat {
        return false;
    }
    let span = (max_x - min_x).abs().max((max_y - min_y).abs());
    // Geographic city/network extents in degrees have small span (< 10 deg) and non-zero geographic coordinates
    span < 10.0 && (min_x.abs() > 0.5 || min_y.abs() > 0.5 || span < 0.5)
}

fn snap_or_create_node(
    model: &mut NetworkModel,
    x: f64,
    y: f64,
    tol: f64,
    elev: Option<f64>,
    added_nodes: &mut usize,
    used_node_ids: &mut std::collections::HashSet<String>,
) -> String {
    for n in &model.nodes {
        let d = ((n.x - x).powi(2) + (n.y - y).powi(2)).sqrt();
        if d <= tol {
            return n.id.clone();
        }
    }
    let raw = model.next_node_id("J");
    let nid = sanitize_epanet_id(&raw, "J", used_node_ids);
    let mut node = Node::new_junction(nid.clone(), x, y);
    if let Some(e) = elev {
        node.elevation = e;
    }
    node.base_demand = 0.0;
    model.nodes.push(node);
    *added_nodes += 1;
    nid
}

fn import_csv_rows(
    model: &mut NetworkModel,
    preview: &GisPreview,
    mapping: &GisMapping,
    replace_existing: bool,
) -> Result<String, String> {
    let xi = preview.csv_headers.iter().position(|h| h == &mapping.x_field);
    let yi = preview.csv_headers.iter().position(|h| h == &mapping.y_field);
    let (Some(xi), Some(yi)) = (xi, yi) else {
        return Err("Pilih kolom X dan Y untuk impor CSV".into());
    };
    let idi = preview.csv_headers.iter().position(|h| h == &mapping.id_field);
    let elevi = preview.csv_headers.iter().position(|h| h == &mapping.elevation_field);
    let demi = preview.csv_headers.iter().position(|h| h == &mapping.demand_field);

    if replace_existing && !mapping.import_as_customers {
        model.nodes.clear();
        model.links.clear();
    }

    let mut added = 0usize;
    let mut used_csv_nodes: std::collections::HashSet<String> = model.nodes.iter().map(|n| n.id.clone()).collect();
    let mut used_csv_custs: std::collections::HashSet<String> = model.customers.iter().map(|c| c.id.clone()).collect();
    for row in &preview.csv_rows {
        let (Some(xs), Some(ys)) = (row.get(xi), row.get(yi)) else { continue };
        let (Ok(x), Ok(y)) = (xs.trim().parse::<f64>(), ys.trim().parse::<f64>()) else { continue };

        if mapping.import_as_customers {
            let raw_id = idi
                .and_then(|i| row.get(i))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| model.next_customer_id());
            let id = sanitize_epanet_id(&raw_id, "C", &mut used_csv_custs);
            let dem = demi
                .and_then(|i| row.get(i))
                .and_then(|s| s.trim().parse::<f64>().ok())
                .unwrap_or(10_000.0);
            model.customers.push(CustomerPoint::new(id, x, y, dem));
        } else {
            let raw_id = idi
                .and_then(|i| row.get(i))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| model.next_node_id("J"));
            let id = sanitize_epanet_id(&raw_id, "J", &mut used_csv_nodes);
            let mut n = Node::new_junction(id, x, y);
            if let Some(v) = elevi.and_then(|i| row.get(i)).and_then(|s| s.trim().parse::<f64>().ok()) {
                n.elevation = v;
            }
            if let Some(v) = demi.and_then(|i| row.get(i)).and_then(|s| s.trim().parse::<f64>().ok()) {
                n.base_demand = v;
            }
            for cf in &mapping.custom_fields {
                if let Some(ci) = preview.csv_headers.iter().position(|h| h == cf) {
                    if let Some(cv) = row.get(ci) {
                        n.custom_attrs.insert(cf.clone(), cv.trim().to_string());
                    }
                }
            }
            model.nodes.push(n);
        }
        added += 1;
    }

    if let Some((x0, y0, x1, y1)) = model.bounds() {
        model.geo.auto_detect_from_bounds(x0, y0, x1, y1);
    }

    Ok(format!("Berhasil impor {added} fitur dari CSV."))
}

pub fn export_geojson(
    path: &str,
    model: &NetworkModel,
    results: Option<&SimulationResults>,
    step_idx: usize,
) -> Result<(), String> {
    let node_map = model.node_index_map();
    let step = results.and_then(|r| r.step(step_idx));
    let mut features = Vec::new();

    for n in &model.nodes {
        let mut props = serde_json::Map::new();
        props.insert("asset_type".into(), json!(n.kind.label()));
        props.insert("id".into(), json!(n.id));
        props.insert("active".into(), json!(n.active));
        props.insert("ground_elevation".into(), json!(n.elevation));
        props.insert("relative_elevation".into(), json!(n.relative_elevation));
        props.insert("elevation".into(), json!(n.actual_elevation()));
        props.insert("base_demand".into(), json!(n.base_demand));
        if let Some(nr) = step.and_then(|s| s.nodes.get(&n.id)) {
            props.insert("pressure".into(), json!(nr.pressure));
            props.insert("head".into(), json!(nr.head));
            props.insert("demand".into(), json!(nr.demand));
        }
        for (k, v) in &n.custom_attrs {
            props.insert(k.clone(), json!(v));
        }
        features.push(json!({
            "type": "Feature",
            "geometry": { "type": "Point", "coordinates": [n.x, n.y] },
            "properties": props
        }));
    }

    for l in &model.links {
        let (Some(&ai), Some(&bi)) = (node_map.get(&l.from), node_map.get(&l.to)) else { continue };
        let mut coords = vec![json!([model.nodes[ai].x, model.nodes[ai].y])];
        for &(vx, vy) in &l.vertices {
            coords.push(json!([vx, vy]));
        }
        coords.push(json!([model.nodes[bi].x, model.nodes[bi].y]));

        let mut props = serde_json::Map::new();
        props.insert("asset_type".into(), json!(l.kind.label()));
        props.insert("id".into(), json!(l.id));
        props.insert("active".into(), json!(l.active));
        props.insert("from".into(), json!(l.from));
        props.insert("to".into(), json!(l.to));
        props.insert("length".into(), json!(l.length));
        props.insert("diameter".into(), json!(l.diameter));
        props.insert("roughness".into(), json!(l.roughness));
        if let Some(lr) = step.and_then(|s| s.links.get(&l.id)) {
            props.insert("flow".into(), json!(lr.flow));
            props.insert("velocity".into(), json!(lr.velocity));
            props.insert("headloss".into(), json!(lr.headloss));
        }
        for (k, v) in &l.custom_attrs {
            props.insert(k.clone(), json!(v));
        }
        features.push(json!({
            "type": "Feature",
            "geometry": { "type": "LineString", "coordinates": coords },
            "properties": props
        }));
    }

    let fc = json!({
        "type": "FeatureCollection",
        "name": model.title,
        "features": features
    });
    let txt = serde_json::to_string_pretty(&fc).map_err(|e| e.to_string())?;
    fs::write(path, txt).map_err(|e| format!("Gagal ekspor GeoJSON: {e}"))?;
    crate::platform::commit_saved_file(path);
    Ok(())
}

pub fn export_csv_bundle(
    path: &str,
    model: &NetworkModel,
    results: Option<&SimulationResults>,
    step_idx: usize,
) -> Result<(), String> {
    let step = results.and_then(|r| r.step(step_idx));
    let mut out = String::with_capacity(model.nodes.len() * 88 + model.links.len() * 96 + 512);
    out.push('\u{feff}');
    let custom_cols: Vec<&str> = model.custom_attr_defs.iter().map(|d| d.name.as_str()).collect();

    out.push_str("# NODES\r\nID,Type,Active,X,Y,GroundElevation,RelativeElevation,ActualElevation,BaseDemand,Pressure,Head,ActualDemand");
    for c in &custom_cols {
        out.push(',');
        out.push_str(c);
    }
    out.push_str("\r\n");
    for n in &model.nodes {
        use std::fmt::Write as _;
        let _ = write!(
            out,
            "{},{},{},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},",
            n.id, n.kind.label(), n.active, n.x, n.y, n.elevation, n.relative_elevation, n.actual_elevation(), n.base_demand
        );
        if let Some(r) = step.and_then(|s| s.nodes.get(&n.id)) {
            let _ = write!(out, "{:.4},{:.4},{:.4}", r.pressure, r.head, r.demand);
        } else {
            out.push_str(",,");
        }
        for c in &custom_cols {
            out.push(',');
            out.push_str(n.custom_attrs.get(*c).map(|s| s.as_str()).unwrap_or(""));
        }
        out.push_str("\r\n");
    }

    out.push_str("\r\n# LINKS\r\nID,Type,Active,From,To,Length,Diameter,Roughness,Status,Flow,Velocity,Headloss");
    for c in &custom_cols {
        out.push(',');
        out.push_str(c);
    }
    out.push_str("\r\n");
    for l in &model.links {
        let (q, v, hl) = step
            .and_then(|s| s.links.get(&l.id))
            .map(|r| (format!("{:.4}", r.flow), format!("{:.4}", r.velocity), format!("{:.4}", r.headloss)))
            .unwrap_or_else(|| (String::new(), String::new(), String::new()));
        out.push_str(&format!(
            "{},{},{},{},{},{:.4},{:.4},{:.4},{},{},{},{}",
            l.id, l.kind.label(), l.active, l.from, l.to, l.length, l.diameter, l.roughness, l.status, q, v, hl
        ));
        for c in &custom_cols {
            out.push(',');
            out.push_str(l.custom_attrs.get(*c).map(|s| s.as_str()).unwrap_or(""));
        }
        out.push_str("\r\n");
    }

    fs::write(path, out).map_err(|e| format!("Gagal ekspor CSV: {e}"))?;
    crate::platform::commit_saved_file(path);
    Ok(())
}

fn split_csv_line(line: &str, delim: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    for ch in line.chars() {
        if ch == '"' {
            in_quotes = !in_quotes;
        } else if ch == delim && !in_quotes {
            out.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(ch);
        }
    }
    out.push(cur.trim().to_string());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_gis_import_splits_continuous_pipe_at_intermediate_junctions() {
        let mut model = NetworkModel::default();
        let features = vec![
            // Continuous 300 m pipe from (0,0) to (300,0)
            RawFeature {
                layer: "PIPA".into(),
                name: "P_MAIN".into(),
                geom: RawGeometry::LineString(vec![(0.0, 0.0), (150.0, 0.0), (300.0, 0.0)]),
                props: BTreeMap::new(),
            },
            // Two intermediate junctions along the pipe (at x=100 and x=220)
            RawFeature {
                layer: "NODE".into(),
                name: "J_MID1".into(),
                geom: RawGeometry::Point(100.0, 0.1, Some(12.0)),
                props: BTreeMap::new(),
            },
            RawFeature {
                layer: "NODE".into(),
                name: "J_MID2".into(),
                geom: RawGeometry::Point(220.0, -0.1, Some(15.0)),
                props: BTreeMap::new(),
            },
        ];
        let preview = build_preview("test.dxf", "AutoCAD DXF", features);
        let mut mapping = GisMapping::default();
        mapping.snap_tolerance = 0.5;
        let msg = execute_gis_import(&mut model, &preview, &mapping, true).expect("GIS import must succeed");
        assert!(msg.contains("split"), "Expected split summary in message: {msg}");
        assert_eq!(model.links.len(), 3, "Continuous pipe over 2 intermediate nodes must split into 3 pipes");
        assert_eq!(model.links[0].to, "J_MID1");
        assert_eq!(model.links[1].from, "J_MID1");
        assert_eq!(model.links[1].to, "J_MID2");
        assert_eq!(model.links[2].from, "J_MID2");
        assert!((model.links[0].length - 100.0).abs() < 0.5);
        assert!((model.links[1].length - 120.0).abs() < 0.5);
        assert!((model.links[2].length - 80.0).abs() < 0.5);
    }

    #[test]
    fn test_kml_wgs84_import_creates_endpoint_junctions_and_splits_t_junction() {
        let mut model = NetworkModel::default();
        // KML with ONLY pipes (no point/junction features at all!) in WGS84 lon/lat degrees:
        // Main pipe: (110.4000, -7.0000) -> (110.4040, -7.0000) (~442 m)
        // Branch pipe: starts at midpoint (110.4020, -7.0000) -> (110.4020, -7.0020) (~221 m)
        let features = vec![
            RawFeature {
                layer: "Jaringan Pipa".into(),
                name: "P_UTAMA".into(),
                geom: RawGeometry::LineString(vec![(110.4000, -7.0000), (110.4040, -7.0000)]),
                props: BTreeMap::new(),
            },
            RawFeature {
                layer: "Jaringan Pipa".into(),
                name: "P_CABANG".into(),
                geom: RawGeometry::LineString(vec![(110.4020, -7.0000), (110.4020, -7.0020)]),
                props: BTreeMap::new(),
            },
        ];
        let preview = build_preview("jaringan.kml", "KML", features);
        let mapping = GisMapping::default(); // default snap_tolerance = 0.5 meters!
        let _msg = execute_gis_import(&mut model, &preview, &mapping, true).expect("KML import must succeed");

        // Must NOT drop pipes due to 0.5 degree snap! Must auto-create 4 endpoint junctions & split main pipe at T-junction!
        assert_eq!(model.nodes.len(), 4, "Must auto-create 4 endpoint junctions, got {}", model.nodes.len());
        assert_eq!(model.links.len(), 3, "Main pipe must split at branch T-junction into 2 + 1 branch = 3 pipes, got {}", model.links.len());
        let total_len: f64 = model.links.iter().map(|l| l.length).sum();
        assert!(total_len > 600.0 && total_len < 720.0, "Expected ~663 m total pipe length, got {total_len}");
    }
}
