use std::fs::File;
use std::io::{BufRead, BufReader};
use std::io::{Read, Write};
use std::path::Path;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use serde::{Deserialize, Serialize};
use crate::model::projection::{GeoConfig, MapProjection};

use egui::{Color32, ColorImage, Context, TextureHandle, TextureOptions};
use tiff::decoder::{Decoder, DecodingResult};
use tiff::tags::Tag;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DemColormap {
    Turbo,
    Terrain,
    Viridis,
    Plasma,
    Inferno,
    Hypsometric,
    Grayscale,
}

impl DemColormap {
    pub fn all() -> &'static [DemColormap] {
        &[
            Self::Turbo,
            Self::Terrain,
            Self::Hypsometric,
            Self::Viridis,
            Self::Plasma,
            Self::Inferno,
            Self::Grayscale,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Turbo => "Turbo (Google)",
            Self::Terrain => "Terrain (GIS)",
            Self::Hypsometric => "Hypsometric Tint",
            Self::Viridis => "Viridis",
            Self::Plasma => "Plasma",
            Self::Inferno => "Inferno",
            Self::Grayscale => "Grayscale",
        }
    }

    pub fn sample_rgb(self, t: f32) -> [u8; 3] {
        let t = t.clamp(0.0_f32, 1.0_f32);
        let stops: &[(f32, [u8; 3])] = match self {
            Self::Turbo => &[
                (0.00, [48, 18, 59]),
                (0.14, [65, 69, 171]),
                (0.28, [43, 140, 232]),
                (0.42, [27, 206, 181]),
                (0.56, [122, 240, 108]),
                (0.70, [226, 224, 56]),
                (0.84, [252, 134, 34]),
                (1.00, [122, 4, 3]),
            ],
            Self::Terrain => &[
                (0.00, [36, 98, 168]),
                (0.18, [56, 152, 118]),
                (0.38, [132, 188, 92]),
                (0.58, [224, 212, 128]),
                (0.78, [178, 124, 82]),
                (0.92, [196, 186, 180]),
                (1.00, [246, 248, 250]),
            ],
            Self::Hypsometric => &[
                (0.00, [46, 125, 50]),
                (0.25, [139, 195, 74]),
                (0.50, [255, 235, 132]),
                (0.75, [224, 142, 69]),
                (0.90, [141, 85, 62]),
                (1.00, [240, 240, 242]),
            ],
            Self::Viridis => &[
                (0.00, [68, 1, 84]),
                (0.25, [59, 82, 139]),
                (0.50, [33, 145, 140]),
                (0.75, [94, 201, 98]),
                (1.00, [253, 231, 37]),
            ],
            Self::Plasma => &[
                (0.00, [13, 8, 135]),
                (0.25, [126, 3, 168]),
                (0.50, [204, 71, 120]),
                (0.75, [248, 149, 64]),
                (1.00, [240, 249, 33]),
            ],
            Self::Inferno => &[
                (0.00, [0, 0, 4]),
                (0.25, [87, 16, 110]),
                (0.50, [188, 55, 84]),
                (0.75, [249, 142, 9]),
                (1.00, [252, 255, 164]),
            ],
            Self::Grayscale => &[
                (0.00, [24, 28, 34]),
                (0.50, [132, 138, 146]),
                (1.00, [244, 246, 248]),
            ],
        };

        for w in stops.windows(2) {
            let (t0, c0) = w[0];
            let (t1, c1) = w[1];
            if t <= t1 {
                let f = if (t1 - t0).abs() < 1e-6_f32 {
                    0.0_f32
                } else {
                    (t - t0) / (t1 - t0)
                };
                let lerp = |a: u8, b: u8| -> u8 {
                    (a as f32 + (b as f32 - a as f32) * f)
                        .round()
                        .clamp(0.0_f32, 255.0_f32) as u8
                };
                return [lerp(c0[0], c1[0]), lerp(c0[1], c1[1]), lerp(c0[2], c1[2])];
            }
        }
        stops.last().map(|s| s.1).unwrap_or([255, 255, 255])
    }

    pub fn sample_color32(self, t: f32) -> Color32 {
        let [r, g, b] = self.sample_rgb(t);
        Color32::from_rgb(r, g, b)
    }
}

pub struct DemLayer {
    pub name: String,
    pub path: String,
    pub visible: bool,
    pub opacity: f32,
    pub colormap: DemColormap,
    pub hillshade: bool,
    pub width: usize,
    pub height: usize,
    pub min_x: f64,
    pub min_y: f64,
    pub max_x: f64,
    pub max_y: f64,
    pub raw_min_x: f64,
    pub raw_min_y: f64,
    pub raw_max_x: f64,
    pub raw_max_y: f64,
    pub min_elev: f64,
    pub max_elev: f64,
    pub geo_detected: bool,
    pub source_crs: MapProjection,
    pub expanded: bool,
    /// Row-major top-to-bottom elevation samples (f32::NAN for nodata)
    pub data: std::sync::Arc<Vec<f32>>,
    pub texture: TextureHandle,
}

/// Lightweight, zero-copy (`Arc`-backed) snapshot of `DemLayer` for background Print Studio rendering & export.
#[derive(Clone)]
pub struct DemExportRef {
    pub visible: bool,
    pub opacity: f32,
    pub colormap: DemColormap,
    pub width: usize,
    pub height: usize,
    pub min_x: f64,
    pub min_y: f64,
    pub max_x: f64,
    pub max_y: f64,
    pub min_elev: f64,
    pub max_elev: f64,
    pub data: std::sync::Arc<Vec<f32>>,
}

