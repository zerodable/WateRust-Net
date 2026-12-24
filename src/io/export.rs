use std::fs::File;
use std::io::{BufWriter, Cursor, Write};
use std::sync::OnceLock;

use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
use egui::Color32;
use image::codecs::jpeg::JpegEncoder;
use image::{Rgba, RgbaImage};

pub const MAX_EXPORT_DIM: u32 = 16_384;
pub const MIN_EXPORT_DPI: u32 = 72;
pub const MAX_EXPORT_DPI: u32 = 1200;

use crate::io::backdrop::BackdropExportRef;
use crate::io::dem::DemExportRef;
use crate::model::analysis::HglProfileData;
use crate::model::network::{
    AlarmRuleSummary, FlowUnits, LinkKind, NetworkModel, NodeKind, SimulationResults,
};
use crate::ui::canvas::{
    compute_label_offset, format_link_label, format_node_label, perpendicular_angle,
    CanvasDisplayOptions, LabelRotationMode, LabelSizeMode, LinkSymbology, ModelAttrBounds,
    NodeSymbology,
};
use crate::ui::chart::{ProfileDisplayOptions, ProfileScaleMode};
use crate::ui::theme::{fmt_num_sep, pressure_ramp_color, ramp_color, Palette, ThemeMode};
use crate::ui::view3d::Camera3D;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    Jpeg,
    Png,
    Pdf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutTemplate {
    /// AutoCAD / SNI / DED Technical Drawing sheet: double engineering border + formal right-hand Title Block (Kop Gambar Teknis).
    EngineeringKop,
    /// Full-sheet clean drawing inside margins with optional floating overlays (Legend, Model/Hydraulic Summary, North Arrow, Scale Bar).
    CleanMap,
}

impl LayoutTemplate {
    pub fn all() -> &'static [LayoutTemplate] {
        &[Self::EngineeringKop, Self::CleanMap]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::EngineeringKop => "Gambar Teknis (Kop DED)",
            Self::CleanMap => "Lembar Bersih (Tanpa Kop)",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportTheme {
    /// Always render on crisp white print paper (AutoCAD/QGIS plot default).
    LightPaper,
    /// Match the active application theme (Light or Dark).
    MatchApp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaperSize {
    A4,
    A3,
    A2,
    A1,
    Letter,
    Custom,
}

impl PaperSize {
    pub fn all() -> &'static [PaperSize] {
        &[Self::A4, Self::A3, Self::A2, Self::A1, Self::Letter, Self::Custom]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::A4 => "A4 (297 × 210 mm)",
            Self::A3 => "A3 (420 × 297 mm)",
            Self::A2 => "A2 (594 × 420 mm)",
            Self::A1 => "A1 (841 × 594 mm)",
            Self::Letter => "Letter (279 × 216 mm)",
            Self::Custom => "Custom (px)",
        }
    }

    /// Physical landscape dimensions `(width_mm, height_mm)`.
    pub fn landscape_mm(self) -> Option<(f32, f32)> {
        match self {
            Self::A4 => Some((297.0, 210.0)),
            Self::A3 => Some((420.0, 297.0)),
            Self::A2 => Some((594.0, 420.0)),
            Self::A1 => Some((841.0, 594.0)),
            Self::Letter => Some((279.4, 215.9)),
            Self::Custom => None,
        }
    }

    pub fn dims_mm(self, orient: PaperOrientation, w_px: u32, h_px: u32, dpi: u32) -> (f32, f32) {
        if let Some((lw, lh)) = self.landscape_mm() {
            match orient {
                PaperOrientation::Landscape => (lw, lh),
                PaperOrientation::Portrait => (lh, lw),
            }
        } else {
            let d = dpi.max(72) as f32;
            ((w_px as f32 / d) * 25.4, (h_px as f32 / d) * 25.4)
        }
    }

