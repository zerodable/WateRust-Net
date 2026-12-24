use std::fs::File;
use std::io::{BufReader, Cursor, Read};

use serde::{Deserialize, Serialize};
use std::path::Path;
use tiff::decoder::{Decoder, DecodingResult};
use crate::io::dem::{
    infer_crs_from_bounds, parse_aux_xml_bounds, parse_geotiff_bounds_from_decoder,
    parse_geotiff_crs_from_decoder, parse_prj_sidecar_crs, parse_sidecar_world_file,
};
use crate::model::projection::MapProjection;

use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use flate2::read::ZlibDecoder;

use crate::model::projection::GeoConfig;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GeoSourceKind {
    GeoTiff,
    WorldFile,
    GeoPdf,
    Manual,
}

impl GeoSourceKind {
    pub fn label(&self) -> &'static str {
        match self {
            Self::GeoTiff => "GeoTIFF",
            Self::WorldFile => "World File",
            Self::GeoPdf => "GeoPDF",
            Self::Manual => "Manual Fit",
        }
    }
}

pub struct BackdropLayer {
    pub id: usize,
    pub name: String,
    pub path: String,
    pub visible: bool,
    pub opacity: f32,
    pub min_x: f64,
    pub min_y: f64,
    pub max_x: f64,
    pub max_y: f64,
    pub raw_min_x: f64,
    pub raw_min_y: f64,
    pub raw_max_x: f64,
    pub raw_max_y: f64,
    pub img_w: u32,
    pub img_h: u32,
    pub geo_source: GeoSourceKind,
    pub source_crs: MapProjection,
    pub expanded: bool,
    pub texture: TextureHandle,
    pub preview_w: usize,
    pub preview_h: usize,
    pub preview_rgb: Vec<[u8; 3]>,
    pub cached_png: Vec<u8>,
    pub decoded_rgba: Option<std::sync::Arc<image::RgbaImage>>,
}

/// Lightweight, `Arc`-backed snapshot of `BackdropLayer` for background Print Studio rendering & export.
#[derive(Clone)]
pub struct BackdropExportRef {
    pub visible: bool,
    pub opacity: f32,
    pub min_x: f64,
    pub min_y: f64,
    pub max_x: f64,
    pub max_y: f64,
    pub preview_w: usize,
    pub preview_h: usize,
    pub preview_rgb: Vec<[u8; 3]>,
    pub decoded_rgba: Option<std::sync::Arc<image::RgbaImage>>,
}

impl BackdropExportRef {
    pub fn sample_rgb(&self, wx: f64, wy: f64) -> Option<[u8; 3]> {
        if !self.visible || self.preview_w == 0 || self.preview_h == 0 {
            return None;
        }
        let span_x = self.max_x - self.min_x;
        let span_y = self.max_y - self.min_y;
        if span_x <= 1e-9_f64 || span_y <= 1e-9_f64 {
            return None;
        }
        let u = (wx - self.min_x) / span_x;
        let v = (self.max_y - wy) / span_y;
        if !(0.0_f64..=1.0_f64).contains(&u) || !(0.0_f64..=1.0_f64).contains(&v) {
            return None;
        }
        let ix = ((u * (self.preview_w - 1) as f64).round() as usize).min(self.preview_w - 1);
        let iy = ((v * (self.preview_h - 1) as f64).round() as usize).min(self.preview_h - 1);
        self.preview_rgb.get(iy * self.preview_w + ix).copied()
    }
}

impl BackdropLayer {
    pub fn to_export_ref(&self) -> BackdropExportRef {
        BackdropExportRef {
            visible: self.visible,
            opacity: self.opacity,
            min_x: self.min_x,
            min_y: self.min_y,
            max_x: self.max_x,
            max_y: self.max_y,
            preview_w: self.preview_w,
            preview_h: self.preview_h,
            preview_rgb: self.preview_rgb.clone(),
            decoded_rgba: self.decoded_rgba.as_ref().map(std::sync::Arc::clone),
        }
    }
    /// Sample RGB color at world coordinate (wx, wy) for 3D terrain draping.
    pub fn sample_rgb(&self, wx: f64, wy: f64) -> Option<[u8; 3]> {
        if !self.visible || self.preview_w == 0 || self.preview_h == 0 {
            return None;
        }
        let span_x = self.max_x - self.min_x;
        let span_y = self.max_y - self.min_y;
        if span_x <= 1e-9_f64 || span_y <= 1e-9_f64 {
            return None;
        }
        let u = (wx - self.min_x) / span_x;
        let v = (self.max_y - wy) / span_y;
        if !(0.0_f64..=1.0_f64).contains(&u) || !(0.0_f64..=1.0_f64).contains(&v) {
            return None;
        }
        let ix = ((u * (self.preview_w - 1) as f64).round() as usize).min(self.preview_w - 1);
        let iy = ((v * (self.preview_h - 1) as f64).round() as usize).min(self.preview_h - 1);
        self.preview_rgb.get(iy * self.preview_w + ix).copied()
    }