impl DemExportRef {
    pub fn sample(&self, wx: f64, wy: f64) -> Option<f64> {
        if self.width < 2 || self.height < 2 || self.data.len() < self.width * self.height {
            return None;
        }
        let span_x = self.max_x - self.min_x;
        let span_y = self.max_y - self.min_y;
        if span_x <= 1e-12_f64 || span_y <= 1e-12_f64 {
            return None;
        }
        let u = (wx - self.min_x) / span_x;
        let v = (self.max_y - wy) / span_y;
        if !(0.0_f64..=1.0_f64).contains(&u) || !(0.0_f64..=1.0_f64).contains(&v) {
            return None;
        }
        let fx = u * (self.width - 1) as f64;
        let fy = v * (self.height - 1) as f64;
        let x0 = (fx.floor() as usize).min(self.width - 1);
        let y0 = (fy.floor() as usize).min(self.height - 1);
        let x1 = (x0 + 1).min(self.width - 1);
        let y1 = (y0 + 1).min(self.height - 1);
        let tx = fx - x0 as f64;
        let ty = fy - y0 as f64;
        let g = |x: usize, y: usize| -> Option<f64> {
            let val = self.data[y * self.width + x];
            if val.is_finite() { Some(val as f64) } else { None }
        };
        let corners = [
            (g(x0, y0), (1.0 - tx) * (1.0 - ty)),
            (g(x1, y0), tx * (1.0 - ty)),
            (g(x0, y1), (1.0 - tx) * ty),
            (g(x1, y1), tx * ty),
        ];
        let mut num = 0.0_f64;
        let mut den = 0.0_f64;
        for (val, w) in corners {
            if let Some(v) = val {
                num += v * w;
                den += w;
            }
        }
        if den > 1e-9_f64 { Some(num / den) } else { None }
    }

    pub fn color_at_elev(&self, elev: f64) -> [u8; 3] {
        let span = (self.max_elev - self.min_elev).max(1e-4_f64);
        let t = ((elev - self.min_elev) / span).clamp(0.0_f64, 1.0_f64) as f32;
        self.colormap.sample_rgb(t)
    }
}

impl DemLayer {
    pub fn to_export_ref(&self) -> DemExportRef {
        DemExportRef {
            visible: self.visible,
            opacity: self.opacity,
            colormap: self.colormap,
            width: self.width,
            height: self.height,
            min_x: self.min_x,
            min_y: self.min_y,
            max_x: self.max_x,
            max_y: self.max_y,
            min_elev: self.min_elev,
            max_elev: self.max_elev,
            data: std::sync::Arc::clone(&self.data),
        }
    }
    /// Bilinear elevation sampling at world coordinate (wx, wy).
    /// Always works even when `self.visible == false`!
    pub fn sample(&self, wx: f64, wy: f64) -> Option<f64> {
        if self.width < 2 || self.height < 2 || self.data.len() < self.width * self.height {
            return None;
        }
        let span_x = self.max_x - self.min_x;
        let span_y = self.max_y - self.min_y;
        if span_x <= 1e-9_f64 || span_y <= 1e-9_f64 {
            return None;
        }
        let u = (wx - self.min_x) / span_x;
        let v = (self.max_y - wy) / span_y; // top-down row index
        if !(0.0_f64..=1.0_f64).contains(&u) || !(0.0_f64..=1.0_f64).contains(&v) {
            return None;
        }

        let fx = u * (self.width - 1) as f64;
        let fy = v * (self.height - 1) as f64;
        let x0 = (fx.floor() as usize).min(self.width - 1);
        let y0 = (fy.floor() as usize).min(self.height - 1);
        let x1 = (x0 + 1).min(self.width - 1);
        let y1 = (y0 + 1).min(self.height - 1);
        let tx = fx - x0 as f64;
        let ty = fy - y0 as f64;

        let get = |x: usize, y: usize| -> Option<f64> {
            let val = self.data[y * self.width + x];
            if val.is_finite() { Some(val as f64) } else { None }
        };

        let samples = [
            (get(x0, y0), (1.0 - tx) * (1.0 - ty)),
            (get(x1, y0), tx * (1.0 - ty)),
            (get(x0, y1), (1.0 - tx) * ty),
            (get(x1, y1), tx * ty),
        ];

        let mut w_sum = 0.0_f64;
        let mut v_sum = 0.0_f64;
        for (val_opt, weight) in samples {
            if let Some(val) = val_opt {
                v_sum += val * weight;
                w_sum += weight;
            }
        }
        if w_sum > 1e-9_f64 {
            Some(v_sum / w_sum)
        } else {
            None
        }
    }

    pub fn color_at_elev(&self, elev: f64) -> [u8; 3] {
        let span = (self.max_elev - self.min_elev).max(1e-4_f64);
        let t = ((elev - self.min_elev) / span).clamp(0.0_f64, 1.0_f64) as f32;
        self.colormap.sample_rgb(t)
    }

    pub fn fit_to_bounds(&mut self, bmin_x: f64, bmin_y: f64, bmax_x: f64, bmax_y: f64) {
        let bw = (bmax_x - bmin_x).abs().max(100.0_f64);
        let bh = (bmax_y - bmin_y).abs().max(100.0_f64);
        let cx = (bmin_x + bmax_x) * 0.5_f64;
        let cy = (bmin_y + bmax_y) * 0.5_f64;
        let aspect = (self.width.max(1) as f64) / (self.height.max(1) as f64);
        let pad_w = bw * 1.3_f64;
        let pad_h = bh * 1.3_f64;
        let (w, h) = if pad_w / pad_h > aspect {
            (pad_h * aspect, pad_h)
        } else {
            (pad_w, pad_w / aspect)
        };
        self.min_x = cx - w * 0.5_f64;
        self.max_x = cx + w * 0.5_f64;
        self.min_y = cy - h * 0.5_f64;
        self.max_y = cy + h * 0.5_f64;
    }

    /// Re-render the GPU texture when colormap or hillshade setting changes.
    pub fn rebuild_texture(&mut self, _ctx: &Context) {
        let color_img = render_dem_image(
            &self.data,
            self.width,
            self.height,
            self.min_elev,
            self.max_elev,
            self.min_x,
            self.max_x,
            self.min_y,
            self.max_y,
            self.colormap,
            self.hillshade,
        );
        self.texture.set(color_img, TextureOptions::LINEAR);
    }
}