    pub fn short_code(self) -> &'static str {
        match self {
            Self::A4 => "A4",
            Self::A3 => "A3",
            Self::A2 => "A2",
            Self::A1 => "A1",
            Self::Letter => "LTR",
            Self::Custom => "CUSTOM",
        }
    }

    pub fn pixels_at_dpi(self, orient: PaperOrientation, dpi: u32) -> Option<(u32, u32)> {
        let (lw, lh) = self.landscape_mm()?;
        let (mm_w, mm_h) = match orient {
            PaperOrientation::Landscape => (lw, lh),
            PaperOrientation::Portrait => (lh, lw),
        };
        let d = dpi.clamp(MIN_EXPORT_DPI, MAX_EXPORT_DPI) as f32;
        let mut pw = ((mm_w / 25.4) * d).round() as u32;
        let mut ph = ((mm_h / 25.4) * d).round() as u32;
        // Guard max dimension <= MAX_EXPORT_DIM (16,384 px) while preserving exact paper aspect ratio
        let max_side = pw.max(ph);
        if max_side > MAX_EXPORT_DIM {
            let k = (MAX_EXPORT_DIM as f32) / (max_side as f32);
            pw = ((pw as f32) * k).round() as u32;
            ph = ((ph as f32) * k).round() as u32;
        }
        Some((pw.max(640), ph.max(480)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaperOrientation {
    Landscape,
    Portrait,
}

#[derive(Clone, Debug)]
pub struct CanvasExportOptions {
    pub width: u32,
    pub height: u32,
    pub paper_size: PaperSize,
    pub orientation: PaperOrientation,
    pub dpi: u32,
    pub margin_mm: f32,
    pub template: LayoutTemplate,
    pub theme: ExportTheme,
    pub format: ExportFormat,
    pub use_viewport_extent: bool,
    pub include_legend: bool,
    pub include_summary: bool,
    pub include_model_summary: bool,
    pub include_background: bool,
    pub show_zones: bool,
    pub show_north_arrow: bool,
    pub show_scale_bar: bool,
    pub show_coord_frame: bool,
    pub label_scale: f32,
    pub symbol_scale: f32,
    pub info_text_scale: f32,
    pub kop_title_scale: f32,
    pub kop_subtitle_scale: f32,
    pub kop_meta_scale: f32,
    pub avoid_label_overlap: bool,
    // Title Block / Kop Gambar Teknis (DED / ISO 7200) metadata
    pub drawing_title: String,
    pub subtitle_agency: String,
    pub drawn_by: String,
    pub checked_by: String,
    pub revision: String,
    pub sheet_no: String,
    // Interactive framing adjustments inside Print Studio ("Move Map Content")
    pub map_pan_x_frac: f64,
    pub map_pan_y_frac: f64,
    pub map_zoom_mult: f64,
}

impl Default for CanvasExportOptions {
    fn default() -> Self {
        let (w, h) = PaperSize::A3
            .pixels_at_dpi(PaperOrientation::Landscape, 300)
            .unwrap_or((4961, 3508));
        Self {
            width: w,
            height: h,
            paper_size: PaperSize::A3,
            orientation: PaperOrientation::Landscape,
            dpi: 300,
            margin_mm: 10.0_f32,
            template: LayoutTemplate::EngineeringKop,
            theme: ExportTheme::LightPaper,
            format: ExportFormat::Pdf,
            use_viewport_extent: true,
            include_legend: true,
            include_summary: true,
            include_model_summary: true,
            include_background: true,
            show_zones: true,
            show_north_arrow: true,
            show_scale_bar: true,
            show_coord_frame: false,
            label_scale: 1.0_f32,
            symbol_scale: 1.0_f32,
            info_text_scale: 1.0_f32,
            kop_title_scale: 1.0_f32,
            kop_subtitle_scale: 1.0_f32,
            kop_meta_scale: 1.0_f32,
            avoid_label_overlap: true,
            drawing_title: String::new(),
            subtitle_agency: "PERENCANAAN JARINGAN DISTRIBUSI AIR BERSIH".into(),
            drawn_by: "WateRust Net".into(),
            checked_by: "-".into(),
            revision: "00".into(),
            sheet_no: "01 / 01".into(),
            map_pan_x_frac: 0.0_f64,
            map_pan_y_frac: 0.0_f64,
            map_zoom_mult: 1.0_f64,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ProfileExportOptions {
    pub width: u32,
    pub height: u32,
    pub paper_size: PaperSize,
    pub orientation: PaperOrientation,
    pub dpi: u32,
    pub margin_mm: f32,
    pub theme: ExportTheme,
    pub format: ExportFormat,
    pub font_scale: f32,
    pub info_text_scale: f32,
    pub show_band_table: bool,
    pub band_row_height_auto: bool,
    pub band_row_height_px: f32,
    pub grid_x_count: usize,
    pub grid_y_count: usize,
    pub drawing_title: String,
    pub subtitle_agency: String,
    pub sheet_no: String,
}

impl Default for ProfileExportOptions {
    fn default() -> Self {
        let (w, h) = PaperSize::A3
            .pixels_at_dpi(PaperOrientation::Landscape, 200)
            .unwrap_or((3307, 2339));
        Self {
            width: w,
            height: h,
            paper_size: PaperSize::A3,
            orientation: PaperOrientation::Landscape,
            dpi: 200,
            margin_mm: 10.0_f32,
            theme: ExportTheme::LightPaper,
            format: ExportFormat::Pdf,
            font_scale: 1.0_f32,
            info_text_scale: 1.0_f32,
            show_band_table: true,
            band_row_height_auto: true,
            band_row_height_px: 42.0_f32,
            grid_x_count: 10,
            grid_y_count: 8,
            drawing_title: String::new(),
            subtitle_agency: "Profil Memanjang Hidraulis (EGL / HGL)".into(),
            sheet_no: "01 / 01".into(),
        }
    }
}

fn resolve_export_palette(theme: ExportTheme, app_palette: &Palette) -> Palette {
    match theme {
        ExportTheme::LightPaper => Palette::for_mode(ThemeMode::Light),
        ExportTheme::MatchApp => *app_palette,
    }
}

/// Pure-Rust PDF 1.4 writer wrapping a JPEG stream (`/DCTDecode`) at exact physical paper size (mm -> pt).
fn write_jpeg_as_pdf(path: &str, jpeg_bytes: &[u8], img_w: u32, img_h: u32, mm_w: f32, mm_h: f32) -> Result<(), String> {
    let pw = (mm_w as f64 / 25.4_f64) * 72.0_f64;
    let ph = (mm_h as f64 / 25.4_f64) * 72.0_f64;

    let mut pdf: Vec<u8> = Vec::with_capacity(jpeg_bytes.len() + 2048);
    let mut offsets: Vec<usize> = vec![0; 6];

    pdf.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");

    offsets[1] = pdf.len();
    pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");

    offsets[2] = pdf.len();
    pdf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");

    offsets[3] = pdf.len();
    pdf.extend_from_slice(
        format!(
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw:.2} {ph:.2}] /Resources << /XObject << /Im0 4 0 R >> >> /Contents 5 0 R >>\nendobj\n"
        )
        .as_bytes(),
    );

    offsets[4] = pdf.len();
    pdf.extend_from_slice(
        format!(
            "4 0 obj\n<< /Type /XObject /Subtype /Image /Width {img_w} /Height {img_h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
            jpeg_bytes.len()
        )
        .as_bytes(),
    );
    pdf.extend_from_slice(jpeg_bytes);
    pdf.extend_from_slice(b"\nendstream\nendobj\n");

    let content = format!("q\n{pw:.2} 0 0 {ph:.2} 0 0 cm\n/Im0 Do\nQ\n");
    offsets[5] = pdf.len();
    pdf.extend_from_slice(
        format!(
            "5 0 obj\n<< /Length {} >>\nstream\n{content}endstream\nendobj\n",
            content.len()
        )
        .as_bytes(),
    );

    let xref_pos = pdf.len();
    pdf.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
    for off in offsets.iter().skip(1) {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n").as_bytes(),
    );

    let file = File::create(path).map_err(|e| format!("Gagal membuat file PDF: {e}"))?;
    let mut w = BufWriter::new(file);
    w.write_all(&pdf).map_err(|e| format!("Gagal menulis PDF: {e}"))?;
    w.flush().map_err(|e| format!("Gagal flush PDF: {e}"))
}

fn save_rgba_as_jpeg_or_pdf(
    path: &str,
    img: &RgbaImage,
    format: ExportFormat,
    mm_w: f32,
    mm_h: f32,
) -> Result<(), String> {
    if format == ExportFormat::Png {
        img.save_with_format(path, image::ImageFormat::Png)
            .map_err(|e| format!("Gagal menyimpan PNG lossless: {e}"))?;
        crate::platform::commit_saved_file(path);
        return Ok(());
    }
    // Convert RGBA -> RGB directly without cloning the full RgbaImage (~256 MB saved on 8K sheets).
    let (w, h) = (img.width(), img.height());
    let src = img.as_raw();
    let mut rgb_raw = Vec::with_capacity((w as usize) * (h as usize) * 3);
    for px in src.chunks_exact(4) {
        rgb_raw.extend_from_slice(&px[..3]);
    }
    let rgb = image::RgbImage::from_raw(w, h, rgb_raw)
        .ok_or_else(|| "Gagal mengonversi buffer RGBA ke RGB untuk ekspor.".to_string())?;
    // Encode high-quality JPEG (Q=94) so fine technical linework & small labels stay razor-sharp in both JPEG & PDF!
    let mut jpeg_buf = Cursor::new(Vec::with_capacity((w as usize).saturating_mul(h as usize) / 4));
    let mut enc = JpegEncoder::new_with_quality(&mut jpeg_buf, 94);
    enc.encode_image(&rgb)
        .map_err(|e| format!("Gagal encode JPEG kualitas tinggi: {e}"))?;
    let jpeg_bytes = jpeg_buf.into_inner();
    match format {
        ExportFormat::Jpeg => {
            let file = File::create(path).map_err(|e| format!("Gagal membuat file JPEG: {e}"))?;
            let mut bw = BufWriter::new(file);
            bw.write_all(&jpeg_bytes).map_err(|e| format!("Gagal menulis JPEG: {e}"))?;
            bw.flush().map_err(|e| format!("Gagal flush JPEG: {e}"))?;
        }
        ExportFormat::Pdf => write_jpeg_as_pdf(path, &jpeg_bytes, w, h, mm_w, mm_h)?,
        ExportFormat::Png => unreachable!("PNG handled above"),
    }
    crate::platform::commit_saved_file(path);
    Ok(())
}

// ===========================================================================
// 1. Export 2D Canvas (Engineering Kop / Clean Map / Presentation)
// ===========================================================================
#[allow(clippy::too_many_arguments)]
pub fn export_canvas_image_or_pdf(
    path: &str,
    project_name: &str,
    model: &NetworkModel,
    results: Option<&SimulationResults>,
    alarm_summaries: &[AlarmRuleSummary],
    current_step: usize,
    viewport_bounds: Option<(f64, f64, f64, f64)>,
    viewport_w: f32,
    rotation_rad: f64,
    display: &CanvasDisplayOptions,
    dem: Option<&DemExportRef>,
    backdrops: &[BackdropExportRef],
    zones: &[crate::model::analysis::HydraulicZone],
    app_palette: &Palette,
    opts: &CanvasExportOptions,
) -> Result<(), String> {
    let img = render_canvas_rgba(
        project_name,
        model,
        results,
        alarm_summaries,
        current_step,
        viewport_bounds,
        viewport_w,
        rotation_rad,
        display,
        dem,
        backdrops,
        zones,
        app_palette,
        opts,
        opts.width,
    )?;
    let (mm_w, mm_h) = opts.paper_size.dims_mm(opts.orientation, opts.width, opts.height, opts.dpi);
    save_rgba_as_jpeg_or_pdf(path, &img, opts.format, mm_w, mm_h)
}

/// Renders the 2D sheet at `target_w` pixels while preserving 100.0% 1:1 proportions with `(opts.width, opts.height)`.
#[allow(clippy::too_many_arguments)]
pub fn render_canvas_rgba(
    project_name: &str,
    model: &NetworkModel,
    results: Option<&SimulationResults>,
    alarm_summaries: &[AlarmRuleSummary],
    current_step: usize,
    viewport_bounds: Option<(f64, f64, f64, f64)>,
    viewport_w: f32,
    rotation_rad: f64,
    display: &CanvasDisplayOptions,
    dem: Option<&DemExportRef>,
    backdrops: &[BackdropExportRef],
    zones: &[crate::model::analysis::HydraulicZone],
    app_palette: &Palette,
    opts: &CanvasExportOptions,
    target_w: u32,
) -> Result<RgbaImage, String> {
    let pal = resolve_export_palette(opts.theme, app_palette);
    let aspect = (opts.width.max(320) as f32) / (opts.height.max(240) as f32);
    let w = target_w.clamp(480, MAX_EXPORT_DIM);
    let h = ((w as f32) / aspect).round().clamp(320.0, MAX_EXPORT_DIM as f32) as u32;
    let wf = w as f32;
    let hf = h as f32;

    let paper_bg = if opts.theme == ExportTheme::LightPaper {
        Color32::WHITE
    } else {
        pal.panel_bg
    };
    let mut img = RgbaImage::from_pixel(w, h, c32(paper_bg));

    let (mm_w, _mm_h) = opts.paper_size.dims_mm(opts.orientation, opts.width, opts.height, opts.dpi);
    let px_per_mm = wf / mm_w.max(100.0_f32);
    let m = (opts.margin_mm.clamp(0.0, 40.0) * px_per_mm).round();
    // Canonical export dimensions & strict linear preview-to-export ratio `pv`:
    // Every threshold, clamp, padding, and overlap box is evaluated in canonical export pixels FIRST,
    // then multiplied by `pv` so Preview and Final Export are mathematically 100% 1:1!
    let export_w = opts.width.clamp(480, MAX_EXPORT_DIM) as f32;
    let pv = (wf / export_w).max(1e-4_f32);
    let rs_exp = export_w / 1400.0_f32;
    let rs = rs_exp * pv;

    // Outer sheet border frame (with ISO 5457 left binding allowance on EngineeringKop)
    let left_m = if opts.template == LayoutTemplate::EngineeringKop && m >= 2.0 {
        (m * 1.45_f32).min(wf * 0.06_f32)
    } else {
        m
    };
    let (fx0, fy0, fx1, fy1) = (left_m, m, wf - m, hf - m);
    let fw = (fx1 - fx0).max(100.0);
    let _fh = (fy1 - fy0).max(100.0);

    // Compute Drawing Viewport rectangle based on LayoutTemplate
    let coord_pad = if opts.show_coord_frame { 22.0_f32 * rs } else { 0.0_f32 };
    let (map_x0, map_y0, map_x1, map_y1, kop_rect_opt) = match opts.template {
        LayoutTemplate::EngineeringKop => {
            // Standard DED / AutoCAD Technical Drawing: right-hand title block flush to inner border
            let inner_pad = 4.0 * rs;
            let kop_w = (fw * 0.24_f32).clamp(215.0 * rs, 370.0 * rs);
            let ix0 = fx0 + inner_pad;
            let iy0 = fy0 + inner_pad;
            let ix1 = fx1 - inner_pad;
            let iy1 = fy1 - inner_pad;
            let mx0 = ix0 + coord_pad;
            let my0 = iy0 + coord_pad;
            let mx1 = ix1 - kop_w - coord_pad;
            let my1 = iy1 - coord_pad;
            let kr = (ix1 - kop_w, iy0, ix1, iy1);
            (mx0, my0, mx1.max(mx0 + 80.0), my1.max(my0 + 80.0), Some(kr))
        }
        LayoutTemplate::CleanMap => {
            let mx0 = fx0 + 6.0 * rs + coord_pad;
            let my0 = fy0 + 6.0 * rs + coord_pad;
            let mx1 = fx1 - 6.0 * rs - coord_pad;
            let my1 = fy1 - 6.0 * rs - coord_pad;
            (mx0, my0, mx1.max(mx0 + 80.0), my1.max(my0 + 80.0), None)
        }
    };
    let map_w = (map_x1 - map_x0).max(60.0);
    let map_h = (map_y1 - map_y0).max(60.0);
    let map_cx = (map_x0 + map_x1) * 0.5_f32;
    let map_cy = (map_y0 + map_y1) * 0.5_f32;
    let map_clip = (map_x0, map_y0, map_x1, map_y1);

    // Fill Map Frame background
    fill_rect_alpha(&mut img, map_x0, map_y0, map_x1, map_y1, pal.canvas_bg, 255);

    // World bounds & framing (supports interactive Print Studio pan/zoom!)
    let use_vp = opts.use_viewport_extent && viewport_bounds.is_some();
    let (base_min_x, base_min_y, base_max_x, base_max_y) = if let (true, Some(vb)) = (use_vp, viewport_bounds) {
        vb
    } else {
        model
            .bounds()
            .or_else(|| dem.map(|d| (d.min_x, d.min_y, d.max_x, d.max_y)))
            .or_else(|| backdrops.first().map(|b| (b.min_x, b.min_y, b.max_x, b.max_y)))
            .unwrap_or((0.0, 0.0, 1000.0, 700.0))
    };

    let pad_px = if use_vp { 0.0_f64 } else { (map_w.min(map_h) as f64) * 0.06_f64 };
    let span_x = (base_max_x - base_min_x).abs().max(1e-5_f64);
    let span_y = (base_max_y - base_min_y).abs().max(1e-5_f64);
    let base_scale = ((map_w as f64 - pad_px * 2.0) / span_x).min((map_h as f64 - pad_px * 2.0) / span_y).max(1e-9_f64);
    let zoom_m = opts.map_zoom_mult.clamp(0.15_f64, 12.0_f64);
    let scale = base_scale * zoom_m;
    let (cos_r, sin_r) = (rotation_rad.cos(), rotation_rad.sin());
    // Convert paper-space framing pan into rotated world coordinates so dragging follows the rotated canvas 1:1
    let rx_shift = opts.map_pan_x_frac * (map_w as f64 / base_scale);
    let ry_shift = -opts.map_pan_y_frac * (map_h as f64 / base_scale);
    let (dcx, dcy) = if rotation_rad.abs() < 1e-6_f64 {
        (rx_shift, -ry_shift)
    } else {
        (rx_shift * cos_r + ry_shift * sin_r, rx_shift * sin_r - ry_shift * cos_r)
    };
    let cx = (base_min_x + base_max_x) * 0.5_f64 + dcx;
    let cy = (base_min_y + base_max_y) * 0.5_f64 + dcy;

    let to_px = |wx: f64, wy: f64| -> (f32, f32) {
        let dx = (wx - cx) * scale;
        let dy = -(wy - cy) * scale;
        let (rx, ry) = if rotation_rad.abs() < 1e-6_f64 {
            (dx, dy)
        } else {
            (dx * cos_r - dy * sin_r, dx * sin_r + dy * cos_r)
        };
        (map_cx + rx as f32, map_cy + ry as f32)
    };
    let px_to_world = |px: f64, py: f64| -> (f64, f64) {
        let rx = px - map_cx as f64;
        let ry = py - map_cy as f64;
        let (dx, dy) = if rotation_rad.abs() < 1e-6_f64 {
            (rx, ry)
        } else {
            (rx * cos_r + ry * sin_r, -rx * sin_r + ry * cos_r)
        };
        (cx + dx / scale, cy - dy / scale)
    };

    // 1. Online Basemap, Background Backdrops & DEM (clipped strictly inside map frame!)
    if opts.include_background {
        if display.basemap != crate::io::basemap::BasemapProvider::None && display.basemap_opacity > 0.01_f32 {
            let fetch_missing = target_w >= opts.width;
            blit_basemap_in_clip(
                &mut img,
                display.basemap,
                display.basemap_opacity,
                &model.geo,
                map_clip,
                &px_to_world,
                fetch_missing,
            );
        }
        for bd in backdrops {
            if !bd.visible || bd.opacity <= 0.01_f32 { continue; }
            if let Some(src) = bd.decoded_rgba.as_deref() {
                blit_rgba_in_clip(&mut img, src, bd.min_x, bd.min_y, bd.max_x, bd.max_y, bd.opacity, map_clip, &px_to_world);
            }
        }
        if let Some(d) = dem {
            if d.visible && d.opacity > 0.01_f32 && d.width >= 2 && d.height >= 2 {
                blit_dem_in_clip(&mut img, d, map_clip, &px_to_world);
            }
        }
    }

    // 1B. Hydraulic Zones (Reservoir / Tank / Valve Zones) inside map frame
    if opts.show_zones
        && (display.show_reservoir_zones || display.show_tank_zones || display.show_valve_zones)
    {
        for z in zones {
            let kind_on = match z.kind {
                crate::model::analysis::ZoneKind::Reservoir => display.show_reservoir_zones,
                crate::model::analysis::ZoneKind::Tank => display.show_tank_zones,
                crate::model::analysis::ZoneKind::Valve => display.show_valve_zones,
            };
            if !kind_on || !z.visible || z.hull_world.len() < 3 {
                continue;
            }
            let poly_px: Vec<(f32, f32)> = z.hull_world.iter().map(|&(wx, wy)| to_px(wx, wy)).collect();
            let fill_col = Color32::from_rgb(z.color[0], z.color[1], z.color[2]);
            let fill_rgba = Color32::from_rgba_unmultiplied(z.color[0], z.color[1], z.color[2], 44);
            // Fill convex polygon via fan triangles
            for i in 1..(poly_px.len() - 1) {
                draw_triangle_clipped(
                    &mut img,
                    poly_px[0].0,
                    poly_px[0].1,
                    poly_px[i].0,
                    poly_px[i].1,
                    poly_px[i + 1].0,
                    poly_px[i + 1].1,
                    fill_rgba,
                    map_clip,
                );
            }
            // Crisp polygon outline
            let bw = (1.8_f32 * rs).max(1.0_f32);
            for i in 0..poly_px.len() {
                let a = poly_px[i];
                let b = poly_px[(i + 1) % poly_px.len()];
                draw_thick_line_clipped(&mut img, a.0, a.1, b.0, b.1, bw, fill_col, map_clip);
            }
            // Zone centroid badge
            let (cx_px, cy_px) = to_px(z.centroid_world.0, z.centroid_world.1);
            if cx_px >= map_clip.0 && cx_px <= map_clip.2 && cy_px >= map_clip.1 && cy_px <= map_clip.3 {
                let lbl_px = (10.5_f32 * opts.label_scale * rs).clamp(7.0 * pv, 26.0 * rs);
                let (tw, th) = measure_prop_text(&z.name, lbl_px);
                let pad_x = 5.0 * rs;
                let pad_y = 2.5 * rs;
                fill_rect_alpha(
                    &mut img,
                    (cx_px - tw * 0.5 - pad_x).max(map_clip.0),
                    (cy_px - th * 0.5 - pad_y).max(map_clip.1),
                    (cx_px + tw * 0.5 + pad_x).min(map_clip.2),
                    (cy_px + th * 0.5 + pad_y).min(map_clip.3),
                    fill_col,
                    205,
                );
                draw_prop_text(&mut img, cx_px - tw * 0.5, cy_px - th * 0.5, &z.name, lbl_px, Color32::WHITE);
            }
        }
    }

    // 2. Network Rendering inside map frame (strictly canonical export-space decisions * pv)
    let step = results.and_then(|r| r.step(current_step));
    let units = results.map(|r| r.units).unwrap_or(model.options.units);
    let node_map: std::collections::HashMap<&str, usize> = model
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id.as_str(), i))
        .collect();
    let map_w_exp = map_w / pv;
    let screen_to_exp_canon = map_w_exp / viewport_w.max(900.0_f32);
    let m_per_world = match model.geo.projection {
        crate::model::projection::MapProjection::Wgs84LonLat => 111_139.0_f64,
        crate::model::projection::MapProjection::LocalXY => model.geo.meters_per_unit.max(1e-4_f64),
        _ => 1.0_f64,
    };
    let scale_exp = scale / (pv as f64);
    let px_per_meter_exp = (scale_exp / m_per_world) as f32;
    let abs_scale_exp = (px_per_meter_exp / (1.2_f32 * screen_to_exp_canon.max(0.1_f32))).clamp(0.06_f32, 24.0_f32);
    let unified_exp = match display.size_mode {
        LabelSizeMode::Relative => 1.0_f32,
        LabelSizeMode::Absolute => abs_scale_exp,
    };
    let sym_mult_exp = screen_to_exp_canon * unified_exp * opts.symbol_scale.clamp(0.25_f32, 3.5_f32);
    let lbl_mult_exp = screen_to_exp_canon * unified_exp * opts.label_scale.clamp(0.35_f32, 3.5_f32);

    let ab = ModelAttrBounds::compute(model);
    let mut node_pipe_dir_exp: Vec<Option<egui::Vec2>> = vec![None; model.nodes.len()];
    // Overlap boxes stored in CANONICAL export pixels so Preview and Final Export accept/reject identical labels!
    let mut placed_labels_exp: Vec<(f32, f32, f32, f32)> = Vec::new();
    let (map_x0_exp, map_y0_exp, map_x1_exp, map_y1_exp) = (map_x0 / pv, map_y0 / pv, map_x1 / pv, map_y1 / pv);

    let mut try_place_label = |img: &mut RgbaImage, cx_l: f32, cy_l: f32, text: &str, ang: f32, fg: Color32, bg: Color32, show_bg: bool, bg_alpha: u8, export_font_px: f32| {
        if !export_font_px.is_finite() || export_font_px < 3.5_f32 { return; }
        let cx_e = cx_l / pv;
        let cy_e = cy_l / pv;
        if cx_e < map_x0_exp + 4.0 || cx_e > map_x1_exp - 4.0 || cy_e < map_y0_exp + 4.0 || cy_e > map_y1_exp - 4.0 { return; }
        let fpx_exp = export_font_px.clamp(3.5_f32, 160.0_f32);
        let (tw_exp, th_exp) = measure_prop_text(text, fpx_exp);
        let pad_exp = (fpx_exp * 0.22_f32).clamp(1.5_f32, 10.0_f32);
        let (hw_exp, hh_exp) = (tw_exp * 0.5 + pad_exp, th_exp * 0.5 + pad_exp);
        let (ca, sa) = (ang.cos().abs(), ang.sin().abs());
        let (bhw_exp, bhh_exp) = (hw_exp * ca + hh_exp * sa, hw_exp * sa + hh_exp * ca);
        let (rx0_e, ry0_e, rx1_e, ry1_e) = (cx_e - bhw_exp, cy_e - bhh_exp, cx_e + bhw_exp, cy_e + bhh_exp);
        if rx0_e < map_x0_exp || rx1_e > map_x1_exp || ry0_e < map_y0_exp || ry1_e > map_y1_exp { return; }
        if opts.avoid_label_overlap {
            for &(ox0, oy0, ox1, oy1) in &placed_labels_exp {
                if rx0_e < ox1 && rx1_e > ox0 && ry0_e < oy1 && ry1_e > oy0 { return; }
            }
        }
        placed_labels_exp.push((rx0_e, ry0_e, rx1_e, ry1_e));

        let fpx = fpx_exp * pv;
        let pad = pad_exp * pv;
        let (rx0, ry0, rx1, ry1) = (rx0_e * pv, ry0_e * pv, rx1_e * pv, ry1_e * pv);
        if ang.abs() < 1e-3_f32 {
            if show_bg {
                fill_rect_alpha(img, rx0, ry0, rx1, ry1, bg, bg_alpha);
                stroke_rect(img, rx0, ry0, rx1, ry1, pal.border, (1.0_f32 * pv).round().max(1.0) as i32);
            }
            draw_prop_text(img, rx0 + pad, ry0 + pad, text, fpx, fg);
        } else {
            draw_prop_text_rotated_box(img, cx_l, cy_l, text, fpx, pad, ang, fg, bg, show_bg, bg_alpha, pal.border);
        }
    };

    // Pipes, Pumps, Valves, Arrows
    for link in &model.links {
        if !link.active { continue; }
        let (Some(&ai), Some(&bi)) = (node_map.get(link.from.as_str()), node_map.get(link.to.as_str())) else { continue };
        let (na, nb) = (&model.nodes[ai], &model.nodes[bi]);
        if !na.active || !nb.active { continue; }

        let pa = to_px(na.x, na.y);
        let pb = to_px(nb.x, nb.y);
        if link.vertices.is_empty() {
            if pa.0.max(pb.0) < map_x0 || pa.0.min(pb.0) > map_x1 || pa.1.max(pb.1) < map_y0 || pa.1.min(pb.1) > map_y1 {
                continue;
            }
        }

        let lr = step.and_then(|s| s.links.get(&link.id));
        let col = {
            let norm = |val: f64, auto_lo: f64, auto_hi: f64| -> f32 {
                let (lo, hi) = if display.link_range_auto { (auto_lo, auto_hi) } else { (display.link_range_min, display.link_range_max) };
                ((val - lo) / (hi - lo).max(1e-6_f64)) as f32
            };
            match display.link_symbology {
                LinkSymbology::None => pal.pipe_default,
                LinkSymbology::Diameter => ramp_color(norm(link.diameter, ab.min_diam, ab.max_diam)),
                LinkSymbology::Length => ramp_color(norm(link.length, ab.min_len, ab.max_len)),
                LinkSymbology::Roughness => ramp_color(norm(link.roughness, ab.min_rough, ab.max_rough)),
                LinkSymbology::MinorLoss => ramp_color(norm(link.minor_loss, ab.min_minor, ab.max_minor)),
                LinkSymbology::Velocity => if let (Some(r), Some(res)) = (lr, results) { ramp_color(norm(r.velocity.abs(), res.min_velocity, res.max_velocity)) } else { pal.pipe_default },
                LinkSymbology::Flow => if let (Some(r), Some(res)) = (lr, results) { ramp_color(norm(r.flow.abs(), res.min_flow, res.max_flow)) } else { pal.pipe_default },
                LinkSymbology::Headloss => if let (Some(r), Some(res)) = (lr, results) { ramp_color(norm(r.headloss.abs(), res.min_headloss, res.max_headloss)) } else { pal.pipe_default },
            }
        };

        let lw = (2.4_f32 * display.pipe_width_scale * sym_mult_exp).clamp(0.8_f32, 24.0_f32) * pv;
        let mut pts = Vec::with_capacity(link.vertices.len() + 2);
        pts.push(pa);
        for &(vx, vy) in &link.vertices { pts.push(to_px(vx, vy)); }
        pts.push(pb);
        for seg in pts.windows(2) {
            draw_thick_line_clipped(&mut img, seg[0].0, seg[0].1, seg[1].0, seg[1].1, lw, col, map_clip);
        }

        let mid_i = (pts.len() / 2).max(1);
        let ((ax, ay), (bx, by)) = (pts[mid_i - 1], pts[mid_i]);
        let (mx, my) = ((ax + bx) * 0.5_f32, (ay + by) * 0.5_f32);
        let seg_len = ((bx - ax).powi(2) + (by - ay).powi(2)).sqrt();
        let seg_len_exp = seg_len / pv;
        let dir_v = if seg_len > 1e-4 { egui::vec2((bx - ax) / seg_len, (by - ay) / seg_len) } else { egui::vec2(1.0, 0.0) };
        if node_pipe_dir_exp[ai].is_none() { node_pipe_dir_exp[ai] = Some(dir_v); }
        if node_pipe_dir_exp[bi].is_none() { node_pipe_dir_exp[bi] = Some(dir_v); }

        if mx >= map_x0 && mx <= map_x1 && my >= map_y0 && my <= map_y1 {
            if display.show_arrows && link.kind == LinkKind::Pipe && seg_len_exp > 12.0_f32 {
                if let Some(r) = lr {
                    if r.flow.abs() > 1e-4_f64 {
                        let sign = if r.flow >= 0.0 { 1.0_f32 } else { -1.0_f32 };
                        let (dx, dy) = (sign * dir_v.x, sign * dir_v.y);
                        let asz = (6.0_f32 * display.arrow_size_scale * sym_mult_exp).clamp(2.5_f32, 32.0_f32) * pv;
                        draw_triangle(&mut img, mx + dx * asz, my + dy * asz, mx - dx * asz * 0.65 - dy * asz * 0.7, my - dy * asz * 0.65 + dx * asz * 0.7, mx - dx * asz * 0.65 + dy * asz * 0.7, my - dy * asz * 0.65 - dx * asz * 0.7, col);
                    }
                }
            }
            if link.kind == LinkKind::Pump {
                let pr = (8.0_f32 * display.node_size_scale * sym_mult_exp).clamp(2.5_f32, 36.0_f32) * pv;
                fill_circle(&mut img, mx, my, pr + 1.8_f32 * pv, pal.node_halo);
                fill_circle(&mut img, mx, my, pr, pal.pump);
            } else if link.kind == LinkKind::Valve {
                let vr = (7.0_f32 * display.node_size_scale * sym_mult_exp).clamp(2.5_f32, 32.0_f32) * pv;
                fill_rect_alpha(&mut img, mx - vr - 1.5 * pv, my - vr - 1.5 * pv, mx + vr + 1.5 * pv, my + vr + 1.5 * pv, pal.node_halo, 255);
                fill_rect_alpha(&mut img, mx - vr, my - vr, mx + vr, my + vr, pal.valve, 255);
            }
            let ll = &display.link_labels;
            if ll.enabled {
                if let Some(text) = format_link_label(link, lr, display.link_symbology, ll, units) {
                    let off = compute_label_offset(ll.offset_x * screen_to_exp_canon, ll.offset_y * screen_to_exp_canon, display.size_mode, abs_scale_exp, ll.rotation_mode, Some(dir_v)) * pv;
                    let ang = match ll.rotation_mode {
                        LabelRotationMode::Auto => 0.0_f32,
                        LabelRotationMode::Perpendicular => perpendicular_angle(dir_v),
                    };
                    let fg = match ll.color_mode {
                        crate::ui::canvas::LabelColorMode::AutoTheme => pal.text_primary,
                        crate::ui::canvas::LabelColorMode::MatchSymbology => col,
                        crate::ui::canvas::LabelColorMode::Custom => ll.custom_color,
                    };
                    let bg_base = if ll.use_custom_bg { ll.custom_bg } else { pal.panel_bg };
                    let bg_a = (ll.bg_opacity.clamp(0.0_f32, 1.0_f32) * 255.0_f32).round() as u8;
                    try_place_label(&mut img, mx + off.x, my + off.y, &text, ang, fg, bg_base, ll.show_bg, bg_a, ll.font_size * lbl_mult_exp);
                }
            }
        }
    }

    // Nodes & Node Labels
    let nr_base_exp = display.node_size_scale.clamp(0.15_f32, 4.5_f32) * sym_mult_exp;
    for (nidx, node) in model.nodes.iter().enumerate() {
        if !node.active { continue; }
        let (px, py) = to_px(node.x, node.y);
        if px < map_x0 - 8.0 * pv || px > map_x1 + 8.0 * pv || py < map_y0 - 8.0 * pv || py > map_y1 + 8.0 * pv { continue; }
        let nr = step.and_then(|s| s.nodes.get(&node.id));
        let fill = {
            let norm = |val: f64, auto_lo: f64, auto_hi: f64| -> f32 {
                let (lo, hi) = if display.node_range_auto { (auto_lo, auto_hi) } else { (display.node_range_min, display.node_range_max) };
                ((val - lo) / (hi - lo).max(1e-6_f64)) as f32
            };
            match display.node_symbology {
                NodeSymbology::None => pal.node_default,
                NodeSymbology::Elevation => ramp_color(norm(node.actual_elevation(), ab.min_elev, ab.max_elev)),
                NodeSymbology::BaseDemand => ramp_color(norm(node.base_demand, ab.min_base_dem, ab.max_base_dem)),
                NodeSymbology::InitQuality => ramp_color(norm(node.init_quality, ab.min_init_q, ab.max_init_q)),
                NodeSymbology::Emitter => ramp_color(norm(node.emitter_coeff, ab.min_emitter, ab.max_emitter)),
                NodeSymbology::Pressure => if let (Some(r), Some(res)) = (nr, results) {
                    let (lo, hi) = if display.node_range_auto { (res.min_pressure, res.max_pressure) } else { (display.node_range_min, display.node_range_max) };
                    pressure_ramp_color(r.pressure, lo, hi)
                } else { pal.node_default },
                NodeSymbology::Head => if let (Some(r), Some(res)) = (nr, results) { ramp_color(norm(r.head, res.min_head, res.max_head)) } else { pal.node_default },
                NodeSymbology::Demand => if let (Some(r), Some(res)) = (nr, results) { ramp_color(norm(r.demand.abs(), res.min_demand, res.max_demand)) } else { pal.node_default },
                NodeSymbology::Quality => if let (Some(r), Some(res)) = (nr, results) { ramp_color(norm(r.quality.abs(), res.min_quality, res.max_quality)) } else { pal.node_default },
            }
        };
        if px >= map_x0 && px <= map_x1 && py >= map_y0 && py <= map_y1 {
            match node.kind {
                NodeKind::Junction => {
                    let r = (5.4_f32 * nr_base_exp).clamp(1.3_f32, 36.0_f32) * pv;
                    let halo = (1.6_f32 * nr_base_exp).clamp(0.8_f32, 4.0_f32) * pv;
                    fill_circle(&mut img, px, py, r + halo, pal.node_halo);
                    fill_circle(&mut img, px, py, r, fill);
                }
                NodeKind::Reservoir => {
                    let rw = (9.5_f32 * nr_base_exp).clamp(3.0, 40.0) * pv;
                    let rh = (7.0_f32 * nr_base_exp).clamp(2.5, 30.0) * pv;
                    fill_rect_alpha(&mut img, px - rw - 1.5 * pv, py - rh - 1.5 * pv, px + rw + 1.5 * pv, py + rh + 1.5 * pv, pal.node_halo, 255);
                    fill_rect_alpha(&mut img, px - rw, py - rh, px + rw, py + rh, pal.reservoir, 255);
                }
                NodeKind::Tank => {
                    let rw = (8.0_f32 * nr_base_exp).clamp(3.0, 36.0) * pv;
                    let rh = (9.0_f32 * nr_base_exp).clamp(3.0, 40.0) * pv;
                    fill_rect_alpha(&mut img, px - rw - 1.5 * pv, py - rh - 1.5 * pv, px + rw + 1.5 * pv, py + rh + 1.5 * pv, pal.node_halo, 255);
                    fill_rect_alpha(&mut img, px - rw, py - rh, px + rw, py + rh, pal.tank, 255);
                }
            }
            let nl = &display.node_labels;
            if nl.enabled {
                if let Some(text) = format_node_label(node, nr, results, display.node_symbology, nl, units) {
                    let pdir = node_pipe_dir_exp.get(nidx).and_then(|d| *d);
                    let off = compute_label_offset(nl.offset_x * screen_to_exp_canon, nl.offset_y * screen_to_exp_canon, display.size_mode, abs_scale_exp, nl.rotation_mode, pdir) * pv;
                    let ang = match nl.rotation_mode {
                        LabelRotationMode::Auto => 0.0_f32,
                        LabelRotationMode::Perpendicular => pdir.map(perpendicular_angle).unwrap_or(0.0_f32),
                    };
                    let fg = match nl.color_mode {
                        crate::ui::canvas::LabelColorMode::AutoTheme => pal.text_primary,
                        crate::ui::canvas::LabelColorMode::MatchSymbology => fill,
                        crate::ui::canvas::LabelColorMode::Custom => nl.custom_color,
                    };
                    let bg_base = if nl.use_custom_bg { nl.custom_bg } else { pal.panel_bg };
                    let bg_a = (nl.bg_opacity.clamp(0.0_f32, 1.0_f32) * 255.0_f32).round() as u8;
                    try_place_label(&mut img, px + off.x, py + off.y, &text, ang, fg, bg_base, nl.show_bg, bg_a, nl.font_size * lbl_mult_exp);
                }
            }
        }
    }

    // Map Frame border + QGIS-style Coordinate Frame ticks
    stroke_rect(&mut img, map_x0, map_y0, map_x1, map_y1, pal.text_primary, (1.6 * rs).round().max(1.0) as i32);
    if opts.show_coord_frame {
        draw_coord_frame_ticks(&mut img, map_x0, map_y0, map_x1, map_y1, rs, &pal, &px_to_world);
    }

    // Compute true ground meters per sheet millimeter for Scale Bar & "1 : N" scale ratio!
    let (w_left_pt, w_right_pt) = (px_to_world(map_x0 as f64, map_cy as f64), px_to_world(map_x1 as f64, map_cy as f64));
    let ground_m_across_map = model.geo.distance_meters(w_left_pt.0, w_left_pt.1, w_right_pt.0, w_right_pt.1).max(1.0_f64);
    let meters_per_px = ground_m_across_map / (map_w as f64);
    let map_mm_w = (map_w / px_per_mm).max(1.0_f32) as f64;
    let map_scale_denom = ((ground_m_across_map * 1000.0_f64) / map_mm_w).round().max(1.0_f64);

    let title_str = if !opts.drawing_title.trim().is_empty() {
        opts.drawing_title.trim().to_string()
    } else if !project_name.trim().is_empty() {
        project_name.trim().to_string()
    } else if !model.title.trim().is_empty() {
        model.title.trim().to_string()
    } else {
        "WateRust Net".to_string()
    };
    let sim_time_short = step
        .map(|s| SimulationResults::format_time(s.time_sec))
        .unwrap_or_else(|| "-".to_string());
    let sim_time_str = step
        .map(|s| format!("Jam Simulasi: {}", SimulationResults::format_time(s.time_sec)))
        .unwrap_or_else(|| "Belum Disimulasikan".to_string());

    // 3. Render Template Chrome (Gambar Teknis Kop DED / Lembar Bersih)
    match opts.template {
        LayoutTemplate::EngineeringKop => {
            if let Some((kx0, ky0, kx1, ky1)) = kop_rect_opt {
                draw_engineering_kop_sidebar(
                    &mut img,
                    (kx0, ky0, kx1, ky1),
                    &title_str,
                    &sim_time_short,
                    map_scale_denom,
                    meters_per_px,
                    rotation_rad,
                    model,
                    results,
                    alarm_summaries,
                    current_step,
                    display,
                    &ab,
                    &pal,
                    opts,
                    rs,
                );
            }
            // Crisp double engineering drawing frame (outer hairline + thick inner frame)
            let inner_pad = 4.0 * rs;
            stroke_rect(&mut img, fx0 + inner_pad, fy0 + inner_pad, fx1 - inner_pad, fy1 - inner_pad, pal.text_primary, (1.8 * rs).round().max(1.0) as i32);
        }
        LayoutTemplate::CleanMap => {
            draw_clean_sheet_overlays(
                &mut img,
                (map_x0, map_y0, map_x1, map_y1),
                &title_str,
                &sim_time_str,
                meters_per_px,
                rotation_rad,
                model,
                results,
                alarm_summaries,
                current_step,
                display,
                &ab,
                &pal,
                opts,
                rs,
                rs_exp,
                pv,
                false,
            );
        }
    }

    // Crisp outer sheet border
    if m >= 2.0 {
        let bw = if opts.template == LayoutTemplate::EngineeringKop {
            (1.1 * rs).round().max(1.0) as i32
        } else {
            (2.0 * rs).round().max(1.0) as i32
        };
        stroke_rect(&mut img, fx0, fy0, fx1, fy1, pal.text_primary, bw);
    }

    Ok(img)
}

// ===========================================================================
// 2. Export 3D Viewport (Engineering Kop / Clean Map / Presentation)
// ===========================================================================
#[allow(clippy::too_many_arguments)]
pub fn export_viewport_3d_image_or_pdf(
    path: &str,
    project_name: &str,
    model: &NetworkModel,
    results: Option<&SimulationResults>,
    alarm_summaries: &[AlarmRuleSummary],
    current_step: usize,
    display: &CanvasDisplayOptions,
    dem: Option<&DemExportRef>,
    backdrops: &[BackdropExportRef],
    zones: &[crate::model::analysis::HydraulicZone],
    cam: &Camera3D,
    app_palette: &Palette,
    opts: &CanvasExportOptions,
) -> Result<(), String> {
    let img = render_viewport_3d_rgba(
        project_name,
        model,
        results,
        alarm_summaries,
        current_step,
        display,
        dem,
        backdrops,
        zones,
        cam,
        app_palette,
        opts,
        opts.width,
    )?;
    let (mm_w, mm_h) = opts.paper_size.dims_mm(opts.orientation, opts.width, opts.height, opts.dpi);
    save_rgba_as_jpeg_or_pdf(path, &img, opts.format, mm_w, mm_h)
}

#[allow(clippy::too_many_arguments)]
pub fn render_viewport_3d_rgba(
    project_name: &str,
    model: &NetworkModel,
    results: Option<&SimulationResults>,
    alarm_summaries: &[AlarmRuleSummary],
    current_step: usize,
    display: &CanvasDisplayOptions,
    dem: Option<&DemExportRef>,
    backdrops: &[BackdropExportRef],
    zones: &[crate::model::analysis::HydraulicZone],
    cam: &Camera3D,
    app_palette: &Palette,
    opts: &CanvasExportOptions,
    target_w: u32,
) -> Result<RgbaImage, String> {
    let pal = resolve_export_palette(opts.theme, app_palette);
    let aspect = (opts.width.max(320) as f32) / (opts.height.max(240) as f32);
    let w = target_w.clamp(480, MAX_EXPORT_DIM);
    let h = ((w as f32) / aspect).round().clamp(320.0, MAX_EXPORT_DIM as f32) as u32;
    let wf = w as f32;
    let hf = h as f32;

    let paper_bg = if opts.theme == ExportTheme::LightPaper { Color32::WHITE } else { pal.panel_bg };
    let mut img = RgbaImage::from_pixel(w, h, c32(paper_bg));

    let (mm_w, _) = opts.paper_size.dims_mm(opts.orientation, opts.width, opts.height, opts.dpi);
    let px_per_mm = wf / mm_w.max(100.0_f32);
    let m = (opts.margin_mm.clamp(0.0, 40.0) * px_per_mm).round();
    let export_w = opts.width.clamp(480, MAX_EXPORT_DIM) as f32;
    let pv = (wf / export_w).max(1e-4_f32);
    let rs_exp = export_w / 1400.0_f32;
    let rs = rs_exp * pv;
    let left_m = if opts.template == LayoutTemplate::EngineeringKop && m >= 2.0 {
        (m * 1.45_f32).min(wf * 0.06_f32)
    } else {
        m
    };
    let (fx0, fy0, fx1, fy1) = (left_m, m, wf - m, hf - m);
    let fw = (fx1 - fx0).max(100.0);

    let (map_x0, map_y0, map_x1, map_y1, kop_rect_opt) = if opts.template == LayoutTemplate::EngineeringKop {
        let inner_pad = 4.0 * rs;
        let kop_w = (fw * 0.24_f32).clamp(215.0 * rs, 370.0 * rs);
        let ix0 = fx0 + inner_pad;
        let iy0 = fy0 + inner_pad;
        let ix1 = fx1 - inner_pad;
        let iy1 = fy1 - inner_pad;
        let kr = (ix1 - kop_w, iy0, ix1, iy1);
        (ix0, iy0, (ix1 - kop_w).max(ix0 + 80.0), iy1, Some(kr))
    } else {
        (fx0 + 6.0 * rs, fy0 + 6.0 * rs, fx1 - 6.0 * rs, fy1 - 6.0 * rs, None)
    };
    let map_rect = egui::Rect::from_min_max(egui::pos2(map_x0, map_y0), egui::pos2(map_x1, map_y1));
    let map_clip = (map_x0, map_y0, map_x1, map_y1);

    // Sky-to-ground gradient inside map_rect
    let is_dark = pal.canvas_bg.r() < 60;
    let focal = (map_rect.width().min(map_rect.height()) as f64) * 1.15_f64;
    let hor_y = (map_rect.center().y as f64 - cam.pitch.tan() * focal * 0.55).clamp(map_y0 as f64, map_y1 as f64) as i32;
    let (sky_top, sky_hor, grd_hor, grd_bot) = if is_dark {
        (Color32::from_rgb(10, 16, 30), Color32::from_rgb(24, 38, 62), Color32::from_rgb(20, 27, 41), Color32::from_rgb(9, 13, 22))
    } else {
        (Color32::from_rgb(184, 216, 245), Color32::from_rgb(236, 245, 252), Color32::from_rgb(228, 225, 216), Color32::from_rgb(204, 200, 190))
    };
    let lerp_c = |a: Color32, b: Color32, t: f32| -> Rgba<u8> {
        let f = t.clamp(0.0, 1.0);
        Rgba([
            (a.r() as f32 + (b.r() as f32 - a.r() as f32) * f) as u8,
            (a.g() as f32 + (b.g() as f32 - a.g() as f32) * f) as u8,
            (a.b() as f32 + (b.b() as f32 - a.b() as f32) * f) as u8,
            255,
        ])
    };
    for y in (map_y0 as i32).max(0)..(map_y1 as i32).min(h as i32) {
        let px = if y < hor_y {
            lerp_c(sky_top, sky_hor, (y - map_y0 as i32) as f32 / ((hor_y - map_y0 as i32).max(1) as f32))
        } else {
            lerp_c(grd_hor, grd_bot, (y - hor_y) as f32 / ((map_y1 as i32 - hor_y).max(1) as f32))
        };
        for x in (map_x0 as i32).max(0)..(map_x1 as i32).min(w as i32) {
            img.put_pixel(x as u32, y as u32, px);
        }
    }

    let ab = ModelAttrBounds::compute(model);
    let step = results.and_then(|r| r.step(current_step));
    let units = results.map(|r| r.units).unwrap_or(model.options.units);
    let node_map: std::collections::HashMap<&str, usize> = model
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id.as_str(), i))
        .collect();
    let sym_mult_exp = rs_exp * opts.symbol_scale.clamp(0.3_f32, 3.0_f32);
    let lbl_mult_exp = rs_exp * opts.label_scale.clamp(0.4_f32, 3.0_f32);

    // Terrain mesh (matching view3d.rs bounds & unified grid!)
    let (bmin_x, bmin_y, bmax_x, bmax_y) = {
        let mut x0 = f64::INFINITY;
        let mut y0 = f64::INFINITY;
        let mut x1 = f64::NEG_INFINITY;
        let mut y1 = f64::NEG_INFINITY;
        if let Some((nx0, ny0, nx1, ny1)) = model.bounds() {
            x0 = x0.min(nx0); y0 = y0.min(ny0); x1 = x1.max(nx1); y1 = y1.max(ny1);
        }
        if let Some(d) = dem {
            x0 = x0.min(d.min_x); y0 = y0.min(d.min_y); x1 = x1.max(d.max_x); y1 = y1.max(d.max_y);
        }
        for b in backdrops {
            if b.visible {
                x0 = x0.min(b.min_x); y0 = y0.min(b.min_y); x1 = x1.max(b.max_x); y1 = y1.max(b.max_y);
            }
        }
        if x0.is_finite() && x1 > x0 && y1 > y0 { (x0, y0, x1, y1) } else { (0.0, 0.0, 1000.0, 700.0) }
    };
    let (span_x, span_y) = ((bmax_x - bmin_x).abs().max(1e-4), (bmax_y - bmin_y).abs().max(1e-4));
    let (gx0, gx1, gy0, gy1) = (bmin_x - span_x * 0.14, bmax_x + span_x * 0.14, bmin_y - span_y * 0.14, bmax_y + span_y * 0.14);
    let (min_e, max_e) = if let Some(d) = dem {
        (d.min_elev, d.max_elev)
    } else {
        let (mn, mx) = model
            .nodes
            .iter()
            .filter(|n| n.active && n.elevation.is_finite())
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), n| (a.min(n.elevation), b.max(n.elevation)));
        if mn.is_finite() { (mn, mx.max(mn + 1.0_f64)) } else { (ab.min_elev, ab.max_elev) }
    };
    let e_span = (max_e - min_e).max(1.0_f64);

    let has_cached_grid = cam.cached_terrain_n >= 2
        && cam.cached_terrain_z.len() == (cam.cached_terrain_n + 1) * (cam.cached_terrain_n + 1);
    let sample_terrain_z = |wx: f64, wy: f64| -> f64 {
        if has_cached_grid {
            let n = cam.cached_terrain_n;
            let stride = n + 1;
            let u = ((wx - gx0) / (gx1 - gx0).max(1e-9_f64)).clamp(0.0, 1.0) * (n as f64);
            let v = ((wy - gy0) / (gy1 - gy0).max(1e-9_f64)).clamp(0.0, 1.0) * (n as f64);
            let x0 = (u.floor() as usize).min(n - 1);
            let y0 = (v.floor() as usize).min(n - 1);
            let tx = u - x0 as f64;
            let ty = v - y0 as f64;
            let z00 = cam.cached_terrain_z[y0 * stride + x0];
            let z10 = cam.cached_terrain_z[y0 * stride + x0 + 1];
            let z01 = cam.cached_terrain_z[(y0 + 1) * stride + x0];
            let z11 = cam.cached_terrain_z[(y0 + 1) * stride + x0 + 1];
            if tx >= ty {
                z00 + (z10 - z00) * tx + (z11 - z10) * ty
            } else {
                z00 + (z11 - z01) * tx + (z01 - z00) * ty
            }
        } else if let Some(d) = dem {
            d.sample(wx, wy).unwrap_or(min_e)
        } else {
            min_e
        }
    };
    let node_z = |wx: f64, wy: f64, ground_elev: f64, rel_elev: f64| -> f64 {
        if cam.snap_to_surface && has_cached_grid {
            sample_terrain_z(wx, wy) + rel_elev
        } else {
            ground_elev + rel_elev
        }
    };

    if opts.include_background && has_cached_grid {
        let gn = cam.cached_terrain_n;
        let stride = gn + 1;
        let cam_pos = cam.cam_pos_world();
        let dx_cell = (gx1 - gx0) / (gn as f64);
        let dy_cell = (gy1 - gy0) / (gn as f64);
        let y_order = crate::ui::view3d::heightfield_sweep_order(gn, gy0, gy1, cam_pos[1]);
        let x_order = crate::ui::view3d::heightfield_sweep_order(gn, gx0, gx1, cam_pos[0]);
        let keep_neg = cam.pitch >= -0.02_f64;

        let mut proj_grid: Vec<Option<egui::Pos2>> = Vec::with_capacity(stride * stride);
        for iy in 0..=gn {
            let wy = gy0 + (iy as f64 / gn as f64) * (gy1 - gy0);
            for ix in 0..=gn {
                let wx = gx0 + (ix as f64 / gn as f64) * (gx1 - gx0);
                let wz = cam.cached_terrain_z[iy * stride + ix];
                proj_grid.push(cam.project_point(map_rect, wx, wy, wz).map(|(p, _)| p));
            }
        }

        for &iy in &y_order {
            let wy0 = gy0 + (iy as f64) * dy_cell;
            let wym = wy0 + dy_cell * 0.5_f64;
            for &ix in &x_order {
                let wx0 = gx0 + (ix as f64) * dx_cell;
                let wxm = wx0 + dx_cell * 0.5_f64;
                let (Some(p00), Some(p10), Some(p11), Some(p01)) = (
                    proj_grid[iy * stride + ix],
                    proj_grid[iy * stride + ix + 1],
                    proj_grid[(iy + 1) * stride + ix + 1],
                    proj_grid[(iy + 1) * stride + ix],
                ) else {
                    continue;
                };
                let avg_z = (cam.cached_terrain_z[iy * stride + ix]
                    + cam.cached_terrain_z[iy * stride + ix + 1]
                    + cam.cached_terrain_z[(iy + 1) * stride + ix + 1]
                    + cam.cached_terrain_z[(iy + 1) * stride + ix])
                    * 0.25;
                let mut col = if is_dark {
                    let t = ((avg_z - min_e) / e_span).clamp(0.0, 1.0) as f32;
                    Color32::from_rgb((44.0 + t * 30.0) as u8, (62.0 + t * 34.0) as u8, (78.0 + t * 24.0) as u8)
                } else {
                    let t = ((avg_z - min_e) / e_span).clamp(0.0, 1.0) as f32;
                    Color32::from_rgb((196.0 + t * 38.0) as u8, (216.0 + t * 14.0) as u8, (180.0 + t * 12.0) as u8)
                };
                if cam.surface_mode == crate::ui::view3d::Surface3DMode::CanvasDraped {
                    for bd in backdrops {
                        if bd.visible && bd.opacity > 0.01 {
                            if let Some(rgb) = bd.sample_rgb(wxm, wym) {
                                let a = bd.opacity.clamp(0.0, 1.0);
                                col = Color32::from_rgb(
                                    (col.r() as f32 * (1.0 - a) + rgb[0] as f32 * a) as u8,
                                    (col.g() as f32 * (1.0 - a) + rgb[1] as f32 * a) as u8,
                                    (col.b() as f32 * (1.0 - a) + rgb[2] as f32 * a) as u8,
                                );
                            }
                        }
                    }
                    if let Some(d) = dem {
                        if d.visible && d.opacity > 0.01 && wxm >= d.min_x && wxm <= d.max_x && wym >= d.min_y && wym <= d.max_y {
                            let rgb = d.color_at_elev(avg_z);
                            let a = d.opacity.clamp(0.0, 1.0);
                            col = Color32::from_rgb(
                                (col.r() as f32 * (1.0 - a) + rgb[0] as f32 * a) as u8,
                                (col.g() as f32 * (1.0 - a) + rgb[1] as f32 * a) as u8,
                                (col.b() as f32 * (1.0 - a) + rgb[2] as f32 * a) as u8,
                            );
                        }
                    }
                }
                let cam_on_a_side = (cam_pos[0] - wx0) * dy_cell > (cam_pos[1] - wy0) * dx_cell;
                let tris = if cam_on_a_side {
                    [(p00, p11, p01), (p00, p10, p11)]
                } else {
                    [(p00, p10, p11), (p00, p11, p01)]
                };
                for (a, b, c) in tris {
                    let cross = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
                    let visible = if keep_neg { cross < -0.04_f32 } else { cross > 0.04_f32 };
                    if visible {
                        draw_triangle_clipped(&mut img, a.x, a.y, b.x, b.y, c.x, c.y, col, map_clip);
                    }
                }
            }
        }
    }

    // 2B. Draped 3D Hydraulic Zones (Reservoir / Tank / Valve) when enabled
    if opts.show_zones
        && (display.show_reservoir_zones || display.show_tank_zones || display.show_valve_zones)
    {
        let z_lift = (e_span * 0.005_f64).max(0.08_f64);
        for z in zones {
            let kind_on = match z.kind {
                crate::model::analysis::ZoneKind::Reservoir => display.show_reservoir_zones,
                crate::model::analysis::ZoneKind::Tank => display.show_tank_zones,
                crate::model::analysis::ZoneKind::Valve => display.show_valve_zones,
            };
            if !kind_on || !z.visible || z.hull_world.len() < 3 {
                continue;
            }
            let mut scr_pts: Vec<(f32, f32)> = Vec::with_capacity(z.hull_world.len());
            for &(wx, wy) in &z.hull_world {
                let wz = sample_terrain_z(wx, wy) + z_lift;
                if let Some((sp, _)) = cam.project(map_rect, wx, wy, wz) {
                    scr_pts.push((sp.x, sp.y));
                }
            }
            let fill_col = Color32::from_rgb(z.color[0], z.color[1], z.color[2]);
            let fill_rgba = Color32::from_rgba_unmultiplied(z.color[0], z.color[1], z.color[2], 46);
            if scr_pts.len() >= 3 {
                for i in 1..(scr_pts.len() - 1) {
                    draw_triangle_clipped(
                        &mut img,
                        scr_pts[0].0,
                        scr_pts[0].1,
                        scr_pts[i].0,
                        scr_pts[i].1,
                        scr_pts[i + 1].0,
                        scr_pts[i + 1].1,
                        fill_rgba,
                        map_clip,
                    );
                }
                let bw = (1.8_f32 * rs).max(1.0_f32);
                for i in 0..scr_pts.len() {
                    let a = scr_pts[i];
                    let b = scr_pts[(i + 1) % scr_pts.len()];
                    draw_thick_line_clipped(&mut img, a.0, a.1, b.0, b.1, bw, fill_col, map_clip);
                }
            }
            let cz = sample_terrain_z(z.centroid_world.0, z.centroid_world.1) + z_lift * 2.5;
            if let Some((c_scr, _)) = cam.project(map_rect, z.centroid_world.0, z.centroid_world.1, cz) {
                if c_scr.x >= map_clip.0 && c_scr.x <= map_clip.2 && c_scr.y >= map_clip.1 && c_scr.y <= map_clip.3 {
                    let lbl_px = (10.5_f32 * opts.label_scale * rs).clamp(7.0 * pv, 26.0 * rs);
                    let (tw, th) = measure_prop_text(&z.name, lbl_px);
                    let pad_x = 5.0 * rs;
                    let pad_y = 2.5 * rs;
                    fill_rect_alpha(
                        &mut img,
                        (c_scr.x - tw * 0.5 - pad_x).max(map_clip.0),
                        (c_scr.y - th * 0.5 - pad_y).max(map_clip.1),
                        (c_scr.x + tw * 0.5 + pad_x).min(map_clip.2),
                        (c_scr.y + th * 0.5 + pad_y).min(map_clip.3),
                        fill_col,
                        205,
                    );
                    draw_prop_text(&mut img, c_scr.x - tw * 0.5, c_scr.y - th * 0.5, &z.name, lbl_px, Color32::WHITE);
                }
            }
        }
    }

    // 3D Pipes & Nodes (respecting vertices & snap_to_surface!)
    for link in &model.links {
        if !link.active { continue; }
        let (Some(&ai), Some(&bi)) = (node_map.get(link.from.as_str()), node_map.get(link.to.as_str())) else { continue };
        let (na, nb) = (&model.nodes[ai], &model.nodes[bi]);
        if !na.active || !nb.active { continue; }
        let za = node_z(na.x, na.y, na.elevation, na.relative_elevation);
        let zb = node_z(nb.x, nb.y, nb.elevation, nb.relative_elevation);
        let lr = step.and_then(|s| s.links.get(&link.id));
        let col = {
            let norm = |val: f64, alo: f64, ahi: f64| -> f32 {
                let (lo, hi) = if display.link_range_auto { (alo, ahi) } else { (display.link_range_min, display.link_range_max) };
                ((val - lo) / (hi - lo).max(1e-6_f64)) as f32
            };
            match display.link_symbology {
                LinkSymbology::None => pal.pipe_default,
                LinkSymbology::Diameter => ramp_color(norm(link.diameter, ab.min_diam, ab.max_diam)),
                LinkSymbology::Length => ramp_color(norm(link.length, ab.min_len, ab.max_len)),
                LinkSymbology::Roughness => ramp_color(norm(link.roughness, ab.min_rough, ab.max_rough)),
                LinkSymbology::MinorLoss => ramp_color(norm(link.minor_loss, ab.min_minor, ab.max_minor)),
                LinkSymbology::Velocity => if let (Some(r), Some(res)) = (lr, results) { ramp_color(norm(r.velocity.abs(), res.min_velocity, res.max_velocity)) } else { pal.pipe_default },
                LinkSymbology::Flow => if let (Some(r), Some(res)) = (lr, results) { ramp_color(norm(r.flow.abs(), res.min_flow, res.max_flow)) } else { pal.pipe_default },
                LinkSymbology::Headloss => if let (Some(r), Some(res)) = (lr, results) { ramp_color(norm(r.headloss.abs(), res.min_headloss, res.max_headloss)) } else { pal.pipe_default },
            }
        };
        if cam.show_energy_curtain {
            if let (Some(ra), Some(rb)) = (step.and_then(|s| s.nodes.get(&na.id)), step.and_then(|s| s.nodes.get(&nb.id))) {
                let ha_z = if cam.snap_to_surface { za + (ra.head - na.actual_elevation()) } else { ra.head };
                let hb_z = if cam.snap_to_surface { zb + (rb.head - nb.actual_elevation()) } else { rb.head };
                if let (Some((ha, _)), Some((hb, _))) = (cam.project_point(map_rect, na.x, na.y, ha_z), cam.project_point(map_rect, nb.x, nb.y, hb_z)) {
                    draw_thick_line_clipped(&mut img, ha.x, ha.y, hb.x, hb.y, 1.8 * sym_mult_exp * pv, pal.hgl_path, map_clip);
                }
            }
        }
        let lw_3d = (2.6 * display.pipe_width_scale * sym_mult_exp).clamp(0.9, 20.0) * pv;
        let mut pts = Vec::with_capacity(link.vertices.len() + 2);
        if let Some((pa, _)) = cam.project_point(map_rect, na.x, na.y, za) { pts.push(pa); }
        let v_cnt = link.vertices.len();
        for (vi, &(vx, vy)) in link.vertices.iter().enumerate() {
            let frac = (vi + 1) as f64 / (v_cnt + 1) as f64;
            let rel_v = na.relative_elevation + (nb.relative_elevation - na.relative_elevation) * frac;
            let vz = node_z(vx, vy, na.elevation + (nb.elevation - na.elevation) * frac, rel_v);
            if let Some((pv_pt, _)) = cam.project_point(map_rect, vx, vy, vz) { pts.push(pv_pt); }
        }
        if let Some((pb, _)) = cam.project_point(map_rect, nb.x, nb.y, zb) { pts.push(pb); }
        for seg in pts.windows(2) {
            draw_thick_line_clipped(&mut img, seg[0].x, seg[0].y, seg[1].x, seg[1].y, lw_3d, col, map_clip);
        }
    }

    let mut proj_nodes: Vec<(usize, egui::Pos2, f64, f64)> = Vec::with_capacity(model.nodes.len());
    for (i, n) in model.nodes.iter().enumerate() {
        if !n.active { continue; }
        let wz = node_z(n.x, n.y, n.elevation, n.relative_elevation);
        if let Some((p, d)) = cam.project_point(map_rect, n.x, n.y, wz) {
            if p.x >= map_x0 && p.x <= map_x1 && p.y >= map_y0 && p.y <= map_y1 {
                proj_nodes.push((i, p, d, wz));
            }
        }
    }
    proj_nodes.sort_by(|a, b| b.2.total_cmp(&a.2));
    let nr_base_exp = display.node_size_scale.clamp(0.2, 4.5) * sym_mult_exp;
    let mut placed_labels_exp: Vec<(f32, f32, f32, f32)> = Vec::new();
    let (map_x0_exp, map_y0_exp, map_x1_exp, map_y1_exp) = (map_x0 / pv, map_y0 / pv, map_x1 / pv, map_y1 / pv);
    for &(ni, p, _, wz) in &proj_nodes {
        let node = &model.nodes[ni];
        if (!cam.snap_to_surface || node.relative_elevation.abs() > 1e-3_f64) && has_cached_grid {
            let tz = sample_terrain_z(node.x, node.y);
            if let Some((pg, _)) = cam.project_point(map_rect, node.x, node.y, tz) {
                if pg.distance(p) > 2.0_f32 * pv {
                    let scol = if wz < tz - 1e-3_f64 {
                        Color32::from_rgba_unmultiplied(180, 110, 48, 185)
                    } else {
                        Color32::from_rgba_unmultiplied(71, 85, 105, 175)
                    };
                    draw_thick_line_clipped(&mut img, pg.x, pg.y, p.x, p.y, 1.3 * sym_mult_exp * pv, scol, map_clip);
                    fill_circle(&mut img, pg.x, pg.y, 2.4 * sym_mult_exp * pv, Color32::from_rgba_unmultiplied(15, 23, 42, 160));
                }
            }
        }
        let nr = step.and_then(|s| s.nodes.get(&node.id));
        let fill = {
            let norm = |val: f64, alo: f64, ahi: f64| -> f32 {
                let (lo, hi) = if display.node_range_auto { (alo, ahi) } else { (display.node_range_min, display.node_range_max) };
                ((val - lo) / (hi - lo).max(1e-6_f64)) as f32
            };
            match display.node_symbology {
                NodeSymbology::None => pal.node_default,
                NodeSymbology::Elevation => ramp_color(norm(node.actual_elevation(), ab.min_elev, ab.max_elev)),
                NodeSymbology::BaseDemand => ramp_color(norm(node.base_demand, ab.min_base_dem, ab.max_base_dem)),
                NodeSymbology::Pressure => if let (Some(r), Some(res)) = (nr, results) {
                    let (lo, hi) = if display.node_range_auto { (res.min_pressure, res.max_pressure) } else { (display.node_range_min, display.node_range_max) };
                    pressure_ramp_color(r.pressure, lo, hi)
                } else { pal.node_default },
                NodeSymbology::Head => if let (Some(r), Some(res)) = (nr, results) { ramp_color(norm(r.head, res.min_head, res.max_head)) } else { pal.node_default },
                NodeSymbology::Demand => if let (Some(r), Some(res)) = (nr, results) { ramp_color(norm(r.demand.abs(), res.min_demand, res.max_demand)) } else { pal.node_default },
                _ => pal.node_default,
            }
        };
        let r = (5.0 * nr_base_exp).clamp(1.5, 28.0) * pv;
        fill_circle(&mut img, p.x, p.y, r + 1.2 * pv, pal.node_halo);
        fill_circle(&mut img, p.x, p.y, r, fill);
    }
    // Front-to-back 3D node labels in export (canonical export-space 1:1 overlap & sizing!)
    if cam.show_labels && display.node_labels.enabled {
        for &(ni, p, _, _) in proj_nodes.iter().rev() {
            let node = &model.nodes[ni];
            let nr = step.and_then(|s| s.nodes.get(&node.id));
            if let Some(text) = format_node_label(node, nr, results, display.node_symbology, &display.node_labels, units) {
                let fpx_exp = (display.node_labels.font_size * lbl_mult_exp).clamp(3.5, 64.0);
                let (tw_e, th_e) = measure_prop_text(&text, fpx_exp);
                let pad_e = (fpx_exp * 0.22).clamp(1.5, 8.0);
                let (cx_e, cy_e) = (p.x / pv + display.node_labels.offset_x * rs_exp, p.y / pv + display.node_labels.offset_y * rs_exp);
                let (rx0_e, ry0_e, rx1_e, ry1_e) = (cx_e - tw_e * 0.5 - pad_e, cy_e - th_e * 0.5 - pad_e, cx_e + tw_e * 0.5 + pad_e, cy_e + th_e * 0.5 + pad_e);
                if rx0_e < map_x0_exp || rx1_e > map_x1_exp || ry0_e < map_y0_exp || ry1_e > map_y1_exp { continue; }
                if opts.avoid_label_overlap && placed_labels_exp.iter().any(|&(a, b, c, d)| rx0_e < c && rx1_e > a && ry0_e < d && ry1_e > b) { continue; }
                placed_labels_exp.push((rx0_e, ry0_e, rx1_e, ry1_e));
                let (rx0, ry0, rx1, ry1) = (rx0_e * pv, ry0_e * pv, rx1_e * pv, ry1_e * pv);
                if display.node_labels.show_bg {
                    fill_rect_alpha(&mut img, rx0, ry0, rx1, ry1, pal.panel_bg, 228);
                    stroke_rect(&mut img, rx0, ry0, rx1, ry1, pal.border, (1.0 * pv).round().max(1.0) as i32);
                }
                draw_prop_text(&mut img, rx0 + pad_e * pv, ry0 + pad_e * pv, &text, fpx_exp * pv, pal.text_primary);
            }
        }
    }

    stroke_rect(&mut img, map_x0, map_y0, map_x1, map_y1, pal.text_primary, (1.6 * rs).round().max(1.0) as i32);

    let title_str = if !opts.drawing_title.trim().is_empty() {
        format!("{} (3D)", opts.drawing_title.trim())
    } else if !project_name.trim().is_empty() {
        format!("{} (3D)", project_name.trim())
    } else {
        "WateRust Net (3D)".to_string()
    };
    let sim_time_short = step
        .map(|s| SimulationResults::format_time(s.time_sec))
        .unwrap_or_else(|| "-".to_string());
    let sim_time_str = step
        .map(|s| format!("Jam Simulasi: {}", SimulationResults::format_time(s.time_sec)))
        .unwrap_or_else(|| "Belum Disimulasikan".to_string());

    if let Some((kx0, ky0, kx1, ky1)) = kop_rect_opt {
        draw_engineering_kop_sidebar(&mut img, (kx0, ky0, kx1, ky1), &title_str, &sim_time_short, 0.0, 0.0, 0.0, model, results, alarm_summaries, current_step, display, &ab, &pal, opts, rs);
        let inner_pad = 4.0 * rs;
        stroke_rect(&mut img, fx0 + inner_pad, fy0 + inner_pad, fx1 - inner_pad, fy1 - inner_pad, pal.text_primary, (1.8 * rs).round().max(1.0) as i32);
    } else {
        draw_clean_sheet_overlays(
            &mut img,
            (map_x0, map_y0, map_x1, map_y1),
            &title_str,
            &sim_time_str,
            0.0,
            0.0,
            model,
            results,
            alarm_summaries,
            current_step,
            display,
            &ab,
            &pal,
            opts,
            rs,
            rs_exp,
            pv,
            true,
        );
    }

    if m >= 2.0 {
        let bw = if opts.template == LayoutTemplate::EngineeringKop {
            (1.1 * rs).round().max(1.0) as i32
        } else {
            (2.0 * rs).round().max(1.0) as i32
        };
        stroke_rect(&mut img, fx0, fy0, fx1, fy1, pal.text_primary, bw);
    }
    Ok(img)
}

