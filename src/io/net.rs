use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use crate::io::inp::parse_inp_str;
use crate::model::network::{
    CurveKind, DataCurve, FlowUnits, Link, LinkKind, NetworkModel, Node, NodeKind, TimePattern,
};

/// Result metadata when opening an EPANET `.net` file.
pub struct NetLoadOutcome {
    pub model: NetworkModel,
    pub note: String,
}

pub fn load_net_file(path: &str) -> Result<NetLoadOutcome, String> {
    if let Ok(meta) = fs::metadata(path) {
        if meta.len() > 256 * 1024 * 1024 {
            return Err("File .net melebihi batas aman 256 MB.".into());
        }
    }
    let bytes = fs::read(path).map_err(|e| format!("Gagal membaca file .net: {e}"))?;
    if bytes.is_empty() {
        return Err("File .net kosong.".into());
    }

    // 1. Check for plain-text .net (EPANET 1.x or .inp saved with .net extension)
    if let Some(model) = try_parse_text_or_embedded_inp(&bytes) {
        let mut m = model;
        if let Some((x0, y0, x1, y1)) = m.bounds() {
            m.geo.auto_detect_from_bounds(x0, y0, x1, y1);
        }
        return Ok(NetLoadOutcome {
            model: m,
            note: "EPANET .net (format teks/embedded INP) berhasil dimuat.".into(),
        });
    }

    // 2. Check for EPANET 2.0 / 2.2 Desktop Delphi binary .net (<EPANET2>)
    if let Some((hdr_end, version_hint)) = detect_epanet2_binary_header(&bytes) {
        if let Ok(mut model) = parse_epanet2_binary_net(&bytes, hdr_end, version_hint) {
            if let Some((x0, y0, x1, y1)) = model.bounds() {
                model.geo.auto_detect_from_bounds(x0, y0, x1, y1);
            }
            let ver_lbl = version_hint
                .map(|v| format!("v{v}"))
                .unwrap_or_else(|| "2.x".into());
            return Ok(NetLoadOutcome {
                model,
                note: format!("EPANET {ver_lbl} Binary .net berhasil dibaca."),
            });
        }

        // 3. Smart fallback: check if a companion `.inp` file sits next to the `.net` file
        let p = Path::new(path);
        let sibling_inp = p.with_extension("inp");
        if sibling_inp.exists() {
            if let Ok(txt) = fs::read_to_string(&sibling_inp) {
                if let Ok(mut model) = parse_inp_str(&txt) {
                    if let Some((x0, y0, x1, y1)) = model.bounds() {
                        model.geo.auto_detect_from_bounds(x0, y0, x1, y1);
                    }
                    let sib_name = sibling_inp
                        .file_name()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_else(|| "sibling.inp".into());
                    return Ok(NetLoadOutcome {
                        model,
                        note: format!(
                            "Header biner EPANET .net terdeteksi — otomatis memuat pasangan '{sib_name}' di folder yang sama."
                        ),
                    });
                }
            }
        }

        let ver_str = version_hint
            .map(|v| format!("versi internal {v}"))
            .unwrap_or_else(|| "versi tidak standar".into());
        return Err(format!(
            "File ini adalah EPANET 2.x Binary .net ({ver_str}) dengan struktur GUI Delphi yang berbeda dari profil standar. \
             Untuk akurasi 100% (termasuk kurva, pola, dan kontrol), ekspor dari EPANET Desktop lewat File -> Export -> Network... (.inp), \
             lalu buka file .inp tersebut di WateRust Net."
        ));
    }

    Err("Format file .net tidak dikenali (bukan teks EPANET maupun header biner <EPANET2>).".into())
}