    /// Synchronize a georeferenced Backdrop (GeoTIFF / WorldFile / GeoPDF) with the active model GeoConfig & Basemap.
    /// Reproject this Backdrop's raw file bounds from `self.source_crs` into `model_geo.projection` on the fly.
    pub fn reproject_to_model(&mut self, model_geo: &GeoConfig) {
        if self.source_crs == model_geo.projection {
            self.min_x = self.raw_min_x;
            self.max_x = self.raw_max_x;
            self.min_y = self.raw_min_y;
            self.max_y = self.raw_max_y;
            return;
        }
        let src_geo = GeoConfig {
            projection: self.source_crs,
            ..*model_geo
        };
        let corners = [
            (self.raw_min_x, self.raw_min_y),
            (self.raw_max_x, self.raw_min_y),
            (self.raw_min_x, self.raw_max_y),
            (self.raw_max_x, self.raw_max_y),
        ];
        let mut nx0 = f64::INFINITY;
        let mut nx1 = f64::NEG_INFINITY;
        let mut ny0 = f64::INFINITY;
        let mut ny1 = f64::NEG_INFINITY;
        for (cx, cy) in corners {
            let (lat, lon) = src_geo.world_to_latlon(cx, cy);
            let (wx, wy) = model_geo.latlon_to_world(lat, lon);
            if wx.is_finite() && wy.is_finite() {
                nx0 = nx0.min(wx);
                nx1 = nx1.max(wx);
                ny0 = ny0.min(wy);
                ny1 = ny1.max(wy);
            }
        }
        if nx0.is_finite() && nx1 > nx0 && ny1 > ny0 {
            self.min_x = nx0;
            self.max_x = nx1;
            self.min_y = ny0;
            self.max_y = ny1;
        }
    }

    pub fn sync_with_model_geo(&mut self, model_geo: &mut GeoConfig, _model_is_empty: bool) {
        if self.geo_source == GeoSourceKind::Manual {
            return;
        }
        self.reproject_to_model(model_geo);
    }

    pub fn fit_to_bounds(&mut self, bmin_x: f64, bmin_y: f64, bmax_x: f64, bmax_y: f64) {
        let bw = (bmax_x - bmin_x).abs().max(100.0);
        let bh = (bmax_y - bmin_y).abs().max(100.0);
        let cx = (bmin_x + bmax_x) * 0.5;
        let cy = (bmin_y + bmax_y) * 0.5;

        let img_aspect = (self.img_w.max(1) as f64) / (self.img_h.max(1) as f64);
        let pad_w = bw * 1.25;
        let pad_h = bh * 1.25;

        let (w, h) = if pad_w / pad_h > img_aspect {
            (pad_h * img_aspect, pad_h)
        } else {
            (pad_w, pad_w / img_aspect)
        };
        self.min_x = cx - w * 0.5;
        self.max_x = cx + w * 0.5;
        self.min_y = cy - h * 0.5;
        self.max_y = cy + h * 0.5;
    }
}

pub struct PreparedBackdrop {
    pub id: usize,
    pub name: String,
    pub path: String,
    pub min_x: f64,
    pub min_y: f64,
    pub max_x: f64,
    pub max_y: f64,
    pub img_w: u32,
    pub img_h: u32,
    pub geo_source: GeoSourceKind,
    pub backdrop_crs: Option<MapProjection>,
    pub color_img: ColorImage,
    pub preview_w: usize,
    pub preview_h: usize,
    pub preview_rgb: Vec<[u8; 3]>,
    pub cached_png: Vec<u8>,
}

impl BackdropLayer {
    pub fn from_prepared(ctx: &Context, p: PreparedBackdrop) -> Self {
        let mut raw = Vec::with_capacity(p.color_img.pixels.len() * 4);
        for px in &p.color_img.pixels {
            raw.extend_from_slice(&px.to_array());
        }
        let decoded_rgba = image::RgbaImage::from_raw(
            p.color_img.size[0] as u32,
            p.color_img.size[1] as u32,
            raw,
        )
        .map(std::sync::Arc::new);
        let texture = ctx.load_texture(format!("backdrop_{}_{}", p.id, p.name), p.color_img, TextureOptions::LINEAR);
        Self {
            id: p.id,
            name: p.name,
            path: p.path,
            visible: true,
            opacity: 0.78_f32,
            min_x: p.min_x,
            min_y: p.min_y,
            max_x: p.max_x,
            max_y: p.max_y,
            raw_min_x: p.min_x,
            raw_min_y: p.min_y,
            raw_max_x: p.max_x,
            raw_max_y: p.max_y,
            img_w: p.img_w,
            img_h: p.img_h,
            geo_source: p.geo_source,
            source_crs: p.backdrop_crs.unwrap_or(MapProjection::Wgs84LonLat),
            expanded: false,
            texture,
            preview_w: p.preview_w,
            preview_h: p.preview_h,
            preview_rgb: p.preview_rgb,
            cached_png: p.cached_png,
            decoded_rgba,
        }
    }
}