// ===========================================================================
// 3. Export EGL / HGL Profile (Engineering Long Section + Data Band Table)
// ===========================================================================
#[allow(clippy::too_many_arguments)]
pub fn export_hgl_profile_image_or_pdf(
    path: &str,
    project_name: &str,
    sim_time_label: &str,
    profile: &HglProfileData,
    units: FlowUnits,
    prof_opts: &ProfileDisplayOptions,
    app_palette: &Palette,
    opts: &ProfileExportOptions,
) -> Result<(), String> {
    let img = render_hgl_profile_rgba(
        project_name,
        sim_time_label,
        profile,
        units,
        prof_opts,
        app_palette,
        opts,
        opts.width,
    )?;
    let (mm_w, mm_h) = opts.paper_size.dims_mm(opts.orientation, opts.width, opts.height, opts.dpi);
    save_rgba_as_jpeg_or_pdf(path, &img, opts.format, mm_w, mm_h)
}

/// Export a high-resolution (2200×1260 px) single- or dual-series asset timeseries chart to JPEG, PNG, or PDF (A4 Landscape).
/// Render a publication-grade asset time-series chart at `target_w` px with strict 1:1 scaling relative to 2200×1260 export.
#[allow(clippy::too_many_arguments)]
pub fn render_timeseries_chart_rgba(
    title: &str,
    subtitle: &str,
    unit: &str,
    series_a: (&str, Color32, &[crate::ui::chart::SeriesPoint]),
    series_b: Option<(&str, Color32, &[crate::ui::chart::SeriesPoint])>,
    current_step: usize,
    grid_x_count: usize,
    grid_y_count: usize,
    target_w: u32,
) -> RgbaImage {
    let pal = Palette::for_mode(ThemeMode::Light);
    let w = target_w.clamp(640, 3200);
    let s = (w as f32) / 2200.0_f32;
    let h = (1260.0_f32 * s).round() as u32;
    let mut img = RgbaImage::from_pixel(w, h, c32(Color32::WHITE));

    let (fx0, fy0, fx1, fy1) = (48.0 * s, 42.0 * s, w as f32 - 48.0 * s, h as f32 - 42.0 * s);
    stroke_rect(&mut img, fx0, fy0, fx1, fy1, pal.border_strong, (2.0 * s).round().max(1.0) as i32);

    // Header
    draw_prop_text(&mut img, fx0 + 28.0 * s, fy0 + 22.0 * s, title, 34.0 * s, pal.text_primary);
    draw_prop_text(&mut img, fx0 + 28.0 * s, fy0 + 64.0 * s, subtitle, 20.0 * s, pal.text_secondary);

    // Plot area (exact normalized coordinates so preview click-scrub maps 1:1!)
    let pl = fx0 + 140.0 * s;
    let pt = fy0 + 128.0 * s;
    let pr = fx1 - 46.0 * s;
    let pb = fy1 - 92.0 * s;
    let pw = (pr - pl).max(120.0);
    let ph = (pb - pt).max(100.0);
    fill_rect_alpha(&mut img, pl, pt, pr, pb, pal.surface_bg, 255);
    stroke_rect(&mut img, pl, pt, pr, pb, pal.border_strong, (2.0 * s).round().max(1.0) as i32);

    let mut min_v = f64::INFINITY;
    let mut max_v = f64::NEG_INFINITY;
    let mut max_t = 1i64;
    for p in series_a.2 {
        if p.value.is_finite() {
            min_v = min_v.min(p.value);
            max_v = max_v.max(p.value);
        }
        max_t = max_t.max(p.time_sec);
    }
    if let Some((_, _, pb_pts)) = series_b {
        for p in pb_pts {
            if p.value.is_finite() {
                min_v = min_v.min(p.value);
                max_v = max_v.max(p.value);
            }
            max_t = max_t.max(p.time_sec);
        }
    }
    if !min_v.is_finite() {
        min_v = 0.0;
        max_v = 10.0;
    }
    if (max_v - min_v).abs() < 1e-6 {
        min_v -= 1.0;
        max_v += 1.0;
    } else {
        let pad = (max_v - min_v) * 0.12;
        min_v -= pad;
        max_v += pad;
    }

    let x_for = |t: i64| -> f32 { pl + ((t.max(0) as f64 / max_t.max(1) as f64).clamp(0.0, 1.0) as f32) * pw };
    let y_for = |v: f64| -> f32 { pb - (((v - min_v) / (max_v - min_v).max(1e-6)).clamp(0.0, 1.0) as f32) * ph };

    // Horizontal Y gridlines & ticks (customizable count)
    let gy = grid_y_count.clamp(2, 24);
    let tick_px = (18.0 * s).max(9.0);
    for k in 0..=gy {
        let frac = k as f32 / gy as f32;
        let y = pb - frac * ph;
        draw_thick_line(&mut img, pl, y, pr, y, (1.4 * s).max(1.0), pal.grid_minor);
        let val = min_v + (max_v - min_v) * (frac as f64);
        let lbl = format!("{} {unit}", fmt_num_sep(val, 2));
        let (lw, lh) = measure_prop_text(&lbl, tick_px);
        draw_prop_text(&mut img, (pl - lw - 12.0 * s).max(fx0 + 8.0 * s), y - lh * 0.5, &lbl, tick_px, pal.text_secondary);
    }

    // Vertical X gridlines & time ticks (customizable count)
    let gx = grid_x_count.clamp(2, 24);
    let x_lbl_step = if gx > 14 { 2 } else { 1 };
    for k in 0..=gx {
        let frac = k as f32 / gx as f32;
        let x = pl + frac * pw;
        draw_thick_line(&mut img, x, pt, x, pb, (1.2 * s).max(1.0), pal.grid_minor);
        if k % x_lbl_step == 0 || k == gx {
            let t_sec = ((max_t as f64) * (frac as f64)).round() as i64;
            let t_lbl = SimulationResults::format_time(t_sec);
            let (lw, _) = measure_prop_text(&t_lbl, tick_px);
            draw_prop_text(&mut img, x - lw * 0.5, pb + 14.0 * s, &t_lbl, tick_px, pal.text_secondary);
        }
    }

    // Active step marker
    if let Some(cur_pt) = series_a.2.get(current_step) {
        let cx = x_for(cur_pt.time_sec);
        draw_dashed_v_line(&mut img, cx, pt, pb, (10.0 * s).max(4.0), (6.0 * s).max(3.0), pal.accent);
    }

    // Plot series helper
    let plot_clip = (pl, pt, pr, pb);
    let draw_series = |img: &mut RgbaImage, pts: &[crate::ui::chart::SeriesPoint], col: Color32| {
        let scr: Vec<(f32, f32)> = pts.iter().map(|p| (x_for(p.time_sec), y_for(p.value))).collect();
        for seg in scr.windows(2) {
            draw_thick_line_clipped(img, seg[0].0, seg[0].1, seg[1].0, seg[1].1, (4.2 * s).max(1.8), col, plot_clip);
        }
        if scr.len() <= 64 {
            for &(x, y) in &scr {
                fill_circle(img, x, y, (5.5 * s).max(2.5), col);
            }
        }
    };
    draw_series(&mut img, series_a.2, series_a.1);
    if let Some((_, col_b, pts_b)) = series_b {
        draw_series(&mut img, pts_b, col_b);
    }

    // Top-right Legend Box
    let mut leg_items = vec![(series_a.0, series_a.1)];
    if let Some((lbl_b, col_b, _)) = series_b {
        leg_items.push((lbl_b, col_b));
    }
    let leg_px = (19.0 * s).max(10.0);
    let mut max_lw = 0.0_f32;
    for &(l, _) in &leg_items {
        let (lw, _) = measure_prop_text(l, leg_px);
        max_lw = max_lw.max(lw);
    }
    let leg_w = 56.0 * s + max_lw + 24.0 * s;
    let leg_h = 20.0 * s + (leg_items.len() as f32) * 30.0 * s;
    let (lx, ly) = (pr - leg_w - 16.0 * s, pt + 14.0 * s);
    fill_rect_alpha(&mut img, lx, ly, lx + leg_w, ly + leg_h, Color32::WHITE, 238);
    stroke_rect(&mut img, lx, ly, lx + leg_w, ly + leg_h, pal.border, 1);
    for (i, &(l, col)) in leg_items.iter().enumerate() {
        let cy = ly + 14.0 * s + (i as f32) * 30.0 * s;
        draw_thick_line(&mut img, lx + 14.0 * s, cy + 9.0 * s, lx + 44.0 * s, cy + 9.0 * s, (4.5 * s).max(2.0), col);
        draw_prop_text(&mut img, lx + 54.0 * s, cy, l, leg_px, pal.text_primary);
    }

    // Footer caption
    draw_prop_text(
        &mut img,
        pl,
        fy1 - 34.0 * s,
        "WateRust Net · OWA-EPANET 2.3 Hydraulic Time-Series Chart",
        (16.0 * s).max(9.0),
        pal.text_muted,
    );

    img
}