/// Detect pure text INP or binary-wrapped embedded INP sections inside `.net`.
fn try_parse_text_or_embedded_inp(bytes: &[u8]) -> Option<NetworkModel> {
    let lossy = String::from_utf8_lossy(bytes);
    // Use ASCII-only uppercasing so byte offsets and UTF-8 char boundaries match `lossy` 1:1.
    let upper = lossy.to_ascii_uppercase();

    let has_net_sections = (upper.contains("[JUNCTIONS]") || upper.contains("[RESERVOIRS]"))
        && (upper.contains("[PIPES]") || upper.contains("[COORDINATES]"));
    if !has_net_sections {
        return None;
    }

    // Find the earliest known EPANET section marker
    let start_pos = [
        "[TITLE]",
        "[JUNCTIONS]",
        "[RESERVOIRS]",
        "[TANKS]",
        "[PIPES]",
        "[OPTIONS]",
    ]
    .iter()
    .filter_map(|tag| upper.find(tag))
    .min()?;

    // Keep clean printable lines from start_pos up to [END] (if present)
    let tail = lossy.get(start_pos..)?;
    let slice = if let Some(end_idx) = tail.to_ascii_uppercase().find("[END]") {
        tail.get(..end_idx + 5).unwrap_or(tail)
    } else {
        tail
    };

    // Strip any stray NUL bytes from binary wrapper
    let cleaned: String = slice
        .chars()
        .filter(|&c| c == '\n' || c == '\r' || c == '\t' || (c >= ' ' && c != '\u{fffd}'))
        .collect();

    let model = parse_inp_str(&cleaned).ok()?;
    if !model.nodes.is_empty() {
        Some(model)
    } else {
        None
    }
}

/// Detect `<EPANET2>` magic header in Delphi binary `.net` files.
/// Returns `(offset_after_magic_and_version, Option<version_i32>)`.
fn detect_epanet2_binary_header(bytes: &[u8]) -> Option<(usize, Option<i32>)> {
    let magic = b"<EPANET2>";
    let search_len = bytes.len().min(64);
    let pos = bytes[..search_len]
        .windows(magic.len())
        .position(|w| w == magic)?;
    let after_magic = pos + magic.len();

    // Check if followed by a 4-byte LE version integer (typically 20005..=20300)
    if after_magic + 4 <= bytes.len() {
        let ver = i32::from_le_bytes([
            bytes[after_magic],
            bytes[after_magic + 1],
            bytes[after_magic + 2],
            bytes[after_magic + 3],
        ]);
        if (20000..=29999).contains(&ver) {
            return Some((after_magic + 4, Some(ver)));
        }
    }
    // Some EPANET 2 .net headers include a trailing CRLF or NUL after `<EPANET2>`
    let mut off = after_magic;
    while off < bytes.len() && matches!(bytes[off], b'\r' | b'\n' | 0) {
        off += 1;
    }
    if off + 4 <= bytes.len() {
        let ver = i32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]]);
        if (20000..=29999).contains(&ver) {
            return Some((off + 4, Some(ver)));
        }
    }
    Some((after_magic, None))
}

/// Binary reader helper for Delphi TFileStream records (LE ints, length-prefixed ANSI strings, f32/f64/f80).
struct BinCursor<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> BinCursor<'a> {
    fn new(buf: &'a [u8], pos: usize) -> Self {
        Self { buf, pos }
    }

    fn remaining(&self) -> usize {
        self.buf.len().saturating_sub(self.pos)
    }

    fn read_i32(&mut self) -> Option<i32> {
        let s = self.buf.get(self.pos..self.pos + 4)?;
        self.pos += 4;
        Some(i32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }

    fn read_u8(&mut self) -> Option<u8> {
        let b = *self.buf.get(self.pos)?;
        self.pos += 1;
        Some(b)
    }

    fn read_f32(&mut self) -> Option<f64> {
        let s = self.buf.get(self.pos..self.pos + 4)?;
        self.pos += 4;
        Some(f32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f64)
    }

    fn read_f64(&mut self) -> Option<f64> {
        let s = self.buf.get(self.pos..self.pos + 8)?;
        self.pos += 8;
        let arr: [u8; 8] = s.try_into().ok()?;
        Some(f64::from_le_bytes(arr))
    }

    /// Decode x87 80-bit IEEE-754 Extended float (used by 32-bit Delphi `Extended`).
    fn read_f80(&mut self) -> Option<f64> {
        let s = self.buf.get(self.pos..self.pos + 10)?;
        self.pos += 10;
        let arr: [u8; 10] = s.try_into().ok()?;
        Some(decode_f80_le(arr))
    }

    /// Read Delphi length-prefixed ANSI string (`i32` length + bytes).
    fn read_pascal_str(&mut self, max_len: usize) -> Option<String> {
        let len = self.read_i32()?;
        if len < 0 || (len as usize) > max_len {
            return None;
        }
        let ulen = len as usize;
        let s = self.buf.get(self.pos..self.pos + ulen)?;
        self.pos += ulen;
        Some(String::from_utf8_lossy(s).trim().to_string())
    }
}