pub fn prepare_backdrop_with_progress<F>(
    id: usize,
    path: &str,
    fallback_bounds: Option<(f64, f64, f64, f64)>,
    geo: &GeoConfig,
    max_tex_dim: Option<u32>,
    mut on_progress: F,
) -> Result<PreparedBackdrop, String>
where
    F: FnMut(f32, &str),
{
    let p = Path::new(path);
    let name = p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| path.to_string());
    let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();

    let cap = max_tex_dim.unwrap_or(8192).clamp(512, 8192);

    let (orig_w, orig_h, detected_bounds, geo_source, backdrop_crs, color_img, preview_w, preview_h, preview_rgb) =
        if ext == "tif" || ext == "tiff" {
            // Streaming chunk-by-chunk GeoTIFF / BigTIFF decoder (low RAM, supports BigTIFF!)
            load_geotiff_backdrop_streaming(path, cap, &mut on_progress)?
        } else {
            on_progress(0.10_f32, "Membaca file backdrop dari disk...");
            let raw_bytes = std::fs::read(path).map_err(|e| format!("Gagal membaca backdrop: {e}"))?;
            on_progress(0.32_f32, &format!("Decode gambar ({ext}) & membaca georeferensi..."));
            let (dyn_img, det_bounds, g_src) = if ext == "pdf" {
                load_pdf_or_geopdf(path, &raw_bytes, geo)?
            } else {
                let img = image::load_from_memory(&raw_bytes)
                    .map_err(|e| format!("Gagal decode gambar ({ext}): {e}"))?;
                let (ow, oh) = (img.width(), img.height());
                if let Some(b) = parse_world_file_bounds(p, ow, oh) {
                    (img, Some(b), GeoSourceKind::WorldFile)
                } else {
                    (img, None, GeoSourceKind::Manual)
                }
            };
            let (ow, oh) = (dyn_img.width().max(1), dyn_img.height().max(1));
            on_progress(0.68_f32, "Menyesuaikan ukuran tekstur untuk GPU...");
            let final_img = if ow > cap || oh > cap {
                dyn_img.resize(cap, cap, image::imageops::FilterType::Triangle)
            } else {
                dyn_img
            };
            on_progress(0.84_f32, "Menyiapkan preview 3D & buffer RGBA...");
            let preview_img = final_img.resize(256, 256, image::imageops::FilterType::Triangle).to_rgb8();
            let (pw, ph) = (preview_img.width() as usize, preview_img.height() as usize);
            let prgb: Vec<[u8; 3]> = preview_img.as_raw().as_chunks::<3>().0.to_vec();
            let rgba = final_img.to_rgba8();
            let (tw, th) = (rgba.width() as usize, rgba.height() as usize);
            let cimg = ColorImage::from_rgba_unmultiplied([tw, th], rgba.as_raw());
            let bcrs = det_bounds.and_then(|(x0, y0, x1, y1)| infer_crs_from_bounds(x0, y0, x1, y1));
            (ow, oh, det_bounds, g_src, bcrs, cimg, pw, ph, prgb)
        };

    let (mut min_x, mut min_y, mut max_x, mut max_y) = (0.0_f64, 0.0_f64, orig_w as f64, orig_h as f64);
    if let Some((x0, y0, x1, y1)) = detected_bounds {
        min_x = x0.min(x1);
        max_x = x0.max(x1);
        min_y = y0.min(y1);
        max_y = y0.max(y1);
    } else if let Some((fx0, fy0, fx1, fy1)) = fallback_bounds {
        let bw = (fx1 - fx0).abs().max(100.0_f64);
        let bh = (fy1 - fy0).abs().max(100.0_f64);
        let cx = (fx0 + fx1) * 0.5_f64;
        let cy = (fy0 + fy1) * 0.5_f64;
        let img_aspect = (orig_w as f64) / (orig_h as f64);
        let (w, h) = if (bw * 1.25) / (bh * 1.25) > img_aspect {
            (bh * 1.25 * img_aspect, bh * 1.25)
        } else {
            (bw * 1.25, bw * 1.25 / img_aspect)
        };
        min_x = cx - w * 0.5;
        max_x = cx + w * 0.5;
        min_y = cy - h * 0.5;
        max_y = cy + h * 0.5;
    }

    on_progress(0.92_f32, "Menyimpan cache PNG cepat untuk proyek...");
    let cached_png = encode_color_image_png(&color_img);
    on_progress(0.96_f32, "Mengunggah tekstur ke GPU...");
    Ok(PreparedBackdrop {
        id,
        name,
        path: path.to_string(),
        min_x,
        min_y,
        max_x,
        max_y,
        img_w: orig_w,
        img_h: orig_h,
        geo_source,
        backdrop_crs,
        color_img,
        preview_w,
        preview_h,
        preview_rgb,
        cached_png,
    })
}