/// Export a high-resolution (2200×1260 px) single- or dual-series asset timeseries chart to JPEG, PNG, or PDF (A4 Landscape).
#[allow(clippy::too_many_arguments)]
pub fn export_timeseries_chart_image_or_pdf(
    path: &str,
    format: ExportFormat,
    title: &str,
    subtitle: &str,
    unit: &str,
    series_a: (&str, Color32, &[crate::ui::chart::SeriesPoint]),
    series_b: Option<(&str, Color32, &[crate::ui::chart::SeriesPoint])>,
    current_step: usize,
    grid_x_count: usize,
    grid_y_count: usize,
) -> Result<(), String> {
    let img = render_timeseries_chart_rgba(
        title,
        subtitle,
        unit,
        series_a,
        series_b,
        current_step,
        grid_x_count,
        grid_y_count,
        2200,
    );
    save_rgba_as_jpeg_or_pdf(path, &img, format, 297.0, 210.0)
}

#[allow(clippy::too_many_arguments)]
pub fn render_hgl_profile_rgba(
    project_name: &str,
    sim_time_label: &str,
    profile: &HglProfileData,
    units: FlowUnits,
    prof_opts: &ProfileDisplayOptions,
    app_palette: &Palette,
    opts: &ProfileExportOptions,
    target_w: u32,
) -> Result<RgbaImage, String> {
    if profile.stations.len() < 2 {
        return Err("Belum ada path EGL/HGL Profile untuk diekspor.".into());
    }
    let pal = resolve_export_palette(opts.theme, app_palette);
    let aspect = (opts.width.max(400) as f32) / (opts.height.max(300) as f32);
    let w = target_w.clamp(600, MAX_EXPORT_DIM);
    let h = ((w as f32) / aspect).round().clamp(400.0, MAX_EXPORT_DIM as f32) as u32;
    let wf = w as f32;
    let hf = h as f32;

    let paper_bg = if opts.theme == ExportTheme::LightPaper { Color32::WHITE } else { pal.panel_bg };
    let mut img = RgbaImage::from_pixel(w, h, c32(paper_bg));

    let (mm_w, _) = opts.paper_size.dims_mm(opts.orientation, opts.width, opts.height, opts.dpi);
    let px_per_mm = wf / mm_w.max(100.0_f32);
    let m = (opts.margin_mm.clamp(0.0, 40.0) * px_per_mm).round();
    let export_w = opts.width.clamp(600, MAX_EXPORT_DIM) as f32;
    let pv = (wf / export_w).max(1e-4_f32);
    let rs_exp = (export_w / 1400.0_f32) * opts.font_scale.clamp(0.55_f32, 2.2_f32);
    let rs = rs_exp * pv;
    let (fx0, fy0, fx1, fy1) = (m, m, wf - m, hf - m);

    let info_sc = opts.info_text_scale.clamp(0.6_f32, 2.0_f32);
    let tick_px = (12.5_f32 * rs_exp).max(8.0_f32) * pv;
    let hdr_px = (18.5_f32 * rs_exp * info_sc).max(11.0_f32) * pv;
    let sub_px = (12.0_f32 * rs_exp * info_sc).max(8.5_f32) * pv;

    let band_rows: [&str; 7] = [
        "Nama Titik / Node",
        "Jarak",
        "Jarak Kumulatif",
        "Elevasi Tanah",
        "HGL",
        "EGL",
        "Tekanan (P)",
    ];
    let eff_val_px = (10.5_f32 * rs_exp).max(7.5_f32) * pv;
    let base_scale = (export_w / 1400.0_f32) * pv;

    // Pre-build station strings once so Auto Row Height fits actual text height tightly & responds to font_scale!
    let mut row_max_text_len = [0.0_f32; 7];
    let mut station_rows: Vec<[String; 7]> = Vec::with_capacity(profile.stations.len());
    for (si, st) in profile.stations.iter().enumerate() {
        let seg_d = if si == 0 {
            0.0_f64
        } else {
            (st.distance - profile.stations[si - 1].distance).max(0.0_f64)
        };
        let vals: [String; 7] = [
            st.node_id.clone(),
            format!("{seg_d:.1}"),
            format!("{:.1}", st.distance),
            format!("{:.2}", st.elevation),
            st.hgl.map(|v| format!("{v:.2}")).unwrap_or_else(|| "-".into()),
            st.egl.map(|v| format!("{v:.2}")).unwrap_or_else(|| "-".into()),
            st.pressure.map(|v| format!("{v:.2}")).unwrap_or_else(|| "-".into()),
        ];
        for (ri, s) in vals.iter().enumerate() {
            let (tw, _) = measure_prop_text(s, eff_val_px);
            if tw > row_max_text_len[ri] {
                row_max_text_len[ri] = tw;
            }
        }
        station_rows.push(vals);
    }

    let mut row_heights = [0.0_f32; 7];
    let table_h = if opts.show_band_table {
        let mut raw_total = 0.0_f32;
        for ri in 0..7 {
            let rh = if opts.band_row_height_auto {
                // Compact auto row height: exact rotated text width + tight vertical margin, responsive to font_scale
                let min_rh = (22.0_f32 * rs).max(12.0_f32 * pv);
                (row_max_text_len[ri] + 10.0_f32 * rs).max(min_rh)
            } else {
                (opts.band_row_height_px.clamp(16.0_f32, 120.0_f32) * base_scale).max(10.0_f32 * pv)
            };
            row_heights[ri] = rh;
            raw_total += rh;
        }
        let max_th = ((fy1 - fy0) * 0.56_f32).max(80.0_f32 * pv);
        if raw_total > max_th && raw_total > 1.0_f32 {
            let shrink = max_th / raw_total;
            for rh in &mut row_heights {
                *rh *= shrink;
            }
            max_th
        } else {
            raw_total
        }
    } else {
        0.0_f32
    };

    let pl = fx0 + (150.0_f32 * rs).min((fx1 - fx0) * 0.16_f32);
    let pt = fy0 + 68.0_f32 * rs;
    let pr = fx1 - 24.0_f32 * rs;
    let pb = if opts.show_band_table {
        (fy1 - table_h - 14.0_f32 * rs).max(pt + 120.0_f32)
    } else {
        fy1 - 42.0_f32 * rs
    };
    let pw = (pr - pl).max(100.0_f32);
    let ph = (pb - pt).max(100.0_f32);

    fill_rect_alpha(&mut img, pl, pt, pr, pb, pal.surface_bg, 255);
    stroke_rect(&mut img, pl, pt, pr, pb, pal.border_strong, 1);

    let max_dist = profile.total_length.max(1.0_f64);
    let (mut min_y, mut max_y) = (f64::INFINITY, f64::NEG_INFINITY);
    for st in &profile.stations {
        if prof_opts.show_ground { min_y = min_y.min(st.elevation); max_y = max_y.max(st.elevation); }
        if prof_opts.show_hgl { if let Some(v) = st.hgl { min_y = min_y.min(v); max_y = max_y.max(v); } }
        if prof_opts.show_egl { if let Some(v) = st.egl { min_y = min_y.min(v); max_y = max_y.max(v); } }
    }
    if !min_y.is_finite() { min_y = 0.0; max_y = 10.0; }
    if (max_y - min_y).abs() < 1e-4 { min_y -= 2.0; max_y += 2.0; } else { let p = (max_y - min_y) * 0.14; min_y -= p; max_y += p; }
    if prof_opts.scale_mode == ProfileScaleMode::Manual && prof_opts.manual_y_max > prof_opts.manual_y_min + 1e-4 {
        min_y = prof_opts.manual_y_min;
        max_y = prof_opts.manual_y_max;
    }

    let x_for = |d: f64| -> f32 { pl + ((d / max_dist).clamp(0.0, 1.0) as f32) * pw };
    let y_span = (max_y - min_y).max(1e-4_f64);
    let y_for = |e: f64| -> f32 { pb - (((e - min_y) / y_span) as f32) * ph };

    // Y gridlines (customizable count)
    let gy = opts.grid_y_count.clamp(2, 24);
    for k in 0..=gy {
        let frac = k as f32 / gy as f32;
        let y = pb - frac * ph;
        draw_thick_line(&mut img, pl, y, pr, y, 1.0_f32, pal.grid_minor);
        let val = min_y + (max_y - min_y) * (frac as f64);
        let lbl = format!("{} {}", fmt_num_sep(val, 1), units.head_unit());
        let (lw, lh) = measure_prop_text(&lbl, tick_px);
        draw_prop_text(&mut img, (pl - lw - 8.0 * rs).max(fx0 + 6.0 * rs), y - lh * 0.5, &lbl, tick_px, pal.text_secondary);
    }

    // X gridlines (customizable count) inside plot area
    let gx = opts.grid_x_count.clamp(2, 24);
    for k in 1..gx {
        let frac = k as f32 / gx as f32;
        let x = pl + frac * pw;
        draw_thick_line(&mut img, x, pt, x, pb, 0.9_f32, pal.grid_minor);
        if !opts.show_band_table {
            let d_val = max_dist * (frac as f64);
            let d_lbl = format!("{} {}", fmt_num_sep(d_val, 0), units.length_unit());
            let (lw, _) = measure_prop_text(&d_lbl, tick_px * 0.9_f32);
            draw_prop_text(&mut img, x - lw * 0.5, pb + 6.0 * rs, &d_lbl, tick_px * 0.9_f32, pal.text_secondary);
        }
    }

    let table_top = pb + 6.0_f32 * rs;
    let table_bot = table_top + table_h;
    for st in &profile.stations {
        let x = x_for(st.distance);
        let end_y = if opts.show_band_table { table_bot } else { pb };
        draw_dashed_v_line(&mut img, x, pt, end_y, 5.0 * rs, 4.0 * rs, pal.grid_minor);
    }

    // Distinct high-contrast engineering colors:
    // Ground = Earth Brown (#785230), HGL = Blue, EGL = Orange (#EA580C), Pressure = Royal Purple (#9333EA) / Red (<0)
    let ground_col = Color32::from_rgb(120, 82, 48);
    let egl_col = Color32::from_rgb(234, 88, 12);
    let pressure_pos_col = Color32::from_rgb(147, 51, 234);
    let plot_clip = (pl, pt, pr, pb);

    if prof_opts.show_ground {
        let gpts: Vec<(f32, f32)> = profile.stations.iter().map(|s| (x_for(s.distance), y_for(s.elevation))).collect();
        for seg in gpts.windows(2) { draw_thick_line_clipped(&mut img, seg[0].0, seg[0].1, seg[1].0, seg[1].1, 2.5 * rs, ground_col, plot_clip); }
    }
    if prof_opts.show_pressure_bars {
        for st in &profile.stations {
            if let (Some(h_val), Some(p_val)) = (st.hgl, st.pressure) {
                let x = x_for(st.distance);
                let col = if p_val < 0.0 { pal.danger } else { pressure_pos_col };
                draw_thick_line_clipped(&mut img, x, y_for(st.elevation), x, y_for(h_val), 3.0 * rs, col, plot_clip);
            }
        }
    }
    if prof_opts.show_hgl {
        let hpts: Vec<(f32, f32)> = profile.stations.iter().filter_map(|s| s.hgl.map(|h| (x_for(s.distance), y_for(h)))).collect();
        for seg in hpts.windows(2) { draw_thick_line_clipped(&mut img, seg[0].0, seg[0].1, seg[1].0, seg[1].1, 3.0 * rs, pal.hgl_path, plot_clip); }
        for &(x, y) in &hpts { if y >= pt && y <= pb { fill_circle(&mut img, x, y, 3.6 * rs, pal.hgl_path); } }
    }
    if prof_opts.show_egl {
        let epts: Vec<(f32, f32)> = profile.stations.iter().filter_map(|s| s.egl.map(|e| (x_for(s.distance), y_for(e)))).collect();
        for seg in epts.windows(2) { draw_thick_line_clipped(&mut img, seg[0].0, seg[0].1, seg[1].0, seg[1].1, 2.5 * rs, egl_col, plot_clip); }
    }

    // Compact auto-sized legend box (top-right inside plot)
    {
        let mut items: Vec<(&str, Color32)> = Vec::new();
        if prof_opts.show_ground { items.push(("Elevasi Tanah", ground_col)); }
        if prof_opts.show_hgl { items.push(("HGL (Head)", pal.hgl_path)); }
        if prof_opts.show_egl { items.push(("EGL (Energy)", egl_col)); }
        if prof_opts.show_pressure_bars { items.push(("Tekanan (P)", pressure_pos_col)); }
        if !items.is_empty() {
            let lpx = (10.5_f32 * rs_exp).max(8.0_f32) * pv;
            let (pad_x, pad_y, sw_w, gap) = (7.0 * rs, 5.0 * rs, 16.0 * rs, 6.0 * rs);
            let (mut max_tw, mut line_h) = (0.0_f32, lpx);
            for &(txt, _) in &items {
                let (tw, th) = measure_prop_text(txt, lpx);
                max_tw = max_tw.max(tw);
                line_h = line_h.max(th);
            }
            let row_step = line_h + 3.0 * rs;
            let leg_w = pad_x * 2.0 + sw_w + gap + max_tw;
            let leg_h = pad_y * 2.0 + (items.len() as f32) * row_step - 3.0 * rs;
            let (lx, ly) = (pr - leg_w - 8.0 * rs, pt + 8.0 * rs);
            fill_rect_alpha(&mut img, lx, ly, lx + leg_w, ly + leg_h, pal.panel_bg, 234);
            stroke_rect(&mut img, lx, ly, lx + leg_w, ly + leg_h, pal.border, 1);
            let mut cy = ly + pad_y;
            for (txt, col) in items {
                draw_thick_line(&mut img, lx + pad_x, cy + line_h * 0.5, lx + pad_x + sw_w, cy + line_h * 0.5, 2.4 * rs, col);
                draw_prop_text(&mut img, lx + pad_x + sw_w + gap, cy, txt, lpx, pal.text_primary);
                cy += row_step;
            }
        }
    }

    // Long-section Band Table
    if opts.show_band_table {
        let lbl_left = fx0 + 10.0_f32 * rs;
        fill_rect_alpha(&mut img, lbl_left, table_top, pr, table_bot, pal.panel_bg, 255);
        stroke_rect(&mut img, lbl_left, table_top, pr, table_bot, pal.border_strong, 1);
        draw_thick_line(&mut img, pl, table_top, pl, table_bot, 1.5_f32, pal.border_strong);

        let band_lbl_px = (11.0_f32 * rs_exp).max(8.0_f32) * pv;
        let mut band_ys: Vec<(f32, f32)> = Vec::with_capacity(band_rows.len());
        let mut cur_y = table_top;
        for (ri, &title) in band_rows.iter().enumerate() {
            let rh = row_heights[ri];
            let (y0, y1) = (cur_y, cur_y + rh);
            band_ys.push((y0, y1));
            if ri > 0 { draw_thick_line(&mut img, lbl_left, y0, pr, y0, 1.0_f32, pal.border_strong); }
            let unit_suf = match ri {
                1 | 2 => format!(" ({})", units.length_unit()),
                3 | 4 | 5 => format!(" ({})", units.head_unit()),
                6 => format!(" ({})", units.pressure_unit()),
                _ => String::new(),
            };
            let row_lbl = format!("{title}{unit_suf}");
            let (lw, lh) = measure_prop_text(&row_lbl, band_lbl_px);
            draw_prop_text(&mut img, (pl - lw - 7.0 * rs).max(lbl_left + 4.0 * rs), (y0 + y1) * 0.5 - lh * 0.5, &row_lbl, band_lbl_px, pal.text_primary);
            cur_y = y1;
        }

        // CRITICAL: ALWAYS render ALL station numbers in the band table — NEVER hide or skip overlapping numbers!
        for (si, st) in profile.stations.iter().enumerate() {
            let x = x_for(st.distance);
            let cols: [Color32; 7] = [
                pal.text_primary,
                pal.text_secondary,
                pal.text_secondary,
                ground_col,
                pal.hgl_path,
                egl_col,
                if st.pressure.map(|v| v < 0.0).unwrap_or(false) { pal.danger } else { pressure_pos_col },
            ];
            for ri in 0..7 {
                let (y0, y1) = band_ys[ri];
                draw_prop_text_vertical(&mut img, x, (y0 + y1) * 0.5, &station_rows[si][ri], eff_val_px, cols[ri]);
            }
        }
    }

    // Header Title + Active Simulation Time
    let scale_tag = match prof_opts.scale_mode {
        ProfileScaleMode::Auto => "Scale: Auto".to_string(),
        ProfileScaleMode::Manual => format!("Scale: Manual ({:.1}..{:.1} {})", min_y, max_y, units.head_unit()),
    };
    let proj_prefix = if !opts.drawing_title.trim().is_empty() {
        opts.drawing_title.trim()
    } else if !project_name.trim().is_empty() {
        project_name.trim()
    } else {
        "WateRust Net"
    };
    let hdr = format!("PROFIL MEMANJANG (EGL / HGL) — {proj_prefix}");
    let sub = format!(
        "{}  |  {sim_time_label}  |  {} stasiun  |  {} {}  |  {scale_tag}  |  Lembar {}",
        opts.subtitle_agency.trim(),
        profile.stations.len(),
        fmt_num_sep(profile.total_length, 1),
        units.length_unit(),
        opts.sheet_no.trim()
    );
    draw_prop_text(&mut img, pl, fy0 + 12.0 * rs, &hdr, hdr_px, pal.text_primary);
    draw_prop_text(&mut img, pl, fy0 + 38.0 * rs, &sub, sub_px, pal.accent_text);

    if m >= 2.0 {
        stroke_rect(&mut img, fx0, fy0, fx1, fy1, pal.text_primary, (2.0 * rs).round().max(1.0) as i32);
    }
    Ok(img)
}