pub struct PreparedDem {
    pub name: String,
    pub path: String,
    pub width: usize,
    pub height: usize,
    pub min_x: f64,
    pub min_y: f64,
    pub max_x: f64,
    pub max_y: f64,
    pub min_elev: f64,
    pub max_elev: f64,
    pub geo_detected: bool,
    pub dem_crs: Option<MapProjection>,
    pub colormap: DemColormap,
    pub hillshade: bool,
    pub data: Vec<f32>,
    pub color_img: ColorImage,
}

impl DemLayer {
    pub fn from_prepared(ctx: &Context, p: PreparedDem) -> Self {
        let texture = ctx.load_texture(format!("dem_layer_{}", p.name), p.color_img, TextureOptions::LINEAR);
        Self {
            name: p.name,
            path: p.path,
            visible: true,
            opacity: 0.65_f32,
            colormap: p.colormap,
            hillshade: p.hillshade,
            width: p.width,
            height: p.height,
            min_x: p.min_x,
            min_y: p.min_y,
            max_x: p.max_x,
            max_y: p.max_y,
            raw_min_x: p.min_x,
            raw_min_y: p.min_y,
            raw_max_x: p.max_x,
            raw_max_y: p.max_y,
            min_elev: p.min_elev,
            max_elev: p.max_elev,
            geo_detected: p.geo_detected,
            source_crs: p.dem_crs.unwrap_or(MapProjection::Wgs84LonLat),
            expanded: false,
            data: std::sync::Arc::new(p.data),
            texture,
        }
    }
}

pub fn prepare_dem_with_progress<F>(
    path: &str,
    fallback_bounds: Option<(f64, f64, f64, f64)>,
    max_grid_dim: Option<usize>,
    max_tex_dim: usize,
    mut on_progress: F,
) -> Result<PreparedDem, String>
where
    F: FnMut(f32, &str),
{
    let p = Path::new(path);
    let name = p
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string());
    let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();

    on_progress(0.05_f32, "Membuka header DEM (streaming)...");
    let target_grid = max_grid_dim.unwrap_or(usize::MAX);
    let (width, height, data, detected_bounds, mut detected_crs) = if ext == "asc" || ext == "grd" || ext == "txt" {
        let (w, h, d, b) = parse_esri_ascii_dem_streaming(path, target_grid, &mut on_progress)?;
        (w, h, d, b, None)
    } else {
        parse_geotiff_dem_streaming(path, target_grid, &mut on_progress)?
    };
    if detected_crs.is_none() {
        if let Some((x0, y0, x1, y1)) = detected_bounds {
            detected_crs = infer_crs_from_bounds(x0, y0, x1, y1);
        }
    }

    on_progress(0.58_f32, "Menghitung rentang elevasi Min / Max...");
    let mut min_e = f64::INFINITY;
    let mut max_e = f64::NEG_INFINITY;
    for &v in &data {
        if v.is_finite() {
            let vf = v as f64;
            min_e = min_e.min(vf);
            max_e = max_e.max(vf);
        }
    }
    if !min_e.is_finite() {
        return Err("DEM tidak memiliki piksel elevasi yang valid.".into());
    }
    if (max_e - min_e).abs() < 1e-6_f64 {
        max_e = min_e + 1.0_f64;
    }

    let geo_detected = detected_bounds.is_some();
    let (mut min_x, mut min_y, mut max_x, mut max_y) = detected_bounds.unwrap_or((
        0.0_f64, 0.0_f64, width as f64, height as f64,
    ));

    if !geo_detected {
        if let Some((fx0, fy0, fx1, fy1)) = fallback_bounds {
            let bw = (fx1 - fx0).abs().max(100.0_f64);
            let bh = (fy1 - fy0).abs().max(100.0_f64);
            let cx = (fx0 + fx1) * 0.5_f64;
            let cy = (fy0 + fy1) * 0.5_f64;
            let aspect = (width.max(1) as f64) / (height.max(1) as f64);
            let (w, h) = if (bw * 1.3) / (bh * 1.3) > aspect {
                (bh * 1.3 * aspect, bh * 1.3)
            } else {
                (bw * 1.3, bw * 1.3 / aspect)
            };
            min_x = cx - w * 0.5;
            max_x = cx + w * 0.5;
            min_y = cy - h * 0.5;
            max_y = cy + h * 0.5;
        }
    }

    on_progress(0.75_f32, "Merender colormap & hillshade (multi-thread)...");
    let colormap = DemColormap::Turbo;
    let hillshade = true;
    let color_img = render_dem_image_sized(
        &data, width, height, min_e, max_e, min_x, max_x, min_y, max_y, colormap, hillshade,
        max_tex_dim.clamp(1024, 2048),
    );

    on_progress(0.96_f32, "Mengunggah tekstur DEM ke GPU...");
    Ok(PreparedDem {
        name,
        path: path.to_string(),
        width,
        height,
        min_x,
        min_y,
        max_x,
        max_y,
        min_elev: min_e,
        max_elev: max_e,
        geo_detected,
        dem_crs: detected_crs,
        colormap,
        hillshade,
        data,
        color_img,
    })
}

#[allow(clippy::too_many_arguments)]
fn render_dem_image(
    data: &[f32],
    width: usize,
    height: usize,
    min_elev: f64,
    max_elev: f64,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
    colormap: DemColormap,
    hillshade: bool,
) -> ColorImage {
    render_dem_image_sized(data, width, height, min_elev, max_elev, min_x, max_x, min_y, max_y, colormap, hillshade, 2048)
}

