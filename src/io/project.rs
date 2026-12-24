use std::fs;
use std::io::{BufReader, BufWriter, Seek, SeekFrom, Write};
use std::path::Path;
use base64::{engine::general_purpose::STANDARD as B64_STD, Engine as _};
use serde::{Deserialize, Serialize};

const MAX_PROJECT_BYTES: u64 = 512 * 1024 * 1024;
pub const CURRENT_PROJECT_FORMAT_VERSION: u32 = 13;
const MAX_SUPPORTED_FORMAT_VERSION: u32 = CURRENT_PROJECT_FORMAT_VERSION;

use crate::io::backdrop::BackdropCacheData;
use crate::io::dem::DemCacheData;
use crate::model::network::ProjectDocument;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedCamera2D {
    pub center_x: f64,
    pub center_y: f64,
    pub px_per_unit: f64,
    #[serde(default)]
    pub rotation_rad: f64,
}

fn default_true() -> bool {
    true
}

fn default_one_f64() -> f64 {
    1.0_f64
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedCamera3D {
    pub yaw: f64,
    pub pitch: f64,
    pub distance: f64,
    pub target_x: f64,
    pub target_y: f64,
    pub target_z: f64,
    pub z_exaggeration: f64,
    pub show_energy_curtain: bool,
    pub show_wireframe: bool,
    pub show_labels: bool,
    #[serde(default = "default_true")]
    pub snap_to_surface: bool,
    #[serde(default)]
    pub surface_mode_idx: usize,
    #[serde(default)]
    pub xray_mode: bool,
    #[serde(default = "default_one_f64")]
    pub z_scale_mult: f64,
    #[serde(default)]
    pub nav_style_idx: usize,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SavedLabelConfig {
    pub enabled: bool,
    pub show_id: bool,
    pub show_value: bool,
    pub metric_idx: usize,
    pub second_metric_idx: usize,
    pub show_unit: bool,
    pub decimals: usize,
    pub font_size: f32,
    pub size_mode_idx: usize,
    pub rotation_mode_idx: usize,
    pub offset_x: f32,
    pub offset_y: f32,
    pub color_mode_idx: usize,
    pub custom_color: [u8; 4],
    pub show_bg: bool,
    pub use_custom_bg: bool,
    pub custom_bg: [u8; 4],
    pub bg_opacity: f32,
    pub prefix_1: String,
    pub suffix_1: String,
    pub suffix_1_custom: bool,
    pub prefix_2: String,
    pub suffix_2: String,
    pub suffix_2_custom: bool,
    #[serde(default)]
    pub hide_below_px: f32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SavedExportKop {
    pub drawing_title: String,
    pub subtitle_agency: String,
    pub drawn_by: String,
    pub checked_by: String,
    pub revision: String,
    pub sheet_no: String,
    pub paper_size_idx: usize,
    pub orientation_idx: usize,
    pub dpi: u32,
    pub template_idx: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedBackdropMeta {
    pub path: String,
    pub visible: bool,
    pub opacity: f32,
    pub min_x: f64,
    pub min_y: f64,
    pub max_x: f64,
    pub max_y: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedWorkspaceState {
    pub camera_2d: SavedCamera2D,
    pub camera_3d: SavedCamera3D,
    pub view_3d: bool,
    pub show_legend: bool,
    pub node_symbology_idx: usize,
    pub link_symbology_idx: usize,
    pub node_range_auto: bool,
    pub node_range_min: f64,
    pub node_range_max: f64,
    pub link_range_auto: bool,
    pub link_range_min: f64,
    pub link_range_max: f64,
    pub basemap_idx: usize,
    pub basemap_opacity: f32,
    pub show_grid: bool,
    pub show_arrows: bool,
    pub show_customers: bool,
    pub pipe_width_scale: f32,
    pub node_size_scale: f32,
    #[serde(default)]
    pub size_mode_idx: usize,
    #[serde(default)]
    pub arrow_size_scale: Option<f32>,
    #[serde(default)]
    pub node_labels: Option<SavedLabelConfig>,
    #[serde(default)]
    pub link_labels: Option<SavedLabelConfig>,
    #[serde(default)]
    pub export_kop: Option<SavedExportKop>,
    #[serde(default)]
    pub dem_cache: Option<DemCacheData>,
    #[serde(default)]
    pub backdrops: Vec<SavedBackdropMeta>,
    #[serde(default)]
    pub backdrop_caches: Vec<BackdropCacheData>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FullProjectFile {
    pub format_version: u32,
    pub doc: ProjectDocument,
    #[serde(default)]
    pub workspace: Option<SavedWorkspaceState>,
}

pub fn save_full_project_file(path: &str, proj: &FullProjectFile) -> Result<(), String> {
    let target = Path::new(path);
    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));

    // Atomic streaming save: stream JSON directly into temp file via BufWriter (halves peak RAM),
    // flush + sync_all, then rename into place.
    let mut tmp = tempfile::Builder::new()
        .prefix(".waterust_save_")
        .suffix(".tmp")
        .tempfile_in(parent)
        .map_err(|e| format!("Gagal membuat file sementara proyek: {e}"))?;
    {
        let mut writer = BufWriter::with_capacity(256 * 1024, tmp.as_file_mut());
        serde_json::to_writer(&mut writer, proj)
            .map_err(|e| format!("Gagal serialize/menulis proyek .epj: {e}"))?;
        writer
            .flush()
            .map_err(|e| format!("Gagal flush buffer proyek: {e}"))?;
    }
    tmp.as_file()
        .sync_all()
        .map_err(|e| format!("Gagal sinkronisasi file proyek ke disk: {e}"))?;
    tmp.persist(target)
        .map_err(|e| format!("Gagal mengganti file proyek secara atomik: {}", e.error))?;
    crate::platform::commit_saved_file(path);
    Ok(())
}

pub fn load_full_project_file(path: &str) -> Result<FullProjectFile, String> {
    let meta = fs::metadata(path).map_err(|e| format!("Gagal memeriksa file proyek: {e}"))?;
    if meta.len() > MAX_PROJECT_BYTES {
        return Err(format!(
            "File proyek terlalu besar ({:.1} MB, batas maksimum {} MB).",
            meta.len() as f64 / (1024.0 * 1024.0),
            MAX_PROJECT_BYTES / (1024 * 1024)
        ));
    }
    let file = fs::File::open(path).map_err(|e| format!("Gagal membuka file proyek: {e}"))?;
    let mut reader = BufReader::with_capacity(256 * 1024, file);
    if let Ok(full) = serde_json::from_reader::<_, FullProjectFile>(&mut reader) {
        if full.format_version > MAX_SUPPORTED_FORMAT_VERSION {
            return Err(format!(
                "Versi format .epj ({}) lebih baru dari versi aplikasi ini (maks v{}). Perbarui WateRust Net.",
                full.format_version, MAX_SUPPORTED_FORMAT_VERSION
            ));
        }
        return Ok(full);
    }
    reader
        .seek(SeekFrom::Start(0))
        .map_err(|e| format!("Gagal reset posisi baca proyek: {e}"))?;
    let doc: ProjectDocument = serde_json::from_reader(&mut reader)
        .map_err(|e| format!("Format file .epj tidak valid: {e}"))?;
    Ok(FullProjectFile {
        format_version: 1,
        doc,
        workspace: None,
    })
}

/// Standard RFC 4648 Base64 encoder/decoder using the `base64` crate (strict padding & corruption checks).
pub fn b64_encode(input: &[u8]) -> String {
    B64_STD.encode(input)
}

pub fn b64_decode(input: &str) -> Option<Vec<u8>> {
    B64_STD.decode(input.trim()).ok()
}

/// Returns the deterministic path for crash-recovery auto-backup snapshots.
pub fn autosave_backup_path() -> std::path::PathBuf {
    crate::platform::app_temp_dir().join("waterust_autosave.epj")
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_base64_roundtrip_and_strict_reject() {
        let data = b"WateRust Net hydraulic cache";
        let enc = b64_encode(data);
        assert_eq!(b64_decode(&enc).as_deref(), Some(&data[..]));
        // Corrupted padding must be rejected
        assert!(b64_decode("==invalid==").is_none());
        assert!(b64_decode("ABC").is_none());
    }

    #[test]
    fn test_workspace_v12_backward_compat_defaults() {
        // Legacy v12 JSON missing rotation_rad, 3D surface/nav modes, labels, and export_kop
        let legacy_json = r#"{
            "camera_2d": { "center_x": 10.0, "center_y": 20.0, "px_per_unit": 2.5 },
            "camera_3d": {
                "yaw": 0.5, "pitch": 0.6, "distance": 500.0,
                "target_x": 0.0, "target_y": 0.0, "target_z": 10.0,
                "z_exaggeration": 1.0, "show_energy_curtain": true,
                "show_wireframe": false, "show_labels": true
            },
            "view_3d": false, "show_legend": true,
            "node_symbology_idx": 1, "link_symbology_idx": 1,
            "node_range_auto": true, "node_range_min": 0.0, "node_range_max": 50.0,
            "link_range_auto": true, "link_range_min": 0.0, "link_range_max": 2.5,
            "basemap_idx": 0, "basemap_opacity": 0.8,
            "show_grid": true, "show_arrows": true, "show_customers": true,
            "pipe_width_scale": 1.0, "node_size_scale": 1.0
        }"#;
        let ws: SavedWorkspaceState = serde_json::from_str(legacy_json).expect("v12 workspace must deserialize");
        assert!((ws.camera_2d.rotation_rad - 0.0).abs() < 1e-9);
        assert!((ws.camera_3d.z_scale_mult - 1.0).abs() < 1e-9);
        assert!(ws.camera_3d.snap_to_surface);
        assert!(ws.node_labels.is_none());
        assert!(ws.export_kop.is_none());
    }
}