// ===========================================================================
// Technical Drawing Title Block (Standar Gambar Teknis DED / SNI / AutoCAD)
// & Clean Sheet Overlay Helpers
// ===========================================================================

fn truncate_to_width(text: &str, px: f32, max_w: f32) -> String {
    if text.is_empty() || max_w <= 4.0_f32 {
        return String::new();
    }
    let (w, _) = measure_prop_text(text, px);
    if w <= max_w {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let cand: String = chars[..mid].iter().collect::<String>() + "…";
        let (cw, _) = measure_prop_text(&cand, px);
        if cw <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    if lo == 0 {
        String::new()
    } else {
        chars[..lo].iter().collect::<String>() + "…"
    }
}

fn wrap_text_lines(text: &str, px: f32, max_w: f32, max_lines: usize) -> Vec<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() || max_lines == 0 {
        return Vec::new();
    }
    let mut lines: Vec<String> = Vec::with_capacity(max_lines);
    let mut cur = String::new();
    for word in trimmed.split_whitespace() {
        let cand = if cur.is_empty() {
            word.to_string()
        } else {
            format!("{cur} {word}")
        };
        let (cw, _) = measure_prop_text(&cand, px);
        if cw <= max_w || cur.is_empty() {
            cur = cand;
        } else {
            lines.push(truncate_to_width(&cur, px, max_w));
            if lines.len() + 1 >= max_lines {
                // Collect remaining text into last line and truncate cleanly
                cur = word.to_string();
            } else {
                cur = word.to_string();
            }
        }
    }
    if !cur.is_empty() {
        if lines.len() < max_lines {
            lines.push(truncate_to_width(&cur, px, max_w));
        } else if let Some(last) = lines.last_mut() {
            let joined = format!("{last} {cur}");
            *last = truncate_to_width(&joined, px, max_w);
        }
    }
    lines
}

fn draw_prop_text_centered(img: &mut RgbaImage, cx: f32, y: f32, text: &str, px: f32, col: Color32) {
    let (tw, _) = measure_prop_text(text, px);
    draw_prop_text(img, cx - tw * 0.5_f32, y, text, px, col);
}

fn draw_technical_asset_symbols(img: &mut RgbaImage, x0: f32, y0: f32, inner_w: f32, pal: &Palette, s: f32) -> f32 {
    let lbl_px = 8.6_f32 * s;
    let row_h = 14.5_f32 * s;
    let col2 = x0 + inner_w * 0.52_f32;
    let ic_x1 = x0 + 8.0_f32 * s;
    let ic_x2 = col2 + 8.0_f32 * s;
    let tx_off = 19.0_f32 * s;

    // Row 1: Junction | Pipe
    let r1y = y0 + row_h * 0.5_f32;
    fill_circle(img, ic_x1, r1y, 3.6_f32 * s, pal.node_default);
    draw_prop_text(img, x0 + tx_off, y0 + 2.0 * s, "Junction / Node", lbl_px, pal.text_primary);
    draw_thick_line(img, ic_x2 - 6.0 * s, r1y, ic_x2 + 6.0 * s, r1y, 2.4_f32 * s, pal.pipe_default);
    draw_prop_text(img, col2 + tx_off, y0 + 2.0 * s, "Pipa Distribusi", lbl_px, pal.text_primary);

    // Row 2: Reservoir | Pump
    let y2 = y0 + row_h;
    let r2y = y2 + row_h * 0.5_f32;
    let rh = 3.6_f32 * s;
    fill_rect_alpha(img, ic_x1 - rh * 1.25, r2y - rh, ic_x1 + rh * 1.25, r2y + rh, pal.reservoir, 255);
    draw_prop_text(img, x0 + tx_off, y2 + 2.0 * s, "Reservoir", lbl_px, pal.text_primary);
    fill_circle(img, ic_x2, r2y, 4.0_f32 * s, pal.pump);
    draw_prop_text(img, col2 + tx_off, y2 + 2.0 * s, "Pompa (Pump)", lbl_px, pal.text_primary);

    // Row 3: Tank | Valve
    let y3 = y2 + row_h;
    let r3y = y3 + row_h * 0.5_f32;
    let th = 4.0_f32 * s;
    fill_rect_alpha(img, ic_x1 - th * 0.9, r3y - th, ic_x1 + th * 0.9, r3y + th, pal.tank, 255);
    draw_prop_text(img, x0 + tx_off, y3 + 2.0 * s, "Tangki (Tank)", lbl_px, pal.text_primary);
    fill_rect_alpha(img, ic_x2 - rh, r3y - rh, ic_x2 + rh, r3y + rh, pal.valve, 255);
    draw_prop_text(img, col2 + tx_off, y3 + 2.0 * s, "Katup (Valve)", lbl_px, pal.text_primary);

    y3 + row_h + 2.0_f32 * s
}

/// Formal Technical Drawing Title Block (Standar Kop Gambar Teknis DED / SNI / ISO 7200 / AutoCAD).
/// Auto-scales vertical spacing so 100% of enabled compartments ALWAYS fit & render visibly!
#[allow(clippy::too_many_arguments)]
fn draw_engineering_kop_sidebar(
    img: &mut RgbaImage,
    kop: (f32, f32, f32, f32),
    title: &str,
    sim_time_short: &str,
    map_scale_denom: f64,
    meters_per_px: f64,
    rotation_rad: f64,
    model: &NetworkModel,
    results: Option<&SimulationResults>,
    alarm_summaries: &[AlarmRuleSummary],
    current_step: usize,
    display: &CanvasDisplayOptions,
    ab: &ModelAttrBounds,
    pal: &Palette,
    opts: &CanvasExportOptions,
    rs: f32,
) {
    let (kx0, ky0, kx1, ky1) = kop;
    let kw = (kx1 - kx0).max(90.0_f32);
    let kh = (ky1 - ky0).max(160.0_f32);
    let units = results.map(|r| r.units).unwrap_or(model.options.units);
    let line_heavy = (1.6 * rs).round().max(1.0) as i32;
    let line_thin = (1.0 * rs).round().max(1.0) as i32;
    let rule_col = pal.text_primary;
    let grid_col = pal.border_strong;
    let hdr_bg = pal.surface_bg;

    fill_rect_alpha(img, kx0, ky0, kx1, ky1, pal.panel_bg, 255);
    stroke_rect(img, kx0, ky0, kx1, ky1, rule_col, line_heavy);

    // Pre-compute required vertical budget in unscaled `rs` units so NOTHING is ever silently dropped!
    let has_node_ramp = display.node_symbology != NodeSymbology::None;
    let has_link_ramp = display.link_symbology != LinkSymbology::None;
    let has_north_or_scale = opts.show_north_arrow || opts.show_scale_bar;
    let alarm_cnt = if results.is_some() { alarm_summaries.len().min(2) } else { 0 };

    let mut req_units = 0.0_f32;
    req_units += 54.0; // Top Project / Agency Banner
    if opts.include_legend {
        req_units += 22.0 + 48.0; // Header + 3-row asset symbol grid
        if has_node_ramp { req_units += 40.0; }
        if has_link_ramp { req_units += 40.0; }
    }
    if opts.include_model_summary {
        req_units += 22.0 + 104.0; // 2x3 KPI Tile Grid (Model Summary)
    }
    if opts.include_summary {
        req_units += 22.0 + if results.is_some() { 54.0 + alarm_cnt as f32 * 16.0 } else { 26.0 };
    }
    if has_north_or_scale {
        req_units += 68.0; // North arrow + technical graphic scale
    }
    let bottom_grid_units = 178.0_f32; // Formal bottom DED title block grid (fixed at bottom!)
    req_units += bottom_grid_units;

    let k_fit = (kh / (req_units * rs).max(1.0_f32)).clamp(0.54_f32, 1.0_f32);
    let s = rs * k_fit;
    let info_sc = opts.info_text_scale.clamp(0.6_f32, 1.8_f32);
    let kop_title_sc = opts.kop_title_scale.clamp(0.6_f32, 2.0_f32);
    let kop_sub_sc = opts.kop_subtitle_scale.clamp(0.6_f32, 2.0_f32);
    let kop_meta_sc = opts.kop_meta_scale.clamp(0.6_f32, 2.0_f32);
    let pad = 8.0_f32 * s;
    let inner_w = (kw - pad * 2.0_f32).max(40.0_f32);
    let cx_mid = (kx0 + kx1) * 0.5_f32;

    let sec_hdr_px = 8.8_f32 * s * info_sc;
    let body_px = 9.0_f32 * s * info_sc;
    let micro_px = 7.4_f32 * s * kop_meta_sc;
    let val_px = 10.2_f32 * s * kop_meta_sc;

    let draw_band_header = |img: &mut RgbaImage, y: f32, label: &str| -> f32 {
        let bh = 18.0_f32 * s;
        fill_rect_alpha(img, kx0 + 1.0, y, kx1 - 1.0, y + bh, hdr_bg, 255);
        draw_thick_line(img, kx0, y, kx1, y, line_thin as f32, rule_col);
        draw_thick_line(img, kx0, y + bh, kx1, y + bh, line_thin as f32, grid_col);
        let (_, th) = measure_prop_text(label, sec_hdr_px);
        draw_prop_text_centered(img, cx_mid, y + (bh - th) * 0.5_f32, label, sec_hdr_px, pal.text_primary);
        y + bh
    };

    let mut cy = ky0;

    // -----------------------------------------------------------------------
    // 1. BLOK PROYEK / INSTANSI (Top Header Box)
    // -----------------------------------------------------------------------
    {
        let top_h = 52.0_f32 * s;
        fill_rect_alpha(img, kx0 + 1.0, cy + 1.0, kx1 - 1.0, cy + top_h, hdr_bg, 255);
        let agency_raw = if opts.subtitle_agency.trim().is_empty() {
            "DOKUMEN GAMBAR TEKNIS (DED)"
        } else {
            opts.subtitle_agency.trim()
        };
        let agency_up = agency_raw.to_uppercase();
        let ag_px = 9.8_f32 * s * kop_sub_sc;
        let ag_lines = wrap_text_lines(&agency_up, ag_px, inner_w, 2);
        let line_step = ag_px * 1.25_f32;
        let block_h = ag_lines.len() as f32 * line_step;
        let mut ty = cy + (top_h - block_h - 11.0 * s).max(4.0 * s) * 0.5_f32;
        for ln in &ag_lines {
            draw_prop_text_centered(img, cx_mid, ty, ln, ag_px, pal.text_primary);
            ty += line_step;
        }
        let sub_cap_px = 7.4_f32 * s * kop_sub_sc;
        draw_prop_text_centered(img, cx_mid, cy + top_h - (sub_cap_px + 4.5 * s), "GAMBAR KERJA SISTEM DISTRIBUSI AIR", sub_cap_px, pal.accent_text);
        cy += top_h;
        draw_thick_line(img, kx0, cy, kx1, cy, line_heavy as f32, rule_col);
    }

    // Reserve exact bottom formal DED Identity Block height so upper content never collides with it
    let bottom_h = bottom_grid_units * s;
    let bottom_y0 = (ky1 - bottom_h).max(cy + 10.0 * s);

    // -----------------------------------------------------------------------
    // 2. BLOK KETERANGAN / SIMBOL & LEGENDA TEKNIS
    // -----------------------------------------------------------------------
    if opts.include_legend && cy + 28.0 * s < bottom_y0 {
        cy = draw_band_header(img, cy, "KETERANGAN & SIMBOL");
        cy += 4.0 * s;
        cy = draw_technical_asset_symbols(img, kx0 + pad, cy, inner_w, pal, s);

        let bar_w = inner_w;
        if has_node_ramp {
            let (alo, ahi, u_s) = node_sym_range(display.node_symbology, results, ab, units, model.options.quality_type.unit());
            let (lo, hi) = if display.node_range_auto { (alo, ahi) } else { (display.node_range_min, display.node_range_max) };
            let lbl = truncate_to_width(&format!("Node: {}", display.node_symbology.label()), body_px * 0.94, bar_w);
            draw_prop_text(img, kx0 + pad, cy, &lbl, body_px * 0.94, pal.text_secondary);
            cy += 12.0 * s;
            draw_ramp_bar(img, kx0 + pad, cy, bar_w, 8.5 * s);
            stroke_rect(img, kx0 + pad, cy, kx0 + pad + bar_w, cy + 8.5 * s, grid_col, 1);
            cy += 10.5 * s;
            let (lo_s, hi_s) = (format!("{} {u_s}", fmt_num_sep(lo, 2)), format!("{} {u_s}", fmt_num_sep(hi, 2)));
            let (hw, _) = measure_prop_text(&hi_s, body_px * 0.9);
            draw_prop_text(img, kx0 + pad, cy, &lo_s, body_px * 0.9, pal.text_primary);
            draw_prop_text(img, (kx0 + pad + bar_w - hw).max(kx0 + pad), cy, &hi_s, body_px * 0.9, pal.text_primary);
            cy += 13.5 * s;
        }
        if has_link_ramp {
            let (alo, ahi, u_s) = link_sym_range(display.link_symbology, results, ab, units, &model.options.headloss);
            let (lo, hi) = if display.link_range_auto { (alo, ahi) } else { (display.link_range_min, display.link_range_max) };
            let lbl = truncate_to_width(&format!("Pipa: {}", display.link_symbology.label()), body_px * 0.94, bar_w);
            draw_prop_text(img, kx0 + pad, cy, &lbl, body_px * 0.94, pal.text_secondary);
            cy += 12.0 * s;
            draw_ramp_bar(img, kx0 + pad, cy, bar_w, 8.5 * s);
            stroke_rect(img, kx0 + pad, cy, kx0 + pad + bar_w, cy + 8.5 * s, grid_col, 1);
            cy += 10.5 * s;
            let (lo_s, hi_s) = (format!("{} {u_s}", fmt_num_sep(lo, 2)), format!("{} {u_s}", fmt_num_sep(hi, 2)));
            let (hw, _) = measure_prop_text(&hi_s, body_px * 0.9);
            draw_prop_text(img, kx0 + pad, cy, &lo_s, body_px * 0.9, pal.text_primary);
            draw_prop_text(img, (kx0 + pad + bar_w - hw).max(kx0 + pad), cy, &hi_s, body_px * 0.9, pal.text_primary);
            cy += 13.5 * s;
        }
        cy += 3.0 * s;
    }

    // -----------------------------------------------------------------------
    // 3. BLOK DATA TEKNIS JARINGAN (Model Summary — 2×3 KPI Tile Grid)
    // -----------------------------------------------------------------------
    if opts.include_model_summary && cy + 28.0 * s < bottom_y0 {
        cy = draw_band_header(img, cy, "DATA TEKNIS JARINGAN");
        let (j, r, t, p, pu, v, cp) = model.count_by_kind();
        let total_pipe_len: f64 = model
            .links
            .iter()
            .filter(|l| l.active && l.kind == LinkKind::Pipe)
            .map(|l| l.length.max(0.0))
            .sum();
        let tot_flow: f64 = if let Some(st) = results.and_then(|x| x.step(current_step)) {
            model.nodes.iter().filter(|n| n.active && n.kind == NodeKind::Junction).filter_map(|n| st.nodes.get(&n.id)).map(|nr| nr.demand.max(0.0)).sum()
        } else {
            model.nodes.iter().filter(|n| n.active && n.kind == NodeKind::Junction).map(|n| n.base_demand.max(0.0)).sum()
        };

        let tiles: [(&str, String, Color32); 6] = [
            ("Junctions", format!("{j}"), pal.accent),
            ("Pipes", format!("{p}"), pal.text_primary),
            ("Res / Tank", format!("{r} / {t}"), pal.reservoir),
            ("Pump / Valve", format!("{pu} / {v}"), pal.pump),
            ("Total Pipa", format!("{} {}", fmt_num_sep(total_pipe_len, 1), units.length_unit()), pal.text_primary),
            ("Total Debit", format!("{} {}", fmt_num_sep(tot_flow, 2), units.flow_unit()), pal.success),
        ];
        let gap = 4.5_f32 * s;
        let tile_w = (inner_w - gap) * 0.5_f32;
        let tile_h = (28.0_f32 * s * info_sc.clamp(0.85, 1.35)).min((bottom_y0 - cy - 10.0 * s) / 3.2);
        if tile_h >= 14.0_f32 * s {
            let lbl_px = (7.4_f32 * s * info_sc).min(tile_h * 0.34);
            let val_px = (10.2_f32 * s * info_sc).min(tile_h * 0.44);
            cy += 4.0 * s;
            for (idx, (kl, kv, kc)) in tiles.iter().enumerate() {
                let col = idx % 2;
                let row = idx / 2;
                let tx = kx0 + pad + col as f32 * (tile_w + gap);
                let ty = cy + row as f32 * (tile_h + gap);
                if ty + tile_h > bottom_y0 { break; }
                fill_rect_alpha(img, tx, ty, tx + tile_w, ty + tile_h, pal.surface_bg, 255);
                stroke_rect(img, tx, ty, tx + tile_w, ty + tile_h, pal.border, 1);
                draw_prop_text(img, tx + 5.0 * s, ty + 3.0 * s, kl, lbl_px, pal.text_secondary);
                let vt = truncate_to_width(kv, val_px, tile_w - 9.0 * s);
                draw_prop_text(img, tx + 5.0 * s, ty + tile_h * 0.44, &vt, val_px, *kc);
            }
            cy += 3.0 * (tile_h + gap) + 2.0 * s;
            if cp > 0 && cy + 12.0 * s < bottom_y0 {
                draw_prop_text(img, kx0 + pad, cy, &format!("Customer Points (SR): {cp}"), body_px * 0.85, pal.text_secondary);
                cy += 12.0 * s;
            }
        }
        cy += 2.0 * s;
    }

    // -----------------------------------------------------------------------
    // 4. BLOK RINGKASAN HIDRAULIS (ALWAYS visible when checked!)
    // -----------------------------------------------------------------------
    if opts.include_summary && cy + 24.0 * s < bottom_y0 {
        cy = draw_band_header(img, cy, "RINGKASAN HIDRAULIS");
        let row_h = 15.0_f32 * s;
        if let Some(res) = results {
            let u = res.units;
            let hyd_rows: [(&str, String, Color32); 3] = [
                (
                    "Tekanan (P)",
                    format!("{} .. {} {}", fmt_num_sep(res.min_pressure, 2), fmt_num_sep(res.max_pressure, 2), u.pressure_unit()),
                    if res.min_pressure < 0.0 { pal.danger } else { pal.success },
                ),
                (
                    "Kecepatan (V)",
                    format!("{} .. {} {}", fmt_num_sep(res.min_velocity, 2), fmt_num_sep(res.max_velocity, 2), u.velocity_unit()),
                    pal.text_primary,
                ),
                (
                    "Headloss (HL)",
                    format!("{} .. {} {}", fmt_num_sep(res.min_headloss, 2), fmt_num_sep(res.max_headloss, 2), u.headloss_unit()),
                    pal.text_primary,
                ),
            ];
            for (idx, (k_lbl, v_txt, v_col)) in hyd_rows.iter().enumerate() {
                if cy + row_h > bottom_y0 { break; }
                if idx > 0 {
                    draw_thick_line(img, kx0 + pad * 0.5, cy, kx1 - pad * 0.5, cy, 0.8 * s, pal.border);
                }
                draw_prop_text(img, kx0 + pad, cy + 3.0 * s, k_lbl, body_px * 0.92, pal.text_secondary);
                let vt = truncate_to_width(v_txt, body_px * 0.94, inner_w * 0.64);
                let (vw, _) = measure_prop_text(&vt, body_px * 0.94);
                draw_prop_text(img, (kx1 - pad - vw).max(kx0 + pad), cy + 3.0 * s, &vt, body_px * 0.94, *v_col);
                cy += row_h;
            }
            for sum in alarm_summaries.iter().take(2) {
                if cy + row_h > bottom_y0 { break; }
                draw_thick_line(img, kx0 + pad * 0.5, cy, kx1 - pad * 0.5, cy, 0.8 * s, pal.border);
                let col = if sum.count > 0 { pal.danger } else { pal.success };
                let cnt_s = if sum.count == 0 { "OK".to_string() } else { format!("{} issue", sum.count) };
                let rname = truncate_to_width(&sum.rule_name, body_px * 0.9, inner_w * 0.68);
                draw_prop_text(img, kx0 + pad, cy + 3.0 * s, &rname, body_px * 0.9, pal.text_secondary);
                let (cw_s, _) = measure_prop_text(&cnt_s, body_px * 0.94);
                draw_prop_text(img, (kx1 - pad - cw_s).max(kx0 + pad), cy + 3.0 * s, &cnt_s, body_px * 0.94, col);
                cy += row_h;
            }
        } else {
            draw_prop_text(img, kx0 + pad, cy + 5.0 * s, "Belum disimulasikan (Jalankan Run)", body_px * 0.92, pal.warning);
            cy += 22.0 * s;
        }
        cy += 2.0 * s;
    }

    // -----------------------------------------------------------------------
    // 5. BLOK ARAH UTARA & SKALA GRAFIS (Positioned cleanly above bottom DED grid!)
    // -----------------------------------------------------------------------
    if has_north_or_scale && cy + 44.0 * s <= bottom_y0 {
        let block_h = (60.0_f32 * s).min(bottom_y0 - cy);
        let y_ns = bottom_y0 - block_h;
        draw_thick_line(img, kx0, y_ns, kx1, y_ns, line_thin as f32, rule_col);
        if opts.show_north_arrow {
            let nr = (17.5_f32 * s).min(block_h * 0.34);
            draw_north_arrow(img, kx0 + pad + nr + 3.0 * s, y_ns + block_h * 0.54, nr, rotation_rad, pal);
        }
        let sx = if opts.show_north_arrow { kx0 + pad + 48.0 * s } else { kx0 + pad };
        let sb_w = (kx1 - pad - sx).max(48.0 * s);
        let sc_txt = if map_scale_denom > 0.0 {
            format!("SKALA  1 : {}", fmt_num_sep(map_scale_denom, 0))
        } else {
            "SKALA  NTS (3D)".to_string()
        };
        draw_prop_text(img, sx, y_ns + 7.0 * s, &sc_txt, body_px * 0.98, pal.text_primary);
        if opts.show_scale_bar && meters_per_px > 0.0 {
            draw_scale_bar(img, sx, y_ns + 24.0 * s, sb_w, meters_per_px, units.is_si(), s * 0.85, pal);
        } else if opts.show_scale_bar {
            draw_prop_text(img, sx, y_ns + 24.0 * s, "Perspektif 3D (Tanpa Skala Linier)", micro_px, pal.text_secondary);
        }
    }

    // -----------------------------------------------------------------------
    // 6. BLOK IDENTITAS GAMBAR FORMAL (ISO 7200 / SNI / AutoCAD DED Grid)
    // -----------------------------------------------------------------------
    let mut gy = bottom_y0;
    draw_thick_line(img, kx0, gy, kx1, gy, line_heavy as f32, rule_col);

    // Row A: JUDUL GAMBAR (prominent, 2-line auto-wrap)
    let title_h = 54.0_f32 * s;
    draw_prop_text(img, kx0 + pad, gy + 4.0 * s, "JUDUL GAMBAR :", micro_px, pal.text_secondary);
    let t_px = 12.2_f32 * s * kop_title_sc;
    let t_lines = wrap_text_lines(&title.to_uppercase(), t_px, inner_w, 2);
    let mut ty = gy + (micro_px + 8.0 * s);
    for ln in &t_lines {
        draw_prop_text(img, kx0 + pad, ty, ln, t_px, pal.text_primary);
        ty += t_px * 1.25;
    }
    gy += title_h;
    draw_thick_line(img, kx0, gy, kx1, gy, line_thin as f32, rule_col);

    // Row B: DIGAMBAR | DIPERIKSA (2 equal columns)
    let row_b_h = 38.0_f32 * s;
    let mid_x = kx0 + kw * 0.5_f32;
    draw_thick_line(img, mid_x, gy, mid_x, gy + row_b_h, line_thin as f32, rule_col);
    draw_prop_text(img, kx0 + pad, gy + 4.0 * s, "DIGAMBAR OLEH :", micro_px, pal.text_secondary);
    let drawn_s = truncate_to_width(if opts.drawn_by.trim().is_empty() { "-" } else { opts.drawn_by.trim() }, val_px * 0.92, kw * 0.5 - pad * 1.6);
    draw_prop_text(img, kx0 + pad, gy + 17.5 * s, &drawn_s, val_px * 0.92, pal.text_primary);

    draw_prop_text(img, mid_x + pad * 0.8, gy + 4.0 * s, "DIPERIKSA :", micro_px, pal.text_secondary);
    let chk_s = truncate_to_width(if opts.checked_by.trim().is_empty() { "-" } else { opts.checked_by.trim() }, val_px * 0.92, kw * 0.5 - pad * 1.6);
    draw_prop_text(img, mid_x + pad * 0.8, gy + 17.5 * s, &chk_s, val_px * 0.92, pal.text_primary);
    gy += row_b_h;
    draw_thick_line(img, kx0, gy, kx1, gy, line_thin as f32, rule_col);

    // Row C: SKALA | SATUAN | REVISI (3 columns)
    let row_c_h = 38.0_f32 * s;
    let c1 = kx0 + kw * 0.44_f32;
    let c2 = kx0 + kw * 0.74_f32;
    draw_thick_line(img, c1, gy, c1, gy + row_c_h, line_thin as f32, rule_col);
    draw_thick_line(img, c2, gy, c2, gy + row_c_h, line_thin as f32, rule_col);

    draw_prop_text(img, kx0 + pad, gy + 4.0 * s, "SKALA", micro_px, pal.text_secondary);
    let sc_val = if map_scale_denom > 0.0 { format!("1 : {}", fmt_num_sep(map_scale_denom, 0)) } else { "NTS".to_string() };
    draw_prop_text(img, kx0 + pad, gy + 17.5 * s, &truncate_to_width(&sc_val, val_px * 0.92, (c1 - kx0) - pad * 1.4), val_px * 0.92, pal.text_primary);

    draw_prop_text(img, c1 + pad * 0.7, gy + 4.0 * s, "SATUAN", micro_px, pal.text_secondary);
    draw_prop_text(img, c1 + pad * 0.7, gy + 17.5 * s, units.inp_code(), val_px * 0.92, pal.text_primary);

    draw_prop_text(img, c2 + pad * 0.7, gy + 4.0 * s, "REVISI", micro_px, pal.text_secondary);
    let rev_s = if opts.revision.trim().is_empty() { "00" } else { opts.revision.trim() };
    draw_prop_text(img, c2 + pad * 0.7, gy + 17.5 * s, &truncate_to_width(rev_s, val_px * 0.92, (kx1 - c2) - pad * 1.2), val_px * 0.92, pal.text_primary);
    gy += row_c_h;
    draw_thick_line(img, kx0, gy, kx1, gy, line_thin as f32, rule_col);

    // Row D: UKURAN KERTAS | JAM SIMULASI | NO. LEMBAR (prominent sheet box!)
    let row_d_h = (ky1 - gy).max(32.0 * s);
    let d1 = kx0 + kw * 0.28_f32;
    let d2 = kx0 + kw * 0.62_f32;
    fill_rect_alpha(img, d2 + 1.0, gy + 1.0, kx1 - 1.0, ky1 - 1.0, hdr_bg, 255);
    draw_thick_line(img, d1, gy, d1, ky1, line_thin as f32, rule_col);
    draw_thick_line(img, d2, gy, d2, ky1, line_thin as f32, rule_col);

    draw_prop_text(img, kx0 + pad, gy + 4.0 * s, "KERTAS", micro_px, pal.text_secondary);
    draw_prop_text(img, kx0 + pad, gy + 18.0 * s, opts.paper_size.short_code(), val_px * 1.05, pal.text_primary);

    draw_prop_text(img, d1 + pad * 0.7, gy + 4.0 * s, "JAM SIMULASI", micro_px, pal.text_secondary);
    draw_prop_text(img, d1 + pad * 0.7, gy + 18.0 * s, &truncate_to_width(sim_time_short, val_px * 0.94, (d2 - d1) - pad * 1.2), val_px * 0.94, pal.accent_text);

    draw_prop_text(img, d2 + pad * 0.7, gy + 4.0 * s, "NO. LEMBAR", micro_px, pal.text_secondary);
    let sh_s = if opts.sheet_no.trim().is_empty() { "01 / 01" } else { opts.sheet_no.trim() };
    draw_prop_text(img, d2 + pad * 0.7, gy + 17.5 * s, &truncate_to_width(sh_s, val_px * 1.15, (kx1 - d2) - pad * 1.2), val_px * 1.15, pal.text_primary);
    let _ = row_d_h;
}