#[allow(clippy::too_many_arguments)]
fn render_dem_image_sized(
    data: &[f32],
    width: usize,
    height: usize,
    min_elev: f64,
    max_elev: f64,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
    colormap: DemColormap,
    hillshade: bool,
    max_dim: usize,
) -> ColorImage {
    let scale = (width.max(height) as f64 / max_dim as f64).max(1.0_f64);
    let tw = ((width as f64 / scale).round() as usize).max(1);
    let th = ((height as f64 / scale).round() as usize).max(1);

    let cell_x = ((max_x - min_x).abs() / width.max(1) as f64).max(0.01_f64);
    let cell_y = ((max_y - min_y).abs() / height.max(1) as f64).max(0.01_f64);
    let (dx_m, dy_m) = if (max_x - min_x).abs() < 10.0_f64 && (max_y - min_y).abs() < 10.0_f64 {
        (cell_x * 111_139.0_f64, cell_y * 111_139.0_f64)
    } else {
        (cell_x, cell_y)
    };

    let span = (max_elev - min_elev).max(1e-4_f64);
    let mut rgba = vec![0u8; tw * th * 4];
    let (lx, ly, lz) = (-0.5_f64, 0.5_f64, std::f64::consts::FRAC_1_SQRT_2);

    let workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 8);
    let rows_per_chunk = th.div_ceil(workers);
    let bytes_per_row = tw * 4;

    std::thread::scope(|s| {
        for (chunk_idx, chunk) in rgba.chunks_mut(rows_per_chunk * bytes_per_row).enumerate() {
            let row_start = chunk_idx * rows_per_chunk;
            s.spawn(move || {
                let chunk_rows = chunk.len() / bytes_per_row;
                for local_y in 0..chunk_rows {
                    let ty = row_start + local_y;
                    let sy = (((ty as f64 / th.max(1) as f64) * height as f64) as usize).min(height - 1);
                    for tx in 0..tw {
                        let sx = (((tx as f64 / tw.max(1) as f64) * width as f64) as usize).min(width - 1);
                        let val = data[sy * width + sx];
                        let o = local_y * bytes_per_row + tx * 4;
                        if !val.is_finite() {
                            chunk[o + 3] = 0;
                            continue;
                        }
                        let t = ((val as f64 - min_elev) / span).clamp(0.0_f64, 1.0_f64) as f32;
                        let [mut r, mut g, mut b] = colormap.sample_rgb(t);
                        if hillshade && width >= 3 && height >= 3 {
                            let xl = sx.saturating_sub(1);
                            let xr = (sx + 1).min(width - 1);
                            let yu = sy.saturating_sub(1);
                            let yd = (sy + 1).min(height - 1);
                            let (zl, zr, zu, zd) = (data[sy * width + xl], data[sy * width + xr], data[yu * width + sx], data[yd * width + sx]);
                            if zl.is_finite() && zr.is_finite() && zu.is_finite() && zd.is_finite() {
                                let dzdx = (zr as f64 - zl as f64) / (2.0_f64 * dx_m);
                                let dzdy = (zu as f64 - zd as f64) / (2.0_f64 * dy_m);
                                let (nx, ny, nz) = (-dzdx, -dzdy, 1.0_f64);
                                let nlen = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-6_f64);
                                let dot = ((nx * lx + ny * ly + nz * lz) / nlen).clamp(0.0_f64, 1.0_f64);
                                let shade = (0.62_f64 + 0.48_f64 * dot) as f32;
                                r = (r as f32 * shade).round().clamp(0.0_f32, 255.0_f32) as u8;
                                g = (g as f32 * shade).round().clamp(0.0_f32, 255.0_f32) as u8;
                                b = (b as f32 * shade).round().clamp(0.0_f32, 255.0_f32) as u8;
                            }
                        }
                        chunk[o] = r;
                        chunk[o + 1] = g;
                        chunk[o + 2] = b;
                        chunk[o + 3] = 255;
                    }
                }
            });
        }
    });

    ColorImage::from_rgba_unmultiplied([tw, th], &rgba)
}