fn parse_world_file_bounds(img_path: &Path, w: u32, h: u32) -> Option<(f64, f64, f64, f64)> {
    let ext = img_path.extension()?.to_str()?.to_lowercase();
    let mut candidates = Vec::new();
    match ext.as_str() {
        "tif" | "tiff" => {
            candidates.push(img_path.with_extension("tfw"));
            candidates.push(img_path.with_extension("tifw"));
        }
        "jpg" | "jpeg" => {
            candidates.push(img_path.with_extension("jgw"));
            candidates.push(img_path.with_extension("jpgw"));
        }
        "png" => {
            candidates.push(img_path.with_extension("pgw"));
            candidates.push(img_path.with_extension("pngw"));
        }
        _ => {}
    }
    candidates.push(img_path.with_extension("wld"));

    for cand in candidates {
        if let Ok(text) = std::fs::read_to_string(&cand) {
            let nums: Vec<f64> = text
                .lines()
                .filter_map(|l| l.trim().parse::<f64>().ok())
                .collect();
            if nums.len() >= 6 {
                let (a, d, b, e, c, f) = (nums[0], nums[1], nums[2], nums[3], nums[4], nums[5]);
                let wf = w as f64;
                let hf = h as f64;
                let x0 = c - 0.5 * a - 0.5 * b;
                let y0 = f - 0.5 * d - 0.5 * e;
                let corners = [
                    (x0, y0),
                    (x0 + a * wf, y0 + d * wf),
                    (x0 + b * hf, y0 + e * hf),
                    (x0 + a * wf + b * hf, y0 + d * wf + e * hf),
                ];
                let min_x = corners.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
                let max_x = corners.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
                let min_y = corners.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
                let max_y = corners.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
                if min_x.is_finite() && max_x > min_x && max_y > min_y {
                    return Some((min_x, min_y, max_x, max_y));
                }
            }
        }
    }
    None
}