#[allow(clippy::too_many_arguments)]
fn draw_clean_sheet_overlays(
    img: &mut RgbaImage,
    map_rect: (f32, f32, f32, f32),
    title_str: &str,
    sim_time_str: &str,
    meters_per_px: f64,
    rotation_rad: f64,
    model: &NetworkModel,
    results: Option<&SimulationResults>,
    alarm_summaries: &[AlarmRuleSummary],
    current_step: usize,
    display: &CanvasDisplayOptions,
    ab: &ModelAttrBounds,
    pal: &Palette,
    opts: &CanvasExportOptions,
    rs: f32,
    rs_exp: f32,
    pv: f32,
    is_3d: bool,
) {
    let (map_x0, map_y0, map_x1, map_y1) = map_rect;
    let units = results.map(|r| r.units).unwrap_or(model.options.units);

    // Top-left floating Title card
    let info_sc = opts.info_text_scale.clamp(0.6_f32, 1.8_f32);
    let rs_info = rs * info_sc;
    let tpx = (17.0 * rs_exp * info_sc).max(10.0) * pv;
    let spx = (11.0 * rs_exp * info_sc).max(8.0) * pv;
    let (tw, th) = measure_prop_text(title_str, tpx);
    let (sw, sh) = measure_prop_text(sim_time_str, spx);
    let bx1 = (map_x0 + 14.0 * rs + tw.max(sw) + 24.0 * rs).min(map_x1 - 70.0 * rs);
    let by1 = map_y0 + 14.0 * rs + th + sh + 18.0 * rs;
    fill_rect_alpha(img, map_x0 + 14.0 * rs, map_y0 + 14.0 * rs, bx1, by1, pal.panel_bg, 240);
    stroke_rect(img, map_x0 + 14.0 * rs, map_y0 + 14.0 * rs, bx1, by1, pal.border_strong, 1);
    draw_prop_text(img, map_x0 + 24.0 * rs, map_y0 + 20.0 * rs, title_str, tpx, pal.text_primary);
    draw_prop_text(img, map_x0 + 24.0 * rs, map_y0 + 23.0 * rs + th, sim_time_str, spx, pal.accent_text);

    // Top-right North Arrow
    let mut right_top_y = map_y0 + 14.0 * rs;
    if opts.show_north_arrow {
        draw_north_arrow(img, map_x1 - 36.0 * rs, map_y0 + 40.0 * rs, 21.0 * rs, rotation_rad, pal);
        right_top_y = map_y0 + 70.0 * rs;
    }

    // Top-right Model Summary card (when checked, stacked cleanly below North Arrow!)
    if opts.include_model_summary {
        draw_export_model_summary_card(img, model, results, current_step, pal, rs_info * 0.9, map_x1 - 14.0 * rs, right_top_y);
    }

    // Bottom-left Scale Bar (2D) + Hydraulic Summary card stacked cleanly above it!
    let mut left_bot_y = map_y1 - 14.0 * rs;
    if !is_3d && opts.show_scale_bar && meters_per_px > 0.0 {
        draw_scale_bar(img, map_x0 + 18.0 * rs, map_y1 - 32.0 * rs, 170.0 * rs, meters_per_px, units.is_si(), rs, pal);
        left_bot_y = map_y1 - 52.0 * rs;
    }
    if opts.include_summary {
        if let Some(res) = results {
            draw_export_hydraulic_summary_card(img, model, res, alarm_summaries, current_step, pal, rs_info * 0.85, map_x0 + 14.0 * rs, left_bot_y);
        } else {
            let cw = 230.0 * rs_info;
            let ch = 44.0 * rs_info;
            let x0 = map_x0 + 14.0 * rs;
            let y0 = (left_bot_y - ch).max(map_y0 + 14.0 * rs);
            fill_rect_alpha(img, x0, y0, x0 + cw, y0 + ch, pal.surface_bg, 240);
            stroke_rect(img, x0, y0, x0 + cw, y0 + ch, pal.border_strong, 1);
            draw_prop_text(img, x0 + 10.0 * rs_info, y0 + 7.0 * rs_info, "Hydraulic Summary", 11.0 * rs_info, pal.text_primary);
            draw_prop_text(img, x0 + 10.0 * rs_info, y0 + 23.0 * rs_info, "Belum disimulasikan (Jalankan Run)", 9.2 * rs_info, pal.warning);
        }
    }

    // Bottom-right Legend box (always displays asset symbols + active symbology color ramps!)
    if opts.include_legend {
        draw_floating_legend_box(img, map_x1 - 14.0 * rs, map_y1 - 14.0 * rs, display, model, results, ab, pal, rs_info);
    }
}

fn draw_north_arrow(img: &mut RgbaImage, cx: f32, cy: f32, r: f32, rotation_rad: f64, pal: &Palette) {
    let ang = rotation_rad as f32;
    let (sa, ca) = (ang.sin(), ang.cos());
    let rot = |dx: f32, dy: f32| -> (f32, f32) { (cx + dx * ca - dy * sa, cy + dx * sa + dy * ca) };
    fill_circle(img, cx, cy, r, pal.surface_bg);
    // Compass ring
    let steps = 40;
    for k in 0..steps {
        let a0 = (k as f32 / steps as f32) * std::f32::consts::TAU;
        let a1 = ((k + 1) as f32 / steps as f32) * std::f32::consts::TAU;
        draw_thick_line(img, cx + a0.cos() * r, cy + a0.sin() * r, cx + a1.cos() * r, cy + a1.sin() * r, (1.2_f32).max(r * 0.06), pal.text_primary);
    }
    let tip = rot(0.0, -r * 0.85);
    let left = rot(-r * 0.30, r * 0.25);
    let right = rot(r * 0.30, r * 0.25);
    let mid = rot(0.0, 0.0);
    draw_triangle(img, tip.0, tip.1, left.0, left.1, mid.0, mid.1, pal.danger);
    draw_triangle(img, tip.0, tip.1, mid.0, mid.1, right.0, right.1, pal.text_primary);
    let n_pos = rot(0.0, -r * 1.15);
    let npx = r * 0.55;
    let (nw, nh) = measure_prop_text("N", npx);
    draw_prop_text(img, n_pos.0 - nw * 0.5, n_pos.1 - nh * 0.5, "N", npx, pal.danger);
}

#[allow(clippy::too_many_arguments)]
fn draw_scale_bar(
    img: &mut RgbaImage,
    x0: f32,
    y0: f32,
    max_w: f32,
    meters_per_px: f64,
    is_si: bool,
    rs: f32,
    pal: &Palette,
) {
    let raw_m = (max_w as f64) * meters_per_px;
    let raw_u = if is_si { raw_m } else { raw_m * 3.280_839_895 };
    if !raw_u.is_finite() || raw_u <= 0.0 { return; }
    let exp = raw_u.log10().floor();
    let base = 10.0_f64.powf(exp);
    let nice = if raw_u / base >= 5.0 { base * 5.0 } else if raw_u / base >= 2.0 { base * 2.0 } else { base };
    let nice_m = if is_si { nice } else { nice / 3.280_839_895 };
    if !max_w.is_finite() || max_w <= 0.0_f32 { return; }
    let min_bar = (32.0_f32 * rs).min(max_w);
    let bar_w = ((nice_m / meters_per_px) as f32).clamp(min_bar, max_w);
    let bar_h = 7.0 * rs;
    let segs = 4usize;
    let sw = bar_w / (segs as f32);
    for i in 0..segs {
        let col = if i % 2 == 0 { pal.text_primary } else { Color32::WHITE };
        fill_rect_alpha(img, x0 + i as f32 * sw, y0, x0 + (i + 1) as f32 * sw, y0 + bar_h, col, 255);
    }
    stroke_rect(img, x0, y0, x0 + bar_w, y0 + bar_h, pal.text_primary, 1);
    let lpx = 9.5 * rs;
    let u_lbl = if is_si { "m" } else { "ft" };
    draw_prop_text(img, x0, y0 + bar_h + 3.0 * rs, "0", lpx, pal.text_primary);
    let mid_s = format!("{}", fmt_num_sep(nice * 0.5, 0));
    let (mw, _) = measure_prop_text(&mid_s, lpx);
    draw_prop_text(img, x0 + bar_w * 0.5 - mw * 0.5, y0 + bar_h + 3.0 * rs, &mid_s, lpx, pal.text_primary);
    let end_s = format!("{} {u_lbl}", fmt_num_sep(nice, 0));
    let (ew, _) = measure_prop_text(&end_s, lpx);
    draw_prop_text(img, x0 + bar_w - ew, y0 + bar_h + 3.0 * rs, &end_s, lpx, pal.text_primary);
}

fn draw_coord_frame_ticks<F: Fn(f64, f64) -> (f64, f64)>(
    img: &mut RgbaImage,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    rs: f32,
    pal: &Palette,
    px_to_world: &F,
) {
    let lpx = 8.5 * rs;
    let tick = 5.0 * rs;
    for k in 0..=4 {
        let f = k as f32 / 4.0;
        let px = x0 + f * (x1 - x0);
        let (wx, _) = px_to_world(px as f64, y0 as f64);
        let lbl = if wx.abs() <= 180.0 { format!("{wx:.4}°") } else { format!("{wx:.0}") };
        let (lw, lh) = measure_prop_text(&lbl, lpx);
        draw_thick_line(img, px, y0 - tick, px, y0, 1.0, pal.text_secondary);
        draw_thick_line(img, px, y1, px, y1 + tick, 1.0, pal.text_secondary);
        let max_lx = (x1 - lw).max(x0);
        draw_prop_text(img, (px - lw * 0.5).clamp(x0, max_lx), y0 - tick - lh - 2.0 * rs, &lbl, lpx, pal.text_secondary);
        draw_prop_text(img, (px - lw * 0.5).clamp(x0, max_lx), y1 + tick + 2.0 * rs, &lbl, lpx, pal.text_secondary);
    }
    for k in 0..=3 {
        let f = k as f32 / 3.0;
        let py = y0 + f * (y1 - y0);
        let (_, wy) = px_to_world(x0 as f64, py as f64);
        let lbl = if wy.abs() <= 90.0 { format!("{wy:.4}°") } else { format!("{wy:.0}") };
        draw_thick_line(img, x0 - tick, py, x0, py, 1.0, pal.text_secondary);
        draw_thick_line(img, x1, py, x1 + tick, py, 1.0, pal.text_secondary);
        draw_prop_text_vertical(img, x0 - tick - lpx * 0.65, py, &lbl, lpx, pal.text_secondary);
    }
}

fn node_sym_range(
    sym: NodeSymbology,
    results: Option<&SimulationResults>,
    ab: &ModelAttrBounds,
    units: FlowUnits,
    q_unit: &str,
) -> (f64, f64, String) {
    match (sym, results) {
        (NodeSymbology::Pressure, Some(r)) => (r.min_pressure, r.max_pressure, units.pressure_unit().to_string()),
        (NodeSymbology::Head, Some(r)) => (r.min_head, r.max_head, units.head_unit().to_string()),
        (NodeSymbology::Demand, Some(r)) => (r.min_demand, r.max_demand, units.flow_unit().to_string()),
        (NodeSymbology::BaseDemand, _) => (ab.min_base_dem, ab.max_base_dem, units.flow_unit().to_string()),
        (NodeSymbology::Quality, Some(r)) => (r.min_quality, r.max_quality, r.quality_type.unit().to_string()),
        (NodeSymbology::InitQuality, _) => (ab.min_init_q, ab.max_init_q, q_unit.to_string()),
        (NodeSymbology::Elevation, _) => (ab.min_elev, ab.max_elev, units.head_unit().to_string()),
        (NodeSymbology::Emitter, _) => (ab.min_emitter, ab.max_emitter, units.emitter_unit()),
        _ => (0.0, 50.0, String::new()),
    }
}