/// Convert 10-byte little-endian x87 Extended precision float to IEEE 754 `f64`.
fn decode_f80_le(b: [u8; 10]) -> f64 {
    let mantissa = u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]);
    let exp_sign = u16::from_le_bytes([b[8], b[9]]);
    let sign = if (exp_sign & 0x8000) != 0 { -1.0_f64 } else { 1.0_f64 };
    let exp = (exp_sign & 0x7FFF) as i32;

    if exp == 0 && mantissa == 0 {
        return 0.0_f64;
    }
    if exp == 0x7FFF {
        return if (mantissa & 0x7FFF_FFFF_FFFF_FFFF) == 0 {
            sign * f64::INFINITY
        } else {
            f64::NAN
        };
    }

    // Bias for 80-bit extended is 16383; mantissa has explicit integer bit at bit 63
    let significand = (mantissa as f64) / (2.0_f64.powi(63));
    let e = exp - 16383;
    if e < -1022 {
        0.0_f64
    } else if e > 1023 {
        sign * f64::INFINITY
    } else {
        sign * significand * 2.0_f64.powi(e)
    }
}

/// Parse EPANET 2.x binary `.net` stream (structured reader for standard EPANET 2.00.x / 2.2 layouts).
fn parse_epanet2_binary_net(
    bytes: &[u8],
    start_pos: usize,
    _version: Option<i32>,
) -> Result<NetworkModel, String> {
    // Try scanning structured token table if this is a standard EPANET 2.0/2.2 Delphi binary stream.
    // Standard EPANET 2.0/2.2 `.net` writes 9 counts right after Version:
    //   Njuncs, Nres, Ntanks, Npipes, Npumps, Nvalves, Nlabels, Npatterns, Ncurves
    let mut cur = BinCursor::new(bytes, start_pos);
    let n_junc = cur.read_i32().ok_or("EOF counts")?;
    let n_res = cur.read_i32().ok_or("EOF counts")?;
    let n_tank = cur.read_i32().ok_or("EOF counts")?;
    let n_pipe = cur.read_i32().ok_or("EOF counts")?;
    let n_pump = cur.read_i32().ok_or("EOF counts")?;
    let n_valve = cur.read_i32().ok_or("EOF counts")?;
    let n_label = cur.read_i32().ok_or("EOF counts")?;
    let n_pat = cur.read_i32().ok_or("EOF counts")?;
    let n_curve = cur.read_i32().ok_or("EOF counts")?;

    let valid_count = |v: i32| (0..=100_000).contains(&v);
    if !(valid_count(n_junc)
        && valid_count(n_res)
        && valid_count(n_tank)
        && valid_count(n_pipe)
        && valid_count(n_pump)
        && valid_count(n_valve)
        && valid_count(n_label)
        && valid_count(n_pat)
        && valid_count(n_curve))
    {
        return Err("Header counts tidak cocok dengan profil EPANET 2.x standar.".into());
    }

    let total_nodes = (n_junc + n_res + n_tank) as usize;
    if total_nodes == 0 {
        return Err("Tidak ada node pada header .net.".into());
    }

    // Read Title + Notes
    let title = cur.read_pascal_str(512).ok_or("Gagal baca title")?;
    let notes_count = cur.read_i32().ok_or("Gagal baca notes_count")?;
    if !(0..=10_000).contains(&notes_count) {
        return Err("Notes count tidak valid".into());
    }
    for _ in 0..notes_count {
        let _ = cur.read_pascal_str(4096).ok_or("Gagal baca note line")?;
    }

    // Attempt coordinate-mode variants (Delphi 32-bit Extended 10B vs Double 8B vs Single 4B)
    for coord_bytes in [10usize, 8usize, 4usize] {
        let mut trial = BinCursor::new(bytes, cur.pos);
        if let Ok(model) = try_read_epanet2_body(
            &mut trial,
            &title,
            n_junc as usize,
            n_res as usize,
            n_tank as usize,
            n_pipe as usize,
            n_pump as usize,
            n_valve as usize,
            n_pat as usize,
            n_curve as usize,
            coord_bytes,
        ) {
            return Ok(model);
        }
    }

    Err("Layout biner EPANET 2.x tidak cocok dengan profil internal.".into())
}