#[allow(dead_code)]
fn parse_geotiff_bounds(bytes: &[u8], w: u32, h: u32) -> Option<(f64, f64, f64, f64)> {
    if bytes.len() < 16 {
        return None;
    }
    let le = match &bytes[0..2] {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let read_u16 = |off: usize| -> Option<u16> {
        let s = bytes.get(off..off + 2)?;
        Some(if le { u16::from_le_bytes([s[0], s[1]]) } else { u16::from_be_bytes([s[0], s[1]]) })
    };
    let read_u32 = |off: usize| -> Option<u32> {
        let s = bytes.get(off..off + 4)?;
        Some(if le { u32::from_le_bytes([s[0], s[1], s[2], s[3]]) } else { u32::from_be_bytes([s[0], s[1], s[2], s[3]]) })
    };
    let read_f64 = |off: usize| -> Option<f64> {
        let s = bytes.get(off..off + 8)?;
        let arr: [u8; 8] = s.try_into().ok()?;
        Some(if le { f64::from_le_bytes(arr) } else { f64::from_be_bytes(arr) })
    };

    if read_u16(2)? != 42 {
        return None;
    }
    let ifd_off = read_u32(4)? as usize;
    let entry_count = read_u16(ifd_off)? as usize;

    let mut pixel_scale: Option<Vec<f64>> = None;
    let mut tiepoints: Option<Vec<f64>> = None;
    let mut transform: Option<Vec<f64>> = None;

    for i in 0..entry_count {
        let eoff = ifd_off + 2 + i * 12;
        let tag = read_u16(eoff)?;
        let ftype = read_u16(eoff + 2)?;
        let count = read_u32(eoff + 4)? as usize;
        let val_off = read_u32(eoff + 8)? as usize;

        if matches!(tag, 33550 | 33922 | 34264) && ftype == 12 && count <= 256 {
            let mut vals = Vec::with_capacity(count);
            for k in 0..count {
                if let Some(v) = read_f64(val_off + k * 8) {
                    vals.push(v);
                }
            }
            match tag {
                33550 => pixel_scale = Some(vals),
                33922 => tiepoints = Some(vals),
                34264 => transform = Some(vals),
                _ => {}
            }
        }
    }

    let wf = w as f64;
    let hf = h as f64;

    if let Some(m) = transform {
        if m.len() >= 16 {
            let corners = [(0.0, 0.0), (wf, 0.0), (0.0, hf), (wf, hf)];
            let mut min_x = f64::INFINITY;
            let mut max_x = f64::NEG_INFINITY;
            let mut min_y = f64::INFINITY;
            let mut max_y = f64::NEG_INFINITY;
            for (ci, cj) in corners {
                let wx = m[0] * ci + m[1] * cj + m[3];
                let wy = m[4] * ci + m[5] * cj + m[7];
                min_x = min_x.min(wx);
                max_x = max_x.max(wx);
                min_y = min_y.min(wy);
                max_y = max_y.max(wy);
            }
            if min_x.is_finite() && max_x > min_x && max_y > min_y {
                return Some((min_x, min_y, max_x, max_y));
            }
        }
    }

    if let (Some(scale), Some(tp)) = (pixel_scale, tiepoints) {
        if scale.len() >= 2 && tp.len() >= 6 && scale[0].abs() > 0.0 && scale[1].abs() > 0.0 {
            let (sx, sy) = (scale[0], scale[1]);
            let (ti, tj, tx, ty) = (tp[0], tp[1], tp[3], tp[4]);
            let x_left = tx - ti * sx;
            let y_top = ty + tj * sy;
            let x_right = x_left + wf * sx;
            let y_bottom = y_top - hf * sy;
            let min_x = x_left.min(x_right);
            let max_x = x_left.max(x_right);
            let min_y = y_bottom.min(y_top);
            let max_y = y_bottom.max(y_top);
            if min_x.is_finite() && max_x > min_x && max_y > min_y {
                return Some((min_x, min_y, max_x, max_y));
            }
        }
    }

    None
}

type PdfRasterResult = Result<(image::DynamicImage, Option<(f64, f64, f64, f64)>, GeoSourceKind), String>;

fn load_pdf_or_geopdf(
    path: &str,
    bytes: &[u8],
    geo: &GeoConfig,
) -> PdfRasterResult {
    let geo_bounds = parse_geopdf_bounds(bytes, geo);
    let geo_src = if geo_bounds.is_some() {
        GeoSourceKind::GeoPdf
    } else {
        GeoSourceKind::Manual
    };

    if let Some(img) = extract_largest_pdf_image(bytes) {
        return Ok((img, geo_bounds, geo_src));
    }

    if let Some(img) = render_pdf_via_cli_fallback(path) {
        return Ok((img, geo_bounds, geo_src));
    }

    Err("PDF tidak memiliki gambar raster tersemat (vector-only PDF) dan `pdftoppm`/`mutool` tidak ditemukan di PATH. Ekspor PDF ke PNG/TIFF atau GeoPDF raster terlebih dahulu.".into())
}

fn parse_geopdf_bounds(bytes: &[u8], geo: &GeoConfig) -> Option<(f64, f64, f64, f64)> {
    if let Some(pos) = bytes.windows(5).position(|w| w == b"/GPTS") {
        let end = bytes.len().min(pos + 600);
        let slice = String::from_utf8_lossy(&bytes[pos + 5..end]);
        if let (Some(lb), Some(rb)) = (slice.find('['), slice.find(']')) {
            if rb > lb {
                let nums: Vec<f64> = slice[lb + 1..rb]
                    .split_whitespace()
                    .filter_map(|s| s.parse::<f64>().ok())
                    .collect();
                if nums.len() >= 8 {
                    let mut min_x = f64::INFINITY;
                    let mut max_x = f64::NEG_INFINITY;
                    let mut min_y = f64::INFINITY;
                    let mut max_y = f64::NEG_INFINITY;
                    for pair in nums.as_chunks::<2>().0 {
                        let (lat, lon) = (pair[0], pair[1]);
                        if lat.abs() <= 90.0 && lon.abs() <= 180.0 {
                            let (wx, wy) = geo.latlon_to_world(lat, lon);
                            min_x = min_x.min(wx);
                            max_x = max_x.max(wx);
                            min_y = min_y.min(wy);
                            max_y = max_y.max(wy);
                        }
                    }
                    if min_x.is_finite() && max_x > min_x && max_y > min_y {
                        return Some((min_x, min_y, max_x, max_y));
                    }
                }
            }
        }
    }
    None
}

fn extract_largest_pdf_image(bytes: &[u8]) -> Option<image::DynamicImage> {
    let mut best: Option<(u64, image::DynamicImage)> = None;
    let needle = b"stream";
    let end_needle = b"endstream";
    let mut pos = 0usize;

    while let Some(rel) = find_subslice(&bytes[pos..], needle) {
        let s_idx = pos + rel;
        if s_idx >= 3 && &bytes[s_idx - 3..s_idx] == b"end" {
            pos = s_idx + 6;
            continue;
        }
        let dict_start = s_idx.saturating_sub(700);
        let header = String::from_utf8_lossy(&bytes[dict_start..s_idx]);
        let mut data_start = s_idx + 6;
        if bytes.get(data_start) == Some(&b'\r') {
            data_start += 1;
        }
        if bytes.get(data_start) == Some(&b'\n') {
            data_start += 1;
        }

        let Some(end_rel) = find_subslice(&bytes[data_start..], end_needle) else { break };
        let data_end = data_start + end_rel;
        pos = data_end + end_needle.len();

        if !(header.contains("/Image") && header.contains("/Subtype")) {
            continue;
        }
        let stream = &bytes[data_start..data_end];

        if header.contains("/DCTDecode") {
            if let Ok(img) = image::load_from_memory(stream) {
                let area = (img.width() as u64) * (img.height() as u64);
                if best.as_ref().map(|(a, _)| area > *a).unwrap_or(true) {
                    best = Some((area, img));
                }
            }
            continue;
        }

        if header.contains("/FlateDecode") {
            let w = parse_pdf_int(&header, "/Width").unwrap_or(0) as u32;
            let h = parse_pdf_int(&header, "/Height").unwrap_or(0) as u32;
            if w == 0 || h == 0 || w > 12000 || h > 12000 {
                continue;
            }
            // Guard against decompression bombs: cap expanded bytes to expected RGBA + 16 bytes
            let max_bytes = (w as u64).saturating_mul(h as u64).saturating_mul(4).saturating_add(16);
            let decoder = ZlibDecoder::new(stream);
            let mut raw = Vec::new();
            if decoder.take(max_bytes + 1).read_to_end(&mut raw).is_ok() && (raw.len() as u64) <= max_bytes {
                let pixels = (w as usize) * (h as usize);
                if raw.len() >= pixels * 3 && header.contains("/DeviceRGB") {
                    if let Some(rgb) = image::RgbImage::from_raw(w, h, raw[..pixels * 3].to_vec()) {
                        let area = (w as u64) * (h as u64);
                        if best.as_ref().map(|(a, _)| area > *a).unwrap_or(true) {
                            best = Some((area, image::DynamicImage::ImageRgb8(rgb)));
                        }
                    }
                } else if raw.len() >= pixels && header.contains("/DeviceGray") {
                    if let Some(gray) = image::GrayImage::from_raw(w, h, raw[..pixels].to_vec()) {
                        let area = (w as u64) * (h as u64);
                        if best.as_ref().map(|(a, _)| area > *a).unwrap_or(true) {
                            best = Some((area, image::DynamicImage::ImageLuma8(gray)));
                        }
                    }
                }
            }
        }
    }

    best.map(|(_, img)| img)
}

fn render_pdf_via_cli_fallback(path: &str) -> Option<image::DynamicImage> {
    let temp_dir = tempfile::Builder::new().prefix("waterust_pdf_").tempdir().ok()?;
    let out_prefix = temp_dir.path().join("page");
    let out_png = temp_dir.path().join("page.png");

    // Use `--` before input path so filenames starting with `-` cannot inject CLI flags
    let ok1 = std::process::Command::new("pdftoppm")
        .args(["-png", "-r", "150", "-singlefile", "--", path])
        .arg(&out_prefix)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if ok1 {
        if let Some(img) = std::fs::read(&out_png).ok().and_then(|b| image::load_from_memory(&b).ok()) {
            return Some(img);
        }
    }

    let ok2 = std::process::Command::new("mutool")
        .args(["draw", "-r", "150", "-o"])
        .arg(&out_png)
        .args(["--", path, "1"])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if ok2 {
        std::fs::read(&out_png).ok().and_then(|b| image::load_from_memory(&b).ok())
    } else {
        None
    }
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn parse_pdf_int(dict: &str, key: &str) -> Option<i64> {
    let idx = dict.rfind(key)?;
    let rest = dict[idx + key.len()..].trim_start();
    let token = rest
        .split(|c: char| !c.is_ascii_digit() && c != '-')
        .next()?;
    token.parse::<i64>().ok()
}


#[allow(clippy::type_complexity)]
fn load_geotiff_backdrop_streaming<F>(
    path: &str,
    max_tex: u32,
    on_progress: &mut F,
) -> Result<
    (
        u32,
        u32,
        Option<(f64, f64, f64, f64)>,
        GeoSourceKind,
        Option<MapProjection>,
        ColorImage,
        usize,
        usize,
        Vec<[u8; 3]>,
    ),
    String,
>
where
    F: FnMut(f32, &str),
{
    on_progress(0.06_f32, "Membuka header GeoTIFF / BigTIFF (streaming)...");
    let file = File::open(path).map_err(|e| format!("Gagal membuka GeoTIFF: {e}"))?;
    let reader = BufReader::with_capacity(256 * 1024, file);
    let mut dec = Decoder::new(reader)
        .map_err(|e| format!("Gagal decode GeoTIFF/BigTIFF: {e}"))?
        .with_limits(tiff::decoder::Limits::unlimited());

    let (w_u32, h_u32) = dec.dimensions().map_err(|e| format!("Dimensi TIFF tidak valid: {e}"))?;
    let (orig_w, orig_h) = (w_u32 as usize, h_u32 as usize);
    if orig_w == 0 || orig_h == 0 {
        return Err("Dimensi GeoTIFF nol.".into());
    }

    let p = Path::new(path);
    let (detected_bounds, geo_source) =
        if let Some(b) = parse_geotiff_bounds_from_decoder(&mut dec, w_u32, h_u32) {
            (Some(b), GeoSourceKind::GeoTiff)
        } else if let Some(b) = parse_sidecar_world_file(p, w_u32, h_u32) {
            (Some(b), GeoSourceKind::WorldFile)
        } else if let Some(b) = parse_aux_xml_bounds(p, w_u32, h_u32) {
            (Some(b), GeoSourceKind::GeoTiff)
        } else {
            (None, GeoSourceKind::Manual)
        };

    let backdrop_crs = parse_geotiff_crs_from_decoder(&mut dec)
        .or_else(|| parse_prj_sidecar_crs(p))
        .or_else(|| detected_bounds.and_then(|(x0, y0, x1, y1)| infer_crs_from_bounds(x0, y0, x1, y1)));

    let scale = (orig_w.max(orig_h) as f64 / max_tex.max(512) as f64).max(1.0_f64);
    let tw = ((orig_w as f64 / scale).round() as usize).clamp(1, orig_w);
    let th = ((orig_h as f64 / scale).round() as usize).clamp(1, orig_h);

    let (cw_u32, ch_u32) = dec.chunk_dimensions();
    let chunk_w = (cw_u32 as usize).max(1);
    let chunk_h = (ch_u32 as usize).max(1);
    let chunks_x = orig_w.div_ceil(chunk_w);
    let chunks_y = orig_h.div_ceil(chunk_h);
    let total_chunks = (chunks_x * chunks_y).max(1);

    let src_x_for: Vec<usize> = (0..tw)
        .map(|gx| {
            if tw <= 1 {
                0
            } else {
                (((gx as f64) * ((orig_w - 1) as f64) / ((tw - 1) as f64)).round() as usize).min(orig_w - 1)
            }
        })
        .collect();
    let src_y_for: Vec<usize> = (0..th)
        .map(|gy| {
            if th <= 1 {
                0
            } else {
                (((gy as f64) * ((orig_h - 1) as f64) / ((th - 1) as f64)).round() as usize).min(orig_h - 1)
            }
        })
        .collect();

    let mut rgba = vec![0u8; tw * th * 4];
    let report_every = (total_chunks / 35).max(1);
    let mut chunk_idx: u32 = 0;

    for cy in 0..chunks_y {
        let y0 = cy * chunk_h;
        let y1 = (y0 + chunk_h).min(orig_h);
        let gy_start = src_y_for.partition_point(|&sy| sy < y0);
        let gy_end = src_y_for.partition_point(|&sy| sy < y1);

        for cx in 0..chunks_x {
            let x0 = cx * chunk_w;
            let x1 = (x0 + chunk_w).min(orig_w);

            if (chunk_idx as usize).is_multiple_of(report_every) {
                let frac = 0.08_f32 + 0.76_f32 * (chunk_idx as f32 / total_chunks as f32);
                on_progress(
                    frac,
                    &format!("Streaming GeoTIFF ({orig_w}x{orig_h} -> {tw}x{th}) · chunk {}/{total_chunks}...", chunk_idx + 1),
                );
            }

            let gx_start = src_x_for.partition_point(|&sx| sx < x0);
            let gx_end = src_x_for.partition_point(|&sx| sx < x1);

            if gy_start < gy_end && gx_start < gx_end {
                let (actual_cw_u32, actual_ch_u32) = dec.chunk_data_dimensions(chunk_idx);
                let actual_cw = (actual_cw_u32 as usize).max(1);
                let actual_ch = (actual_ch_u32 as usize).max(1);
                let chunk_pixels = (actual_cw * actual_ch).max(1);

                let chunk = dec
                    .read_chunk(chunk_idx)
                    .map_err(|e| format!("Gagal membaca chunk GeoTIFF #{chunk_idx}: {e}"))?;

                let sample_rgba = |local_idx: usize| -> [u8; 4] {
                    match &chunk {
                        DecodingResult::U8(v) => {
                            let spp = (v.len() / chunk_pixels).max(1);
                            let base = local_idx.saturating_mul(spp);
                            if spp >= 4 {
                                [
                                    v.get(base).copied().unwrap_or(0),
                                    v.get(base + 1).copied().unwrap_or(0),
                                    v.get(base + 2).copied().unwrap_or(0),
                                    v.get(base + 3).copied().unwrap_or(255),
                                ]
                            } else if spp == 3 {
                                [
                                    v.get(base).copied().unwrap_or(0),
                                    v.get(base + 1).copied().unwrap_or(0),
                                    v.get(base + 2).copied().unwrap_or(0),
                                    255,
                                ]
                            } else if spp == 2 {
                                let g = v.get(base).copied().unwrap_or(0);
                                [g, g, g, v.get(base + 1).copied().unwrap_or(255)]
                            } else {
                                let g = v.get(base).copied().unwrap_or(0);
                                [g, g, g, 255]
                            }
                        }
                        DecodingResult::U16(v) => {
                            let spp = (v.len() / chunk_pixels).max(1);
                            let base = local_idx.saturating_mul(spp);
                            let to8 = |x: u16| (x >> 8) as u8;
                            if spp >= 4 {
                                [
                                    to8(v.get(base).copied().unwrap_or(0)),
                                    to8(v.get(base + 1).copied().unwrap_or(0)),
                                    to8(v.get(base + 2).copied().unwrap_or(0)),
                                    to8(v.get(base + 3).copied().unwrap_or(u16::MAX)),
                                ]
                            } else if spp == 3 {
                                [
                                    to8(v.get(base).copied().unwrap_or(0)),
                                    to8(v.get(base + 1).copied().unwrap_or(0)),
                                    to8(v.get(base + 2).copied().unwrap_or(0)),
                                    255,
                                ]
                            } else {
                                let g = to8(v.get(base).copied().unwrap_or(0));
                                [g, g, g, 255]
                            }
                        }
                        DecodingResult::F32(v) => {
                            let spp = (v.len() / chunk_pixels).max(1);
                            let base = local_idx.saturating_mul(spp);
                            let to8 = |x: f32| {
                                if !x.is_finite() { 0 }
                                else if x <= 1.0_f32 && x >= 0.0_f32 { (x * 255.0_f32) as u8 }
                                else { x.clamp(0.0_f32, 255.0_f32) as u8 }
                            };
                            if spp >= 3 {
                                [
                                    to8(v.get(base).copied().unwrap_or(0.0_f32)),
                                    to8(v.get(base + 1).copied().unwrap_or(0.0_f32)),
                                    to8(v.get(base + 2).copied().unwrap_or(0.0_f32)),
                                    255,
                                ]
                            } else {
                                let g = to8(v.get(base).copied().unwrap_or(0.0_f32));
                                [g, g, g, 255]
                            }
                        }
                        _ => [180, 180, 180, 255],
                    }
                };

                for gy in gy_start..gy_end {
                    let ly = (src_y_for[gy] - y0).min(actual_ch - 1);
                    let row_off = ly * actual_cw;
                    let out_row = gy * tw * 4;
                    for gx in gx_start..gx_end {
                        let lx = (src_x_for[gx] - x0).min(actual_cw - 1);
                        let px = sample_rgba(row_off + lx);
                        let o = out_row + gx * 4;
                        rgba[o..o + 4].copy_from_slice(&px);
                    }
                }
            }
            chunk_idx += 1;
        }
    }

    on_progress(0.88_f32, "Menyiapkan preview 3D & tekstur GPU...");
    let pw = tw.min(256);
    let ph = th.min(256);
    let mut prgb = Vec::with_capacity(pw * ph);
    for py in 0..ph {
        let sy = ((py * (th - 1)) / ph.saturating_sub(1).max(1)).min(th - 1);
        for px in 0..pw {
            let sx = ((px * (tw - 1)) / pw.saturating_sub(1).max(1)).min(tw - 1);
            let o = (sy * tw + sx) * 4;
            prgb.push([rgba[o], rgba[o + 1], rgba[o + 2]]);
        }
    }

    let color_img = ColorImage::from_rgba_unmultiplied([tw, th], &rgba);
    Ok((w_u32, h_u32, detected_bounds, geo_source, backdrop_crs, color_img, pw, ph, prgb))
}


#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BackdropCacheData {
    pub id: usize,
    pub name: String,
    pub path: String,
    pub visible: bool,
    pub opacity: f32,
    pub min_x: f64,
    pub min_y: f64,
    pub max_x: f64,
    pub max_y: f64,
    pub raw_min_x: f64,
    pub raw_min_y: f64,
    pub raw_max_x: f64,
    pub raw_max_y: f64,
    pub img_w: u32,
    pub img_h: u32,
    pub geo_source: GeoSourceKind,
    pub source_crs: MapProjection,
    pub png_b64: String,
}

impl BackdropLayer {
    pub fn to_cache(&self) -> BackdropCacheData {
        BackdropCacheData {
            id: self.id,
            name: self.name.clone(),
            path: self.path.clone(),
            visible: self.visible,
            opacity: self.opacity,
            min_x: self.min_x,
            min_y: self.min_y,
            max_x: self.max_x,
            max_y: self.max_y,
            raw_min_x: self.raw_min_x,
            raw_min_y: self.raw_min_y,
            raw_max_x: self.raw_max_x,
            raw_max_y: self.raw_max_y,
            img_w: self.img_w,
            img_h: self.img_h,
            geo_source: self.geo_source,
            source_crs: self.source_crs,
            png_b64: crate::io::project::b64_encode(&self.cached_png),
        }
    }

    pub fn from_cache(ctx: &Context, c: BackdropCacheData) -> Option<Self> {
        let png_bytes = crate::io::project::b64_decode(&c.png_b64)?;
        let img = image::load_from_memory(&png_bytes).ok()?;
        let preview_img = img.resize(256, 256, image::imageops::FilterType::Triangle).to_rgb8();
        let (pw, ph) = (preview_img.width() as usize, preview_img.height() as usize);
        let prgb: Vec<[u8; 3]> = preview_img.as_raw().chunks_exact(3).map(|px| [px[0], px[1], px[2]]).collect();
        let rgba = img.to_rgba8();
        let (tw, th) = (rgba.width() as usize, rgba.height() as usize);
        let color_img = ColorImage::from_rgba_unmultiplied([tw, th], rgba.as_raw());
        let texture = ctx.load_texture(format!("backdrop_{}_{}", c.id, c.name), color_img, TextureOptions::LINEAR);
        Some(Self {
            id: c.id,
            name: c.name,
            path: c.path,
            visible: c.visible,
            opacity: c.opacity,
            min_x: c.min_x,
            min_y: c.min_y,
            max_x: c.max_x,
            max_y: c.max_y,
            raw_min_x: c.raw_min_x,
            raw_min_y: c.raw_min_y,
            raw_max_x: c.raw_max_x,
            raw_max_y: c.raw_max_y,
            img_w: c.img_w,
            img_h: c.img_h,
            geo_source: c.geo_source,
            source_crs: c.source_crs,
            expanded: false,
            texture,
            preview_w: pw,
            preview_h: ph,
            preview_rgb: prgb,
            cached_png: png_bytes,
            decoded_rgba: Some(std::sync::Arc::new(rgba)),
        })
    }
}

fn encode_color_image_png(cimg: &ColorImage) -> Vec<u8> {
    let w = cimg.size[0] as u32;
    let h = cimg.size[1] as u32;
    let mut raw = Vec::with_capacity(cimg.pixels.len() * 4);
    for p in &cimg.pixels {
        raw.extend_from_slice(&p.to_array());
    }
    if let Some(rgba) = image::RgbaImage::from_raw(w, h, raw) {
        let mut buf = Cursor::new(Vec::new());
        if rgba.write_to(&mut buf, image::ImageFormat::Png).is_ok() {
            return buf.into_inner();
        }
    }
    Vec::new()
}