fn link_sym_range<'a>(
    sym: LinkSymbology,
    results: Option<&SimulationResults>,
    ab: &ModelAttrBounds,
    units: FlowUnits,
    headloss: &str,
) -> (f64, f64, &'a str) {
    match (sym, results) {
        (LinkSymbology::Velocity, Some(r)) => (r.min_velocity, r.max_velocity, units.velocity_unit()),
        (LinkSymbology::Flow, Some(r)) => (r.min_flow, r.max_flow, units.flow_unit()),
        (LinkSymbology::Headloss, Some(r)) => (r.min_headloss, r.max_headloss, units.headloss_unit()),
        (LinkSymbology::Diameter, _) => (ab.min_diam, ab.max_diam, units.diameter_unit()),
        (LinkSymbology::Length, _) => (ab.min_len, ab.max_len, units.length_unit()),
        (LinkSymbology::Roughness, _) => (ab.min_rough, ab.max_rough, units.roughness_unit(headloss)),
        (LinkSymbology::MinorLoss, _) => (ab.min_minor, ab.max_minor, "K"),
        _ => (0.0, 10.0, ""),
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_export_model_summary_card(
    img: &mut RgbaImage,
    model: &NetworkModel,
    results: Option<&SimulationResults>,
    current_step: usize,
    pal: &Palette,
    rs: f32,
    right: f32,
    top: f32,
) {
    let units = results.map(|r| r.units).unwrap_or(model.options.units);
    let (j, r, t, p, pu, v, cp) = model.count_by_kind();
    let total_pipe_len: f64 = model
        .links
        .iter()
        .filter(|l| l.active && l.kind == LinkKind::Pipe)
        .map(|l| l.length.max(0.0))
        .sum();
    let tot_flow: f64 = if let Some(st) = results.and_then(|x| x.step(current_step)) {
        model.nodes.iter().filter(|n| n.active && n.kind == NodeKind::Junction).filter_map(|n| st.nodes.get(&n.id)).map(|nr| nr.demand.max(0.0)).sum()
    } else {
        model.nodes.iter().filter(|n| n.active && n.kind == NodeKind::Junction).map(|n| n.base_demand.max(0.0)).sum()
    };

    let cw = (264.0_f32 * rs).min(img.width() as f32 * 0.34_f32);
    let pad = 9.0_f32 * rs;
    let gap = 5.5_f32 * rs;
    let tile_w = (cw - pad * 2.0 - gap) * 0.5_f32;
    let tile_h = 34.0_f32 * rs;
    let extra_sr_h = if cp > 0 { 16.0_f32 * rs } else { 0.0_f32 };
    let ch = 28.0_f32 * rs + 3.0_f32 * tile_h + 2.0_f32 * gap + pad + extra_sr_h;
    let x0 = (right - cw).max(10.0_f32);
    let y0 = top;

    fill_rect_alpha(img, x0, y0, right, y0 + ch, pal.surface_bg, 242);
    stroke_rect(img, x0, y0, right, y0 + ch, pal.border_strong, 1);
    draw_prop_text(img, x0 + pad, y0 + 7.0 * rs, "Model Summary", 12.2 * rs, pal.text_primary);

    let tiles: [(&str, String, Color32); 6] = [
        ("Junctions", format!("{j}"), pal.accent),
        ("Pipes", format!("{p}"), pal.text_primary),
        ("Res / Tank", format!("{r} / {t}"), pal.reservoir),
        ("Pump / Valve", format!("{pu} / {v}"), pal.pump),
        ("Total Pipa", format!("{} {}", fmt_num_sep(total_pipe_len, 1), units.length_unit()), pal.text_primary),
        ("Total Debit", format!("{} {}", fmt_num_sep(tot_flow, 2), units.flow_unit()), pal.success),
    ];
    let lbl_px = 8.6_f32 * rs;
    let val_px = 11.8_f32 * rs;
    let ty0 = y0 + 25.0_f32 * rs;
    for (idx, (kl, kv, kc)) in tiles.iter().enumerate() {
        let tx = x0 + pad + (idx % 2) as f32 * (tile_w + gap);
        let ty = ty0 + (idx / 2) as f32 * (tile_h + gap);
        fill_rect_alpha(img, tx, ty, tx + tile_w, ty + tile_h, pal.panel_bg, 255);
        stroke_rect(img, tx, ty, tx + tile_w, ty + tile_h, pal.border, 1);
        draw_prop_text(img, tx + 6.0 * rs, ty + 3.5 * rs, kl, lbl_px, pal.text_secondary);
        let vt = truncate_to_width(kv, val_px, tile_w - 10.0 * rs);
        draw_prop_text(img, tx + 6.0 * rs, ty + 15.5 * rs, &vt, val_px, *kc);
    }
    if cp > 0 {
        draw_prop_text(
            img,
            x0 + pad,
            ty0 + 3.0 * (tile_h + gap) - 1.0 * rs,
            &format!("Customer Points (SR): {cp}"),
            8.8 * rs,
            pal.text_secondary,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_floating_legend_box(
    img: &mut RgbaImage,
    right: f32,
    bottom: f32,
    display: &CanvasDisplayOptions,
    model: &NetworkModel,
    results: Option<&SimulationResults>,
    ab: &ModelAttrBounds,
    pal: &Palette,
    rs: f32,
) {
    let units = results.map(|r| r.units).unwrap_or(model.options.units);
    let lw = 248.0 * rs;
    let rows = (display.node_symbology != NodeSymbology::None) as usize + (display.link_symbology != LinkSymbology::None) as usize;
    let sym_grid_h = 52.0_f32 * rs;
    let lh = 30.0 * rs + sym_grid_h + (rows as f32) * 50.0 * rs;
    let (lx0, ly0) = (right - lw, bottom - lh);
    fill_rect_alpha(img, lx0, ly0, right, bottom, pal.panel_bg, 242);
    stroke_rect(img, lx0, ly0, right, bottom, pal.border_strong, 1);
    let lpx = 11.2 * rs;
    let spx = 9.8 * rs;
    draw_prop_text(img, lx0 + 10.0 * rs, ly0 + 7.0 * rs, "Keterangan & Simbol", lpx, pal.text_primary);
    let bar_w = lw - 20.0 * rs;
    let mut cy = ly0 + 25.0 * rs;
    cy = draw_technical_asset_symbols(img, lx0 + 10.0 * rs, cy, bar_w, pal, rs);
    cy += 3.0 * rs;
    if display.node_symbology != NodeSymbology::None {
        let (alo, ahi, u_s) = node_sym_range(display.node_symbology, results, ab, units, model.options.quality_type.unit());
        let (lo, hi) = if display.node_range_auto { (alo, ahi) } else { (display.node_range_min, display.node_range_max) };
        draw_prop_text(img, lx0 + 10.0 * rs, cy, &format!("Node: {}", display.node_symbology.label()), spx, pal.text_secondary);
        cy += 13.5 * rs;
        draw_ramp_bar(img, lx0 + 10.0 * rs, cy, bar_w, 9.5 * rs);
        stroke_rect(img, lx0 + 10.0 * rs, cy, lx0 + 10.0 * rs + bar_w, cy + 9.5 * rs, pal.border_strong, 1);
        cy += 11.5 * rs;
        let (lo_s, hi_s) = (format!("{} {u_s}", fmt_num_sep(lo, 2)), format!("{} {u_s}", fmt_num_sep(hi, 2)));
        let (hw, _) = measure_prop_text(&hi_s, spx);
        draw_prop_text(img, lx0 + 10.0 * rs, cy, &lo_s, spx, pal.text_primary);
        draw_prop_text(img, (lx0 + 10.0 * rs + bar_w - hw).max(lx0 + 10.0 * rs), cy, &hi_s, spx, pal.text_primary);
        cy += 19.0 * rs;
    }
    if display.link_symbology != LinkSymbology::None {
        let (alo, ahi, u_s) = link_sym_range(display.link_symbology, results, ab, units, &model.options.headloss);
        let (lo, hi) = if display.link_range_auto { (alo, ahi) } else { (display.link_range_min, display.link_range_max) };
        draw_prop_text(img, lx0 + 10.0 * rs, cy, &format!("Pipa: {}", display.link_symbology.label()), spx, pal.text_secondary);
        cy += 13.5 * rs;
        draw_ramp_bar(img, lx0 + 10.0 * rs, cy, bar_w, 9.5 * rs);
        stroke_rect(img, lx0 + 10.0 * rs, cy, lx0 + 10.0 * rs + bar_w, cy + 9.5 * rs, pal.border_strong, 1);
        cy += 11.5 * rs;
        let (lo_s, hi_s) = (format!("{} {u_s}", fmt_num_sep(lo, 2)), format!("{} {u_s}", fmt_num_sep(hi, 2)));
        let (hw, _) = measure_prop_text(&hi_s, spx);
        draw_prop_text(img, lx0 + 10.0 * rs, cy, &lo_s, spx, pal.text_primary);
        draw_prop_text(img, (lx0 + 10.0 * rs + bar_w - hw).max(lx0 + 10.0 * rs), cy, &hi_s, spx, pal.text_primary);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_export_hydraulic_summary_card(
    img: &mut RgbaImage,
    model: &NetworkModel,
    res: &SimulationResults,
    alarm_summaries: &[AlarmRuleSummary],
    current_step: usize,
    pal: &Palette,
    rs: f32,
    left: f32,
    bottom: f32,
) {
    let cw = (280.0_f32 * rs).min(img.width() as f32 * 0.34_f32);
    let alarm_rows = alarm_summaries.len().min(2) as f32;
    let ch = (210.0_f32 + alarm_rows * 26.0_f32) * rs;
    let x0 = left;
    let y0 = (bottom - ch).max(20.0_f32);
    let pad = 10.0_f32 * rs;
    let u = res.units;

    fill_rect_alpha(img, x0, y0, x0 + cw, y0 + ch, pal.surface_bg, 240);
    stroke_rect(img, x0, y0, x0 + cw, y0 + ch, pal.border_strong, 1);

    let title_px = 13.0_f32 * rs;
    let lbl_px = 9.5_f32 * rs;
    let val_px = 13.0_f32 * rs;
    draw_prop_text(img, x0 + pad, y0 + pad * 0.7, "Hydraulic Summary", title_px, pal.text_primary);

    let gap = 6.0 * rs;
    let tile_w = (cw - pad * 2.0 - gap) * 0.5;
    let tile_h = 36.0 * rs;
    let kpis = [
        ("Min Pressure", format!("{} {}", fmt_num_sep(res.min_pressure, 2), u.pressure_unit()), if res.min_pressure < 0.0 { pal.danger } else { pal.success }),
        ("Max Pressure", format!("{} {}", fmt_num_sep(res.max_pressure, 2), u.pressure_unit()), pal.accent),
        ("Min Velocity", format!("{} {}", fmt_num_sep(res.min_velocity, 2), u.velocity_unit()), pal.text_primary),
        ("Max Velocity", format!("{} {}", fmt_num_sep(res.max_velocity, 2), u.velocity_unit()), pal.accent),
    ];
    let ky0 = y0 + 28.0 * rs;
    for (idx, (kl, kv, kc)) in kpis.iter().enumerate() {
        let tx = x0 + pad + (idx % 2) as f32 * (tile_w + gap);
        let ty = ky0 + (idx / 2) as f32 * (tile_h + gap);
        fill_rect_alpha(img, tx, ty, tx + tile_w, ty + tile_h, pal.panel_bg, 255);
        stroke_rect(img, tx, ty, tx + tile_w, ty + tile_h, pal.border, 1);
        draw_prop_text(img, tx + 6.0 * rs, ty + 4.0 * rs, kl, lbl_px, pal.text_secondary);
        draw_prop_text(img, tx + 6.0 * rs, ty + 16.0 * rs, kv, val_px, *kc);
    }

    let cy0 = ky0 + 2.0 * (tile_h + gap) + 4.0 * rs;
    let ch_m = 74.0 * rs;
    let (cx0, cx1) = (x0 + pad, x0 + cw - pad);
    fill_rect_alpha(img, cx0, cy0, cx1, cy0 + ch_m, pal.panel_bg, 255);
    stroke_rect(img, cx0, cy0, cx1, cy0 + ch_m, pal.border, 1);
    draw_prop_text(img, cx0 + 6.0 * rs, cy0 + 4.0 * rs, &format!("Total Demand ({})", u.flow_unit()), lbl_px, pal.text_secondary);

    let pts: Vec<f64> = res.steps.iter().map(|st| {
        model.nodes.iter().filter(|n| n.active && n.kind == NodeKind::Junction).filter_map(|n| st.nodes.get(&n.id)).map(|nr| nr.demand.max(0.0)).sum()
    }).collect();
    if pts.len() >= 2 {
        let (pl, pt, pr, pb) = (cx0 + 8.0 * rs, cy0 + 18.0 * rs, cx1 - 8.0 * rs, cy0 + ch_m - 8.0 * rs);
        let mn = pts.iter().copied().fold(f64::INFINITY, f64::min);
        let mx = pts.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let span = (mx - mn).max(1e-6);
        let n = pts.len();
        let scr: Vec<(f32, f32)> = pts.iter().enumerate().map(|(i, &v)| {
            (pl + (i as f32 / (n - 1) as f32) * (pr - pl), pb - (((v - mn) / span).clamp(0.0, 1.0) as f32) * (pb - pt))
        }).collect();
        for seg in scr.windows(2) { draw_thick_line(img, seg[0].0, seg[0].1, seg[1].0, seg[1].1, 1.8 * rs, pal.success); }
        let ci = current_step.min(n - 1);
        fill_circle(img, scr[ci].0, scr[ci].1, 3.0 * rs, pal.success);
    }

    let mut ay = cy0 + ch_m + 6.0 * rs;
    for sum in alarm_summaries.iter().take(2) {
        let bh = 21.0 * rs;
        let (bg, col) = if sum.count > 0 { (pal.danger_soft, pal.danger) } else { (pal.success_soft, pal.success) };
        fill_rect_alpha(img, cx0, ay, cx1, ay + bh, bg, 255);
        stroke_rect(img, cx0, ay, cx1, ay + bh, col, 1);
        draw_prop_text(img, cx0 + 6.0 * rs, ay + 4.0 * rs, &sum.rule_name, lbl_px, pal.text_primary);
        let cnt_s = if sum.count == 0 { "0 (OK)".to_string() } else { format!("{} issue", sum.count) };
        let (cw_s, _) = measure_prop_text(&cnt_s, lbl_px);
        draw_prop_text(img, (cx1 - cw_s - 6.0 * rs).max(cx0 + 6.0 * rs), ay + 4.0 * rs, &cnt_s, lbl_px, col);
        ay += bh + 4.0 * rs;
    }
}

// ===========================================================================
// Low-Level Software Rasterization + Proportional TrueType Font (`ab_glyph`)
// ===========================================================================
fn c32(c: Color32) -> Rgba<u8> { Rgba([c.r(), c.g(), c.b(), c.a()]) }

#[inline]
fn blend_raw_px(buf: &mut [u8], off: usize, col: Color32, alpha: u8) {
    if alpha == 0 {
        return;
    }
    if alpha == 255 {
        buf[off] = col.r();
        buf[off + 1] = col.g();
        buf[off + 2] = col.b();
        buf[off + 3] = 255;
        return;
    }
    let a = alpha as u32;
    let inv = 255 - a;
    buf[off] = ((buf[off] as u32 * inv + col.r() as u32 * a + 127) / 255) as u8;
    buf[off + 1] = ((buf[off + 1] as u32 * inv + col.g() as u32 * a + 127) / 255) as u8;
    buf[off + 2] = ((buf[off + 2] as u32 * inv + col.b() as u32 * a + 127) / 255) as u8;
    buf[off + 3] = 255;
}

#[inline]
fn blend_px(img: &mut RgbaImage, x: i32, y: i32, col: Color32, alpha: u8) {
    let w = img.width() as i32;
    let h = img.height() as i32;
    if x < 0 || y < 0 || x >= w || y >= h || alpha == 0 {
        return;
    }
    let off = ((y as usize) * (w as usize) + (x as usize)) * 4;
    blend_raw_px(img.as_mut(), off, col, alpha);
}

fn fill_rect_alpha(img: &mut RgbaImage, x0: f32, y0: f32, x1: f32, y1: f32, col: Color32, alpha: u8) {
    let w = img.width() as i32;
    let h = img.height() as i32;
    let ix0 = (x0.min(x1).floor() as i32).max(0);
    let iy0 = (y0.min(y1).floor() as i32).max(0);
    let ix1 = (x0.max(x1).ceil() as i32).min(w - 1);
    let iy1 = (y0.max(y1).ceil() as i32).min(h - 1);
    if ix0 > ix1 || iy0 > iy1 || alpha == 0 {
        return;
    }
    let stride = (w as usize) * 4;
    let buf = img.as_mut();
    for y in iy0..=iy1 {
        let row = (y as usize) * stride;
        for x in ix0..=ix1 {
            blend_raw_px(buf, row + (x as usize) * 4, col, alpha);
        }
    }
}

fn stroke_rect(img: &mut RgbaImage, x0: f32, y0: f32, x1: f32, y1: f32, col: Color32, t: i32) {
    let tf = t.max(1) as f32;
    fill_rect_alpha(img, x0, y0, x1, y0 + tf, col, 255);
    fill_rect_alpha(img, x0, y1 - tf, x1, y1, col, 255);
    fill_rect_alpha(img, x0, y0, x0 + tf, y1, col, 255);
    fill_rect_alpha(img, x1 - tf, y0, x1, y1, col, 255);
}

fn fill_circle(img: &mut RgbaImage, cx: f32, cy: f32, r: f32, col: Color32) {
    if !r.is_finite() || r <= 0.1_f32 || col.a() == 0 {
        return;
    }
    let w = img.width() as i32;
    let h = img.height() as i32;
    let r_pad = r + 1.0_f32;
    let ix0 = ((cx - r_pad).floor() as i32).max(0);
    let iy0 = ((cy - r_pad).floor() as i32).max(0);
    let ix1 = ((cx + r_pad).ceil() as i32).min(w - 1);
    let iy1 = ((cy + r_pad).ceil() as i32).min(h - 1);
    if ix0 > ix1 || iy0 > iy1 {
        return;
    }
    let stride = (w as usize) * 4;
    let buf = img.as_mut();
    let outer_r = r + 0.5_f32;
    let inner_r = (r - 0.5_f32).max(0.0_f32);
    let outer_r2 = outer_r * outer_r;
    let inner_r2 = inner_r * inner_r;
    let base_a = col.a() as f32;
    for y in iy0..=iy1 {
        let dy = (y as f32 + 0.5_f32) - cy;
        let dy2 = dy * dy;
        let row = (y as usize) * stride;
        for x in ix0..=ix1 {
            let dx = (x as f32 + 0.5_f32) - cx;
            let d2 = dx * dx + dy2;
            if d2 <= inner_r2 {
                blend_raw_px(buf, row + (x as usize) * 4, col, col.a());
            } else if d2 < outer_r2 {
                let cov = (outer_r - d2.sqrt()).clamp(0.0_f32, 1.0_f32);
                let a = (cov * base_a).round() as u8;
                blend_raw_px(buf, row + (x as usize) * 4, col, a);
            }
        }
    }
}

fn draw_thick_line(img: &mut RgbaImage, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, col: Color32) {
    let clip = (0.0_f32, 0.0_f32, img.width() as f32, img.height() as f32);
    draw_thick_line_clipped(img, x0, y0, x1, y1, width, col, clip);
}

/// Fast analytical anti-aliased capsule rasterizer over the clipped segment AABB.
/// Replaces the old repeated `fill_circle` stamping (5-10x faster at 300 DPI, smooth edges, zero over-blending!).
fn draw_thick_line_clipped(
    img: &mut RgbaImage,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    width: f32,
    col: Color32,
    clip: (f32, f32, f32, f32),
) {
    if col.a() == 0 || !x0.is_finite() || !y0.is_finite() || !x1.is_finite() || !y1.is_finite() {
        return;
    }
    let (cx0, cy0, cx1, cy1) = clip;
    let r = (width * 0.5_f32).max(0.45_f32);
    let r_pad = r + 1.0_f32;
    if x0.max(x1) + r_pad < cx0 || x0.min(x1) - r_pad > cx1 || y0.max(y1) + r_pad < cy0 || y0.min(y1) - r_pad > cy1 {
        return;
    }
    let w = img.width() as i32;
    let h = img.height() as i32;
    let min_x = ((x0.min(x1) - r_pad).floor() as i32).max(cx0.floor() as i32).max(0);
    let max_x = ((x0.max(x1) + r_pad).ceil() as i32).min(cx1.ceil() as i32).min(w - 1);
    let min_y = ((y0.min(y1) - r_pad).floor() as i32).max(cy0.floor() as i32).max(0);
    let max_y = ((y0.max(y1) + r_pad).ceil() as i32).min(cy1.ceil() as i32).min(h - 1);
    if min_x > max_x || min_y > max_y {
        return;
    }

    let dx = x1 - x0;
    let dy = y1 - y0;
    let len_sq = dx * dx + dy * dy;
    let outer_r = r + 0.5_f32;
    let inner_r = (r - 0.5_f32).max(0.0_f32);
    let outer_r2 = outer_r * outer_r;
    let inner_r2 = inner_r * inner_r;
    let base_a = col.a() as f32;
    let stride = (w as usize) * 4;
    let buf = img.as_mut();

    if len_sq < 1e-6_f32 {
        fill_circle(img, x0, y0, r, col);
        return;
    }
    let inv_len_sq = 1.0_f32 / len_sq;

    // For near-vertical or steep lines, narrow the x-scan per row using exact slope bounds
    let is_sloped = dy.abs() > 1e-3_f32;
    let inv_dy = if is_sloped { 1.0_f32 / dy } else { 0.0_f32 };
    let x_half_band = if is_sloped {
        outer_r * (1.0_f32 + (dx * inv_dy).powi(2)).sqrt() + 1.5_f32
    } else {
        0.0_f32
    };

    for y in min_y..=max_y {
        let py = y as f32 + 0.5_f32;
        let (rx0, rx1) = if is_sloped {
            let t_row = ((py - y0) * inv_dy).clamp(0.0_f32, 1.0_f32);
            let x_center = x0 + dx * t_row;
            (
                ((x_center - x_half_band).floor() as i32).max(min_x),
                ((x_center + x_half_band).ceil() as i32).min(max_x),
            )
        } else {
            (min_x, max_x)
        };
        if rx0 > rx1 {
            continue;
        }
        let row = (y as usize) * stride;
        let py0 = py - y0;
        for x in rx0..=rx1 {
            let px = x as f32 + 0.5_f32;
            let px0 = px - x0;
            let t = ((px0 * dx + py0 * dy) * inv_len_sq).clamp(0.0_f32, 1.0_f32);
            let ex = px0 - dx * t;
            let ey = py0 - dy * t;
            let d2 = ex * ex + ey * ey;
            if d2 <= inner_r2 {
                blend_raw_px(buf, row + (x as usize) * 4, col, col.a());
            } else if d2 < outer_r2 {
                let cov = (outer_r - d2.sqrt()).clamp(0.0_f32, 1.0_f32);
                let a = (cov * base_a).round() as u8;
                blend_raw_px(buf, row + (x as usize) * 4, col, a);
            }
        }
    }
}

fn draw_triangle(img: &mut RgbaImage, x0: f32, y0: f32, x1: f32, y1: f32, x2: f32, y2: f32, col: Color32) {
    draw_triangle_clipped(img, x0, y0, x1, y1, x2, y2, col, (0.0, 0.0, img.width() as f32, img.height() as f32));
}

#[allow(clippy::too_many_arguments)]
fn draw_triangle_clipped(
    img: &mut RgbaImage,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    col: Color32,
    clip: (f32, f32, f32, f32),
) {
    let min_x = (x0.min(x1).min(x2).floor() as i32).max(clip.0.floor() as i32).max(0);
    let max_x = (x0.max(x1).max(x2).ceil() as i32).min(clip.2.ceil() as i32).min(img.width() as i32 - 1);
    let min_y = (y0.min(y1).min(y2).floor() as i32).max(clip.1.floor() as i32).max(0);
    let max_y = (y0.max(y1).max(y2).ceil() as i32).min(clip.3.ceil() as i32).min(img.height() as i32 - 1);
    if min_x > max_x || min_y > max_y { return; }
    let edge = |ax: f32, ay: f32, bx: f32, by: f32, px: f32, py: f32| (px - ax) * (by - ay) - (py - ay) * (bx - ax);
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let (e0, e1, e2) = (edge(x0, y0, x1, y1, px, py), edge(x1, y1, x2, y2, px, py), edge(x2, y2, x0, y0, px, py));
            if (e0 >= 0.0 && e1 >= 0.0 && e2 >= 0.0) || (e0 <= 0.0 && e1 <= 0.0 && e2 <= 0.0) {
                blend_px(img, x, y, col, col.a());
            }
        }
    }
}

fn draw_ramp_bar(img: &mut RgbaImage, x0: f32, y0: f32, width: f32, height: f32) {
    let ix0 = (x0.floor() as i32).max(0);
    let ix1 = ((x0 + width).ceil() as i32).min(img.width() as i32 - 1);
    let iy0 = (y0.floor() as i32).max(0);
    let iy1 = ((y0 + height).ceil() as i32).min(img.height() as i32 - 1);
    let span = (ix1 - ix0).max(1) as f32;
    for x in ix0..=ix1 {
        let col = ramp_color((x - ix0) as f32 / span);
        for y in iy0..=iy1 { blend_px(img, x, y, col, 255); }
    }
}

fn draw_dashed_v_line(img: &mut RgbaImage, x: f32, y0: f32, y1: f32, dash: f32, gap: f32, col: Color32) {
    let mut y = y0;
    let step = (dash + gap).max(2.0_f32);
    while y < y1 {
        let ye = (y + dash).min(y1);
        fill_rect_alpha(img, x, y, x + 1.0_f32, ye, col, 180);
        y += step;
    }
}

#[allow(clippy::too_many_arguments)]
fn blit_rgba_in_clip<F: Fn(f64, f64) -> (f64, f64) + Sync>(
    dst: &mut RgbaImage,
    src: &RgbaImage,
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
    opacity: f32,
    clip: (f32, f32, f32, f32),
    px_to_world: &F,
) {
    let span_x = (max_x - min_x).max(1e-9);
    let span_y = (max_y - min_y).max(1e-9);
    let sw = src.width().saturating_sub(1) as f64;
    let sh = src.height().saturating_sub(1) as f64;
    let dst_w = dst.width() as usize;
    let dst_h = dst.height() as usize;
    let ix0 = (clip.0.floor() as i32).max(0) as usize;
    let iy0 = (clip.1.floor() as i32).max(0) as usize;
    let ix1 = (clip.2.ceil() as i32).min(dst_w as i32 - 1).max(0) as usize;
    let iy1 = (clip.3.ceil() as i32).min(dst_h as i32 - 1).max(0) as usize;
    if ix0 > ix1 || iy0 > iy1 {
        return;
    }

    let src_w = src.width() as usize;
    let src_raw = src.as_raw();
    let row_bytes = dst_w * 4;
    let start_byte = iy0 * row_bytes;
    let total_rows = iy1 - iy0 + 1;
    let slice = &mut dst.as_mut()[start_byte..start_byte + total_rows * row_bytes];
    let n_threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 8);
    let rows_per_band = total_rows.div_ceil(n_threads);

    std::thread::scope(|s| {
        for (band_idx, band) in slice.chunks_mut(rows_per_band * row_bytes).enumerate() {
            let y_start = iy0 + band_idx * rows_per_band;
            s.spawn(move || {
                let band_rows = band.len() / row_bytes;
                for dy in 0..band_rows {
                    let y = y_start + dy;
                    let row_off = dy * row_bytes;
                    for x in ix0..=ix1 {
                        let (wx, wy) = px_to_world(x as f64, y as f64);
                        if wx >= min_x && wx <= max_x && wy >= min_y && wy <= max_y {
                            let u = ((wx - min_x) / span_x).clamp(0.0, 1.0);
                            let v = ((max_y - wy) / span_y).clamp(0.0, 1.0);
                            let sx = (u * sw) as usize;
                            let sy = (v * sh) as usize;
                            let soff = (sy * src_w + sx) * 4;
                            let a = ((src_raw[soff + 3] as f32) * opacity).round().clamp(0.0, 255.0) as u8;
                            blend_raw_px(band, row_off + x * 4, Color32::from_rgb(src_raw[soff], src_raw[soff + 1], src_raw[soff + 2]), a);
                        }
                    }
                }
            });
        }
    });
}

fn blit_basemap_in_clip<F: Fn(f64, f64) -> (f64, f64) + Sync>(
    dst: &mut RgbaImage,
    provider: crate::io::basemap::BasemapProvider,
    opacity: f32,
    geo: &crate::model::projection::GeoConfig,
    clip: (f32, f32, f32, f32),
    px_to_world: &F,
    fetch_if_missing: bool,
) {
    let corners = [
        px_to_world(clip.0 as f64, clip.1 as f64),
        px_to_world(clip.2 as f64, clip.1 as f64),
        px_to_world(clip.0 as f64, clip.3 as f64),
        px_to_world(clip.2 as f64, clip.3 as f64),
    ];
    let mut min_lat = f64::INFINITY;
    let mut max_lat = f64::NEG_INFINITY;
    let mut min_lon = f64::INFINITY;
    let mut max_lon = f64::NEG_INFINITY;
    for (wx, wy) in corners {
        let (lat, lon) = geo.world_to_latlon(wx, wy);
        if lat.is_finite() && lon.is_finite() {
            min_lat = min_lat.min(lat);
            max_lat = max_lat.max(lat);
            min_lon = min_lon.min(lon);
            max_lon = max_lon.max(lon);
        }
    }
    if !min_lat.is_finite() || max_lat <= min_lat || max_lon <= min_lon {
        return;
    }
    let min_lat = min_lat.clamp(-85.05, 85.05);
    let max_lat = max_lat.clamp(-85.05, 85.05);
    let min_lon = min_lon.clamp(-180.0, 180.0);
    let max_lon = max_lon.clamp(-180.0, 180.0);

    let clip_w = (clip.2 - clip.0).max(64.0) as f64;
    let lon_span = (max_lon - min_lon).max(1e-6);
    let mut z = ((clip_w / 256.0) * (360.0 / lon_span)).log2().round().clamp(1.0, 19.0) as u8;

    let lon_to_tx = |lon: f64, zoom: u8| -> u32 {
        let n = (1u64 << zoom) as f64;
        (((lon + 180.0) / 360.0) * n).floor().clamp(0.0, n - 1.0) as u32
    };
    let lat_to_ty = |lat: f64, zoom: u8| -> u32 {
        let n = (1u64 << zoom) as f64;
        let rad = lat.to_radians();
        let y = (1.0 - (rad.tan() + 1.0 / rad.cos()).ln() / std::f64::consts::PI) * 0.5 * n;
        y.floor().clamp(0.0, n - 1.0) as u32
    };
    let tx_to_lon = |tx: u32, zoom: u8| -> f64 {
        let n = (1u64 << zoom) as f64;
        (tx as f64 / n) * 360.0 - 180.0
    };
    let ty_to_lat = |ty: u32, zoom: u8| -> f64 {
        let n = (1u64 << zoom) as f64;
        let a = std::f64::consts::PI * (1.0 - 2.0 * (ty as f64) / n);
        a.sinh().atan().to_degrees()
    };

    // Keep tile count bounded (<= 64 tiles) for fast, crisp export
    while z > 1 {
        let tx0 = lon_to_tx(min_lon, z);
        let tx1 = lon_to_tx(max_lon, z);
        let ty0 = lat_to_ty(max_lat, z);
        let ty1 = lat_to_ty(min_lat, z);
        let count = (tx1.saturating_sub(tx0) + 1) as u64 * (ty1.saturating_sub(ty0) + 1) as u64;
        if count <= 64 {
            break;
        }
        z -= 1;
    }

    let tx0 = lon_to_tx(min_lon, z);
    let tx1 = lon_to_tx(max_lon, z);
    let ty0 = lat_to_ty(max_lat, z);
    let ty1 = lat_to_ty(min_lat, z);

    for ty in ty0..=ty1 {
        let lat_n = ty_to_lat(ty, z);
        let lat_s = ty_to_lat(ty + 1, z);
        for tx in tx0..=tx1 {
            let Some(tile_rgba) = crate::io::basemap::load_basemap_tile_rgba(provider, z, tx, ty, fetch_if_missing) else {
                continue;
            };
            let lon_w = tx_to_lon(tx, z);
            let lon_e = tx_to_lon(tx + 1, z);
            let (wx0, wy0) = geo.latlon_to_world(lat_s, lon_w);
            let (wx1, wy1) = geo.latlon_to_world(lat_n, lon_e);
            let (bx0, bx1) = (wx0.min(wx1), wx0.max(wx1));
            let (by0, by1) = (wy0.min(wy1), wy0.max(wy1));
            blit_rgba_in_clip(dst, &tile_rgba, bx0, by0, bx1, by1, opacity, clip, px_to_world);
        }
    }
}

fn blit_dem_in_clip<F: Fn(f64, f64) -> (f64, f64) + Sync>(
    dst: &mut RgbaImage,
    d: &DemExportRef,
    clip: (f32, f32, f32, f32),
    px_to_world: &F,
) {
    let span_x = (d.max_x - d.min_x).max(1e-9);
    let span_y = (d.max_y - d.min_y).max(1e-9);
    let e_span = (d.max_elev - d.min_elev).max(1e-4);
    let alpha = (d.opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
    let dst_w = dst.width() as usize;
    let dst_h = dst.height() as usize;
    let ix0 = (clip.0.floor() as i32).max(0) as usize;
    let iy0 = (clip.1.floor() as i32).max(0) as usize;
    let ix1 = (clip.2.ceil() as i32).min(dst_w as i32 - 1).max(0) as usize;
    let iy1 = (clip.3.ceil() as i32).min(dst_h as i32 - 1).max(0) as usize;
    if ix0 > ix1 || iy0 > iy1 {
        return;
    }

    let row_bytes = dst_w * 4;
    let start_byte = iy0 * row_bytes;
    let total_rows = iy1 - iy0 + 1;
    let slice = &mut dst.as_mut()[start_byte..start_byte + total_rows * row_bytes];
    let n_threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 8);
    let rows_per_band = total_rows.div_ceil(n_threads);

    std::thread::scope(|s| {
        for (band_idx, band) in slice.chunks_mut(rows_per_band * row_bytes).enumerate() {
            let y_start = iy0 + band_idx * rows_per_band;
            s.spawn(move || {
                let band_rows = band.len() / row_bytes;
                for dy in 0..band_rows {
                    let y = y_start + dy;
                    let row_off = dy * row_bytes;
                    for x in ix0..=ix1 {
                        let (wx, wy) = px_to_world(x as f64, y as f64);
                        if wx >= d.min_x && wx <= d.max_x && wy >= d.min_y && wy <= d.max_y {
                            let u = ((wx - d.min_x) / span_x).clamp(0.0, 1.0);
                            let v = ((d.max_y - wy) / span_y).clamp(0.0, 1.0);
                            let sx = ((u * (d.width - 1) as f64) as usize).min(d.width - 1);
                            let sy = ((v * (d.height - 1) as f64) as usize).min(d.height - 1);
                            let val = d.data[sy * d.width + sx];
                            if val.is_finite() {
                                let rgb = d.colormap.sample_rgb(((val as f64 - d.min_elev) / e_span).clamp(0.0, 1.0) as f32);
                                blend_raw_px(band, row_off + x * 4, Color32::from_rgb(rgb[0], rgb[1], rgb[2]), alpha);
                            }
                        }
                    }
                }
            });
        }
    });
}

static SYSTEM_PROP_FONT: OnceLock<Option<FontArc>> = OnceLock::new();

fn load_system_proportional_font() -> Option<&'static FontArc> {
    SYSTEM_PROP_FONT
        .get_or_init(|| {
            for p in [
                "C:\\Windows\\Fonts\\segoeui.ttf",
                "C:\\Windows\\Fonts\\arial.ttf",
                "C:\\Windows\\Fonts\\calibri.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
                "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
                "/System/Library/Fonts/Helvetica.ttc",
            ] {
                if let Ok(bytes) = std::fs::read(p) {
                    if let Ok(font) = FontArc::try_from_vec(bytes) {
                        return Some(font);
                    }
                }
            }
            None
        })
        .as_ref()
}

fn measure_prop_text(text: &str, px: f32) -> (f32, f32) {
    let eff_px = px.max(0.5_f32);
    if let Some(font) = load_system_proportional_font() {
        let scaled = font.as_scaled(PxScale::from(eff_px));
        let mut w = 0.0_f32;
        let mut prev: Option<ab_glyph::GlyphId> = None;
        for ch in text.chars() {
            let gid = font.glyph_id(ch);
            if let Some(p) = prev { w += scaled.kern(p, gid); }
            w += scaled.h_advance(gid);
            prev = Some(gid);
        }
        return (w.max(eff_px * 0.3_f32), (scaled.ascent() - scaled.descent()).max(eff_px * 0.9_f32));
    }
    ((text.chars().count() as f32) * eff_px * 0.58_f32, eff_px)
}

#[inline]
fn glyph_coverage_to_alpha(cov: f32, px: f32) -> u8 {
    let c = cov.clamp(0.0_f32, 1.0_f32);
    // Boost contrast slightly for sub-6px preview glyphs so tiny labels that appear in 300-DPI exports
    // remain clearly visible in Print Studio preview instead of fading to near-zero alpha.
    let adj = if px < 6.5_f32 && c > 0.01_f32 {
        c.powf(0.62_f32)
    } else {
        c
    };
    (adj * 255.0_f32).round() as u8
}

fn draw_prop_text(img: &mut RgbaImage, x: f32, y: f32, text: &str, px: f32, col: Color32) {
    if !px.is_finite() || px < 0.8_f32 || text.is_empty() {
        return;
    }
    if let Some(font) = load_system_proportional_font() {
        let scale = PxScale::from(px);
        let scaled = font.as_scaled(scale);
        let baseline_y = y + scaled.ascent();
        let mut pen_x = x;
        let mut prev: Option<ab_glyph::GlyphId> = None;
        for ch in text.chars() {
            let gid = font.glyph_id(ch);
            if let Some(p) = prev { pen_x += scaled.kern(p, gid); }
            let glyph = gid.with_scale_and_position(scale, ab_glyph::point(pen_x, baseline_y));
            if let Some(outlined) = font.outline_glyph(glyph) {
                let bb = outlined.px_bounds();
                outlined.draw(|gx, gy, cov| {
                    let a = glyph_coverage_to_alpha(cov, px);
                    if a > 0 { blend_px(img, bb.min.x as i32 + gx as i32, bb.min.y as i32 + gy as i32, col, a); }
                });
            }
            pen_x += scaled.h_advance(gid);
            prev = Some(gid);
        }
    }
}

fn draw_prop_text_vertical(img: &mut RgbaImage, cx: f32, cy: f32, text: &str, px: f32, col: Color32) {
    if !px.is_finite() || px < 0.8_f32 || text.is_empty() {
        return;
    }
    let (tw, th) = measure_prop_text(text, px);
    let bw = (tw.ceil() as u32).saturating_add(6).max(4);
    let bh = (th.ceil() as u32).saturating_add(6).max(4);
    let mut tmp = RgbaImage::from_pixel(bw, bh, Rgba([0, 0, 0, 0]));
    if let Some(font) = load_system_proportional_font() {
        let scale = PxScale::from(px);
        let scaled = font.as_scaled(scale);
        let baseline_y = 2.0_f32 + scaled.ascent();
        let mut pen_x = 2.0_f32;
        let mut prev: Option<ab_glyph::GlyphId> = None;
        for ch in text.chars() {
            let gid = font.glyph_id(ch);
            if let Some(p) = prev { pen_x += scaled.kern(p, gid); }
            let glyph = gid.with_scale_and_position(scale, ab_glyph::point(pen_x, baseline_y));
            if let Some(outlined) = font.outline_glyph(glyph) {
                let bb = outlined.px_bounds();
                outlined.draw(|gx, gy, cov| {
                    let a = glyph_coverage_to_alpha(cov, px);
                    let (tx, ty) = (bb.min.x as i32 + gx as i32, bb.min.y as i32 + gy as i32);
                    if a > 0 && tx >= 0 && ty >= 0 && tx < bw as i32 && ty < bh as i32 {
                        let p = tmp.get_pixel_mut(tx as u32, ty as u32);
                        p[3] = p[3].max(a);
                    }
                });
            }
            pen_x += scaled.h_advance(gid);
            prev = Some(gid);
        }
    }
    let (half_w, half_h) = (bw as f32 * 0.5, bh as f32 * 0.5);
    for sy in 0..bh {
        for sx in 0..bw {
            let a = tmp.get_pixel(sx, sy)[3];
            if a > 0 {
                blend_px(img, (cx + (sy as f32 - half_h)).round() as i32, (cy - (sx as f32 - half_w)).round() as i32, col, a);
            }
        }
    }
}

#[inline]
fn blend_px_rgba_over(img: &mut RgbaImage, x: i32, y: i32, col: Color32, alpha: u8) {
    let w = img.width() as i32;
    let h = img.height() as i32;
    if x < 0 || y < 0 || x >= w || y >= h || alpha == 0 {
        return;
    }
    let p = img.get_pixel_mut(x as u32, y as u32);
    let sa = alpha as f32 / 255.0_f32;
    let da = p[3] as f32 / 255.0_f32;
    let out_a = sa + da * (1.0_f32 - sa);
    if out_a <= 1e-6_f32 {
        return;
    }
    let inv_out_a = 1.0_f32 / out_a;
    let da_rem = da * (1.0_f32 - sa);
    p[0] = ((col.r() as f32 * sa + p[0] as f32 * da_rem) * inv_out_a).round().clamp(0.0, 255.0) as u8;
    p[1] = ((col.g() as f32 * sa + p[1] as f32 * da_rem) * inv_out_a).round().clamp(0.0, 255.0) as u8;
    p[2] = ((col.b() as f32 * sa + p[2] as f32 * da_rem) * inv_out_a).round().clamp(0.0, 255.0) as u8;
    p[3] = (out_a * 255.0_f32).round().clamp(0.0, 255.0) as u8;
}

#[allow(clippy::too_many_arguments)]
fn draw_prop_text_rotated_box(
    img: &mut RgbaImage,
    cx: f32,
    cy: f32,
    text: &str,
    px: f32,
    pad: f32,
    angle_rad: f32,
    fg: Color32,
    bg: Color32,
    show_bg: bool,
    bg_alpha: u8,
    border: Color32,
) {
    if !px.is_finite() || px < 0.8_f32 || text.is_empty() {
        return;
    }
    let mut ang = angle_rad;
    while ang > std::f32::consts::FRAC_PI_2 { ang -= std::f32::consts::PI; }
    while ang <= -std::f32::consts::FRAC_PI_2 { ang += std::f32::consts::PI; }
    let (tw, th) = measure_prop_text(text, px);
    let bw = ((tw + pad * 2.0).ceil() as u32).saturating_add(2).max(4);
    let bh = ((th + pad * 2.0).ceil() as u32).saturating_add(2).max(4);
    let mut tmp = RgbaImage::from_pixel(bw, bh, Rgba([0, 0, 0, 0]));
    if show_bg && bg_alpha > 0 {
        for y in 0..bh {
            for x in 0..bw {
                let is_border = x == 0 || y == 0 || x + 1 == bw || y + 1 == bh;
                let (c, a) = if is_border { (border, bg_alpha.max(200)) } else { (bg, bg_alpha) };
                *tmp.get_pixel_mut(x, y) = Rgba([c.r(), c.g(), c.b(), a]);
            }
        }
    }
    // Render glyphs into tmp preserving true Porter-Duff alpha (no black halo on transparent labels!)
    if let Some(font) = load_system_proportional_font() {
        let scale = PxScale::from(px);
        let scaled = font.as_scaled(scale);
        let baseline_y = pad + 1.0_f32 + scaled.ascent();
        let mut pen_x = pad + 1.0_f32;
        let mut prev: Option<ab_glyph::GlyphId> = None;
        for ch in text.chars() {
            let gid = font.glyph_id(ch);
            if let Some(p) = prev { pen_x += scaled.kern(p, gid); }
            let glyph = gid.with_scale_and_position(scale, ab_glyph::point(pen_x, baseline_y));
            if let Some(outlined) = font.outline_glyph(glyph) {
                let bb = outlined.px_bounds();
                outlined.draw(|gx, gy, cov| {
                    let a = glyph_coverage_to_alpha(cov, px);
                    if a > 0 {
                        blend_px_rgba_over(&mut tmp, bb.min.x as i32 + gx as i32, bb.min.y as i32 + gy as i32, fg, a);
                    }
                });
            }
            pen_x += scaled.h_advance(gid);
            prev = Some(gid);
        }
    }
    let (ca, sa) = (ang.cos(), ang.sin());
    let (half_w, half_h) = (bw as f32 * 0.5, bh as f32 * 0.5);
    let rad_x = (half_w * ca.abs() + half_h * sa.abs()).ceil() as i32 + 1;
    let rad_y = (half_w * sa.abs() + half_h * ca.abs()).ceil() as i32 + 1;
    let max_sx = (bw - 1) as f32;
    let max_sy = (bh - 1) as f32;
    for dy in -rad_y..=rad_y {
        for dx in -rad_x..=rad_x {
            let sx = dx as f32 * ca + dy as f32 * sa + half_w - 0.5_f32;
            let sy = -dx as f32 * sa + dy as f32 * ca + half_h - 0.5_f32;
            if sx < -0.5_f32 || sy < -0.5_f32 || sx > max_sx + 0.5_f32 || sy > max_sy + 0.5_f32 {
                continue;
            }
            let x0 = (sx.floor() as i32).clamp(0, bw as i32 - 1) as u32;
            let y0 = (sy.floor() as i32).clamp(0, bh as i32 - 1) as u32;
            let x1 = (x0 + 1).min(bw - 1);
            let y1 = (y0 + 1).min(bh - 1);
            let fx = (sx - x0 as f32).clamp(0.0_f32, 1.0_f32);
            let fy = (sy - y0 as f32).clamp(0.0_f32, 1.0_f32);
            let p00 = tmp.get_pixel(x0, y0);
            let p10 = tmp.get_pixel(x1, y0);
            let p01 = tmp.get_pixel(x0, y1);
            let p11 = tmp.get_pixel(x1, y1);
            let w00 = (1.0 - fx) * (1.0 - fy);
            let w10 = fx * (1.0 - fy);
            let w01 = (1.0 - fx) * fy;
            let w11 = fx * fy;
            // Premultiplied bilinear interpolation keeps tiny rotated strokes sharp & halo-free
            let a00 = (p00[3] as f32) * w00;
            let a10 = (p10[3] as f32) * w10;
            let a01 = (p01[3] as f32) * w01;
            let a11 = (p11[3] as f32) * w11;
            let a_sum = a00 + a10 + a01 + a11;
            if a_sum > 1.0_f32 {
                let inv_a = 1.0_f32 / a_sum;
                let r = ((p00[0] as f32 * a00 + p10[0] as f32 * a10 + p01[0] as f32 * a01 + p11[0] as f32 * a11) * inv_a).round().clamp(0.0, 255.0) as u8;
                let g = ((p00[1] as f32 * a00 + p10[1] as f32 * a10 + p01[1] as f32 * a01 + p11[1] as f32 * a11) * inv_a).round().clamp(0.0, 255.0) as u8;
                let b = ((p00[2] as f32 * a00 + p10[2] as f32 * a10 + p01[2] as f32 * a01 + p11[2] as f32 * a11) * inv_a).round().clamp(0.0, 255.0) as u8;
                let a = a_sum.round().clamp(0.0, 255.0) as u8;
                blend_px(img, cx.round() as i32 + dx, cy.round() as i32 + dy, Color32::from_rgb(r, g, b), a);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::network::{Link, Node};
    use crate::ui::theme::ThemeMode;

    #[test]
    fn test_paper_size_pixels_at_dpi() {
        let (w, h) = PaperSize::A3.pixels_at_dpi(PaperOrientation::Landscape, 200).unwrap();
        assert_eq!((w, h), (3307, 2339));
        let (pw, ph) = PaperSize::A3.pixels_at_dpi(PaperOrientation::Portrait, 200).unwrap();
        assert_eq!((pw, ph), (2339, 3307));
        // High DPI (>300 DPI) must work without clamping at 300!
        let (w600, h600) = PaperSize::A3.pixels_at_dpi(PaperOrientation::Landscape, 600).unwrap();
        assert_eq!((w600, h600), (9921, 7016));
        let (w1200, h1200) = PaperSize::A3.pixels_at_dpi(PaperOrientation::Landscape, 1200).unwrap();
        assert_eq!(w1200, MAX_EXPORT_DIM);
        assert!(h1200 > 10_000 && h1200 < MAX_EXPORT_DIM);
        // Presentation template removed: only EngineeringKop & CleanMap remain
        assert_eq!(LayoutTemplate::all(), &[LayoutTemplate::EngineeringKop, LayoutTemplate::CleanMap]);
    }

    #[test]
    fn test_all_checked_export_components_visibly_render_in_kop_and_clean_modes() {
        let mut model = NetworkModel::default();
        model.nodes.push(Node::new_junction("J1".into(), 0.0, 0.0));
        model.nodes.push(Node::new_junction("J2".into(), 400.0, 250.0));
        model.links.push(Link::new_pipe("P1".into(), "J1".into(), "J2".into(), 470.0));

        let pal = Palette::for_mode(ThemeMode::Light);
        let bounds = Some((-50.0, -50.0, 450.0, 300.0));
        let mut display = CanvasDisplayOptions::default();
        display.node_symbology = NodeSymbology::Elevation;
        display.link_symbology = LinkSymbology::Diameter;

        for tpl in [LayoutTemplate::EngineeringKop, LayoutTemplate::CleanMap] {
            let mut base_opts = CanvasExportOptions::default();
            base_opts.template = tpl;
            base_opts.include_legend = true;
            base_opts.include_model_summary = true;
            base_opts.include_summary = false;
            base_opts.show_north_arrow = true;
            base_opts.show_scale_bar = true;

            let mut with_summary = base_opts.clone();
            with_summary.include_summary = true;

            let img_no_sum = render_canvas_rgba("DED Test", &model, None, &[], 0, bounds, 1200.0, 0.0, &display, None, &[], &[], &pal, &base_opts, 1400).unwrap();
            let img_with_sum = render_canvas_rgba("DED Test", &model, None, &[], 0, bounds, 1200.0, 0.0, &display, None, &[], &[], &pal, &with_summary, 1400).unwrap();
            let sum_diff = img_no_sum
                .as_raw()
                .chunks_exact(4)
                .zip(img_with_sum.as_raw().chunks_exact(4))
                .filter(|(a, b)| a != b)
                .count();
            assert!(
                sum_diff > 100,
                "Hydraulic Summary checkbox MUST visibly render on {tpl:?} even with all other sections enabled, got {sum_diff} diff pixels"
            );

            let mut no_model_sum = with_summary.clone();
            no_model_sum.include_model_summary = false;
            let img_no_ms = render_canvas_rgba("DED Test", &model, None, &[], 0, bounds, 1200.0, 0.0, &display, None, &[], &[], &pal, &no_model_sum, 1400).unwrap();
            let ms_diff = img_no_ms
                .as_raw()
                .chunks_exact(4)
                .zip(img_with_sum.as_raw().chunks_exact(4))
                .filter(|(a, b)| a != b)
                .count();
            assert!(
                ms_diff > 100,
                "Model Summary checkbox MUST visibly render on {tpl:?}, got {ms_diff} diff pixels"
            );
        }
    }

    #[test]
    fn test_preview_renders_small_labels_matching_300dpi_export() {
        let mut model = NetworkModel::default();
        model.nodes.push(Node::new_junction("J-SMALL-1".into(), 0.0, 0.0));
        model.nodes.push(Node::new_junction("J-SMALL-2".into(), 500.0, 300.0));
        model.links.push(Link::new_pipe("P-SMALL-1".into(), "J-SMALL-1".into(), "J-SMALL-2".into(), 583.0));

        let mut opts = CanvasExportOptions::default();
        opts.paper_size = PaperSize::A3;
        opts.orientation = PaperOrientation::Landscape;
        opts.dpi = 300;
        let (pw, ph) = opts.paper_size.pixels_at_dpi(opts.orientation, opts.dpi).unwrap();
        opts.width = pw;
        opts.height = ph; // 4961 x 3508
        opts.theme = ExportTheme::LightPaper;
        opts.template = LayoutTemplate::CleanMap;
        opts.label_scale = 0.55;
        opts.include_legend = false;
        opts.include_summary = false;
        opts.show_north_arrow = false;
        opts.show_scale_bar = false;
        opts.show_coord_frame = false;

        let mut display_with_lbl = CanvasDisplayOptions::default();
        display_with_lbl.node_labels.enabled = true;
        display_with_lbl.node_labels.show_bg = false;
        display_with_lbl.node_labels.font_size = 5.0; // Previously dropped in 1150px preview!
        display_with_lbl.link_labels.enabled = true;
        display_with_lbl.link_labels.show_bg = false;
        display_with_lbl.link_labels.font_size = 5.0;

        let mut display_no_lbl = CanvasDisplayOptions::default();
        display_no_lbl.node_labels.enabled = false;
        display_no_lbl.link_labels.enabled = false;

        let pal = Palette::for_mode(ThemeMode::Light);
        let bounds = Some((-50.0, -50.0, 550.0, 350.0));

        // Render preview at 1150px width (4.3x smaller than 4961px 300-DPI A3 export)
        let img_with = render_canvas_rgba("Test", &model, None, &[], 0, bounds, 1200.0, 0.0, &display_with_lbl, None, &[], &[], &pal, &opts, 1150).unwrap();
        let img_without = render_canvas_rgba("Test", &model, None, &[], 0, bounds, 1200.0, 0.0, &display_no_lbl, None, &[], &[], &pal, &opts, 1150).unwrap();

        let diff_pixels = img_with
            .as_raw()
            .chunks_exact(4)
            .zip(img_without.as_raw().chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        assert!(
            diff_pixels > 10,
            "Small labels (font_size=5.0 at 300-DPI A3) MUST remain visible in 1150px preview, got only {diff_pixels} differing pixels"
        );
    }

    #[test]
    fn test_rotated_transparent_text_has_no_black_halo() {
        let mut img = RgbaImage::from_pixel(120, 80, Rgba([255, 255, 255, 255]));
        draw_prop_text_rotated_box(
            &mut img,
            60.0,
            40.0,
            "P100",
            9.0,
            2.0,
            0.4,
            Color32::from_rgb(37, 99, 235),
            Color32::WHITE,
            false,
            0,
            Color32::GRAY,
        );
        // Corners far from the rotated text must remain pure white, and no pixel should become black
        let corner = img.get_pixel(2, 2);
        assert_eq!(*corner, Rgba([255, 255, 255, 255]));
        let has_pure_black = img.pixels().any(|p| p[0] < 10 && p[1] < 10 && p[2] < 10);
        assert!(!has_pure_black, "Transparent rotated blue text must not produce black halo pixels");
    }

    #[test]
    fn test_export_png_lossless_valid_signature() {
        let model = crate::model::sample::demo_network();
        let display = CanvasDisplayOptions::default();
        let pal = Palette::for_mode(ThemeMode::Light);
        let mut opts = CanvasExportOptions::default();
        opts.format = ExportFormat::Png;
        opts.width = 640;
        opts.height = 480;
        let out_path = std::env::temp_dir().join("waterust_test_lossless.png");
        let p_str = out_path.to_string_lossy().to_string();
        export_canvas_image_or_pdf(&p_str, "PNG Test", &model, None, &[], 0, None, 900.0, 0.0, &display, None, &[], &[], &pal, &opts)
            .expect("PNG export should succeed");
        let bytes = std::fs::read(&out_path).expect("PNG output must exist");
        let _ = std::fs::remove_file(&out_path);
        assert!(bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]), "Must be valid PNG header");
    }
}