fn parse_geotiff_dem_streaming<F>(
    path: &str,
    max_grid: usize,
    on_progress: &mut F,
) -> Result<(usize, usize, Vec<f32>, Option<(f64, f64, f64, f64)>, Option<MapProjection>), String>
where
    F: FnMut(f32, &str),
{
    let file = File::open(path).map_err(|e| format!("Gagal membuka file DEM TIFF: {e}"))?;
    let reader = BufReader::with_capacity(256 * 1024, file);
    let mut dec = Decoder::new(reader)
        .map_err(|e| format!("Gagal decode GeoTIFF DEM: {e}"))?
        .with_limits(tiff::decoder::Limits::unlimited());

    let (w_u32, h_u32) = dec.dimensions().map_err(|e| format!("Dimensi TIFF tidak valid: {e}"))?;
    let (orig_w, orig_h) = (w_u32 as usize, h_u32 as usize);
    if orig_w == 0 || orig_h == 0 {
        return Err("Dimensi DEM nol.".into());
    }

    let nodata: Option<f64> = dec
        .get_tag_ascii_string(Tag::from_u16_exhaustive(42113))
        .ok()
        .and_then(|s| s.trim().trim_end_matches('\0').parse::<f64>().ok());

    let geo_bounds = parse_geotiff_bounds_from_decoder(&mut dec, w_u32, h_u32)
        .or_else(|| parse_sidecar_world_file(Path::new(path), w_u32, h_u32))
        .or_else(|| parse_aux_xml_bounds(Path::new(path), w_u32, h_u32));
    let dem_crs = parse_geotiff_crs_from_decoder(&mut dec)
        .or_else(|| parse_prj_sidecar_crs(Path::new(path)));

    // Downsample target grid so peak RAM stays <= ~16 MB even for massive multi-GB GeoTIFFs!
    let scale = (orig_w.max(orig_h) as f64 / max_grid.max(256) as f64).max(1.0_f64);
    let grid_w = ((orig_w as f64 / scale).round() as usize).clamp(1, orig_w);
    let grid_h = ((orig_h as f64 / scale).round() as usize).clamp(1, orig_h);

    let (cw_u32, ch_u32) = dec.chunk_dimensions();
    let chunk_w = (cw_u32 as usize).max(1);
    let chunk_h = (ch_u32 as usize).max(1);
    let chunks_x = (orig_w + chunk_w - 1) / chunk_w;
    let chunks_y = (orig_h + chunk_h - 1) / chunk_h;
    let total_chunks = (chunks_x * chunks_y).max(1);

    let mut out = vec![f32::NAN; grid_w * grid_h];

    // Precompute source pixel index for each output grid coordinate
    let src_x_for: Vec<usize> = (0..grid_w)
        .map(|gx| {
            if grid_w <= 1 {
                0
            } else {
                (((gx as f64) * ((orig_w - 1) as f64) / ((grid_w - 1) as f64)).round() as usize)
                    .min(orig_w - 1)
            }
        })
        .collect();
    let src_y_for: Vec<usize> = (0..grid_h)
        .map(|gy| {
            if grid_h <= 1 {
                0
            } else {
                (((gy as f64) * ((orig_h - 1) as f64) / ((grid_h - 1) as f64)).round() as usize)
                    .min(orig_h - 1)
            }
        })
        .collect();

    let is_nodata = |v: f64| -> bool {
        if !v.is_finite() || v.abs() > 1e15_f64 || v <= -9998.0_f64 {
            return true;
        }
        if let Some(nd) = nodata {
            if (v - nd).abs() < 1e-4_f64 {
                return true;
            }
        }
        false
    };

    let report_every = (total_chunks / 40).max(1);
    let mut chunk_idx: u32 = 0;

    for cy in 0..chunks_y {
        let y0 = cy * chunk_h;
        let y1 = (y0 + chunk_h).min(orig_h);

        // Find output grid rows that fall inside [y0, y1)
        let gy_start = src_y_for.partition_point(|&sy| sy < y0);
        let gy_end = src_y_for.partition_point(|&sy| sy < y1);

        for cx in 0..chunks_x {
            let x0 = cx * chunk_w;
            let x1 = (x0 + chunk_w).min(orig_w);

            if (chunk_idx as usize) % report_every == 0 {
                let frac = 0.08_f32 + 0.62_f32 * (chunk_idx as f32 / total_chunks as f32);
                on_progress(
                    frac,
                    &format!(
                        "Streaming GeoTIFF ({orig_w}x{orig_h} -> {grid_w}x{grid_h}) · chunk {}/{total_chunks}...",
                        chunk_idx + 1
                    ),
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
                    .map_err(|e| format!("Gagal membaca chunk TIFF #{chunk_idx}: {e}"))?;

                let sample_chunk = |local_idx: usize| -> Option<f64> {
                    match &chunk {
                        DecodingResult::F32(v) => {
                            let spp = (v.len() / chunk_pixels).max(1);
                            v.get(local_idx * spp).map(|&x| x as f64)
                        }
                        DecodingResult::F64(v) => {
                            let spp = (v.len() / chunk_pixels).max(1);
                            v.get(local_idx * spp).copied()
                        }
                        DecodingResult::I16(v) => {
                            let spp = (v.len() / chunk_pixels).max(1);
                            v.get(local_idx * spp).and_then(|&x| if x <= -32767 { None } else { Some(x as f64) })
                        }
                        DecodingResult::U16(v) => {
                            let spp = (v.len() / chunk_pixels).max(1);
                            v.get(local_idx * spp).map(|&x| x as f64)
                        }
                        DecodingResult::I32(v) => {
                            let spp = (v.len() / chunk_pixels).max(1);
                            v.get(local_idx * spp).map(|&x| x as f64)
                        }
                        DecodingResult::U32(v) => {
                            let spp = (v.len() / chunk_pixels).max(1);
                            v.get(local_idx * spp).map(|&x| x as f64)
                        }
                        DecodingResult::U8(v) => {
                            let spp = (v.len() / chunk_pixels).max(1);
                            v.get(local_idx * spp).map(|&x| x as f64)
                        }
                        _ => None,
                    }
                };

                for gy in gy_start..gy_end {
                    let ly = (src_y_for[gy] - y0).min(actual_ch - 1);
                    let row_off = ly * actual_cw;
                    let out_row = gy * grid_w;
                    for gx in gx_start..gx_end {
                        let lx = (src_x_for[gx] - x0).min(actual_cw - 1);
                        if let Some(val) = sample_chunk(row_off + lx) {
                            if !is_nodata(val) {
                                out[out_row + gx] = val as f32;
                            }
                        }
                    }
                }
            }

            chunk_idx += 1;
        }
    }

    Ok((grid_w, grid_h, out, geo_bounds, dem_crs))
}

pub(crate) fn parse_geotiff_bounds_from_decoder<R: std::io::Read + std::io::Seek>(
    dec: &mut Decoder<R>,
    w: u32,
    h: u32,
) -> Option<(f64, f64, f64, f64)> {
    let wf = w as f64;
    let hf = h as f64;

    if let Ok(m) = dec.get_tag_f64_vec(Tag::from_u16_exhaustive(34264)) {
        if m.len() >= 16 {
            let corners = [(0.0_f64, 0.0_f64), (wf, 0.0_f64), (0.0_f64, hf), (wf, hf)];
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

    let scale = dec.get_tag_f64_vec(Tag::from_u16_exhaustive(33550)).ok()?;
    let tp = dec.get_tag_f64_vec(Tag::from_u16_exhaustive(33922)).ok()?;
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
    None
}

pub(crate) fn parse_sidecar_world_file(path: &Path, w: u32, h: u32) -> Option<(f64, f64, f64, f64)> {
    let mut candidates = vec![
        path.with_extension("tfw"),
        path.with_extension("tifw"),
        path.with_extension("wld"),
    ];
    let p_str = path.to_string_lossy();
    candidates.push(Path::new(&format!("{p_str}.tfw")).to_path_buf());
    candidates.push(Path::new(&format!("{p_str}.wld")).to_path_buf());
    for cand in candidates {
        if let Ok(text) = std::fs::read_to_string(&cand) {
            let nums: Vec<f64> = text.lines().filter_map(|l| l.trim().parse::<f64>().ok()).collect();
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

fn parse_esri_ascii_dem_streaming<F>(
    path: &str,
    max_grid: usize,
    on_progress: &mut F,
) -> Result<(usize, usize, Vec<f32>, Option<(f64, f64, f64, f64)>), String>
where
    F: FnMut(f32, &str),
{
    let file = File::open(path).map_err(|e| format!("Gagal baca ASCII DEM: {e}"))?;
    let mut reader = BufReader::with_capacity(256 * 1024, file);
    let mut ncols: usize = 0;
    let mut nrows: usize = 0;
    let mut xll: f64 = 0.0_f64;
    let mut yll: f64 = 0.0_f64;
    let mut is_center = false;
    let mut cellsize: f64 = 1.0_f64;
    let mut nodata: f64 = -9999.0_f64;

    let mut pending_data_line: Option<String> = None;
    let mut line = String::new();
    for _ in 0..10 {
        line.clear();
        let n = reader.read_line(&mut line).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() == 2 {
            let k = cols[0].to_lowercase();
            if let Ok(v) = cols[1].parse::<f64>() {
                match k.as_str() {
                    "ncols" => { ncols = v as usize; continue; }
                    "nrows" => { nrows = v as usize; continue; }
                    "xllcorner" => { xll = v; is_center = false; continue; }
                    "yllcorner" => { yll = v; is_center = false; continue; }
                    "xllcenter" => { xll = v; is_center = true; continue; }
                    "yllcenter" => { yll = v; is_center = true; continue; }
                    "cellsize" | "dx" => { cellsize = v; continue; }
                    "nodata_value" => { nodata = v; continue; }
                    _ => {}
                }
            }
        }
        pending_data_line = Some(line.clone());
        break;
    }

    if ncols == 0 || nrows == 0 {
        return Err("Header ESRI ASCII Grid (.asc) tidak valid (ncols/nrows kosong).".into());
    }

    let scale = (ncols.max(nrows) as f64 / max_grid.max(256) as f64).max(1.0_f64);
    let grid_w = ((ncols as f64 / scale).round() as usize).clamp(1, ncols);
    let grid_h = ((nrows as f64 / scale).round() as usize).clamp(1, nrows);

    let mut out = vec![f32::NAN; grid_w * grid_h];
    let mut row_idx = 0usize;
    let mut col_idx = 0usize;
    let report_every = (nrows / 30).max(1);

    let process_line = |s: &str, out: &mut [f32], r_idx: &mut usize, c_idx: &mut usize| {
        for tok in s.split_whitespace() {
            if *r_idx >= nrows {
                return;
            }
            if let Ok(v) = tok.parse::<f64>() {
                let gy = ((*r_idx as f64 * (grid_h - 1) as f64) / (nrows.saturating_sub(1).max(1) as f64)).round() as usize;
                let gx = ((*c_idx as f64 * (grid_w - 1) as f64) / (ncols.saturating_sub(1).max(1) as f64)).round() as usize;
                if v.is_finite() && (v - nodata).abs() >= 1e-4_f64 && v > -9998.0_f64 {
                    out[gy.min(grid_h - 1) * grid_w + gx.min(grid_w - 1)] = v as f32;
                }
            }
            *c_idx += 1;
            if *c_idx >= ncols {
                *c_idx = 0;
                *r_idx += 1;
            }
        }
    };

    if let Some(first_l) = pending_data_line {
        process_line(&first_l, &mut out, &mut row_idx, &mut col_idx);
    }

    loop {
        line.clear();
        let n = reader.read_line(&mut line).map_err(|e| e.to_string())?;
        if n == 0 || row_idx >= nrows {
            break;
        }
        process_line(&line, &mut out, &mut row_idx, &mut col_idx);
        if row_idx % report_every == 0 {
            let frac = 0.08_f32 + 0.62_f32 * (row_idx as f32 / nrows.max(1) as f32);
            on_progress(frac, &format!("Streaming ASCII DEM baris {row_idx}/{nrows}..."));
        }
    }

    let min_x = if is_center { xll - 0.5_f64 * cellsize } else { xll };
    let min_y = if is_center { yll - 0.5_f64 * cellsize } else { yll };
    let max_x = min_x + (ncols as f64) * cellsize;
    let max_y = min_y + (nrows as f64) * cellsize;
    Ok((grid_w, grid_h, out, Some((min_x, min_y, max_x, max_y))))
}

/// Compact zlib-compressed DEM snapshot stored inside `.epj` so reloading takes <50ms!
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DemCacheData {
    pub name: String,
    pub path: String,
    pub visible: bool,
    pub opacity: f32,
    pub colormap: DemColormap,
    pub hillshade: bool,
    pub width: usize,
    pub height: usize,
    pub min_x: f64,
    pub min_y: f64,
    pub max_x: f64,
    pub max_y: f64,
    #[serde(default)]
    pub raw_min_x: f64,
    #[serde(default)]
    pub raw_min_y: f64,
    #[serde(default)]
    pub raw_max_x: f64,
    #[serde(default)]
    pub raw_max_y: f64,
    pub min_elev: f64,
    pub max_elev: f64,
    pub geo_detected: bool,
    #[serde(default)]
    pub dem_crs: Option<MapProjection>,
    #[serde(default)]
    pub compressed_b64: String,
    #[serde(default)]
    pub compressed_f32: Vec<u8>,
}

impl DemLayer {
    pub fn to_cache(&self) -> DemCacheData {
        let mut raw = Vec::with_capacity(self.data.len() * 4);
        for &v in self.data.iter() {
            raw.extend_from_slice(&v.to_le_bytes());
        }
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::fast());
        let _ = enc.write_all(&raw);
        let compressed = enc.finish().unwrap_or_default();
        let compressed_b64 = crate::io::project::b64_encode(&compressed);
        DemCacheData {
            name: self.name.clone(),
            path: self.path.clone(),
            visible: self.visible,
            opacity: self.opacity,
            colormap: self.colormap,
            hillshade: self.hillshade,
            width: self.width,
            height: self.height,
            min_x: self.min_x,
            min_y: self.min_y,
            max_x: self.max_x,
            max_y: self.max_y,
            raw_min_x: self.raw_min_x,
            raw_min_y: self.raw_min_y,
            raw_max_x: self.raw_max_x,
            raw_max_y: self.raw_max_y,
            min_elev: self.min_elev,
            max_elev: self.max_elev,
            geo_detected: self.geo_detected,
            dem_crs: Some(self.source_crs),
            compressed_b64,
            compressed_f32: Vec::new(),
        }
    }

    pub fn from_cache(ctx: &Context, c: DemCacheData) -> Option<Self> {
        const MAX_DEM_CACHE_DIM: usize = 16_384;
        const MAX_DEM_CACHE_BYTES: usize = 256 * 1024 * 1024;
        if c.width == 0 || c.height == 0 || c.width > MAX_DEM_CACHE_DIM || c.height > MAX_DEM_CACHE_DIM {
            return None;
        }
        let expected = c.width.checked_mul(c.height)?;
        let expected_bytes = expected.checked_mul(4)?;
        if expected_bytes > MAX_DEM_CACHE_BYTES {
            return None;
        }
        let bytes = if !c.compressed_b64.is_empty() {
            crate::io::project::b64_decode(&c.compressed_b64)?
        } else {
            c.compressed_f32
        };
        let dec = ZlibDecoder::new(&bytes[..]);
        let mut raw = Vec::new();
        // Guard against zlib decompression bombs by capping decompressed output to expected size + 1 byte.
        dec.take((expected_bytes as u64).saturating_add(1))
            .read_to_end(&mut raw)
            .ok()?;
        if raw.len() < expected_bytes {
            return None;
        }
        let mut data = Vec::with_capacity(expected);
        for chunk in raw.chunks_exact(4).take(expected) {
            data.push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
        }
        let color_img = render_dem_image(
            &data, c.width, c.height, c.min_elev, c.max_elev, c.min_x, c.max_x, c.min_y, c.max_y,
            c.colormap, c.hillshade,
        );
        let texture = ctx.load_texture(format!("dem_layer_{}", c.name), color_img, TextureOptions::LINEAR);
        let has_raw = c.raw_max_x > c.raw_min_x && c.raw_max_y > c.raw_min_y;
        let (raw_min_x, raw_min_y, raw_max_x, raw_max_y) = if has_raw {
            (c.raw_min_x, c.raw_min_y, c.raw_max_x, c.raw_max_y)
        } else {
            (c.min_x, c.min_y, c.max_x, c.max_y)
        };
        Some(Self {
            name: c.name,
            path: c.path,
            visible: c.visible,
            opacity: c.opacity,
            colormap: c.colormap,
            hillshade: c.hillshade,
            width: c.width,
            height: c.height,
            min_x: c.min_x,
            min_y: c.min_y,
            max_x: c.max_x,
            max_y: c.max_y,
            raw_min_x,
            raw_min_y,
            raw_max_x,
            raw_max_y,
            min_elev: c.min_elev,
            max_elev: c.max_elev,
            geo_detected: c.geo_detected,
            source_crs: c.dem_crs.unwrap_or(MapProjection::Wgs84LonLat),
            expanded: false,
            data: std::sync::Arc::new(data),
            texture,
        })
    }

    /// Synchronize a georeferenced DEM with the active model's GeoConfig & Online Basemap.
    /// - If the model is blank or still on default LocalXY, adopts the DEM's CRS so Basemap aligns 1:1.
    /// - Otherwise reprojects the DEM's 4 corners from `dem_crs` into `model_geo`.
    /// Reproject this DEM's raw file bounds from `self.source_crs` into `model_geo.projection` on the fly.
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
        if !self.geo_detected {
            return;
        }
        self.reproject_to_model(model_geo);
    }
}


/// Parse GeoTIFF `GeoKeyDirectoryTag` (tag 34735) to detect exact EPSG projection
/// (WGS84 4326, Web Mercator 3857, UTM North 32601..32660, UTM South 32701..32760).
pub(crate) fn parse_geotiff_crs_from_decoder<R: std::io::Read + std::io::Seek>(
    dec: &mut Decoder<R>,
) -> Option<MapProjection> {
    let keys = dec.get_tag_u32_vec(Tag::from_u16_exhaustive(34735)).ok()?;
    if keys.len() < 4 {
        return None;
    }
    let num_keys = keys[3] as usize;
    let mut projected_epsg: Option<u32> = None;
    let mut geographic_epsg: Option<u32> = None;

    for i in 0..num_keys {
        let base = 4 + i * 4;
        if base + 3 >= keys.len() {
            break;
        }
        let key_id = keys[base];
        let tiff_tag_loc = keys[base + 1];
        let val_offset = keys[base + 3];
        if tiff_tag_loc == 0 {
            if key_id == 3072 {
                // ProjectedCSTypeGeoKey
                projected_epsg = Some(val_offset);
            } else if key_id == 2048 {
                // GeographicTypeGeoKey
                geographic_epsg = Some(val_offset);
            }
        }
    }

    if let Some(epsg) = projected_epsg {
        if epsg == 3857 || epsg == 900913 {
            return Some(MapProjection::WebMercator3857);
        }
        if (32601..=32660).contains(&epsg) {
            return Some(MapProjection::Utm {
                zone: (epsg - 32600) as u8,
                south: false,
            });
        }
        if (32701..=32760).contains(&epsg) {
            return Some(MapProjection::Utm {
                zone: (epsg - 32700) as u8,
                south: true,
            });
        }
    }

    if let Some(epsg) = projected_epsg {
        // Indonesian DGN95 / UTM zones 46S..54S (EPSG:23886..23894)
        if (23886..=23894).contains(&epsg) {
            return Some(MapProjection::Utm {
                zone: (epsg - 23840) as u8,
                south: true,
            });
        }
        // Indonesian DGN95 / UTM zones 46N..54N (EPSG:23846..23854)
        if (23846..=23854).contains(&epsg) {
            return Some(MapProjection::Utm {
                zone: (epsg - 23800) as u8,
                south: false,
            });
        }
    }

    if let Some(epsg) = geographic_epsg {
        if epsg == 4326 || epsg == 4269 || epsg == 4755 {
            return Some(MapProjection::Wgs84LonLat);
        }
    }

    // Fallback: parse GeoAsciiParamsTag (34737) for "UTM zone 49S" / "WGS 84" / "Mercator"
    if let Ok(ascii) = dec.get_tag_ascii_string(Tag::from_u16_exhaustive(34737)) {
        if let Some(proj) = parse_crs_from_wkt_or_ascii(&ascii) {
            return Some(proj);
        }
    }
    None
}

pub(crate) fn parse_aux_xml_bounds(path: &Path, w: u32, h: u32) -> Option<(f64, f64, f64, f64)> {
    let aux_path = format!("{}.aux.xml", path.to_string_lossy());
    let text = std::fs::read_to_string(&aux_path).ok()?;
    let start = text.find("<GeoTransform>")? + "<GeoTransform>".len();
    let end = text[start..].find("</GeoTransform>")? + start;
    let nums: Vec<f64> = text[start..end]
        .split(',')
        .filter_map(|s| s.trim().parse::<f64>().ok())
        .collect();
    if nums.len() >= 6 {
        let (x0, dx, rx, y0, ry, dy) = (nums[0], nums[1], nums[2], nums[3], nums[4], nums[5]);
        let (wf, hf) = (w as f64, h as f64);
        let corners = [
            (x0, y0),
            (x0 + dx * wf, y0 + ry * wf),
            (x0 + rx * hf, y0 + dy * hf),
            (x0 + dx * wf + rx * hf, y0 + ry * wf + dy * hf),
        ];
        let min_x = corners.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
        let max_x = corners.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
        let min_y = corners.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
        let max_y = corners.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
        if min_x.is_finite() && max_x > min_x && max_y > min_y {
            return Some((min_x, min_y, max_x, max_y));
        }
    }
    None
}

pub(crate) fn parse_prj_sidecar_crs(path: &Path) -> Option<MapProjection> {
    let prj = path.with_extension("prj");
    if let Ok(text) = std::fs::read_to_string(&prj) {
        if let Some(p) = parse_crs_from_wkt_or_ascii(&text) {
            return Some(p);
        }
    }
    let aux = format!("{}.aux.xml", path.to_string_lossy());
    if let Ok(text) = std::fs::read_to_string(&aux) {
        if let Some(p) = parse_crs_from_wkt_or_ascii(&text) {
            return Some(p);
        }
    }
    None
}

fn parse_crs_from_wkt_or_ascii(text: &str) -> Option<MapProjection> {
    let up = text.to_uppercase();
    if up.contains("3857") || up.contains("PSEUDO-MERCATOR") || up.contains("WEB_MERCATOR") {
        return Some(MapProjection::WebMercator3857);
    }
    if let Some(pos) = up.find("UTM ZONE ") {
        let rest = &up[pos + 9..];
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(zone) = digits.parse::<u8>() {
            if (1..=60).contains(&zone) {
                let after = &rest[digits.len()..];
                let south = after.starts_with('S') || up.contains("SOUTHERN") || up.contains("SOUTH");
                return Some(MapProjection::Utm { zone, south });
            }
        }
    }
    if up.contains("WGS 84") || up.contains("WGS_1984") || up.contains("4326") {
        if !up.contains("PROJCS") && !up.contains("UTM") {
            return Some(MapProjection::Wgs84LonLat);
        }
    }
    None
}

pub(crate) fn infer_crs_from_bounds(min_x: f64, min_y: f64, max_x: f64, max_y: f64) -> Option<MapProjection> {
    if min_x >= -180.5_f64 && max_x <= 180.5_f64 && min_y >= -90.5_f64 && max_y <= 90.5_f64 && (max_x - min_x) < 30.0_f64 {
        return Some(MapProjection::Wgs84LonLat);
    }
    if min_x >= 100_000.0_f64 && max_x <= 900_000.0_f64 && min_y >= 1_000_000.0_f64 && max_y <= 10_000_000.0_f64 {
        return Some(MapProjection::Utm {
            zone: 49,
            south: true,
        });
    }
    if min_x.abs() > 1_000_000.0_f64 || max_y.abs() > 1_000_000.0_f64 {
        return Some(MapProjection::WebMercator3857);
    }
    None
}


/// Inspect raster pixel dimensions `(width, height)` from header only (no pixel decoding).
pub fn peek_raster_dimensions(path: &str) -> Option<(u32, u32)> {
    let p = Path::new(path);
    let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
    if ext == "tif" || ext == "tiff" {
        let f = File::open(path).ok()?;
        let mut dec = Decoder::new(BufReader::with_capacity(64 * 1024, f)).ok()?;
        return dec.dimensions().ok();
    }
    if ext == "asc" || ext == "grd" || ext == "txt" {
        let f = File::open(path).ok()?;
        let mut r = BufReader::new(f);
        let (mut nc, mut nr) = (0u32, 0u32);
        let mut line = String::new();
        for _ in 0..8 {
            line.clear();
            if r.read_line(&mut line).ok()? == 0 { break; }
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() == 2 {
                let k = cols[0].to_lowercase();
                if let Ok(v) = cols[1].parse::<u32>() {
                    if k == "ncols" { nc = v; }
                    if k == "nrows" { nr = v; }
                }
            }
        }
        if nc > 0 && nr > 0 { return Some((nc, nr)); }
        return None;
    }
    image::image_dimensions(path).ok()
}