#[allow(clippy::too_many_arguments)]
fn try_read_epanet2_body(
    cur: &mut BinCursor<'_>,
    title: &str,
    n_junc: usize,
    n_res: usize,
    n_tank: usize,
    n_pipe: usize,
    n_pump: usize,
    n_valve: usize,
    n_pat: usize,
    n_curve: usize,
    coord_bytes: usize,
) -> Result<NetworkModel, String> {
    let mut model = NetworkModel::default();
    if !title.is_empty() {
        model.title = title.to_string();
    }

    let read_coord = |c: &mut BinCursor<'_>| -> Option<f64> {
        match coord_bytes {
            10 => c.read_f80(),
            8 => c.read_f64(),
            _ => c.read_f32(),
        }
    };

    // Options block (count + string values)
    let n_opts = cur.read_i32().ok_or("EOF options")?;
    if !(5..=64).contains(&n_opts) {
        return Err("Jumlah opsi tidak valid".into());
    }
    let mut opts = Vec::with_capacity(n_opts as usize);
    for _ in 0..n_opts {
        opts.push(cur.read_pascal_str(128).ok_or("EOF opt")?);
    }
    if let Some(u_str) = opts.first() {
        model.options.units = FlowUnits::from_inp_str(u_str);
    }
    if let Some(hl_str) = opts.get(1) {
        if !hl_str.is_empty() {
            model.options.headloss = hl_str.to_uppercase();
        }
    }

    // Junctions, Reservoirs, Tanks
    for (count, kind) in [
        (n_junc, NodeKind::Junction),
        (n_res, NodeKind::Reservoir),
        (n_tank, NodeKind::Tank),
    ] {
        for _ in 0..count {
            let id = cur.read_pascal_str(64).ok_or("EOF node id")?;
            if id.is_empty() || !id.chars().all(|c| c.is_ascii_graphic() || c == ' ') {
                return Err("ID node tidak valid".into());
            }
            let x = read_coord(cur).ok_or("EOF node x")?;
            let y = read_coord(cur).ok_or("EOF node y")?;
            if !x.is_finite() || !y.is_finite() {
                return Err("Koordinat node non-finite".into());
            }
            let nprops = cur.read_i32().ok_or("EOF node props")?;
            if !(1..=32).contains(&nprops) {
                return Err("Jumlah properti node tidak valid".into());
            }
            let mut props = Vec::with_capacity(nprops as usize);
            for _ in 0..nprops {
                props.push(cur.read_pascal_str(128).ok_or("EOF node prop")?);
            }
            let mut node = match kind {
                NodeKind::Junction => Node::new_junction(id, x, y),
                NodeKind::Reservoir => Node::new_reservoir(id, x, y),
                NodeKind::Tank => Node::new_tank(id, x, y),
            };
            node.elevation = props.get(2).and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0);
            if kind == NodeKind::Junction {
                node.base_demand = props.get(3).and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0);
                node.demand_pattern = props.get(4).cloned().unwrap_or_default();
            } else if kind == NodeKind::Tank {
                node.init_level = props.get(3).and_then(|s| s.parse::<f64>().ok()).unwrap_or(2.0);
                node.min_level = props.get(4).and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0);
                node.max_level = props.get(5).and_then(|s| s.parse::<f64>().ok()).unwrap_or(5.0);
                node.tank_diameter = props.get(6).and_then(|s| s.parse::<f64>().ok()).unwrap_or(10.0);
            }
            node.custom_attrs = BTreeMap::new();
            model.nodes.push(node);
        }
    }

    // Pipes, Pumps, Valves
    for (count, kind) in [
        (n_pipe, LinkKind::Pipe),
        (n_pump, LinkKind::Pump),
        (n_valve, LinkKind::Valve),
    ] {
        for _ in 0..count {
            let id = cur.read_pascal_str(64).ok_or("EOF link id")?;
            let from = cur.read_pascal_str(64).ok_or("EOF from")?;
            let to = cur.read_pascal_str(64).ok_or("EOF to")?;
            if id.is_empty() || from.is_empty() || to.is_empty() {
                return Err("Link ID/Node kosong".into());
            }
            let nverts = cur.read_i32().ok_or("EOF nverts")?;
            if !(0..=10_000).contains(&nverts) {
                return Err("Jumlah vertex tidak valid".into());
            }
            let mut verts = Vec::with_capacity(nverts as usize);
            for _ in 0..nverts {
                let vx = read_coord(cur).ok_or("EOF vx")?;
                let vy = read_coord(cur).ok_or("EOF vy")?;
                verts.push((vx, vy));
            }
            let nprops = cur.read_i32().ok_or("EOF link props")?;
            if !(1..=32).contains(&nprops) {
                return Err("Jumlah properti link tidak valid".into());
            }
            let mut props = Vec::with_capacity(nprops as usize);
            for _ in 0..nprops {
                props.push(cur.read_pascal_str(128).ok_or("EOF link prop")?);
            }

            let mut link = match kind {
                LinkKind::Pipe => {
                    let len = props.get(2).and_then(|s| s.parse::<f64>().ok()).unwrap_or(100.0);
                    let mut p = Link::new_pipe(id, from, to, len);
                    p.diameter = props.get(3).and_then(|s| s.parse::<f64>().ok()).unwrap_or(150.0);
                    p.roughness = props.get(4).and_then(|s| s.parse::<f64>().ok()).unwrap_or(130.0);
                    p.minor_loss = props.get(5).and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0);
                    if let Some(st) = props.get(6) {
                        if !st.is_empty() {
                            p.status = st.clone();
                        }
                    }
                    p
                }
                LinkKind::Pump => {
                    let mut pu = Link::new_pump(id, from, to);
                    if let Some(curve) = props.get(2) {
                        if !curve.is_empty() {
                            pu.pump_params = format!("HEAD {curve}");
                        }
                    }
                    pu
                }
                LinkKind::Valve => {
                    let mut v = Link::new_valve(id, from, to);
                    v.diameter = props.get(2).and_then(|s| s.parse::<f64>().ok()).unwrap_or(150.0);
                    if let Some(vt) = props.get(3) {
                        if !vt.is_empty() {
                            v.valve_type = vt.to_uppercase();
                        }
                    }
                    v.valve_setting = props.get(4).and_then(|s| s.parse::<f64>().ok()).unwrap_or(25.0);
                    v
                }
            };
            link.vertices = verts;
            model.links.push(link);
        }
    }

    // Optional Patterns & Curves if stream continues cleanly
    if cur.remaining() > 4 {
        for _ in 0..n_pat {
            let Some(pid) = cur.read_pascal_str(64) else { break };
            let Some(cnt) = cur.read_i32() else { break };
            if !(0..=10_000).contains(&cnt) {
                break;
            }
            let mut mults = Vec::new();
            for _ in 0..cnt {
                if let Some(s) = cur.read_pascal_str(64) {
                    if let Ok(v) = s.parse::<f64>() {
                        mults.push(v);
                    }
                }
            }
            if !pid.is_empty() && !mults.is_empty() {
                model.patterns.push(TimePattern { id: pid, multipliers: mults });
            }
        }
        for _ in 0..n_curve {
            let Some(cid) = cur.read_pascal_str(64) else { break };
            let Some(cnt) = cur.read_i32() else { break };
            if !(0..=10_000).contains(&cnt) {
                break;
            }
            let mut pts = Vec::new();
            for _ in 0..cnt {
                let (Some(xs), Some(ys)) = (cur.read_pascal_str(64), cur.read_pascal_str(64)) else { break };
                if let (Ok(x), Ok(y)) = (xs.parse::<f64>(), ys.parse::<f64>()) {
                    pts.push((x, y));
                }
            }
            if !cid.is_empty() && !pts.is_empty() {
                model.curves.push(DataCurve {
                    id: cid,
                    kind: CurveKind::Pump,
                    points: pts,
                });
            }
        }
    }

    // Also silence unused helper warning cleanly
    let _ = cur.read_u8();

    if model.nodes.is_empty() {
        return Err("Model kosong".into());
    }
    Ok(model)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_embedded_inp_handles_multibyte_utf8_prefix_without_panic() {
        // 'ß' expands to "SS" under Unicode to_uppercase(), which used to shift byte offsets and panic.
        let payload = "straße_prefix_ßßß\n[JUNCTIONS]\nJ1 10.0 1.0\n[PIPES]\n[END]\n";
        let parsed = try_parse_text_or_embedded_inp(payload.as_bytes());
        assert!(parsed.is_some());
        assert_eq!(parsed.unwrap().nodes.len(), 1);
    }
}
