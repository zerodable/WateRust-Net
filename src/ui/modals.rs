use egui::{pos2, vec2, Align2, Color32, FontId, Frame, Key, Margin, RichText, Rounding, ScrollArea, Sense, Stroke, Window};

use crate::io::gis::{
    auto_guess_mapping, execute_gis_import, inspect_gis_file, GisMapping, GisPreview, LayerRole,
};
use crate::io::export::{
    CanvasExportOptions, ExportFormat, ExportTheme, LayoutTemplate, PaperOrientation, PaperSize,
    ProfileExportOptions, MAX_EXPORT_DIM, MAX_EXPORT_DPI, MIN_EXPORT_DPI,
};
use crate::ui::chart::{ProfileDisplayOptions, ProfileScaleMode};
use crate::io::inp::{export_pat_file, import_pat_file};
use crate::model::network::{
    AlarmRuleSummary, AllocationRule, CoordinateMode, CurveKind, CustomAttrType,
    CustomAttributeDef, DataCurve, DemandModel, FlowUnits, NetworkModel, QualityType,
    SimulationError, SimulationResults,
    TimePattern,
};
use crate::ui::canvas::Selection;
use crate::ui::theme::{ease_out_cubic, Palette};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpDataTab {
    Patterns,
    Curves,
    Controls,
    Options,
    CustomAttrs,
    AllocationRules,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PendingDiscardAction {
    CloseApp,
    OpenProject,
    NewBlank,
    LoadDemo,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnsavedChoice {
    Save,
    DontSave,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RasterImportKind {
    Dem,
    Backdrop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RasterScalePreset {
    Res1080p,
    Res2K,
    Res4K,
    Custom,
    Original,
}

#[derive(Clone, Debug)]
pub struct PendingRasterImport {
    pub kind: RasterImportKind,
    pub paths: Vec<String>,
    pub orig_dims: Option<(u32, u32)>,
    pub preset: RasterScalePreset,
    pub custom_max_px: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FetchConfirmKind {
    ElevationFromDem,
    DistanceFromMap,
}

#[derive(Clone, Debug)]
pub enum SimPopupKind {
    Success,
    Error(SimulationError),
}

pub struct ModalState {
    pub show_welcome: bool,
    pub show_search: bool,
    pub search_query: String,
    pub search_cursor: usize,
    pub search_just_opened: bool,

    pub show_report: bool,
    pub report_filter: String,
    pub report_show_glossary: bool,

    pub show_sim_popup: bool,
    pub sim_popup_enabled: bool,
    pub sim_popup_kind: Option<SimPopupKind>,

    pub show_op_data: bool,
    pub op_tab: Option<OpDataTab>,
    pub selected_pattern: usize,
    pub selected_curve: usize,
    pub new_pattern_id: String,
    pub new_curve_id: String,
    pub new_attr_name: String,
    pub new_attr_type: CustomAttrType,
    pub new_attr_default: String,

    pub show_gis_wizard: bool,
    pub gis_preview: Option<GisPreview>,
    pub gis_mapping: GisMapping,
    pub gis_replace_existing: bool,
    pub gis_error: Option<String>,
    pub pending_orphan_delete: Option<(usize, String)>,
    pub pending_pipe_split: Option<crate::ui::canvas::PendingPipeSplitNode>,
    pub pending_fetch_confirm: Option<FetchConfirmKind>,
    pub pending_unsaved_action: Option<PendingDiscardAction>,
    pub pending_raster_import: Option<PendingRasterImport>,
    pub show_export_canvas: bool,
    pub export_canvas_opts: CanvasExportOptions,
    pub show_export_profile: bool,
    pub export_profile_opts: ProfileExportOptions,
    pub canvas_preview_tex: Option<egui::TextureHandle>,
    pub profile_preview_tex: Option<egui::TextureHandle>,
    pub export_studio_tab: u8,
    pub export_move_map_mode: bool,
    pub export_sheet_zoom: f32,
    pub export_sheet_pan: egui::Vec2,
    pub export_last_render_ms: u128,
    pub export_canvas_rendered_w: u32,
    pub export_canvas_desired_w: u32,
    pub export_profile_rendered_w: u32,
    pub export_profile_desired_w: u32,
    pub canvas_preview_dirty_at: Option<std::time::Instant>,
    pub profile_preview_dirty_at: Option<std::time::Instant>,
    pub canvas_preview_busy: bool,
    pub profile_preview_busy: bool,
    pub export_busy_label: Option<String>,
    pub last_exported_path: Option<String>,
    // K Calculator (Minor Headloss Coefficient)
    pub show_k_calc: bool,
    pub k_calc_counts: [u32; 16],
    pub k_calc_custom_k: f64,
    pub k_calc_custom_qty: u32,
    pub k_calc_pick_on_map: bool,
    pub k_calc_show_list: bool,
    pub k_calc_list_filter: String,
    pub k_calc_selected_links: std::collections::HashSet<usize>,
    // Fullscreen Asset Chart Popup (1:1 Export Preview + Custom Grid X/Y)
    pub fullscreen_chart: Option<crate::ui::inspector::FullscreenChartTarget>,
    pub fullscreen_chart_grid_x: usize,
    pub fullscreen_chart_grid_y: usize,
    pub fullscreen_chart_tex: Option<egui::TextureHandle>,
    pub fullscreen_chart_cache_key: u64,
}

impl Default for ModalState {
    fn default() -> Self {
        Self {
            show_welcome: false,
            show_search: false,
            search_query: String::new(),
            search_cursor: 0,
            search_just_opened: false,
            show_report: false,
            report_filter: String::new(),
            report_show_glossary: false,
            show_sim_popup: false,
            sim_popup_enabled: true,
            sim_popup_kind: None,
            show_op_data: false,
            op_tab: None,
            selected_pattern: 0,
            selected_curve: 0,
            new_pattern_id: String::new(),
            new_curve_id: String::new(),
            new_attr_name: String::new(),
            new_attr_type: CustomAttrType::Text,
            new_attr_default: String::new(),
            show_gis_wizard: false,
            gis_preview: None,
            gis_mapping: GisMapping::default(),
            gis_replace_existing: false,
            gis_error: None,
            pending_orphan_delete: None,
            pending_pipe_split: None,
            pending_fetch_confirm: None,
            pending_unsaved_action: None,
            pending_raster_import: None,
            show_export_canvas: false,
            export_canvas_opts: CanvasExportOptions::default(),
            show_export_profile: false,
            export_profile_opts: ProfileExportOptions::default(),
            canvas_preview_tex: None,
            profile_preview_tex: None,
            export_studio_tab: 0,
            export_move_map_mode: false,
            export_sheet_zoom: 1.0_f32,
            export_sheet_pan: egui::Vec2::ZERO,
            export_last_render_ms: 0,
            export_canvas_rendered_w: 0,
            export_canvas_desired_w: 1800,
            export_profile_rendered_w: 0,
            export_profile_desired_w: 1800,
            canvas_preview_dirty_at: None,
            profile_preview_dirty_at: None,
            canvas_preview_busy: false,
            profile_preview_busy: false,
            export_busy_label: None,
            last_exported_path: None,
            show_k_calc: false,
            k_calc_counts: [0; 16],
            k_calc_custom_k: 0.0_f64,
            k_calc_custom_qty: 0,
            k_calc_pick_on_map: false,
            k_calc_show_list: false,
            k_calc_list_filter: String::new(),
            k_calc_selected_links: std::collections::HashSet::new(),
            fullscreen_chart: None,
            fullscreen_chart_grid_x: 12,
            fullscreen_chart_grid_y: 8,
            fullscreen_chart_tex: None,
            fullscreen_chart_cache_key: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PipeSplitChoice {
    Split,
    PlaceWithoutSplit,
    Cancel,
}

#[derive(Default)]
pub struct ModalAction {
    pub model_mutated: bool,
    pub open_model_dialog: bool,
    pub import_network_dialog: bool,
    pub load_demo: bool,
    pub new_blank: bool,
    pub open_gis_wizard: bool,
    pub gis_import_completed: bool,
    pub run_allocation: bool,
    pub apply_quick_symbology: bool,
    pub open_network_review: bool,
    pub pipe_split_choice: Option<(crate::ui::canvas::PendingPipeSplitNode, PipeSplitChoice)>,
    pub open_review_alarm: Option<usize>,
    pub open_report: bool,
    pub confirm_orphan_delete: Option<usize>,
    pub confirm_fetch: Option<FetchConfirmKind>,
    pub unsaved_choice: Option<(PendingDiscardAction, UnsavedChoice)>,
    pub confirm_raster_import: Option<(RasterImportKind, Vec<String>, Option<usize>)>,
    pub execute_export_canvas: bool,
    pub execute_export_profile: bool,
    pub refresh_canvas_preview: bool,
    pub refresh_profile_preview: bool,
    pub select_and_focus: Option<(Selection, f64, f64)>,
    pub status_msg: Option<String>,
}

// ---------------------------------------------------------------------------
// 1. Simulation Result & Error Diagnostic Pop-up Dialog
// ---------------------------------------------------------------------------
pub fn draw_sim_notification_modal(
    ctx: &egui::Context,
    palette: &Palette,
    model: &NetworkModel,
    results: Option<&SimulationResults>,
    alarm_summaries: &[AlarmRuleSummary],
    state: &mut ModalState,
    action: &mut ModalAction,
) {
    if !state.show_sim_popup {
        return;
    }
    let Some(kind) = state.sim_popup_kind.clone() else {
        state.show_sim_popup = false;
        return;
    };

    let mut close_now = false;
    match kind {
        SimPopupKind::Success => {
            let Some(res) = results else {
                state.show_sim_popup = false;
                return;
            };
            let has_warns = !res.warnings.is_empty();
            let title = if has_warns {
                "Simulation Completed with Warnings"
            } else {
                "Simulation Successful"
            };
            let banner_bg = if has_warns { palette.warning_soft } else { palette.success_soft };
            let banner_fg = if has_warns { palette.warning } else { palette.success };
            let u = res.units;
            let sum = res.to_summary(model);

            Window::new(title)
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, vec2(0.0_f32, 0.0_f32))
                .fixed_size(vec2(485.0_f32, 0.0_f32))
                .show(ctx, |ui| {
                    Frame::none()
                        .fill(banner_bg)
                        .stroke(Stroke::new(1.2_f32, banner_fg))
                        .rounding(Rounding::same(9.0_f32))
                        .inner_margin(Margin::same(12.0_f32))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let icon_txt = if has_warns { "[!] " } else { "[OK] " };
                            ui.label(
                                RichText::new(format!("{icon_txt}{title}"))
                                    .size(16.0_f32)
                                    .strong()
                                    .color(banner_fg),
                            );
                            ui.label(
                                RichText::new(format!(
                                    "Mesin OWA-EPANET 2.3 selesai dalam {} ms · {} timestep · Satuan {}",
                                    res.elapsed_ms,
                                    res.steps.len(),
                                    u.inp_code()
                                ))
                                .size(11.5_f32)
                                .color(palette.text_secondary),
                            );
                        });

                    ui.add_space(10.0_f32);

                    ui.columns(2, |cols| {
                        mini_kpi(
                            &mut cols[0],
                            palette,
                            "Min / Max Pressure",
                            format!("{:.2} .. {:.2} {}", res.min_pressure, res.max_pressure, u.pressure_unit()),
                            if res.min_pressure < 0.0 { palette.danger } else { palette.accent },
                        );
                        mini_kpi(
                            &mut cols[1],
                            palette,
                            "Max Velocity",
                            format!("{:.2} {}", res.max_velocity, u.velocity_unit()),
                            palette.success,
                        );
                    });
                    ui.add_space(6.0_f32);
                    let neg_rule_id = alarm_summaries.iter().find(|a| a.is_negative_pressure).map(|a| a.rule_id).unwrap_or(1);
                    let neg_count = alarm_summaries.iter().find(|a| a.is_negative_pressure).map(|a| a.count).unwrap_or(sum.neg_pressure_nodes);

                    ui.columns(2, |cols| {
                        mini_kpi(&mut cols[0], palette, "Total Network Demand", format!("{:.2} {}", sum.total_demand, u.flow_unit()), palette.text_primary);
                        let neg_col = if neg_count > 0 { palette.danger } else { palette.success };
                        let neg_bg = if neg_count > 0 { palette.danger_soft } else { palette.surface_bg };
                        let neg_lbl = if neg_count > 0 { "Negative Pressure (klik Review)" } else { "Negative Pressure Nodes" };
                        if clickable_mini_kpi(
                            &mut cols[1],
                            palette,
                            neg_lbl,
                            if neg_count > 0 { format!("{neg_count} node  >") } else { "0 (OK)".into() },
                            neg_col,
                            neg_bg,
                        ) {
                            action.open_review_alarm = Some(neg_rule_id);
                            close_now = true;
                        }
                    });

                    let custom_alarms: Vec<&AlarmRuleSummary> = alarm_summaries.iter().filter(|a| !a.is_negative_pressure).collect();
                    if !custom_alarms.is_empty() {
                        ui.add_space(8.0_f32);
                        Frame::none()
                            .fill(palette.surface_bg)
                            .stroke(Stroke::new(1.0_f32, palette.border))
                            .rounding(Rounding::same(8.0_f32))
                            .inner_margin(Margin::same(8.0_f32))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(RichText::new("Active Hydraulic Alarms (klik untuk lihat di Review):").size(11.0_f32).strong().color(palette.text_primary));
                                ui.add_space(3.0_f32);
                                for al in custom_alarms {
                                    let col = if al.count > 0 { palette.warning } else { palette.success };
                                    let bg = if al.count > 0 { palette.warning_soft } else { palette.success_soft };
                                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0_f32), Sense::click());
                                    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                    let fill = if resp.hovered() { Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 40) } else { bg };
                                    ui.painter().rect_filled(r, Rounding::same(5.0_f32), fill);
                                    ui.painter().rect_stroke(r, Rounding::same(5.0_f32), Stroke::new(1.0_f32, col));
                                    ui.painter().text(pos2(r.left() + 8.0_f32, r.center().y), Align2::LEFT_CENTER, format!("{}  {}", al.rule_name, al.range_desc), FontId::proportional(11.0_f32), palette.text_primary);
                                    ui.painter().text(pos2(r.right() - 8.0_f32, r.center().y), Align2::RIGHT_CENTER, if al.count > 0 { format!("{}  >", al.count) } else { "0 (OK)".into() }, FontId::monospace(11.0_f32), col);
                                    if resp.clicked() {
                                        action.open_review_alarm = Some(al.rule_id);
                                        close_now = true;
                                    }
                                    ui.add_space(2.0_f32);
                                }
                            });
                    }

                    if has_warns {
                        ui.add_space(8.0_f32);
                        Frame::none()
                            .fill(palette.surface_bg)
                            .stroke(Stroke::new(1.0_f32, palette.warning))
                            .rounding(Rounding::same(8.0_f32))
                            .inner_margin(Margin::same(8.0_f32))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(
                                    RichText::new(format!("Warnings ({}):", res.warnings.len()))
                                        .size(11.5_f32)
                                        .strong()
                                        .color(palette.warning),
                                );
                                ScrollArea::vertical().max_height(110.0_f32).show(ui, |ui| {
                                    for w in &res.warnings {
                                        ui.label(RichText::new(format!("• {w}")).size(10.5_f32).monospace().color(palette.text_primary));
                                    }
                                });
                            });
                    }

                    ui.add_space(10.0_f32);
                    ui.checkbox(&mut state.sim_popup_enabled, "Selalu tampilkan dialog ringkasan setelah simulasi");
                    ui.add_space(6.0_f32);

                    ui.horizontal(|ui| {
                        let cta = egui::Button::new(
                            RichText::new("Warnai Peta & Tampilkan Nilai")
                                .strong()
                                .color(Color32::WHITE),
                        )
                        .fill(palette.accent)
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(7.0_f32));
                        if ui.add(cta).clicked() {
                            action.apply_quick_symbology = true;
                            close_now = true;
                        }
                        if ui.button("View Report").clicked() {
                            action.open_report = true;
                            close_now = true;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("OK").clicked() {
                                close_now = true;
                            }
                        });
                    });
                });
        }
        SimPopupKind::Error(err) => {
            Window::new(crate::ui::i18n::tr("Diagnostik Error Simulasi", "Simulation Error Diagnostic"))
                .collapsible(false)
                .resizable(true)
                .anchor(Align2::CENTER_CENTER, vec2(0.0_f32, 0.0_f32))
                .default_size(vec2(540.0_f32, 340.0_f32))
                .show(ctx, |ui| {
                    Frame::none()
                        .fill(palette.danger_soft)
                        .stroke(Stroke::new(1.3_f32, palette.danger))
                        .rounding(Rounding::same(9.0_f32))
                        .inner_margin(Margin::same(12.0_f32))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new("[ERROR] Simulasi Gagal — Detail Error EPANET 2.3")
                                    .size(15.5_f32)
                                    .strong()
                                    .color(palette.danger),
                            );
                            ui.label(
                                RichText::new(&err.summary)
                                    .size(12.0_f32)
                                    .strong()
                                    .color(palette.text_primary),
                            );
                        });

                    ui.add_space(8.0_f32);
                    ui.label(
                        RichText::new("Penyebab terdeteksi langsung dari engine & log EPANET:")
                            .size(11.5_f32)
                            .color(palette.text_secondary),
                    );
                    ui.add_space(4.0_f32);

                    Frame::none()
                        .fill(palette.surface_bg)
                        .stroke(Stroke::new(1.0_f32, palette.border))
                        .rounding(Rounding::same(8.0_f32))
                        .inner_margin(Margin::same(10.0_f32))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ScrollArea::vertical().max_height(175.0_f32).show(ui, |ui| {
                                for line in &err.details {
                                    ui.label(
                                        RichText::new(format!("• {line}"))
                                            .monospace()
                                            .size(11.0_f32)
                                            .color(palette.danger),
                                    );
                                    ui.add_space(2.0_f32);
                                }
                            });
                        });

                    ui.add_space(10.0_f32);
                    ui.horizontal(|ui| {
                        let rev_btn = egui::Button::new(
                            RichText::new("Buka Network Review (Auto-Fix)")
                                .strong()
                                .color(Color32::WHITE),
                        )
                        .fill(palette.accent)
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(7.0_f32));
                        if ui.add(rev_btn).clicked() {
                            action.open_network_review = true;
                            close_now = true;
                        }
                        if ui.button("Copy Error").clicked() {
                            let full = format!("{}\n\n{}", err.summary, err.details.join("\n"));
                            ui.output_mut(|o| o.copied_text = full);
                            action.status_msg = Some("Detail error disalin ke clipboard.".into());
                        }
                        if !err.raw_report.is_empty() && ui.button("Lihat .rpt").clicked() {
                            action.open_report = true;
                            close_now = true;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Tutup").clicked() {
                                close_now = true;
                            }
                        });
                    });
                });
        }
    }

    if close_now {
        state.show_sim_popup = false;
    }
}

fn mini_kpi(ui: &mut egui::Ui, palette: &Palette, label: &str, value: String, color: Color32) {
    Frame::none()
        .fill(palette.surface_bg)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .rounding(Rounding::same(8.0_f32))
        .inner_margin(Margin::symmetric(10.0_f32, 7.0_f32))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(label).size(10.5_f32).color(palette.text_secondary));
            ui.label(RichText::new(value).size(14.0_f32).strong().monospace().color(color));
        });
}


fn clickable_mini_kpi(
    ui: &mut egui::Ui,
    palette: &Palette,
    label: &str,
    value: String,
    color: Color32,
    base_bg: Color32,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0_f32), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let fill = if resp.is_pointer_button_down_on() {
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 52)
    } else if resp.hovered() {
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 34)
    } else {
        base_bg
    };
    let border = if resp.hovered() { Stroke::new(1.6_f32, color) } else { Stroke::new(1.0_f32, color) };
    ui.painter().rect_filled(rect, Rounding::same(8.0_f32), fill);
    ui.painter().rect_stroke(rect, Rounding::same(8.0_f32), border);
    ui.painter().text(pos2(rect.left() + 10.0_f32, rect.top() + 14.0_f32), Align2::LEFT_CENTER, label, FontId::proportional(10.2_f32), palette.text_secondary);
    ui.painter().text(pos2(rect.left() + 10.0_f32, rect.top() + 33.0_f32), Align2::LEFT_CENTER, value, FontId::monospace(14.0_f32), color);
    resp.clicked()
}

// ---------------------------------------------------------------------------
// 2. Welcome Modal
// ---------------------------------------------------------------------------
pub fn draw_welcome_modal(
    ctx: &egui::Context,
    palette: &Palette,
    model: &mut NetworkModel,
    state: &mut ModalState,
    action: &mut ModalAction,
) {
    if !state.show_welcome {
        return;
    }

    let mut close_now = false;
    Window::new(crate::ui::i18n::tr("Selamat Datang di WateRust Net", "Welcome to WateRust Net"))
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, vec2(0.0_f32, 0.0_f32))
        .fixed_size(vec2(540.0_f32, 315.0_f32))
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                crate::ui::icons::draw_app_logo(ui, 28.0_f32);
                ui.label(
                    RichText::new("WateRust Net v1.0.2 — Hydraulic Network Studio")
                        .size(18.0_f32)
                        .strong()
                        .color(palette.text_primary),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mut lang = crate::ui::i18n::current_lang();
                    if ui.selectable_value(&mut lang, crate::ui::i18n::Lang::En, "EN").changed() {
                        crate::ui::i18n::set_lang(lang);
                    }
                    if ui.selectable_value(&mut lang, crate::ui::i18n::Lang::Id, "ID").changed() {
                        crate::ui::i18n::set_lang(lang);
                    }
                });
            });
            ui.label(
                RichText::new("OWA-EPANET 2.3 Native · Online Basemap · Multi-Layer GeoTIFF/GeoPDF · Auto-Pipe CAD/GIS Import")
                    .size(11.5_f32)
                    .color(palette.text_secondary),
            );
            ui.add_space(10.0_f32);

            ui.columns(2, |cols| {
                if card_action_button(
                    &mut cols[0],
                    palette,
                    crate::ui::i18n::tr("Buka Proyek (.epj)", "Open Project (.epj)"),
                    crate::ui::i18n::tr(
                        "Buka file proyek WateRust Net (.epj) lengkap dengan kamera & cache DEM",
                        "Open a WateRust Net (.epj) project with camera, symbology & DEM cache",
                    ),
                    true,
                ) {
                    action.open_model_dialog = true;
                    close_now = true;
                }
                if card_action_button(
                    &mut cols[1],
                    palette,
                    crate::ui::i18n::tr("Impor Jaringan (.inp / .net)", "Import Network (.inp / .net)"),
                    crate::ui::i18n::tr(
                        "Impor atau gabungkan beberapa file EPANET .inp / .net sekaligus",
                        "Import or merge multiple EPANET .inp / .net files at once",
                    ),
                    false,
                ) {
                    action.import_network_dialog = true;
                    close_now = true;
                }
            });

            ui.add_space(8.0_f32);
            ui.columns(2, |cols| {
                if card_action_button(
                    &mut cols[0],
                    palette,
                    crate::ui::i18n::tr("Buka Jaringan Demo (24j)", "Open Demo Network (24h)"),
                    crate::ui::i18n::tr(
                        "Jaringan SI lengkap (Pompa, PRV, Tank, Customer Points)",
                        "Complete SI sample network (Pump, PRV, Tank, Customer Points)",
                    ),
                    false,
                ) {
                    action.load_demo = true;
                    close_now = true;
                }
                if card_action_button(
                    &mut cols[1],
                    palette,
                    crate::ui::i18n::tr("Model Kosong Baru", "New Blank Model"),
                    crate::ui::i18n::tr(
                        "Mulai dari kanvas kosong dengan alat gambar 2–8",
                        "Start from a blank canvas using drawing tools 2–8",
                    ),
                    false,
                ) {
                    action.new_blank = true;
                    close_now = true;
                }
            });

            ui.add_space(12.0_f32);
            ui.separator();
            ui.add_space(6.0_f32);

            ui.horizontal(|ui| {
                ui.label(RichText::new(crate::ui::i18n::tr("Mode Koordinat:", "Coordinate Mode:")).size(11.5_f32).strong());
                ui.radio_value(&mut model.coord_mode, CoordinateMode::LocalXY, "Local XY Grid");
                ui.radio_value(&mut model.coord_mode, CoordinateMode::ProjectedMap, "Georeferenced / Basemap");
            });
        });

    if close_now {
        state.show_welcome = false;
    }
}

fn card_action_button(
    ui: &mut egui::Ui,
    palette: &Palette,
    title: &str,
    desc: &str,
    primary: bool,
) -> bool {
    let desired = vec2(ui.available_width(), 78.0_f32);
    let (base_rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let hovered = resp.hovered();
    let pressed = resp.is_pointer_button_down_on();
    let t_hover = ease_out_cubic(ui.ctx().animate_bool_with_time(resp.id.with("hov"), hovered, 0.15_f32));
    let t_press = ease_out_cubic(ui.ctx().animate_bool_with_time(resp.id.with("prs"), pressed, 0.09_f32));

    let y_off = -1.2_f32 * t_hover + 2.5_f32 * t_press;
    let rect = base_rect.translate(vec2(0.0_f32, y_off));

    let painter = ui.painter();
    let shadow_alpha = (38.0_f32 * t_hover * (1.0_f32 - t_press)).round() as u8;
    if shadow_alpha > 1 {
        painter.rect_filled(
            rect.translate(vec2(0.0_f32, 3.0_f32 * t_hover)),
            Rounding::same(10.0_f32),
            Color32::from_rgba_unmultiplied(palette.accent.r(), palette.accent.g(), palette.accent.b(), shadow_alpha),
        );
    }

    let fill = if pressed {
        Color32::from_rgba_unmultiplied(palette.accent.r(), palette.accent.g(), palette.accent.b(), 48)
    } else if hovered {
        if primary {
            Color32::from_rgba_unmultiplied(palette.accent.r(), palette.accent.g(), palette.accent.b(), 34)
        } else {
            palette.accent_soft
        }
    } else if primary {
        palette.accent_soft
    } else {
        palette.surface_bg
    };

    let border_stroke = if pressed || hovered {
        Stroke::new(1.8_f32, palette.accent)
    } else if primary {
        Stroke::new(1.2_f32, palette.accent)
    } else {
        Stroke::new(1.0_f32, palette.border)
    };

    painter.rect_filled(rect, Rounding::same(10.0_f32), fill);
    painter.rect_stroke(rect, Rounding::same(10.0_f32), border_stroke);

    let title_col = if primary || hovered || pressed { palette.accent_text } else { palette.text_primary };
    let inner_w = (rect.width() - 24.0_f32).max(80.0_f32);
    let title_galley = painter.layout(title.to_string(), FontId::proportional(13.0_f32), title_col, inner_w);
    painter.galley(pos2(rect.left() + 12.0_f32, rect.top() + 11.0_f32), title_galley.clone(), title_col);
    painter.galley(pos2(rect.left() + 12.45_f32, rect.top() + 11.0_f32), title_galley, title_col);

    let desc_galley = painter.layout(desc.to_string(), FontId::proportional(10.5_f32), palette.text_secondary, inner_w);
    painter.galley(pos2(rect.left() + 12.0_f32, rect.top() + 33.0_f32), desc_galley, palette.text_secondary);

    if hovered {
        let cx = rect.right() - 14.0_f32;
        let cy = rect.top() + 18.0_f32;
        let st = Stroke::new(1.8_f32, palette.accent);
        painter.line_segment([pos2(cx - 3.0_f32, cy - 4.0_f32), pos2(cx + 1.5_f32, cy)], st);
        painter.line_segment([pos2(cx + 1.5_f32, cy), pos2(cx - 3.0_f32, cy + 4.0_f32)], st);
    }

    resp.clicked()
}

// ---------------------------------------------------------------------------
// 3. Quick Search (Ctrl+K)
// ---------------------------------------------------------------------------
pub fn draw_quick_search_modal(
    ctx: &egui::Context,
    palette: &Palette,
    model: &NetworkModel,
    state: &mut ModalState,
    action: &mut ModalAction,
) {
    if !state.show_search {
        return;
    }

    let q = state.search_query.trim().to_lowercase();
    struct Hit {
        label: String,
        kind: &'static str,
        sel: Selection,
        x: f64,
        y: f64,
    }
    let mut hits = Vec::new();
    let node_map = model.node_index_map();

    for (i, n) in model.nodes.iter().enumerate() {
        let attr_match = n.custom_attrs.values().any(|v| v.to_lowercase().contains(&q));
        if q.is_empty() || n.id.to_lowercase().contains(&q) || attr_match {
            hits.push(Hit {
                label: n.id.clone(),
                kind: n.kind.label(),
                sel: Selection::Node(i),
                x: n.x,
                y: n.y,
            });
        }
        if hits.len() >= 25 {
            break;
        }
    }
    for (i, l) in model.links.iter().enumerate() {
        if hits.len() >= 40 {
            break;
        }
        let attr_match = l.custom_attrs.values().any(|v| v.to_lowercase().contains(&q));
        if q.is_empty() || l.id.to_lowercase().contains(&q) || attr_match {
            let (x, y) = node_map
                .get(&l.from)
                .map(|&ni| (model.nodes[ni].x, model.nodes[ni].y))
                .unwrap_or((0.0, 0.0));
            hits.push(Hit {
                label: format!("{} ({} -> {})", l.id, l.from, l.to),
                kind: l.kind.label(),
                sel: Selection::Link(i),
                x,
                y,
            });
        }
    }
    for (i, c) in model.customers.iter().enumerate() {
        if hits.len() >= 55 {
            break;
        }
        if q.is_empty() || c.id.to_lowercase().contains(&q) {
            hits.push(Hit {
                label: c.id.clone(),
                kind: "Customer",
                sel: Selection::Customer(i),
                x: c.x,
                y: c.y,
            });
        }
    }

    if state.search_cursor >= hits.len() {
        state.search_cursor = 0;
    }

    let mut close_now = false;
    ctx.input(|i| {
        if i.key_pressed(Key::Escape) {
            close_now = true;
        } else if i.key_pressed(Key::ArrowDown) && !hits.is_empty() {
            state.search_cursor = (state.search_cursor + 1) % hits.len();
        } else if i.key_pressed(Key::ArrowUp) && !hits.is_empty() {
            state.search_cursor = if state.search_cursor == 0 {
                hits.len() - 1
            } else {
                state.search_cursor - 1
            };
        } else if i.key_pressed(Key::Enter) && !hits.is_empty() {
            let h = &hits[state.search_cursor];
            action.select_and_focus = Some((h.sel, h.x, h.y));
            close_now = true;
        }
    });

    let just_opened_frame = state.search_just_opened;
    let ModalState {
        search_query,
        search_cursor,
        search_just_opened,
        ..
    } = state;

    let win_resp = Window::new(crate::ui::i18n::tr("Cari Aset (Ctrl+K)", "Search Assets (Ctrl+K)"))
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_TOP, vec2(0.0_f32, 74.0_f32))
        .fixed_size(vec2(440.0_f32, 320.0_f32))
        .show(ctx, |ui| {
            let resp = ui.add(
                egui::TextEdit::singleline(search_query)
                    .hint_text("Ketik ID Node, Pipe, Customer, atau Custom Attribute...")
                    .desired_width(f32::INFINITY),
            );
            if *search_just_opened {
                resp.request_focus();
                *search_just_opened = false;
            }
            ui.add_space(6.0_f32);

            ScrollArea::vertical().max_height(240.0_f32).show(ui, |ui| {
                if hits.is_empty() {
                    ui.label(RichText::new("Tidak ada aset yang cocok.").color(palette.text_muted));
                }
                for (idx, h) in hits.iter().enumerate() {
                    let selected = idx == *search_cursor;
                    let text = format!("[{}]  {}", h.kind, h.label);
                    if ui.selectable_label(selected, RichText::new(text).size(12.5_f32)).clicked() {
                        action.select_and_focus = Some((h.sel, h.x, h.y));
                        close_now = true;
                    }
                }
            });
            ui.add_space(4.0_f32);
            ui.label(RichText::new("Up/Down pilih · Enter zoom & buka Asset · Esc atau klik di luar untuk tutup").size(10.5_f32).color(palette.text_muted));
        });

    let clicked_outside = ctx.input(|i| {
        if i.pointer.primary_clicked() {
            if let Some(pos) = i.pointer.interact_pos() {
                if let Some(inner) = &win_resp {
                    return !inner.response.rect.contains(pos);
                }
            }
        }
        false
    });
    if clicked_outside && !just_opened_frame {
        close_now = true;
    }

    if close_now {
        state.show_search = false;
    }
}

// ---------------------------------------------------------------------------
// 4. Report Viewer Modal (.rpt)
// ---------------------------------------------------------------------------
pub fn draw_report_modal(
    ctx: &egui::Context,
    palette: &Palette,
    report_text: Option<&str>,
    state: &mut ModalState,
) {
    if !state.show_report {
        return;
    }
    let mut open = state.show_report;
    let report_filter = &mut state.report_filter;
    let show_glossary = &mut state.report_show_glossary;
    Window::new(crate::ui::i18n::tr("Laporan Simulasi EPANET 2.3 (.rpt) & Glosarium", "EPANET 2.3 Simulation Report (.rpt) & Error Glossary"))
        .open(&mut open)
        .default_size(vec2(780.0_f32, 520.0_f32))
        .show(ctx, |ui| {
            let full = report_text.unwrap_or("Belum ada laporan simulasi.");
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(show_glossary, false, "Laporan Simulasi (.rpt)");
                ui.selectable_value(show_glossary, true, "Glosarium Error & Warning EPANET (ID)");
                ui.separator();
                ui.add(
                    egui::TextEdit::singleline(report_filter)
                        .hint_text(if *show_glossary {
                            "Cari kode / kata kunci (mis. 106, 219, Negative, Pump, Valve)..."
                        } else {
                            "Filter baris laporan (mis. WARNING, Error, Negative, Pump)..."
                        })
                        .desired_width(300.0_f32),
                );
                if !*show_glossary && ui.button("Copy Full Report").clicked() {
                    ui.output_mut(|o| o.copied_text = full.to_string());
                }
            });
            ui.separator();
            let q = report_filter.trim().to_lowercase();

            if *show_glossary {
                ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    for entry in crate::engine::glossary::glossary_entries() {
                        if !q.is_empty()
                            && !entry.code.to_lowercase().contains(&q)
                            && !entry.category.to_lowercase().contains(&q)
                            && !entry.original.to_lowercase().contains(&q)
                            && !entry.explanation.to_lowercase().contains(&q)
                            && !entry.suggestion.to_lowercase().contains(&q)
                        {
                            continue;
                        }
                        Frame::none()
                            .fill(palette.surface_bg)
                            .stroke(Stroke::new(1.0_f32, palette.border))
                            .rounding(Rounding::same(7.0_f32))
                            .inner_margin(Margin::same(8.0_f32))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    let is_err = entry.code.starts_with("ERROR");
                                    ui.label(
                                        RichText::new(entry.code)
                                            .monospace()
                                            .strong()
                                            .size(11.5_f32)
                                            .color(if is_err { palette.danger } else { palette.warning }),
                                    );
                                    ui.label(RichText::new(format!("[{}] {}", entry.category, entry.original)).size(11.0_f32).strong().color(palette.text_primary));
                                });
                                ui.label(RichText::new(format!("Arti: {}", entry.explanation)).size(11.0_f32).color(palette.text_primary));
                                ui.label(RichText::new(format!("Saran: {}", entry.suggestion)).size(10.5_f32).color(palette.accent_text));
                            });
                        ui.add_space(4.0_f32);
                    }
                });
            } else {
                ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                    for line in full.lines() {
                        if !q.is_empty() && !line.to_lowercase().contains(&q) {
                            continue;
                        }
                        let up = line.to_uppercase();
                        let is_diag = up.contains("WARNING") || up.contains("ERROR");
                        let col = if is_diag { palette.danger } else { palette.text_primary };
                        ui.label(RichText::new(line).monospace().size(11.0_f32).color(col));
                        if is_diag {
                            let tr = crate::engine::glossary::translate_epanet_message(line);
                            ui.label(
                                RichText::new(format!("   -> [Terjemahan] {} | Saran: {}", tr.explanation, tr.suggestion))
                                    .size(10.5_f32)
                                    .color(palette.accent_text),
                            );
                        }
                    }
                });
            }
        });
    state.show_report = open;
}

// ---------------------------------------------------------------------------
// 5. Multi-Format GIS / CAD Model Builder Wizard (DXF, KML/KMZ, GPKG, GeoJSON, CSV)
// ---------------------------------------------------------------------------
pub fn draw_gis_wizard_modal(
    ctx: &egui::Context,
    palette: &Palette,
    model: &mut NetworkModel,
    state: &mut ModalState,
    action: &mut ModalAction,
) {
    if !state.show_gis_wizard {
        return;
    }
    let mut open = state.show_gis_wizard;
    let mut close_after = false;

    // Destructure fields up front so Rust borrow checker sees 100% disjoint mutable refs
    let ModalState {
        gis_preview,
        gis_mapping,
        gis_replace_existing,
        gis_error,
        ..
    } = state;

    Window::new("GIS / CAD Model Builder (DXF · KML/KMZ · GPKG · GeoJSON · CSV)")
        .open(&mut open)
        .default_size(vec2(690.0_f32, 540.0_f32))
        .show(ctx, |ui| {
            ui.label(
                RichText::new("Impor jaringan dari AutoCAD DXF, Google Earth KML/KMZ, QGIS GeoPackage (.gpkg), GeoJSON, atau CSV. Sistem otomatis mendeteksi layer pipa, diameter (DN/mm/inch), dan material.")
                    .size(11.5_f32)
                    .color(palette.text_secondary),
            );
            ui.add_space(6.0_f32);

            ui.horizontal(|ui| {
                if ui.button("Pilih File GIS / CAD...").clicked() {
                    if let Some(path) = crate::platform::FileDialog::new()
                        .add_filter(
                            "GIS & CAD Files",
                            &["dxf", "kml", "kmz", "gpkg", "geojson", "json", "csv", "tsv"],
                        )
                        .pick_file()
                    {
                        let p = path.to_string_lossy().to_string();
                        match inspect_gis_file(&p) {
                            Ok(prev) => {
                                *gis_mapping = auto_guess_mapping(&prev);
                                *gis_preview = Some(prev);
                                *gis_error = None;
                            }
                            Err(e) => *gis_error = Some(e),
                        }
                    }
                }
                if let Some(prev) = gis_preview.as_ref() {
                    Frame::none()
                        .fill(palette.accent_soft)
                        .rounding(Rounding::same(5.0_f32))
                        .inner_margin(Margin::symmetric(8.0_f32, 3.0_f32))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{} · {} fitur ({} garis, {} titik)",
                                    prev.format_label, prev.feature_count, prev.line_count, prev.point_count
                                ))
                                .size(11.0_f32)
                                .strong()
                                .color(palette.accent_text),
                            );
                        });
                }
            });

            if let Some(err) = gis_error.as_ref() {
                ui.label(RichText::new(err).color(palette.danger));
            }

            if let Some(prev) = gis_preview.as_mut() {
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Mode:").strong());
                    ui.radio_value(&mut gis_mapping.import_as_customers, false, "Build Hydraulic Network");
                    ui.radio_value(&mut gis_mapping.import_as_customers, true, "Import Customer Points (Billing)");
                    if !gis_mapping.import_as_customers {
                        ui.checkbox(gis_replace_existing, "Replace model");
                    }
                });

                ScrollArea::vertical().max_height(380.0_f32).show(ui, |ui| {
                    if !prev.layer_rules.is_empty() && !gis_mapping.import_as_customers {
                        ui.add_space(6.0_f32);
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut gis_mapping.use_auto_layer_rules, RichText::new("Auto-Identifikasi Layer Pipa").strong());
                            ui.label(RichText::new("(ubah Role / Diameter / C tiap layer di bawah bila perlu)").size(10.5_f32).color(palette.text_secondary));
                        });
                        ui.add_space(4.0_f32);
                        Frame::none()
                            .fill(palette.surface_bg)
                            .stroke(Stroke::new(1.0_f32, palette.border))
                            .rounding(Rounding::same(8.0_f32))
                            .inner_margin(Margin::same(8.0_f32))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                egui::Grid::new("auto_layers_grid")
                                    .striped(true)
                                    .spacing(vec2(10.0_f32, 5.0_f32))
                                    .show(ui, |ui| {
                                        ui.label(RichText::new("Layer / Table").strong().size(11.0_f32));
                                        ui.label(RichText::new("Geom (L/P)").strong().size(11.0_f32));
                                        ui.label(RichText::new("Auto Role").strong().size(11.0_f32));
                                        ui.label(RichText::new("Diam (mm)").strong().size(11.0_f32));
                                        ui.label(RichText::new("Rough C").strong().size(11.0_f32));
                                        ui.label(RichText::new("Deteksi").strong().size(11.0_f32));
                                        ui.end_row();

                                        for (idx, r) in prev.layer_rules.iter_mut().enumerate() {
                                            ui.label(RichText::new(&r.layer_name).strong().size(11.0_f32));
                                            ui.label(RichText::new(format!("{}/{}", r.line_count, r.point_count)).monospace().size(10.5_f32));
                                            egui::ComboBox::from_id_salt(format!("lrole_{idx}"))
                                                .width(118.0_f32)
                                                .selected_text(r.role.label())
                                                .show_ui(ui, |ui| {
                                                    for &opt in LayerRole::all() {
                                                        ui.selectable_value(&mut r.role, opt, opt.label());
                                                    }
                                                });
                                            if r.role == LayerRole::Pipe {
                                                ui.add(egui::DragValue::new(&mut r.detected_diameter).speed(5.0).range(10.0..=3000.0));
                                                ui.add(egui::DragValue::new(&mut r.detected_roughness).speed(1.0).range(1.0..=200.0));
                                            } else {
                                                ui.label("—");
                                                ui.label("—");
                                            }
                                            let note_col = match r.role {
                                                LayerRole::Pipe => palette.success,
                                                LayerRole::Ignore => palette.text_muted,
                                                _ => palette.accent_text,
                                            };
                                            ui.label(RichText::new(&r.confidence_note).size(10.5_f32).color(note_col));
                                            ui.end_row();
                                        }
                                    });
                            });
                    }

                    ui.add_space(8.0_f32);
                    let mut key_opts = vec![String::new()];
                    key_opts.extend(prev.property_keys.clone());

                    egui::Grid::new("gis_map_grid_v4")
                        .num_columns(2)
                        .spacing(vec2(12.0_f32, 5.0_f32))
                        .show(ui, |ui| {
                            field_combo(ui, "ID / Label Field", "gm_id", &mut gis_mapping.id_field, &key_opts);
                            if gis_mapping.import_as_customers {
                                field_combo(ui, "Demand / Hari", "gm_dem", &mut gis_mapping.demand_field, &key_opts);
                            } else {
                                field_combo(ui, "Diameter Field (opsional)", "gm_diam", &mut gis_mapping.diameter_field, &key_opts);
                                field_combo(ui, "Roughness Field (opsional)", "gm_rough", &mut gis_mapping.roughness_field, &key_opts);
                                field_combo(ui, "Elevasi Field (opsional)", "gm_elev", &mut gis_mapping.elevation_field, &key_opts);
                                let lu = model.options.units.length_unit();
                                ui.label(format!("Endpoint Snap Tol ({lu})"));
                                ui.add(egui::DragValue::new(&mut gis_mapping.snap_tolerance).speed(0.05).range(0.00001..=50.0).suffix(format!(" {lu}")));
                                ui.end_row();
                                let du = model.options.units.diameter_unit();
                                ui.label(format!("Fallback Diam ({du}) / C"));
                                ui.horizontal(|ui| {
                                    ui.add(egui::DragValue::new(&mut gis_mapping.default_diameter).range(10.0..=2000.0));
                                    ui.add(egui::DragValue::new(&mut gis_mapping.default_roughness).range(1.0..=200.0));
                                });
                                ui.end_row();
                            }
                            if prev.features.is_empty() && !prev.csv_headers.is_empty() {
                                field_combo(ui, "Kolom X / Lon", "gm_x", &mut gis_mapping.x_field, &key_opts);
                                field_combo(ui, "Kolom Y / Lat", "gm_y", &mut gis_mapping.y_field, &key_opts);
                            }
                        });

                    if !prev.property_keys.is_empty() {
                        ui.add_space(6.0_f32);
                        ui.label(RichText::new("Bawa kolom atribut sebagai Custom Attributes:").size(11.0_f32).color(palette.text_secondary));
                        ui.horizontal_wrapped(|ui| {
                            for k in &prev.property_keys {
                                let mut checked = gis_mapping.custom_fields.contains(k);
                                if ui.checkbox(&mut checked, k).changed() {
                                    if checked {
                                        gis_mapping.custom_fields.push(k.clone());
                                    } else {
                                        gis_mapping.custom_fields.retain(|x| x != k);
                                    }
                                }
                            }
                        });
                    }
                });

                ui.add_space(8.0_f32);
                ui.horizontal(|ui| {
                    let btn_txt = if gis_mapping.import_as_customers {
                        "Import Customer Points"
                    } else {
                        "Build Network & Open Network Review"
                    };
                    let go_btn = egui::Button::new(
                        RichText::new(btn_txt).strong().color(Color32::WHITE),
                    )
                    .fill(palette.accent)
                    .stroke(Stroke::NONE)
                    .rounding(Rounding::same(7.0_f32));
                    if ui.add(go_btn).clicked() {
                        match execute_gis_import(model, prev, gis_mapping, *gis_replace_existing) {
                            Ok(msg) => {
                                action.model_mutated = true;
                                action.gis_import_completed = true;
                                action.status_msg = Some(msg);
                                *gis_error = None;
                                close_after = true;
                            }
                            Err(e) => *gis_error = Some(e),
                        }
                    }
                });
            }
        });
    state.show_gis_wizard = open && !close_after;
}

fn field_combo(ui: &mut egui::Ui, label: &str, id: &str, val: &mut String, opts: &[String]) {
    ui.label(label);
    let shown = if val.is_empty() { "(Auto / Default)" } else { val.as_str() };
    egui::ComboBox::from_id_salt(id)
        .width(210.0_f32)
        .selected_text(shown)
        .show_ui(ui, |ui| {
            for o in opts {
                let lbl = if o.is_empty() { "(Auto / Default)" } else { o.as_str() };
                ui.selectable_value(val, o.clone(), lbl);
            }
        });
    ui.end_row();
}

// ---------------------------------------------------------------------------
// 6. Operational Data Modal (Destructured borrows -> 0% conflict)
// ---------------------------------------------------------------------------
pub fn draw_operational_data_modal(
    ctx: &egui::Context,
    palette: &Palette,
    model: &mut NetworkModel,
    state: &mut ModalState,
    action: &mut ModalAction,
) {
    if !state.show_op_data {
        return;
    }
    let mut open = state.show_op_data;
    let ModalState {
        op_tab,
        selected_pattern,
        selected_curve,
        new_pattern_id,
        new_curve_id,
        new_attr_name,
        new_attr_type,
        new_attr_default,
        ..
    } = state;
    let active_tab = op_tab.get_or_insert(OpDataTab::Options);

    Window::new(crate::ui::i18n::tr("Data Operasional & Pengaturan Simulasi", "Operational Data & Simulation Settings"))
        .open(&mut open)
        .default_size(vec2(750.0_f32, 480.0_f32))
        .min_size(vec2(620.0_f32, 380.0_f32))
        .show(ctx, |ui| {
            let avail_h = ui.available_height().max(320.0_f32);
            ui.horizontal_top(|ui| {
                // Left Vertical Tab Rail
                ui.allocate_ui_with_layout(
                    vec2(174.0_f32, avail_h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0_f32;
                        for (t, lbl) in [
                            (OpDataTab::Options, crate::ui::i18n::tr("Opsi Simulasi", "Sim Options")),
                            (OpDataTab::Patterns, crate::ui::i18n::tr("Pola Kebutuhan", "Demand Patterns")),
                            (OpDataTab::Curves, crate::ui::i18n::tr("Kurva Pompa & Vol", "Pump & Vol Curves")),
                            (OpDataTab::Controls, crate::ui::i18n::tr("Kontrol & Aturan", "Controls & Rules")),
                            (OpDataTab::AllocationRules, crate::ui::i18n::tr("Alokasi Pelanggan", "Customer Allocation")),
                            (OpDataTab::CustomAttrs, crate::ui::i18n::tr("Atribut Kustom", "Custom Attributes")),
                        ] {
                            let sel = *active_tab == t;
                            let btn = egui::Button::new(
                                RichText::new(lbl)
                                    .size(12.0_f32)
                                    .strong()
                                    .color(if sel { palette.accent_text } else { palette.text_primary }),
                            )
                            .fill(if sel { palette.accent_soft } else { Color32::TRANSPARENT })
                            .stroke(if sel { Stroke::new(1.0_f32, palette.accent) } else { Stroke::NONE })
                            .rounding(Rounding::same(6.0_f32))
                            .min_size(vec2(168.0_f32, 30.0_f32));
                            if ui.add(btn).clicked() {
                                *active_tab = t;
                            }
                        }
                    },
                );

                ui.separator();

                ui.vertical(|ui| {
                    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match *active_tab {
                OpDataTab::Options => {
                    egui::Grid::new("sim_opt_grid").num_columns(2).spacing(vec2(14.0_f32, 7.0_f32)).show(ui, |ui| {
                        ui.label("Flow Units");
                        egui::ComboBox::from_id_salt("opt_units_cb")
                            .selected_text(model.options.units.inp_code())
                            .show_ui(ui, |ui| {
                                for &u in FlowUnits::all() {
                                    if ui.selectable_label(model.options.units == u, format!("{} ({})", u.inp_code(), u.flow_unit())).clicked() {
                                        model.options.units = u;
                                        action.model_mutated = true;
                                    }
                                }
                            });
                        ui.end_row();

                        ui.label("Headloss Formula");
                        egui::ComboBox::from_id_salt("opt_hl_cb")
                            .width(195.0_f32)
                            .selected_text(crate::model::network::headloss_formula_label(&model.options.headloss))
                            .show_ui(ui, |ui| {
                                for f in ["H-W", "D-W", "C-M"] {
                                    if ui.selectable_label(
                                        model.options.headloss.eq_ignore_ascii_case(f),
                                        crate::model::network::headloss_formula_label(f),
                                    ).clicked() {
                                        model.options.headloss = f.to_string();
                                        action.model_mutated = true;
                                    }
                                }
                            });
                        ui.end_row();

                        ui.label("Duration (hh:mm, 0:00 = Steady)");
                        if ui.text_edit_singleline(&mut model.options.duration).changed() {
                            action.model_mutated = true;
                        }
                        ui.end_row();

                        ui.label("Hydraulic Timestep (hh:mm)");
                        if ui.text_edit_singleline(&mut model.options.hydraulic_timestep).changed() {
                            action.model_mutated = true;
                        }
                        ui.end_row();

                        ui.label("Demand Model (EPANET 2.3)");
                        ui.horizontal(|ui| {
                            if ui.radio_value(&mut model.options.demand_model, DemandModel::Dda, DemandModel::Dda.label()).changed() {
                                action.model_mutated = true;
                            }
                            if ui.radio_value(&mut model.options.demand_model, DemandModel::Pda, DemandModel::Pda.label()).changed() {
                                action.model_mutated = true;
                            }
                        });
                        ui.end_row();

                        if model.options.demand_model == DemandModel::Pda {
                            let pu = model.options.units.pressure_unit();
                            ui.label(format!("PDD Min / Req Pressure ({pu})"));
                            ui.horizontal(|ui| {
                                if ui.add(egui::DragValue::new(&mut model.options.pdd_min_pressure).prefix("Min: ").suffix(format!(" {pu}"))).changed() {
                                    action.model_mutated = true;
                                }
                                if ui.add(egui::DragValue::new(&mut model.options.pdd_req_pressure).prefix("Req: ").suffix(format!(" {pu}"))).changed() {
                                    action.model_mutated = true;
                                }
                                if ui.add(egui::DragValue::new(&mut model.options.pdd_exponent).speed(0.05).prefix("Exp: ")).changed() {
                                    action.model_mutated = true;
                                }
                            });
                            ui.end_row();
                        }

                        ui.label("FAVAD / Emitter Leakage");
                        ui.horizontal(|ui| {
                            if ui.checkbox(&mut model.options.favad_enabled, "Aktifkan Pressure-Dependent Leakage").changed() {
                                action.model_mutated = true;
                            }
                            if model.options.favad_enabled
                                && ui.add(egui::DragValue::new(&mut model.options.favad_pressure_exp).speed(0.05).range(0.1..=2.5).prefix("N1: ")).changed()
                            {
                                action.model_mutated = true;
                            }
                        });
                        ui.end_row();

                        ui.label("Water Quality Analysis");
                        egui::ComboBox::from_id_salt("opt_qual_cb")
                            .selected_text(model.options.quality_type.label())
                            .show_ui(ui, |ui| {
                                for q in [QualityType::None, QualityType::Age, QualityType::Trace, QualityType::Chemical] {
                                    if ui.selectable_label(model.options.quality_type == q, q.label()).clicked() {
                                        model.options.quality_type = q;
                                        action.model_mutated = true;
                                    }
                                }
                            });
                        ui.end_row();

                        if model.options.quality_type == QualityType::Trace {
                            ui.label("Trace Source Node ID");
                            if ui.text_edit_singleline(&mut model.options.trace_node).changed() {
                                action.model_mutated = true;
                            }
                            ui.end_row();
                        } else if model.options.quality_type == QualityType::Chemical {
                            ui.label("Chemical / Kb (1/d) / Kw (m/d)");
                            ui.horizontal(|ui| {
                                if ui.add(egui::TextEdit::singleline(&mut model.options.chemical_name).desired_width(90.0_f32)).changed() {
                                    action.model_mutated = true;
                                }
                                if ui.add(egui::DragValue::new(&mut model.options.bulk_coeff).speed(0.05).prefix("Kb: ")).changed() {
                                    action.model_mutated = true;
                                }
                                if ui.add(egui::DragValue::new(&mut model.options.wall_coeff).speed(0.05).prefix("Kw: ")).changed() {
                                    action.model_mutated = true;
                                }
                            });
                            ui.end_row();
                        }
                    });
                }
                OpDataTab::Patterns => {
                    ui.horizontal_wrapped(|ui| {
                        ui.add(egui::TextEdit::singleline(new_pattern_id).hint_text("ID Pattern baru...").desired_width(135.0_f32));
                        if ui.button("+ Add 24h Pattern").clicked() {
                            let pid = if new_pattern_id.trim().is_empty() {
                                let mut n = model.patterns.len() + 1;
                                loop {
                                    let cand = format!("PAT{n}");
                                    if !model.patterns.iter().any(|p| p.id.eq_ignore_ascii_case(&cand)) {
                                        break cand;
                                    }
                                    n += 1;
                                }
                            } else {
                                new_pattern_id.trim().to_string()
                            };
                            model.patterns.push(TimePattern {
                                id: pid,
                                multipliers: vec![1.0; 24],
                            });
                            *selected_pattern = model.patterns.len() - 1;
                            new_pattern_id.clear();
                            action.model_mutated = true;
                        }
                        if ui.button("Import .pat...").clicked() {
                            if let Some(path) = crate::platform::FileDialog::new()
                                .add_filter("EPANET Pattern (.pat)", &["pat", "txt"])
                                .pick_file()
                            {
                                match import_pat_file(&path.to_string_lossy()) {
                                    Ok(mut pat) => {
                                        if model.patterns.iter().any(|p| p.id.eq_ignore_ascii_case(&pat.id)) {
                                            pat.id = format!("{}_{}", pat.id, model.patterns.len() + 1);
                                        }
                                        let pid = pat.id.clone();
                                        let cnt = pat.multipliers.len();
                                        model.patterns.push(pat);
                                        *selected_pattern = model.patterns.len() - 1;
                                        action.model_mutated = true;
                                        action.status_msg = Some(format!("Pattern '{pid}' diimpor ({cnt} step)."));
                                    }
                                    Err(e) => action.status_msg = Some(e),
                                }
                            }
                        }
                        if !model.patterns.is_empty() {
                            if ui.button("Export .pat...").clicked() {
                                let cur_p = (*selected_pattern).min(model.patterns.len() - 1);
                                let pat = &model.patterns[cur_p];
                                if let Some(path) = crate::platform::FileDialog::new()
                                    .set_file_name(format!("{}.pat", pat.id))
                                    .add_filter("EPANET Pattern (.pat)", &["pat"])
                                    .save_file()
                                {
                                    match export_pat_file(&path.to_string_lossy(), pat) {
                                        Ok(()) => action.status_msg = Some(format!("Pattern '{}' diekspor ke .pat.", pat.id)),
                                        Err(e) => action.status_msg = Some(e),
                                    }
                                }
                            }
                        }
                    });
                    ui.add_space(6.0_f32);
                    if model.patterns.is_empty() {
                        ui.label("Belum ada pattern. Klik '+ Add 24h Pattern' atau 'Import .pat...'.");
                    } else {
                        if *selected_pattern >= model.patterns.len() {
                            *selected_pattern = model.patterns.len() - 1;
                        }
                        ui.horizontal_wrapped(|ui| {
                            for (i, p) in model.patterns.iter().enumerate() {
                                ui.selectable_value(selected_pattern, i, &p.id);
                            }
                        });
                        ui.add_space(6.0_f32);

                        let mut delete_cur = false;
                        let old_id = model.patterns[*selected_pattern].id.clone();
                        let mut edit_id = old_id.clone();
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Rename ID:").strong());
                            if ui.add(egui::TextEdit::singleline(&mut edit_id).desired_width(130.0_f32)).changed() {
                                let clean = edit_id.trim().to_string();
                                if !clean.is_empty() && clean != old_id {
                                    model.patterns[*selected_pattern].id = clean.clone();
                                    for n in &mut model.nodes {
                                        if n.demand_pattern == old_id {
                                            n.demand_pattern = clean.clone();
                                        }
                                    }
                                    for c in &mut model.customers {
                                        if c.pattern == old_id {
                                            c.pattern = clean.clone();
                                        }
                                    }
                                    action.model_mutated = true;
                                }
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.button(RichText::new("Delete Pattern").color(palette.danger)).clicked() {
                                    delete_cur = true;
                                }
                            });
                        });

                        if delete_cur {
                            let removed = model.patterns.remove(*selected_pattern);
                            for n in &mut model.nodes {
                                if n.demand_pattern == removed.id {
                                    n.demand_pattern.clear();
                                }
                            }
                            for c in &mut model.customers {
                                if c.pattern == removed.id {
                                    c.pattern.clear();
                                }
                            }
                            if *selected_pattern >= model.patterns.len() && !model.patterns.is_empty() {
                                *selected_pattern = model.patterns.len() - 1;
                            }
                            action.model_mutated = true;
                            action.status_msg = Some(format!("Pattern '{}' dihapus.", removed.id));
                        } else if let Some(pat) = model.patterns.get_mut(*selected_pattern) {
                            ui.add_space(6.0_f32);
                            egui::Grid::new("pat_mult_grid").num_columns(6).spacing(vec2(8.0_f32, 5.0_f32)).show(ui, |ui| {
                                for (hr, m) in pat.multipliers.iter_mut().enumerate() {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(format!("{hr:02}h")).monospace().size(10.0_f32));
                                        if ui.add(egui::DragValue::new(m).speed(0.05).range(0.0..=5.0)).changed() {
                                            action.model_mutated = true;
                                        }
                                    });
                                    if (hr + 1) % 6 == 0 {
                                        ui.end_row();
                                    }
                                }
                            });
                        }
                    }
                }
                OpDataTab::Curves => {
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(new_curve_id).hint_text("ID Curve baru...").desired_width(150.0_f32));
                        if ui.button("+ Add Pump Curve").clicked() {
                            let cid = if new_curve_id.trim().is_empty() {
                                format!("C{}", model.curves.len() + 1)
                            } else {
                                new_curve_id.trim().to_string()
                            };
                            model.curves.push(DataCurve {
                                id: cid,
                                kind: CurveKind::Pump,
                                points: vec![(0.0, 50.0), (50.0, 40.0), (100.0, 20.0)],
                            });
                            *selected_curve = model.curves.len() - 1;
                            new_curve_id.clear();
                            action.model_mutated = true;
                        }
                    });
                    ui.add_space(6.0_f32);
                    ui.horizontal_wrapped(|ui| {
                        for (i, c) in model.curves.iter().enumerate() {
                            ui.selectable_value(selected_curve, i, format!("{} ({})", c.id, c.kind.label()));
                        }
                    });
                    if let Some(c) = model.curves.get_mut(*selected_curve) {
                        ui.add_space(6.0_f32);
                        let mut del_pt = None;
                        egui::Grid::new("curve_pts_grid").num_columns(3).show(ui, |ui| {
                            ui.label(RichText::new("X (Flow/Level)").strong());
                            ui.label(RichText::new("Y (Head/Eff/Vol)").strong());
                            ui.label("");
                            ui.end_row();
                            for (i, (x, y)) in c.points.iter_mut().enumerate() {
                                if ui.add(egui::DragValue::new(x).speed(1.0)).changed() {
                                    action.model_mutated = true;
                                }
                                if ui.add(egui::DragValue::new(y).speed(1.0)).changed() {
                                    action.model_mutated = true;
                                }
                                if ui.small_button("X").clicked() {
                                    del_pt = Some(i);
                                }
                                ui.end_row();
                            }
                        });
                        if let Some(i) = del_pt {
                            c.points.remove(i);
                            action.model_mutated = true;
                        }
                        if ui.small_button("+ Tambah Titik").clicked() {
                            let next_x = c.points.last().map(|p| p.0 + 10.0).unwrap_or(0.0);
                            c.points.push((next_x, 0.0));
                            action.model_mutated = true;
                        }
                        ui.add_space(10.0_f32);
                        draw_curve_preview_chart(ui, palette, c, model.options.units);
                    }
                }
                OpDataTab::Controls => {
                    ui.label(RichText::new("Simple Controls ([CONTROLS])").strong());
                    if ui.add(egui::TextEdit::multiline(&mut model.controls).code_editor().desired_rows(5).desired_width(f32::INFINITY)).changed() {
                        action.model_mutated = true;
                    }
                    ui.add_space(8.0_f32);
                    ui.label(RichText::new("Rule-Based Controls ([RULES])").strong());
                    if ui.add(egui::TextEdit::multiline(&mut model.rules).code_editor().desired_rows(6).desired_width(f32::INFINITY)).changed() {
                        action.model_mutated = true;
                    }
                }
                OpDataTab::AllocationRules => {
                    ui.label(
                        RichText::new("Aturan berurutan alokasi Customer Points ke pipa terdekat (Rule 1 -> Rule 2 fallback).")
                            .size(11.5_f32)
                            .color(palette.text_secondary),
                    );
                    ui.add_space(6.0_f32);
                    let mut remove_idx = None;
                    for (i, rule) in model.allocation_rules.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("#{}", i + 1)).strong());
                            ui.add(egui::TextEdit::singleline(&mut rule.name).desired_width(180.0_f32));
                            let du = model.options.units.diameter_unit();
                            let lu = model.options.units.length_unit();
                            ui.add(egui::DragValue::new(&mut rule.max_diameter).speed(10.0).range(10.0..=5000.0).prefix("Max D: ").suffix(format!(" {du}")));
                            ui.add(egui::DragValue::new(&mut rule.max_distance).speed(2.0).range(1.0..=5000.0).prefix("Radius: ").suffix(format!(" {lu}")));
                            if ui.small_button("X").clicked() {
                                remove_idx = Some(i);
                            }
                        });
                    }
                    if let Some(i) = remove_idx {
                        model.allocation_rules.remove(i);
                    }
                    ui.add_space(8.0_f32);
                    ui.horizontal(|ui| {
                        if ui.button("+ Add Fallback Rule").clicked() {
                            model.allocation_rules.push(AllocationRule {
                                name: format!("Rule {}", model.allocation_rules.len() + 1),
                                max_diameter: 500.0,
                                max_distance: 80.0,
                            });
                        }
                        if ui.button(RichText::new("Run Auto-Allocation Now").strong().color(palette.accent)).clicked() {
                            action.run_allocation = true;
                        }
                    });
                }
                OpDataTab::CustomAttrs => {
                    ui.label(
                        RichText::new("Tambahkan kolom metadata aset (kode PDAM, tahun pasang, kekritisan). Tidak mempengaruhi engine hidrolik, ikut terekspor ke tabel & GIS.")
                            .size(11.5_f32)
                            .color(palette.text_secondary),
                    );
                    ui.add_space(6.0_f32);
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(new_attr_name).hint_text("Nama kolom...").desired_width(140.0_f32));
                        egui::ComboBox::from_id_salt("new_attr_type_cb")
                            .selected_text(new_attr_type.label())
                            .show_ui(ui, |ui| {
                                ui.selectable_value(new_attr_type, CustomAttrType::Text, "Text");
                                ui.selectable_value(new_attr_type, CustomAttrType::Number, "Number");
                            });
                        ui.add(egui::TextEdit::singleline(new_attr_default).hint_text("Default").desired_width(90.0_f32));
                        if ui.button("+ Add").clicked() && !new_attr_name.trim().is_empty() {
                            let name = new_attr_name.trim().to_string();
                            if !model.custom_attr_defs.iter().any(|d| d.name == name) {
                                model.custom_attr_defs.push(CustomAttributeDef {
                                    name,
                                    attr_type: *new_attr_type,
                                    default_value: new_attr_default.trim().to_string(),
                                });
                                new_attr_name.clear();
                                new_attr_default.clear();
                                action.model_mutated = true;
                            }
                        }
                    });
                    ui.add_space(8.0_f32);
                    let mut del_attr = None;
                    for (i, d) in model.custom_attr_defs.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&d.name).strong());
                            ui.label(RichText::new(format!("({})  default: '{}'", d.attr_type.label(), d.default_value)).color(palette.text_secondary));
                            if ui.small_button(RichText::new("X").color(palette.danger)).clicked() {
                                del_attr = Some(i);
                            }
                        });
                    }
                    if let Some(i) = del_attr {
                        model.custom_attr_defs.remove(i);
                        action.model_mutated = true;
                    }
                }
            });
                });
            });
        });
    state.show_op_data = open;
}


// ---------------------------------------------------------------------------
// 7. Orphan Node Deletion Confirmation Dialog (Y / Enter to confirm, N / Esc to cancel)
// ---------------------------------------------------------------------------
pub fn draw_orphan_confirm_modal(
    ctx: &egui::Context,
    palette: &Palette,
    state: &mut ModalState,
    action: &mut ModalAction,
) {
    let Some((issue_idx, node_id)) = state.pending_orphan_delete.clone() else {
        return;
    };

    let mut confirm = false;
    let mut cancel = false;

    ctx.input(|i| {
        if i.key_pressed(Key::Y) || i.key_pressed(Key::Enter) {
            confirm = true;
        } else if i.key_pressed(Key::N) || i.key_pressed(Key::Escape) {
            cancel = true;
        }
    });

    Window::new(crate::ui::i18n::tr("Konfirmasi Hapus Aset Orphan", "Confirm Delete Orphan Asset"))
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, vec2(0.0_f32, 0.0_f32))
        .fixed_size(vec2(410.0_f32, 0.0_f32))
        .show(ctx, |ui| {
            Frame::none()
                .fill(palette.danger_soft)
                .stroke(Stroke::new(1.2_f32, palette.danger))
                .rounding(Rounding::same(8.0_f32))
                .inner_margin(Margin::same(11.0_f32))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(format!("Anda yakin akan menghapus node orphan '{node_id}'?"))
                            .size(13.5_f32)
                            .strong()
                            .color(palette.danger),
                    );
                    ui.add_space(3.0_f32);
                    ui.label(
                        RichText::new("Tindakan ini akan menghapus node orphan tersebut dari model jaringan aktif.")
                            .size(11.0_f32)
                            .color(palette.text_secondary),
                    );
                });

            ui.add_space(10.0_f32);
            ui.horizontal(|ui| {
                let yes_btn = egui::Button::new(
                    RichText::new("Y (Enter) — Hapus")
                        .size(12.0_f32)
                        .strong()
                        .color(Color32::WHITE),
                )
                .fill(palette.danger)
                .stroke(Stroke::NONE)
                .rounding(Rounding::same(7.0_f32))
                .min_size(vec2(148.0_f32, 30.0_f32));
                if ui.add(yes_btn).clicked() {
                    confirm = true;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let no_btn = egui::Button::new(
                        RichText::new("N (Esc) — Batal")
                            .size(12.0_f32)
                            .color(palette.text_primary),
                    )
                    .rounding(Rounding::same(7.0_f32))
                    .min_size(vec2(124.0_f32, 30.0_f32));
                    if ui.add(no_btn).clicked() {
                        cancel = true;
                    }
                });
            });
        });

    if confirm {
        state.pending_orphan_delete = None;
        action.confirm_orphan_delete = Some(issue_idx);
    } else if cancel {
        state.pending_orphan_delete = None;
        action.status_msg = Some(format!("Penghapusan node orphan '{node_id}' dibatalkan."));
    }
}


// ---------------------------------------------------------------------------
// 7B. Pipe Split Confirmation Dialog when placing Node on a Pipe
// ---------------------------------------------------------------------------
pub fn draw_pipe_split_confirm_modal(
    ctx: &egui::Context,
    palette: &Palette,
    units: FlowUnits,
    state: &mut ModalState,
    action: &mut ModalAction,
) {
    let Some(pending) = state.pending_pipe_split.clone() else {
        return;
    };

    let mut choice: Option<PipeSplitChoice> = None;
    ctx.input(|i| {
        if i.key_pressed(Key::Y) || i.key_pressed(Key::Enter) {
            choice = Some(PipeSplitChoice::Split);
        } else if i.key_pressed(Key::N) {
            choice = Some(PipeSplitChoice::PlaceWithoutSplit);
        } else if i.key_pressed(Key::Escape) {
            choice = Some(PipeSplitChoice::Cancel);
        }
    });

    let len_u = units.length_unit();
    Window::new(crate::ui::i18n::tr("Konfirmasi Split Pipa", "Confirm Pipe Split"))
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, vec2(0.0_f32, 0.0_f32))
        .fixed_size(vec2(440.0_f32, 0.0_f32))
        .show(ctx, |ui| {
            Frame::none()
                .fill(palette.accent_soft)
                .stroke(Stroke::new(1.2_f32, palette.accent))
                .rounding(Rounding::same(8.0_f32))
                .inner_margin(Margin::same(11.0_f32))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(format!(
                            "{} '{}'?",
                            crate::ui::i18n::tr("Node dipasang tepat di atas pipa — Split pipa", "Node placed directly on pipe — Split pipe"),
                            pending.link_id,
                        ))
                        .size(13.0_f32)
                        .strong()
                        .color(palette.accent_text),
                    );
                    ui.add_space(4.0_f32);
                    ui.label(
                        RichText::new(format!(
                            "{}: {:.1} {} ({:.0}%)  +  {:.1} {} ({:.0}%)",
                            crate::ui::i18n::tr("Pembagian panjang proporsional", "Proportional length split"),
                            pending.len1,
                            len_u,
                            pending.frac * 100.0,
                            pending.len2,
                            len_u,
                            (1.0 - pending.frac) * 100.0,
                        ))
                        .size(11.5_f32)
                        .color(palette.text_primary),
                    );
                });

            ui.add_space(10.0_f32);
            ui.horizontal(|ui| {
                let split_btn = egui::Button::new(
                    RichText::new(crate::ui::i18n::tr("Ya (Y / Enter) — Split Pipa", "Yes (Y / Enter) — Split Pipe"))
                        .size(11.5_f32)
                        .strong()
                        .color(Color32::WHITE),
                )
                .fill(palette.accent)
                .stroke(Stroke::NONE)
                .rounding(Rounding::same(7.0_f32))
                .min_size(vec2(172.0_f32, 30.0_f32));
                if ui.add(split_btn).clicked() {
                    choice = Some(PipeSplitChoice::Split);
                }

                let no_split_btn = egui::Button::new(
                    RichText::new(crate::ui::i18n::tr("Tidak (N) — Tanpa Split", "No (N) — Place Only"))
                        .size(11.5_f32)
                        .color(palette.text_primary),
                )
                .rounding(Rounding::same(7.0_f32))
                .min_size(vec2(138.0_f32, 30.0_f32));
                if ui.add(no_split_btn).clicked() {
                    choice = Some(PipeSplitChoice::PlaceWithoutSplit);
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new(crate::ui::i18n::tr("Batal", "Cancel")).size(11.5_f32))
                                .rounding(Rounding::same(7.0_f32))
                                .min_size(vec2(72.0_f32, 30.0_f32)),
                        )
                        .clicked()
                    {
                        choice = Some(PipeSplitChoice::Cancel);
                    }
                });
            });
        });

    if let Some(ch) = choice {
        state.pending_pipe_split = None;
        action.pipe_split_choice = Some((pending, ch));
    }
}

// ---------------------------------------------------------------------------
// 8. Fetch Elevation / Distance Confirmation Dialog
// ---------------------------------------------------------------------------
pub fn draw_fetch_confirm_modal(
    ctx: &egui::Context,
    palette: &Palette,
    state: &mut ModalState,
    action: &mut ModalAction,
) {
    let Some(kind) = state.pending_fetch_confirm else {
        return;
    };

    let (title, question, detail) = match kind {
        FetchConfirmKind::ElevationFromDem => (
            "Konfirmasi Fetch Elevation from DEM",
            "Are you sure you want to fetch elevation from DEM?",
            "Seluruh Node dan Customer Point akan otomatis memakai elevasi dari DEM (atribut DEM tercentang). Nilai elevasi manual saat ini akan disimpan agar kamu bisa klik Revert kapan saja.",
        ),
        FetchConfirmKind::DistanceFromMap => (
            "Konfirmasi Fetch Distance from Map",
            "Are you sure you want to fetch pipe distance from Map?",
            "Seluruh Pipa akan otomatis dihitung panjangnya dari koordinat peta GIS (atribut Map tercentang). Nilai panjang manual saat ini akan disimpan agar kamu bisa klik Revert kapan saja.",
        ),
    };

    let mut yes = false;
    let mut no = false;

    ctx.input(|i| {
        if i.key_pressed(Key::Y) || i.key_pressed(Key::Enter) {
            yes = true;
        } else if i.key_pressed(Key::N) || i.key_pressed(Key::Escape) {
            no = true;
        }
    });

    Window::new(title)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, vec2(0.0_f32, 0.0_f32))
        .fixed_size(vec2(440.0_f32, 0.0_f32))
        .show(ctx, |ui| {
            Frame::none()
                .fill(palette.accent_soft)
                .stroke(Stroke::new(1.2_f32, palette.accent))
                .rounding(Rounding::same(8.0_f32))
                .inner_margin(Margin::same(12.0_f32))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(question).size(13.5_f32).strong().color(palette.accent_text));
                    ui.add_space(4.0_f32);
                    ui.label(RichText::new(detail).size(11.0_f32).color(palette.text_secondary));
                });

            ui.add_space(10.0_f32);
            ui.horizontal(|ui| {
                let yes_btn = egui::Button::new(
                    RichText::new("Yes (Enter)").size(12.0_f32).strong().color(Color32::WHITE),
                )
                .fill(palette.accent)
                .stroke(Stroke::NONE)
                .rounding(Rounding::same(7.0_f32))
                .min_size(vec2(128.0_f32, 30.0_f32));
                if ui.add(yes_btn).clicked() {
                    yes = true;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let no_btn = egui::Button::new(RichText::new("Cancel (Esc)").size(12.0_f32).color(palette.text_primary))
                        .rounding(Rounding::same(7.0_f32))
                        .min_size(vec2(110.0_f32, 30.0_f32));
                    if ui.add(no_btn).clicked() {
                        no = true;
                    }
                });
            });
        });

    if yes {
        state.pending_fetch_confirm = None;
        action.confirm_fetch = Some(kind);
    } else if no {
        state.pending_fetch_confirm = None;
    }
}


// ---------------------------------------------------------------------------
// 9. Unsaved Changes Prompt Modal (Save / Don't Save / Cancel)
// ---------------------------------------------------------------------------
pub fn draw_unsaved_changes_modal(
    ctx: &egui::Context,
    palette: &Palette,
    file_label: &str,
    state: &mut ModalState,
    action: &mut ModalAction,
) {
    let Some(pending) = state.pending_unsaved_action else {
        return;
    };

    let mut chosen: Option<UnsavedChoice> = None;
    ctx.input(|i| {
        if i.key_pressed(Key::Escape) {
            chosen = Some(UnsavedChoice::Cancel);
        }
    });

    Window::new(crate::ui::i18n::tr("Perubahan Belum Disimpan", "Unsaved Changes"))
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, vec2(0.0_f32, 0.0_f32))
        .fixed_size(vec2(430.0_f32, 0.0_f32))
        .show(ctx, |ui| {
            Frame::none()
                .fill(palette.warning_soft)
                .stroke(Stroke::new(1.2_f32, palette.warning))
                .rounding(Rounding::same(8.0_f32))
                .inner_margin(Margin::same(12.0_f32))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(format!(
                            "{} '{file_label}'?",
                            crate::ui::i18n::tr("Simpan perubahan pada", "Save changes to"),
                        ))
                        .size(13.5_f32)
                        .strong()
                        .color(palette.text_primary),
                    );
                    ui.add_space(4.0_f32);
                    ui.label(
                        RichText::new(crate::ui::i18n::tr(
                            "Jika Anda tidak menyimpan, perubahan terakhir akan hilang.",
                            "If you don't save, your recent changes will be lost.",
                        ))
                        .size(11.0_f32)
                        .color(palette.text_secondary),
                    );
                });

            ui.add_space(10.0_f32);
            ui.horizontal(|ui| {
                let save_btn = egui::Button::new(
                    RichText::new(crate::ui::i18n::tr("Simpan", "Save")).size(12.0_f32).strong().color(Color32::WHITE),
                )
                .fill(palette.accent)
                .stroke(Stroke::NONE)
                .rounding(Rounding::same(7.0_f32))
                .min_size(vec2(96.0_f32, 30.0_f32));
                if ui.add(save_btn).clicked() {
                    chosen = Some(UnsavedChoice::Save);
                }

                let dont_btn = egui::Button::new(
                    RichText::new(crate::ui::i18n::tr("Jangan Simpan", "Don't Save")).size(12.0_f32).strong().color(palette.danger),
                )
                .rounding(Rounding::same(7.0_f32))
                .min_size(vec2(104.0_f32, 30.0_f32));
                if ui.add(dont_btn).clicked() {
                    chosen = Some(UnsavedChoice::DontSave);
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let cancel_btn = egui::Button::new(RichText::new(crate::ui::i18n::tr("Batal", "Cancel")).size(12.0_f32).color(palette.text_primary))
                        .rounding(Rounding::same(7.0_f32))
                        .min_size(vec2(88.0_f32, 30.0_f32));
                    if ui.add(cancel_btn).clicked() {
                        chosen = Some(UnsavedChoice::Cancel);
                    }
                });
            });
        });

    if let Some(c) = chosen {
        state.pending_unsaved_action = None;
        action.unsaved_choice = Some((pending, c));
    }
}


// ---------------------------------------------------------------------------
// 10. Raster Import Downscale Prompt Modal (DEM / Orthophoto / Backdrop)
// ---------------------------------------------------------------------------
pub fn draw_raster_import_options_modal(
    ctx: &egui::Context,
    palette: &Palette,
    state: &mut ModalState,
    action: &mut ModalAction,
) {
    let Some(req) = state.pending_raster_import.as_mut() else {
        return;
    };

    let is_dem = req.kind == RasterImportKind::Dem;
    let title = if is_dem {
        "Opsi Resolusi Import DEM"
    } else {
        "Opsi Resolusi Import Backdrop / Orthophoto"
    };

    let mut do_import = false;
    let mut do_cancel = false;

    ctx.input(|i| {
        if i.key_pressed(Key::Escape) {
            do_cancel = true;
        }
    });

    Window::new(title)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, vec2(0.0_f32, 0.0_f32))
        .fixed_size(vec2(470.0_f32, 0.0_f32))
        .show(ctx, |ui| {
            let file_summary = if req.paths.len() == 1 {
                std::path::Path::new(&req.paths[0])
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| req.paths[0].clone())
            } else {
                format!("{} file terpilih", req.paths.len())
            };
            let dim_str = match req.orig_dims {
                Some((w, h)) => format!(" · Asli: {w} × {h} px"),
                None => String::new(),
            };
            ui.label(
                RichText::new(format!("{file_summary}{dim_str}"))
                    .size(12.5_f32)
                    .strong()
                    .color(palette.text_primary),
            );
            ui.add_space(6.0_f32);

            if is_dem {
                Frame::none()
                    .fill(palette.warning_soft)
                    .stroke(Stroke::new(1.0_f32, palette.warning))
                    .rounding(Rounding::same(7.0_f32))
                    .inner_margin(Margin::same(9.0_f32))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            RichText::new("Perhatian DEM: Downscale mempercepat load & menghemat RAM, tetapi mengurangi kerapatan titik elevasi. Pastikan pilihan resolusi sesuai kebutuhan presisi elevasi proyek Anda.")
                                .size(10.5_f32)
                                .color(palette.text_primary),
                        );
                    });
                ui.add_space(6.0_f32);
            }

            ui.label(RichText::new("Pilih resolusi target:").size(11.5_f32).strong().color(palette.text_secondary));
            ui.add_space(4.0_f32);

            ui.radio_value(
                &mut req.preset,
                RasterScalePreset::Res1080p,
                "Downscale ke 1080p (1920 px) — Rekomendasi (Ringan & Anti-Lag)",
            );
            ui.radio_value(
                &mut req.preset,
                RasterScalePreset::Res2K,
                "Downscale ke 2K (2048 px) — Seimbang",
            );
            ui.radio_value(
                &mut req.preset,
                RasterScalePreset::Res4K,
                "Downscale ke 4K (4096 px) — Detail Tinggi",
            );
            ui.horizontal(|ui| {
                ui.radio_value(&mut req.preset, RasterScalePreset::Custom, "Custom (max px):");
                ui.add_enabled(
                    req.preset == RasterScalePreset::Custom,
                    egui::DragValue::new(&mut req.custom_max_px).speed(64.0).range(512..=16384).suffix(" px"),
                );
            });
            ui.radio_value(
                &mut req.preset,
                RasterScalePreset::Original,
                if is_dem {
                    "Original (Tanpa Downscale — Grid Elevasi Penuh, butuh RAM besar)"
                } else {
                    "Original (Tanpa Downscale — maks GPU 8192 px)"
                },
            );

            ui.add_space(10.0_f32);
            ui.horizontal(|ui| {
                let ok_btn = egui::Button::new(
                    RichText::new("Import Sekarang").size(12.0_f32).strong().color(Color32::WHITE),
                )
                .fill(palette.accent)
                .stroke(Stroke::NONE)
                .rounding(Rounding::same(7.0_f32))
                .min_size(vec2(140.0_f32, 30.0_f32));
                if ui.add(ok_btn).clicked() {
                    do_import = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Cancel (Esc)").size(12.0_f32))
                                .rounding(Rounding::same(7.0_f32))
                                .min_size(vec2(106.0_f32, 30.0_f32)),
                        )
                        .clicked()
                    {
                        do_cancel = true;
                    }
                });
            });
        });

    if do_import {
        if let Some(taken) = state.pending_raster_import.take() {
            let max_dim = match taken.preset {
                RasterScalePreset::Res1080p => Some(1920usize),
                RasterScalePreset::Res2K => Some(2048usize),
                RasterScalePreset::Res4K => Some(4096usize),
                RasterScalePreset::Custom => Some(taken.custom_max_px.clamp(512, 16384) as usize),
                RasterScalePreset::Original => None,
            };
            action.confirm_raster_import = Some((taken.kind, taken.paths, max_dim));
        }
    } else if do_cancel {
        state.pending_raster_import = None;
    }
}


// ---------------------------------------------------------------------------
// 11. QGIS / AutoCAD-Grade Print Layout Studio — Canvas
// ---------------------------------------------------------------------------
fn apply_paper_dims(paper: PaperSize, orient: PaperOrientation, dpi: u32, w: &mut u32, h: &mut u32) {
    if let Some((pw, ph)) = paper.pixels_at_dpi(orient, dpi) {
        *w = pw;
        *h = ph;
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_paper_desk_with_rulers(
    ui: &mut egui::Ui,
    palette: &Palette,
    tex: Option<&egui::TextureHandle>,
    mm_w: f32,
    mm_h: f32,
    sheet_zoom: &mut f32,
    sheet_pan: &mut egui::Vec2,
    move_map_mode: bool,
    on_map_pan: &mut Option<(f64, f64)>,
    on_map_zoom: &mut Option<f64>,
) -> f32 {
    let ruler_sz = 20.0_f32;
    let avail = ui.available_size();
    let (desk_rect, resp) = ui.allocate_exact_size(vec2(avail.x.max(240.0), avail.y.max(220.0)), Sense::click_and_drag());
    let painter = ui.painter_at(desk_rect);

    // Drafting desk / pasteboard background
    let is_dark = palette.canvas_bg.r() < 60;
    let desk_bg = if is_dark { Color32::from_rgb(13, 18, 30) } else { Color32::from_rgb(216, 222, 232) };
    let ruler_bg = if is_dark { Color32::from_rgb(22, 30, 46) } else { Color32::from_rgb(241, 245, 249) };
    painter.rect_filled(desk_rect, Rounding::ZERO, desk_bg);

    let work_rect = egui::Rect::from_min_max(
        pos2(desk_rect.left() + ruler_sz, desk_rect.top() + ruler_sz),
        desk_rect.max,
    );

    // Compute base fit size of the paper sheet inside work_rect
    let aspect = (mm_w / mm_h.max(1.0)).clamp(0.35, 3.0);
    let pad = 28.0_f32;
    let fit_w = (work_rect.width() - pad * 2.0).max(120.0);
    let fit_h = (work_rect.height() - pad * 2.0).max(100.0);
    let (base_w, base_h) = if fit_w / fit_h > aspect {
        (fit_h * aspect, fit_h)
    } else {
        (fit_w, fit_w / aspect)
    };

    // Handle interactive scroll & drag (Zoom-to-Cursor in Paper Space OR Model Space / Map Framing!)
    if resp.hovered() {
        let (scroll, ptr) = ui.input(|i| (i.smooth_scroll_delta.y, i.pointer.hover_pos()));
        if scroll.abs() > 0.05_f32 {
            if move_map_mode {
                let factor = (scroll as f64 * 0.0045_f64).exp().clamp(0.75, 1.35);
                *on_map_zoom = Some(factor);
            } else {
                let old_z = *sheet_zoom;
                let factor = (scroll * 0.0042_f32).exp();
                let new_z = (old_z * factor).clamp(0.35_f32, 6.0_f32);
                if let Some(p) = ptr {
                    let old_center = work_rect.center() + *sheet_pan;
                    let rel = p - old_center;
                    let ratio = new_z / old_z.max(1e-4_f32);
                    *sheet_pan += rel * (1.0_f32 - ratio);
                }
                *sheet_zoom = new_z;
            }
        }
    }
    if resp.dragged() {
        let d = resp.drag_delta();
        // Right or middle mouse button ALWAYS pans the paper smoothly, even in Move Map mode!
        if move_map_mode && resp.dragged_by(egui::PointerButton::Primary) {
            let sw = (base_w * *sheet_zoom).max(100.0) as f64;
            let sh = (base_h * *sheet_zoom).max(100.0) as f64;
            *on_map_pan = Some((-(d.x as f64) / sw, (d.y as f64) / sh));
        } else {
            *sheet_pan += d;
        }
    }
    if resp.double_clicked() {
        *sheet_zoom = 1.0_f32;
        *sheet_pan = egui::Vec2::ZERO;
    }

    let disp_w = base_w * *sheet_zoom;
    let disp_h = base_h * *sheet_zoom;
    let sheet_center = work_rect.center() + *sheet_pan;
    let sheet_rect = egui::Rect::from_center_size(sheet_center, vec2(disp_w, disp_h));

    // Soft paper drop shadow + crisp white sheet
    let work_painter = painter.with_clip_rect(work_rect);
    let shadow_col = Color32::from_rgba_unmultiplied(15, 23, 42, if is_dark { 130 } else { 42 });
    work_painter.rect_filled(sheet_rect.translate(vec2(5.0, 6.0)), Rounding::same(2.0), shadow_col);
    work_painter.rect_filled(sheet_rect, Rounding::ZERO, Color32::WHITE);

    if let Some(t) = tex {
        let uv = egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        work_painter.image(t.id(), sheet_rect, uv, Color32::WHITE);
    }
    let sheet_border = if move_map_mode { palette.accent } else { palette.border_strong };
    work_painter.rect_stroke(sheet_rect, Rounding::ZERO, Stroke::new(if move_map_mode { 1.8_f32 } else { 1.0_f32 }, sheet_border));

    // Top & Left Millimeter Rulers
    let top_ruler = egui::Rect::from_min_max(pos2(desk_rect.left() + ruler_sz, desk_rect.top()), pos2(desk_rect.right(), desk_rect.top() + ruler_sz));
    let left_ruler = egui::Rect::from_min_max(pos2(desk_rect.left(), desk_rect.top() + ruler_sz), pos2(desk_rect.left() + ruler_sz, desk_rect.bottom()));
    let corner_rect = egui::Rect::from_min_size(desk_rect.min, vec2(ruler_sz, ruler_sz));

    painter.rect_filled(top_ruler, Rounding::ZERO, ruler_bg);
    painter.rect_filled(left_ruler, Rounding::ZERO, ruler_bg);
    painter.rect_filled(corner_rect, Rounding::ZERO, ruler_bg);
    painter.line_segment([pos2(desk_rect.left(), desk_rect.top() + ruler_sz), pos2(desk_rect.right(), desk_rect.top() + ruler_sz)], Stroke::new(1.0_f32, palette.border));
    painter.line_segment([pos2(desk_rect.left() + ruler_sz, desk_rect.top()), pos2(desk_rect.left() + ruler_sz, desk_rect.bottom())], Stroke::new(1.0_f32, palette.border));
    painter.text(corner_rect.center(), Align2::CENTER_CENTER, "mm", FontId::proportional(8.5), palette.text_muted);

    let px_per_mm_disp = (disp_w / mm_w.max(1.0)).max(0.1);
    let step_mm = if px_per_mm_disp >= 3.5 { 10.0 } else if px_per_mm_disp >= 1.5 { 25.0 } else if px_per_mm_disp >= 0.7 { 50.0 } else { 100.0 };

    let top_p = painter.with_clip_rect(top_ruler);
    let mut x_mm = 0.0_f32;
    while x_mm <= mm_w + 0.1 {
        let sx = sheet_rect.left() + x_mm * px_per_mm_disp;
        top_p.line_segment([pos2(sx, top_ruler.bottom() - 6.0), pos2(sx, top_ruler.bottom())], Stroke::new(1.0_f32, palette.text_secondary));
        top_p.text(pos2(sx + 2.0, top_ruler.top() + 2.0), Align2::LEFT_TOP, format!("{x_mm:.0}"), FontId::monospace(8.5), palette.text_secondary);
        x_mm += step_mm;
    }

    let left_p = painter.with_clip_rect(left_ruler);
    let mut y_mm = 0.0_f32;
    while y_mm <= mm_h + 0.1 {
        let sy = sheet_rect.top() + y_mm * px_per_mm_disp;
        left_p.line_segment([pos2(left_ruler.right() - 6.0, sy), pos2(left_ruler.right(), sy)], Stroke::new(1.0_f32, palette.text_secondary));
        left_p.text(pos2(left_ruler.left() + 2.0, sy + 1.0), Align2::LEFT_TOP, format!("{y_mm:.0}"), FontId::monospace(8.0), palette.text_secondary);
        y_mm += step_mm;
    }

    disp_w * ui.ctx().pixels_per_point()
}

#[allow(clippy::too_many_arguments)]
pub fn draw_export_canvas_modal(
    ctx: &egui::Context,
    palette: &Palette,
    legend_active: bool,
    has_results: bool,
    is_3d: bool,
    rotation_deg: f64,
    viewport_aspect: f32,
    state: &mut ModalState,
    action: &mut ModalAction,
) {
    if !state.show_export_canvas {
        return;
    }

    let mut close_win = false;
    let mut do_export = false;
    let mut refresh_immediate = state.canvas_preview_tex.is_none();
    let mut refresh_debounced = false;
    if state.export_studio_tab > 1 {
        state.export_studio_tab = 0;
    }

    let mut render_studio = |vctx: &egui::Context| {
        if vctx.input(|i| i.viewport().close_requested() || i.key_pressed(Key::Escape)) {
            close_win = true;
        }

        // 1. Clean Top Studio Toolbar
        #[cfg(target_os = "android")]
        let top_h = 74.0_f32;
        #[cfg(not(target_os = "android"))]
        let top_h = 44.0_f32;
        #[cfg(target_os = "android")]
        let top_margin = Margin { left: 12.0, right: 12.0, top: 32.0, bottom: 6.0 };
        #[cfg(not(target_os = "android"))]
        let top_margin = Margin::symmetric(12.0, 6.0);

        egui::TopBottomPanel::top("print_studio_canvas_top")
            .exact_height(top_h)
            .frame(Frame::none().fill(palette.panel_bg).stroke(Stroke::new(1.0_f32, palette.border)).inner_margin(top_margin))
            .show(vctx, |ui| {
                ui.horizontal_centered(|ui| {
                    #[cfg(target_os = "android")]
                    {
                        if ui.add(
                            egui::Button::new(RichText::new("← Tutup").size(12.0).strong().color(palette.text_primary))
                                .fill(palette.surface_bg)
                                .stroke(Stroke::new(1.0_f32, palette.border_strong))
                                .rounding(Rounding::same(6.0))
                                .min_size(vec2(76.0, 28.0)),
                        ).clicked() {
                            close_win = true;
                        }
                        ui.separator();
                    }
                    let mode_txt = if is_3d {
                        "3D Viewport"
                    } else if rotation_deg.abs() > 0.1 {
                        "2D Rotated"
                    } else {
                        "Gambar 2D"
                    };
                    Frame::none()
                        .fill(palette.accent_soft)
                        .stroke(Stroke::new(1.0_f32, palette.accent))
                        .rounding(Rounding::same(5.0))
                        .inner_margin(Margin::symmetric(7.0, 2.0))
                        .show(ui, |ui| {
                            ui.label(RichText::new(mode_txt).size(11.0).strong().color(palette.accent_text));
                        });
                    ui.separator();

                    // Paper Zoom Controls (with quick inspection levels + auto-HD sharpening!)
                    if ui.small_button("Fit").on_hover_text("Paskan kertas ke layar (Dobel-klik meja)").clicked() {
                        state.export_sheet_zoom = 1.0_f32;
                        state.export_sheet_pan = egui::Vec2::ZERO;
                    }
                    if ui.small_button("200%").on_hover_text("Zoom 200% (otomatis pertajam HD)").clicked() {
                        state.export_sheet_zoom = 2.0_f32;
                    }
                    if ui.small_button("−").clicked() { state.export_sheet_zoom = (state.export_sheet_zoom / 1.25).clamp(0.35, 6.0); }
                    ui.label(RichText::new(format!("{:.0}%", state.export_sheet_zoom * 100.0)).monospace().size(11.0));
                    if ui.small_button("+").clicked() { state.export_sheet_zoom = (state.export_sheet_zoom * 1.25).clamp(0.35, 6.0); }

                    if !is_3d {
                        ui.separator();
                        ui.selectable_value(&mut state.export_move_map_mode, false, "Geser Kertas")
                            .on_hover_text("Scroll: Zoom kertas di kursor · Drag: Geser kertas");
                        ui.selectable_value(&mut state.export_move_map_mode, true, "Atur Framing")
                            .on_hover_text("Drag kiri: Geser posisi gambar dalam bingkai · Scroll: Zoom isi gambar · Drag kanan: Geser kertas");
                        if (state.export_canvas_opts.map_pan_x_frac.abs() > 1e-4
                            || state.export_canvas_opts.map_pan_y_frac.abs() > 1e-4
                            || (state.export_canvas_opts.map_zoom_mult - 1.0).abs() > 1e-3)
                            && ui.small_button("Reset Framing").clicked()
                        {
                            state.export_canvas_opts.map_pan_x_frac = 0.0;
                            state.export_canvas_opts.map_pan_y_frac = 0.0;
                            state.export_canvas_opts.map_zoom_mult = 1.0;
                            refresh_immediate = true;
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let is_exporting = state.export_busy_label.is_some();
                        let cta = match state.export_canvas_opts.format {
                            ExportFormat::Pdf => "Export PDF...",
                            ExportFormat::Png => "Export PNG...",
                            ExportFormat::Jpeg => "Export JPEG...",
                        };
                        if ui.add_enabled(
                            !is_exporting,
                            egui::Button::new(RichText::new(cta).size(12.0).strong().color(Color32::WHITE))
                                .fill(palette.accent)
                                .stroke(Stroke::NONE)
                                .rounding(Rounding::same(6.0))
                                .min_size(vec2(126.0, 28.0)),
                        ).clicked() {
                            do_export = true;
                        }
                        if let Some(busy) = &state.export_busy_label {
                            ui.add_space(6.0);
                            ui.spinner();
                            ui.label(RichText::new(busy).size(11.0).strong().color(palette.accent_text));
                        } else if let Some(saved_path) = state.last_exported_path.clone() {
                            ui.add_space(6.0);
                            if ui.small_button("✕").on_hover_text("Tutup notifikasi").clicked() {
                                state.last_exported_path = None;
                            }
                            if ui.small_button("Buka Folder").on_hover_text(&saved_path).clicked() {
                                open_exported_path(&saved_path, true);
                            }
                            if ui.small_button("Buka File").on_hover_text(&saved_path).clicked() {
                                open_exported_path(&saved_path, false);
                            }
                            ui.label(RichText::new("✓ Tersimpan").size(11.0).strong().color(palette.success));
                        }
                        ui.add_space(4.0);
                        ui.selectable_value(&mut state.export_canvas_opts.format, ExportFormat::Jpeg, "JPEG");
                        ui.selectable_value(&mut state.export_canvas_opts.format, ExportFormat::Png, "PNG");
                        ui.selectable_value(&mut state.export_canvas_opts.format, ExportFormat::Pdf, "PDF");
                    });
                });
            });

        // 2. Bottom Status Bar
        let (mm_w, mm_h) = state.export_canvas_opts.paper_size.dims_mm(
            state.export_canvas_opts.orientation,
            state.export_canvas_opts.width,
            state.export_canvas_opts.height,
            state.export_canvas_opts.dpi,
        );
        egui::TopBottomPanel::bottom("print_studio_canvas_status")
            .exact_height(26.0_f32)
            .frame(Frame::none().fill(palette.panel_bg).stroke(Stroke::new(1.0_f32, palette.border)).inner_margin(Margin::symmetric(12.0, 3.0)))
            .show(vctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let orient_s = match state.export_canvas_opts.orientation {
                        PaperOrientation::Landscape => "Landscape",
                        PaperOrientation::Portrait => "Portrait",
                    };
                    ui.label(
                        RichText::new(format!(
                            "Kertas: {:?} {orient_s} ({mm_w:.0} × {mm_h:.0} mm)  ·  Export: {} × {} px @ {} DPI  ·  Margin: {:.0} mm",
                            state.export_canvas_opts.paper_size,
                            state.export_canvas_opts.width,
                            state.export_canvas_opts.height,
                            state.export_canvas_opts.dpi,
                            state.export_canvas_opts.margin_mm,
                        ))
                        .size(10.5)
                        .color(palette.text_secondary),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let status_s = if state.canvas_preview_busy || state.canvas_preview_dirty_at.is_some() {
                            format!("Merender preview HD ({} px)...", state.export_canvas_desired_w)
                        } else if let Some(t) = &state.canvas_preview_tex {
                            let sz = t.size();
                            format!("Preview HD: {}×{} px · {} ms", sz[0], sz[1], state.export_last_render_ms)
                        } else {
                            format!("Preview rendered in {} ms", state.export_last_render_ms)
                        };
                        if state.canvas_preview_busy {
                            ui.spinner();
                        }
                        ui.label(RichText::new(status_s).size(10.0).color(palette.text_muted));
                    });
                });
            });

        // 3. Right Inspector Panel (Intuitive 2-Tab Layout + 1-Click Quick Presets!)
        egui::SidePanel::right("print_studio_canvas_inspector")
            .resizable(true)
            .default_width(320.0_f32)
            .width_range(280.0_f32..=410.0_f32)
            .frame(Frame::none().fill(palette.panel_bg).stroke(Stroke::new(1.0_f32, palette.border)).inner_margin(Margin::same(11.0)))
            .show(vctx, |ui| {
                // 1-Click Presets Bar
                ui.label(RichText::new("Preset Cepat").size(10.5).strong().color(palette.text_secondary));
                ui.add_space(2.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                    let o = &mut state.export_canvas_opts;
                    if ui.small_button("DED A3 · 300").on_hover_text("Gambar Teknis Kop DED ukuran A3 Landscape 300 DPI").clicked() {
                        o.template = LayoutTemplate::EngineeringKop;
                        o.paper_size = PaperSize::A3;
                        o.orientation = PaperOrientation::Landscape;
                        o.dpi = 300;
                        o.theme = ExportTheme::LightPaper;
                        o.show_coord_frame = false;
                        apply_paper_dims(o.paper_size, o.orientation, o.dpi, &mut o.width, &mut o.height);
                        refresh_immediate = true;
                    }
                    if ui.small_button("DED A4 · 300").on_hover_text("Gambar Teknis Kop DED ukuran A4 Landscape 300 DPI").clicked() {
                        o.template = LayoutTemplate::EngineeringKop;
                        o.paper_size = PaperSize::A4;
                        o.orientation = PaperOrientation::Landscape;
                        o.dpi = 300;
                        o.theme = ExportTheme::LightPaper;
                        o.show_coord_frame = false;
                        apply_paper_dims(o.paper_size, o.orientation, o.dpi, &mut o.width, &mut o.height);
                        refresh_immediate = true;
                    }
                    if ui.small_button("Ultra 600 DPI").on_hover_text("Resolusi cetak ultra tajam 600 DPI").clicked() {
                        o.dpi = 600;
                        apply_paper_dims(o.paper_size, o.orientation, o.dpi, &mut o.width, &mut o.height);
                        refresh_immediate = true;
                    }
                    if ui.small_button("Lembar Bersih").on_hover_text("Tampilan penuh tanpa kop gambar").clicked() {
                        o.template = LayoutTemplate::CleanMap;
                        refresh_immediate = true;
                    }
                });
                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    ui.selectable_value(&mut state.export_studio_tab, 0, crate::ui::i18n::tr("Layout & Konten", "Layout & Content"));
                    ui.selectable_value(&mut state.export_studio_tab, 1, crate::ui::i18n::tr("Identitas Kop", "Title Block (Kop)"));
                });
                ui.separator();

                ScrollArea::vertical().id_salt("exp_canvas_insp_scroll").auto_shrink([false, false]).show(ui, |ui| {
                    let o = &mut state.export_canvas_opts;
                    if state.export_studio_tab == 0 {
                        // A. Layout Mode (Only 2 crisp modes: Gambar Teknis DED & Lembar Bersih)
                        ui.label(RichText::new("Mode Lembar").size(11.5).strong().color(palette.text_primary));
                        ui.add_space(3.0);
                        ui.horizontal(|ui| {
                            for &tpl in LayoutTemplate::all() {
                                if ui.selectable_value(&mut o.template, tpl, tpl.label()).changed() {
                                    refresh_immediate = true;
                                }
                            }
                        });
                        ui.add_space(7.0);
                        ui.separator();
                        ui.add_space(4.0);

                        // B. Paper Size, Orientation & Flexible DPI (up to 1200 DPI!)
                        ui.label(RichText::new("Kertas & Resolusi (DPI)").size(11.5).strong().color(palette.text_primary));
                        ui.add_space(3.0);
                        let prev_paper = o.paper_size;
                        egui::ComboBox::from_id_salt("ps_paper_cb")
                            .width(284.0)
                            .selected_text(o.paper_size.label())
                            .show_ui(ui, |ui| {
                                for &ps in PaperSize::all() {
                                    ui.selectable_value(&mut o.paper_size, ps, ps.label());
                                }
                            });
                        if o.paper_size != prev_paper {
                            apply_paper_dims(o.paper_size, o.orientation, o.dpi, &mut o.width, &mut o.height);
                            refresh_immediate = true;
                        }
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            let prev_or = o.orientation;
                            ui.selectable_value(&mut o.orientation, PaperOrientation::Landscape, "Landscape");
                            ui.selectable_value(&mut o.orientation, PaperOrientation::Portrait, "Portrait");
                            if o.orientation != prev_or {
                                apply_paper_dims(o.paper_size, o.orientation, o.dpi, &mut o.width, &mut o.height);
                                refresh_immediate = true;
                            }
                            if ui.small_button("Match Screen").clicked() {
                                o.paper_size = PaperSize::Custom;
                                let asp = viewport_aspect.clamp(0.5, 3.0);
                                o.height = ((o.width as f32) / asp).round().clamp(480.0, MAX_EXPORT_DIM as f32) as u32;
                                refresh_immediate = true;
                            }
                        });
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                            ui.label(RichText::new("DPI:").size(11.0));
                            for d in [150u32, 200u32, 300u32, 450u32, 600u32] {
                                if ui.selectable_value(&mut o.dpi, d, format!("{d}")).changed() {
                                    apply_paper_dims(o.paper_size, o.orientation, o.dpi, &mut o.width, &mut o.height);
                                    refresh_immediate = true;
                                }
                            }
                            if ui.add(
                                egui::DragValue::new(&mut o.dpi)
                                    .speed(10.0)
                                    .range(MIN_EXPORT_DPI..=MAX_EXPORT_DPI)
                                    .suffix(" dpi"),
                            )
                            .on_hover_text("Ketik atau geser DPI bebas (72 – 1200 DPI)")
                            .changed()
                            {
                                apply_paper_dims(o.paper_size, o.orientation, o.dpi, &mut o.width, &mut o.height);
                                refresh_debounced = true;
                            }
                        });
                        if o.paper_size == PaperSize::Custom {
                            ui.horizontal(|ui| {
                                if ui.add(egui::DragValue::new(&mut o.width).speed(64.0).range(640..=MAX_EXPORT_DIM).prefix("W: ").suffix(" px")).changed() { refresh_debounced = true; }
                                if ui.add(egui::DragValue::new(&mut o.height).speed(64.0).range(480..=MAX_EXPORT_DIM).prefix("H: ").suffix(" px")).changed() { refresh_debounced = true; }
                            });
                        }
                        ui.add_space(3.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Margin:").size(11.0));
                            if ui.add(egui::Slider::new(&mut o.margin_mm, 0.0_f32..=25.0_f32).suffix(" mm")).changed() {
                                refresh_debounced = true;
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Tema:").size(11.0));
                            if ui.selectable_value(&mut o.theme, ExportTheme::LightPaper, "Kertas Putih").changed() { refresh_immediate = true; }
                            if ui.selectable_value(&mut o.theme, ExportTheme::MatchApp, "Ikuti App").changed() { refresh_immediate = true; }
                        });

                        ui.add_space(7.0);
                        ui.separator();
                        ui.add_space(4.0);

                        // C. Visible Components & Technical Panels (Every single toggle renders visibly!)
                        ui.label(RichText::new(crate::ui::i18n::tr("Komponen Gambar", "Sheet Components")).size(11.5).strong().color(palette.text_primary));
                        ui.add_space(2.0);
                        if !is_3d && ui.checkbox(&mut o.use_viewport_extent, crate::ui::i18n::tr("Sesuai Area Zoom Kanvas", "Match Canvas Zoom Extent")).changed() { refresh_immediate = true; }
                        if ui.checkbox(&mut o.include_legend, if legend_active { crate::ui::i18n::tr("Keterangan & Simbol (Simbologi ON)", "Legend & Symbols (Symbology ON)") } else { crate::ui::i18n::tr("Keterangan & Simbol Teknis", "Legend & Technical Symbols") }).changed() { refresh_immediate = true; }
                        if ui.checkbox(&mut o.include_model_summary, crate::ui::i18n::tr("Data Teknis / Ringkasan Model", "Model Summary (KPI Cards)")).changed() { refresh_immediate = true; }
                        ui.horizontal(|ui| {
                            if ui.checkbox(&mut o.include_summary, crate::ui::i18n::tr("Ringkasan Hidraulis (Summary)", "Hydraulic Summary")).changed() { refresh_immediate = true; }
                            if !has_results {
                                ui.label(RichText::new(crate::ui::i18n::tr("(belum Run)", "(not run)")).size(10.0).color(palette.warning));
                            }
                        });
                        if ui.checkbox(&mut o.show_north_arrow, crate::ui::i18n::tr("Arah Utara (North Arrow)", "North Arrow")).changed() { refresh_immediate = true; }
                        if !is_3d && ui.checkbox(&mut o.show_scale_bar, crate::ui::i18n::tr("Skala Batang (Scale Bar)", "Scale Bar")).changed() { refresh_immediate = true; }
                        if !is_3d && ui.checkbox(&mut o.show_coord_frame, crate::ui::i18n::tr("Grid Koordinat Tepi (Opsional)", "Coordinate Border Grid")).changed() { refresh_immediate = true; }
                        if ui.checkbox(&mut o.include_background, crate::ui::i18n::tr("Backdrop / DEM Aktif", "Active Backdrop / DEM")).changed() { refresh_immediate = true; }
                        if ui.checkbox(&mut o.show_zones, crate::ui::i18n::tr("Hydraulic Zones (Res / Tank / Valve)", "Hydraulic Zones (Res / Tank / Valve)")).changed() { refresh_immediate = true; }
                        if ui.checkbox(&mut o.avoid_label_overlap, crate::ui::i18n::tr("Cegah Label Menumpuk", "Avoid Overlapping Labels")).changed() { refresh_immediate = true; }

                        ui.add_space(7.0);
                        ui.separator();
                        ui.add_space(4.0);

                        // D. Text & Symbol Scale
                        ui.label(RichText::new(crate::ui::i18n::tr("Skala Teks & Simbol", "Text & Symbol Scale")).size(11.5).strong().color(palette.text_primary));
                        ui.add_space(3.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(crate::ui::i18n::tr("Label Peta:", "Map Labels:")).size(11.0));
                            if ui.add(egui::Slider::new(&mut o.label_scale, 0.35_f32..=3.5_f32).suffix("x")).changed() { refresh_debounced = true; }
                        });
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(crate::ui::i18n::tr("Teks Keterangan:", "Annotation Text:")).size(11.0));
                            if ui.add(egui::Slider::new(&mut o.info_text_scale, 0.6_f32..=1.8_f32).suffix("x"))
                                .on_hover_text(crate::ui::i18n::tr(
                                    "Ukuran teks Hydraulic Summary, Model Summary, Legend & Kop",
                                    "Text size for Hydraulic Summary, Model Summary, Legend & Kop sections",
                                ))
                                .changed()
                            {
                                refresh_debounced = true;
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(crate::ui::i18n::tr("Node/Pipa:", "Nodes/Pipes:")).size(11.0));
                            if ui.add(egui::Slider::new(&mut o.symbol_scale, 0.25_f32..=3.5_f32).suffix("x")).changed() { refresh_debounced = true; }
                        });
                    } else {
                        // Tab 1: Formal DED Title Block Metadata
                        ui.label(RichText::new(crate::ui::i18n::tr("Kop Gambar Teknis (DED / SNI)", "Engineering Title Block (DED / ISO)")).size(11.5).strong().color(palette.text_primary));
                        ui.label(RichText::new(crate::ui::i18n::tr("Diisi langsung ke blok judul standar gambar kerja di sisi kanan lembar.", "Populates the technical title block on the right side of the sheet.")).size(10.0).color(palette.text_muted));
                        ui.add_space(6.0);

                        ui.label(RichText::new(crate::ui::i18n::tr("Judul Gambar (kosong = nama proyek):", "Drawing Title (blank = project name):")).size(10.5).color(palette.text_secondary));
                        if ui.add(egui::TextEdit::singleline(&mut o.drawing_title).hint_text(crate::ui::i18n::tr("Otomatis nama proyek...", "Auto project name...")).desired_width(f32::INFINITY)).changed() { refresh_debounced = true; }
                        ui.add_space(5.0);

                        ui.label(RichText::new(crate::ui::i18n::tr("Instansi / Nama Pekerjaan:", "Agency / Project Subtitle:")).size(10.5).color(palette.text_secondary));
                        if ui.add(egui::TextEdit::singleline(&mut o.subtitle_agency).desired_width(f32::INFINITY)).changed() { refresh_debounced = true; }
                        ui.add_space(5.0);

                        ui.label(RichText::new(crate::ui::i18n::tr("Digambar Oleh:", "Drawn By:")).size(10.5).color(palette.text_secondary));
                        if ui.add(egui::TextEdit::singleline(&mut o.drawn_by).desired_width(f32::INFINITY)).changed() { refresh_debounced = true; }
                        ui.add_space(5.0);

                        ui.label(RichText::new(crate::ui::i18n::tr("Diperiksa / Disetujui:", "Checked / Approved By:")).size(10.5).color(palette.text_secondary));
                        if ui.add(egui::TextEdit::singleline(&mut o.checked_by).hint_text(crate::ui::i18n::tr("Nama pemeriksa / konsultan...", "Reviewer / consultant...")).desired_width(f32::INFINITY)).changed() { refresh_debounced = true; }
                        ui.add_space(5.0);

                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(RichText::new(crate::ui::i18n::tr("Revisi:", "Revision:")).size(10.5).color(palette.text_secondary));
                                if ui.add(egui::TextEdit::singleline(&mut o.revision).desired_width(88.0)).changed() { refresh_debounced = true; }
                            });
                            ui.add_space(10.0);
                            ui.vertical(|ui| {
                                ui.label(RichText::new(crate::ui::i18n::tr("Nomor Lembar:", "Sheet No:")).size(10.5).color(palette.text_secondary));
                                if ui.add(egui::TextEdit::singleline(&mut o.sheet_no).desired_width(120.0)).changed() { refresh_debounced = true; }
                            });
                        });

                        ui.add_space(8.0);
                        ui.separator();
                        ui.add_space(5.0);
                        ui.label(RichText::new(crate::ui::i18n::tr("Ukuran Teks Komponen Kop", "Title Block Text Sizes")).size(11.5).strong().color(palette.text_primary));
                        ui.add_space(3.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(crate::ui::i18n::tr("Judul:", "Title:")).size(11.0));
                            if ui.add(egui::Slider::new(&mut o.kop_title_scale, 0.6_f32..=2.0_f32).suffix("x")).changed() {
                                refresh_debounced = true;
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(crate::ui::i18n::tr("Subjudul / Instansi:", "Subtitle / Agency:")).size(11.0));
                            if ui.add(egui::Slider::new(&mut o.kop_subtitle_scale, 0.6_f32..=2.0_f32).suffix("x")).changed() {
                                refresh_debounced = true;
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(crate::ui::i18n::tr("Nomor & Info Bawah:", "Bottom Info & Sheet No:")).size(11.0));
                            if ui.add(egui::Slider::new(&mut o.kop_meta_scale, 0.6_f32..=2.0_f32).suffix("x"))
                                .on_hover_text(crate::ui::i18n::tr(
                                    "Ukuran teks Digambar, Diperiksa, Skala, Satuan, Revisi, Kertas & No. Lembar",
                                    "Text size for Drawn By, Checked By, Scale, Units, Revision, Paper & Sheet No",
                                ))
                                .changed()
                            {
                                refresh_debounced = true;
                            }
                        });
                    }
                });
            });

        // 4. Center Paper Space Desk (Zoom-to-Cursor + Auto-Sharpening HD Preview!)
        egui::CentralPanel::default()
            .frame(Frame::none())
            .show(vctx, |ui| {
                let mut map_pan_delta = None;
                let mut map_zoom_factor = None;
                let disp_w_phys = draw_paper_desk_with_rulers(
                    ui,
                    palette,
                    state.canvas_preview_tex.as_ref(),
                    mm_w,
                    mm_h,
                    &mut state.export_sheet_zoom,
                    &mut state.export_sheet_pan,
                    !is_3d && state.export_move_map_mode,
                    &mut map_pan_delta,
                    &mut map_zoom_factor,
                );
                // Adaptive HD preview target: automatically sharpens up to 4096 px (or full export width) when zooming in!
                let max_prev_w = state.export_canvas_opts.width.clamp(640, 4096);
                let min_prev_w = 1600u32.min(max_prev_w);
                let desired_w = ((disp_w_phys * 1.15_f32).ceil() as u32).clamp(min_prev_w, max_prev_w);
                state.export_canvas_desired_w = desired_w;
                if state.export_canvas_rendered_w > 0
                    && desired_w > (state.export_canvas_rendered_w.saturating_mul(114) / 100)
                    && state.canvas_preview_dirty_at.is_none()
                {
                    refresh_debounced = true;
                }

                if let Some((dx, dy)) = map_pan_delta {
                    let z = state.export_canvas_opts.map_zoom_mult.max(0.15);
                    state.export_canvas_opts.map_pan_x_frac += dx / z;
                    state.export_canvas_opts.map_pan_y_frac += dy / z;
                    refresh_debounced = true;
                }
                if let Some(zf) = map_zoom_factor {
                    state.export_canvas_opts.map_zoom_mult = (state.export_canvas_opts.map_zoom_mult * zf).clamp(0.15, 12.0);
                    refresh_debounced = true;
                }
            });
    };

    #[cfg(not(target_os = "android"))]
    {
        let vp_id = egui::ViewportId::from_hash_of("waterust_print_studio_canvas");
        let mut vp_builder = egui::ViewportBuilder::default()
            .with_title("WateRust Net — Print Layout Studio")
            .with_inner_size([1240.0_f32, 760.0_f32])
            .with_min_inner_size([900.0_f32, 560.0_f32])
            .with_resizable(true)
            .with_maximize_button(true)
            .with_minimize_button(false)
            .with_close_button(true);
        if let Some(ico) = crate::ui::icons::load_window_icon() {
            vp_builder = vp_builder.with_icon(std::sync::Arc::new(ico));
        }
        ctx.show_viewport_immediate(vp_id, vp_builder, |vctx, _class| {
            render_studio(vctx);
        });
    }
    #[cfg(target_os = "android")]
    {
        render_studio(ctx);
    }

    if close_win {
        state.show_export_canvas = false;
        state.canvas_preview_dirty_at = None;
    } else if refresh_immediate {
        state.canvas_preview_dirty_at = None;
        action.refresh_canvas_preview = true;
    } else if refresh_debounced {
        state.canvas_preview_dirty_at = Some(std::time::Instant::now());
        ctx.request_repaint_after(std::time::Duration::from_millis(120));
    }
    if do_export {
        // Keep Print Studio open so user can cancel Save Dialog or export multiple formats cleanly!
        action.execute_export_canvas = true;
    }
}

// ---------------------------------------------------------------------------
// 12. QGIS / AutoCAD-Grade Print Layout Studio — EGL / HGL Profile
// ---------------------------------------------------------------------------
pub fn draw_export_profile_modal(
    ctx: &egui::Context,
    palette: &Palette,
    profile_opts: &mut ProfileDisplayOptions,
    state: &mut ModalState,
    action: &mut ModalAction,
) {
    if !state.show_export_profile {
        return;
    }

    let mut close_win = false;
    let mut do_export = false;
    let mut refresh_immediate = state.profile_preview_tex.is_none();
    let mut refresh_debounced = false;

    let mut render_prof_studio = |vctx: &egui::Context| {
        if vctx.input(|i| i.viewport().close_requested() || i.key_pressed(Key::Escape)) {
            close_win = true;
        }

        #[cfg(target_os = "android")]
        let top_h = 72.0_f32;
        #[cfg(not(target_os = "android"))]
        let top_h = 42.0_f32;
        #[cfg(target_os = "android")]
        let top_margin = Margin { left: 12.0, right: 12.0, top: 32.0, bottom: 6.0 };
        #[cfg(not(target_os = "android"))]
        let top_margin = Margin::symmetric(12.0, 6.0);

        egui::TopBottomPanel::top("print_studio_prof_top")
            .exact_height(top_h)
            .frame(Frame::none().fill(palette.panel_bg).stroke(Stroke::new(1.0_f32, palette.border)).inner_margin(top_margin))
            .show(vctx, |ui| {
                ui.horizontal_centered(|ui| {
                    #[cfg(target_os = "android")]
                    {
                        if ui.add(
                            egui::Button::new(RichText::new("← Tutup").size(12.0).strong().color(palette.text_primary))
                                .fill(palette.surface_bg)
                                .stroke(Stroke::new(1.0_f32, palette.border_strong))
                                .rounding(Rounding::same(6.0))
                                .min_size(vec2(76.0, 28.0)),
                        ).clicked() {
                            close_win = true;
                        }
                        ui.separator();
                    }
                    Frame::none()
                        .fill(palette.accent_soft)
                        .stroke(Stroke::new(1.0_f32, palette.accent))
                        .rounding(Rounding::same(5.0))
                        .inner_margin(Margin::symmetric(7.0, 2.0))
                        .show(ui, |ui| {
                            ui.label(RichText::new("EGL / HGL Profile").size(11.0).strong().color(palette.accent_text));
                        });
                    ui.separator();
                    if ui.small_button("Fit").clicked() {
                        state.export_sheet_zoom = 1.0_f32;
                        state.export_sheet_pan = egui::Vec2::ZERO;
                    }
                    if ui.small_button("200%").clicked() {
                        state.export_sheet_zoom = 2.0_f32;
                    }
                    if ui.small_button("−").clicked() { state.export_sheet_zoom = (state.export_sheet_zoom / 1.25).clamp(0.35, 6.0); }
                    ui.label(RichText::new(format!("{:.0}%", state.export_sheet_zoom * 100.0)).monospace().size(11.0));
                    if ui.small_button("+").clicked() { state.export_sheet_zoom = (state.export_sheet_zoom * 1.25).clamp(0.35, 6.0); }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let is_exporting = state.export_busy_label.is_some();
                        let cta = match state.export_profile_opts.format {
                            ExportFormat::Pdf => "Export PDF...",
                            ExportFormat::Png => "Export PNG...",
                            ExportFormat::Jpeg => "Export JPEG...",
                        };
                        if ui.add_enabled(
                            !is_exporting,
                            egui::Button::new(RichText::new(cta).size(12.0).strong().color(Color32::WHITE))
                                .fill(palette.accent)
                                .stroke(Stroke::NONE)
                                .rounding(Rounding::same(6.0))
                                .min_size(vec2(124.0, 28.0)),
                        ).clicked() {
                            do_export = true;
                        }
                        if let Some(busy) = &state.export_busy_label {
                            ui.add_space(6.0);
                            ui.spinner();
                            ui.label(RichText::new(busy).size(11.0).strong().color(palette.accent_text));
                        } else if let Some(saved_path) = state.last_exported_path.clone() {
                            ui.add_space(6.0);
                            if ui.small_button("✕").on_hover_text("Tutup notifikasi").clicked() {
                                state.last_exported_path = None;
                            }
                            if ui.small_button("Buka Folder").on_hover_text(&saved_path).clicked() {
                                open_exported_path(&saved_path, true);
                            }
                            if ui.small_button("Buka File").on_hover_text(&saved_path).clicked() {
                                open_exported_path(&saved_path, false);
                            }
                            ui.label(RichText::new("✓ Tersimpan").size(11.0).strong().color(palette.success));
                        }
                        ui.add_space(4.0);
                        ui.selectable_value(&mut state.export_profile_opts.format, ExportFormat::Jpeg, "JPEG");
                        ui.selectable_value(&mut state.export_profile_opts.format, ExportFormat::Png, "PNG");
                        ui.selectable_value(&mut state.export_profile_opts.format, ExportFormat::Pdf, "PDF");
                    });
                });
            });

        let (mm_w, mm_h) = state.export_profile_opts.paper_size.dims_mm(
            state.export_profile_opts.orientation,
            state.export_profile_opts.width,
            state.export_profile_opts.height,
            state.export_profile_opts.dpi,
        );
        egui::TopBottomPanel::bottom("print_studio_prof_status")
            .exact_height(26.0_f32)
            .frame(Frame::none().fill(palette.panel_bg).stroke(Stroke::new(1.0_f32, palette.border)).inner_margin(Margin::symmetric(12.0, 3.0)))
            .show(vctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "Kertas: {:?} ({mm_w:.0} × {mm_h:.0} mm)  ·  Output: {} × {} px @ {} DPI  ·  Margin: {:.0} mm",
                            state.export_profile_opts.paper_size,
                            state.export_profile_opts.width,
                            state.export_profile_opts.height,
                            state.export_profile_opts.dpi,
                            state.export_profile_opts.margin_mm,
                        ))
                        .size(10.5)
                        .color(palette.text_secondary),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(format!("Render: {} ms", state.export_last_render_ms)).size(10.0).color(palette.text_muted));
                    });
                });
            });

        egui::SidePanel::right("print_studio_prof_inspector")
            .resizable(true)
            .default_width(305.0_f32)
            .width_range(265.0_f32..=390.0_f32)
            .frame(Frame::none().fill(palette.panel_bg).stroke(Stroke::new(1.0_f32, palette.border)).inner_margin(Margin::same(11.0)))
            .show(vctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut state.export_studio_tab, 0, "Page");
                    ui.selectable_value(&mut state.export_studio_tab, 1, "Profile");
                    ui.selectable_value(&mut state.export_studio_tab, 2, "Kop / Info");
                });
                ui.separator();

                ScrollArea::vertical().id_salt("exp_prof_insp_scroll").auto_shrink([false, false]).show(ui, |ui| {
                    let o = &mut state.export_profile_opts;
                    match state.export_studio_tab {
                        0 => {
                            ui.label(RichText::new("Ukuran Kertas & DPI").size(11.5).strong().color(palette.text_primary));
                            ui.add_space(3.0);
                            let prev_paper = o.paper_size;
                            egui::ComboBox::from_id_salt("ps_prof_paper_cb")
                                .width(272.0)
                                .selected_text(o.paper_size.label())
                                .show_ui(ui, |ui| {
                                    for &ps in PaperSize::all() {
                                        ui.selectable_value(&mut o.paper_size, ps, ps.label());
                                    }
                                });
                            if o.paper_size != prev_paper {
                                apply_paper_dims(o.paper_size, o.orientation, o.dpi, &mut o.width, &mut o.height);
                                refresh_immediate = true;
                            }
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                let prev_or = o.orientation;
                                ui.selectable_value(&mut o.orientation, PaperOrientation::Landscape, "Landscape");
                                ui.selectable_value(&mut o.orientation, PaperOrientation::Portrait, "Portrait");
                                if o.orientation != prev_or {
                                    apply_paper_dims(o.paper_size, o.orientation, o.dpi, &mut o.width, &mut o.height);
                                    refresh_immediate = true;
                                }
                            });
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                                ui.label(RichText::new("DPI:").size(11.0));
                                for d in [150u32, 200u32, 300u32, 450u32, 600u32] {
                                    if ui.selectable_value(&mut o.dpi, d, format!("{d}")).changed() {
                                        apply_paper_dims(o.paper_size, o.orientation, o.dpi, &mut o.width, &mut o.height);
                                        refresh_immediate = true;
                                    }
                                }
                                if ui.add(
                                    egui::DragValue::new(&mut o.dpi)
                                        .speed(10.0)
                                        .range(MIN_EXPORT_DPI..=MAX_EXPORT_DPI)
                                        .suffix(" dpi"),
                                )
                                .on_hover_text("Ketik atau geser DPI bebas (72 – 1200 DPI)")
                                .changed()
                                {
                                    apply_paper_dims(o.paper_size, o.orientation, o.dpi, &mut o.width, &mut o.height);
                                    refresh_debounced = true;
                                }
                            });
                            if o.paper_size == PaperSize::Custom {
                                ui.horizontal(|ui| {
                                    if ui.add(egui::DragValue::new(&mut o.width).speed(64.0).range(800..=MAX_EXPORT_DIM).prefix("W: ").suffix(" px")).changed() { refresh_debounced = true; }
                                    if ui.add(egui::DragValue::new(&mut o.height).speed(32.0).range(600..=MAX_EXPORT_DIM).prefix("H: ").suffix(" px")).changed() { refresh_debounced = true; }
                                });
                            }
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Margin:").size(11.0));
                                if ui.add(egui::Slider::new(&mut o.margin_mm, 0.0_f32..=25.0_f32).suffix(" mm")).changed() { refresh_debounced = true; }
                            });
                            ui.add_space(8.0);
                            ui.separator();
                            ui.add_space(4.0);
                            ui.label(RichText::new("Tema Kertas").size(11.5).strong().color(palette.text_primary));
                            ui.horizontal(|ui| {
                                if ui.selectable_value(&mut o.theme, ExportTheme::LightPaper, "Light Paper (Cetak)").changed() { refresh_immediate = true; }
                                if ui.selectable_value(&mut o.theme, ExportTheme::MatchApp, "Match App").changed() { refresh_immediate = true; }
                            });
                        }
                        1 => {
                            ui.label(RichText::new("Skala Grafik (Live)").size(11.5).strong().color(palette.text_primary));
                            ui.add_space(3.0);
                            ui.horizontal(|ui| {
                                if ui.selectable_value(&mut profile_opts.scale_mode, ProfileScaleMode::Auto, "Auto").changed() { refresh_immediate = true; }
                                if ui.selectable_value(&mut profile_opts.scale_mode, ProfileScaleMode::Manual, "Manual Y").changed() { refresh_immediate = true; }
                            });
                            if profile_opts.scale_mode == ProfileScaleMode::Manual {
                                ui.horizontal(|ui| {
                                    if ui.add(egui::DragValue::new(&mut profile_opts.manual_y_min).speed(0.5).prefix("Ymin: ")).changed() { refresh_debounced = true; }
                                    if ui.add(egui::DragValue::new(&mut profile_opts.manual_y_max).speed(0.5).prefix("Ymax: ")).changed() { refresh_debounced = true; }
                                });
                            }
                            ui.add_space(6.0);
                            ui.label(RichText::new("Seri & Tabel").size(11.5).strong().color(palette.text_primary));
                            if ui.checkbox(&mut profile_opts.show_hgl, "HGL (Biru)").changed() { refresh_immediate = true; }
                            if ui.checkbox(&mut profile_opts.show_egl, "EGL (Oranye)").changed() { refresh_immediate = true; }
                            if ui.checkbox(&mut profile_opts.show_ground, "Elevasi Tanah (Cokelat)").changed() { refresh_immediate = true; }
                            if ui.checkbox(&mut profile_opts.show_pressure_bars, "Pressure Bars (Ungu / Merah)").changed() { refresh_immediate = true; }
                            if ui.checkbox(&mut o.show_band_table, "Tabel Data Long Section").changed() { refresh_immediate = true; }
                            if o.show_band_table {
                                ui.add_space(4.0);
                                if ui.checkbox(&mut o.band_row_height_auto, "Auto Row Height (Responsif Font)").changed() {
                                    refresh_immediate = true;
                                }
                                if !o.band_row_height_auto {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new("Tinggi Baris:").size(11.0));
                                        if ui.add(egui::Slider::new(&mut o.band_row_height_px, 18.0_f32..=110.0_f32).suffix(" px")).changed() {
                                            refresh_debounced = true;
                                        }
                                    });
                                }
                            }
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Grid Grafik:").size(11.0));
                                if ui.add(egui::DragValue::new(&mut o.grid_x_count).range(2..=24).prefix("X: ")).changed() {
                                    refresh_debounced = true;
                                }
                                if ui.add(egui::DragValue::new(&mut o.grid_y_count).range(2..=24).prefix("Y: ")).changed() {
                                    refresh_debounced = true;
                                }
                            });
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Font Tabel/Sumbu:").size(11.0));
                                if ui.add(egui::Slider::new(&mut o.font_scale, 0.6_f32..=2.2_f32).suffix("x")).changed() { refresh_debounced = true; }
                            });
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Teks Keterangan:").size(11.0));
                                if ui.add(egui::Slider::new(&mut o.info_text_scale, 0.6_f32..=2.0_f32).suffix("x"))
                                    .on_hover_text("Ukuran teks judul, subjudul, dan keterangan profil")
                                    .changed()
                                {
                                    refresh_debounced = true;
                                }
                            });
                        }
                        _ => {
                            ui.label(RichText::new("Judul & Kop Profil").size(11.5).strong().color(palette.text_primary));
                            ui.add_space(4.0);
                            ui.label(RichText::new("Judul (kosong = nama proyek):").size(10.5).color(palette.text_secondary));
                            if ui.add(egui::TextEdit::singleline(&mut o.drawing_title).hint_text("Otomatis nama proyek...").desired_width(f32::INFINITY)).changed() { refresh_debounced = true; }
                            ui.add_space(4.0);
                            ui.label(RichText::new("Subjudul / Instansi:").size(10.5).color(palette.text_secondary));
                            if ui.add(egui::TextEdit::singleline(&mut o.subtitle_agency).desired_width(f32::INFINITY)).changed() { refresh_debounced = true; }
                            ui.add_space(4.0);
                            ui.label(RichText::new("Nomor Lembar:").size(10.5).color(palette.text_secondary));
                            if ui.add(egui::TextEdit::singleline(&mut o.sheet_no).desired_width(120.0)).changed() { refresh_debounced = true; }
                        }
                    }
                });
            });

        egui::CentralPanel::default()
            .frame(Frame::none())
            .show(vctx, |ui| {
                let mut dummy_pan = None;
                let mut dummy_zoom = None;
                let disp_w_phys = draw_paper_desk_with_rulers(
                    ui,
                    palette,
                    state.profile_preview_tex.as_ref(),
                    mm_w,
                    mm_h,
                    &mut state.export_sheet_zoom,
                    &mut state.export_sheet_pan,
                    false,
                    &mut dummy_pan,
                    &mut dummy_zoom,
                );
                let max_prev_w = state.export_profile_opts.width.clamp(800, 4096);
                let min_prev_w = 1600u32.min(max_prev_w);
                let desired_w = ((disp_w_phys * 1.15_f32).ceil() as u32).clamp(min_prev_w, max_prev_w);
                state.export_profile_desired_w = desired_w;
                if state.export_profile_rendered_w > 0
                    && desired_w > (state.export_profile_rendered_w.saturating_mul(114) / 100)
                    && state.profile_preview_dirty_at.is_none()
                {
                    refresh_debounced = true;
                }
            });
    };

    #[cfg(not(target_os = "android"))]
    {
        let vp_id = egui::ViewportId::from_hash_of("waterust_print_studio_profile");
        let mut vp_builder = egui::ViewportBuilder::default()
            .with_title("WateRust Net — Print Layout Studio (EGL / HGL Profile)")
            .with_inner_size([1200.0_f32, 720.0_f32])
            .with_min_inner_size([880.0_f32, 520.0_f32])
            .with_resizable(true)
            .with_maximize_button(true)
            .with_minimize_button(false)
            .with_close_button(true);
        if let Some(ico) = crate::ui::icons::load_window_icon() {
            vp_builder = vp_builder.with_icon(std::sync::Arc::new(ico));
        }
        ctx.show_viewport_immediate(vp_id, vp_builder, |vctx, _class| {
            render_prof_studio(vctx);
        });
    }
    #[cfg(target_os = "android")]
    {
        render_prof_studio(ctx);
    }

    if close_win {
        state.show_export_profile = false;
        state.profile_preview_dirty_at = None;
    } else if refresh_immediate {
        state.profile_preview_dirty_at = None;
        action.refresh_profile_preview = true;
    } else if refresh_debounced {
        state.profile_preview_dirty_at = Some(std::time::Instant::now());
        ctx.request_repaint_after(std::time::Duration::from_millis(95));
    }
    if do_export {
        action.execute_export_profile = true;
    }
}

fn draw_curve_preview_chart(ui: &mut egui::Ui, palette: &Palette, curve: &DataCurve, units: FlowUnits) {
    let desired = vec2(ui.available_width().max(260.0_f32), 185.0_f32);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, Rounding::same(8.0_f32), palette.surface_bg);
    painter.rect_stroke(rect, Rounding::same(8.0_f32), Stroke::new(1.0_f32, palette.border));

    let (x_lbl, y_lbl) = match curve.kind {
        CurveKind::Pump => (format!("Flow ({})", units.flow_unit()), format!("Head ({})", units.head_unit())),
        CurveKind::Efficiency => (format!("Flow ({})", units.flow_unit()), "Efficiency (%)".to_string()),
        CurveKind::Volume => (format!("Depth ({})", units.head_unit()), format!("Volume ({}^3)", units.length_unit())),
        CurveKind::Headloss => (format!("Flow ({})", units.flow_unit()), format!("Headloss ({})", units.head_unit())),
    };

    painter.text(
        pos2(rect.left() + 10.0_f32, rect.top() + 7.0_f32),
        Align2::LEFT_TOP,
        format!("Visualisasi Kurva: {} ({})", curve.id, curve.kind.label()),
        FontId::proportional(11.5_f32),
        palette.text_primary,
    );

    if curve.points.is_empty() {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "Tambahkan titik (X, Y) untuk melihat grafik kurva",
            FontId::proportional(11.0_f32),
            palette.text_muted,
        );
        return;
    }

    let mut pts: Vec<(f64, f64)> = curve.points.iter().copied().filter(|(x, y)| x.is_finite() && y.is_finite()).collect();
    pts.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut plot_curve: Vec<(f64, f64)> = Vec::new();
    if curve.kind == CurveKind::Pump && pts.len() == 1 && pts[0].0 > 0.0 && pts[0].1 > 0.0 {
        let (qd, hd) = pts[0];
        let h0 = 1.3333_f64 * hd;
        let qmax = 2.0_f64 * qd;
        let a = (h0 - hd) / (qd * qd);
        for k in 0..=32 {
            let q = qmax * (k as f64 / 32.0_f64);
            plot_curve.push((q, (h0 - a * q * q).max(0.0_f64)));
        }
    } else {
        plot_curve = pts.clone();
    }

    let min_x = plot_curve.iter().map(|p| p.0).fold(0.0_f64, f64::min);
    let max_x = plot_curve.iter().map(|p| p.0).fold(1.0_f64, f64::max).max(min_x + 1.0);
    let min_y = plot_curve.iter().map(|p| p.1).fold(0.0_f64, f64::min);
    let max_y = plot_curve.iter().map(|p| p.1).fold(1.0_f64, f64::max).max(min_y + 1.0);
    let pad_y = (max_y - min_y) * 0.12_f64;
    let y_lo = (min_y - pad_y).min(0.0_f64);
    let y_hi = max_y + pad_y;

    let plot = egui::Rect::from_min_max(
        pos2(rect.left() + 50.0_f32, rect.top() + 26.0_f32),
        pos2(rect.right() - 16.0_f32, rect.bottom() - 28.0_f32),
    );
    let x_of = |x: f64| plot.left() + (((x - min_x) / (max_x - min_x).max(1e-6)) as f32) * plot.width();
    let y_of = |y: f64| plot.bottom() - (((y - y_lo) / (y_hi - y_lo).max(1e-6)) as f32) * plot.height();

    for k in 0..=3 {
        let f = k as f32 / 3.0_f32;
        let gy = plot.bottom() - f * plot.height();
        painter.line_segment([pos2(plot.left(), gy), pos2(plot.right(), gy)], Stroke::new(1.0_f32, palette.grid_minor));
        let yv = y_lo + (y_hi - y_lo) * (f as f64);
        painter.text(pos2(plot.left() - 5.0_f32, gy), Align2::RIGHT_CENTER, format!("{yv:.1}"), FontId::monospace(9.5_f32), palette.text_muted);

        let gx = plot.left() + f * plot.width();
        painter.line_segment([pos2(gx, plot.top()), pos2(gx, plot.bottom())], Stroke::new(1.0_f32, palette.grid_minor));
        let xv = min_x + (max_x - min_x) * (f as f64);
        painter.text(pos2(gx, plot.bottom() + 4.0_f32), Align2::CENTER_TOP, format!("{xv:.1}"), FontId::monospace(9.5_f32), palette.text_muted);
    }

    let scr: Vec<egui::Pos2> = plot_curve.iter().map(|&(x, y)| pos2(x_of(x), y_of(y))).collect();
    if scr.len() >= 2 {
        painter.add(egui::Shape::line(scr, Stroke::new(2.2_f32, palette.pump)));
    }
    for &(x, y) in &pts {
        painter.circle(pos2(x_of(x), y_of(y)), 4.2_f32, palette.accent, Stroke::new(1.5_f32, palette.panel_bg));
    }

    painter.text(pos2(plot.center().x, rect.bottom() - 4.0_f32), Align2::CENTER_BOTTOM, x_lbl, FontId::proportional(9.5_f32), palette.text_secondary);
    painter.text(pos2(rect.right() - 12.0_f32, rect.top() + 8.0_f32), Align2::RIGHT_TOP, y_lbl, FontId::proportional(9.5_f32), palette.text_secondary);
}

fn open_exported_path(path: &str, reveal_folder: bool) {
    #[cfg(target_os = "windows")]
    {
        if reveal_folder {
            let _ = std::process::Command::new("explorer")
                .arg(format!("/select,{path}"))
                .spawn();
        } else {
            let _ = std::process::Command::new("cmd")
                .args(["/C", "start", "", path])
                .spawn();
        }
    }
    #[cfg(target_os = "macos")]
    {
        if reveal_folder {
            let _ = std::process::Command::new("open").args(["-R", path]).spawn();
        } else {
            let _ = std::process::Command::new("open").arg(path).spawn();
        }
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        let target = if reveal_folder {
            std::path::Path::new(path)
                .parent()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|| path.to_string())
        } else {
            path.to_string()
        };
        let _ = std::process::Command::new("xdg-open").arg(target).spawn();
    }
}

pub const K_CALC_FITTINGS: [(&str, &str, f64); 16] = [
    ("Elbow 90° Standard", "Belokan", 0.90),
    ("Elbow 90° Long Radius", "Belokan", 0.60),
    ("Elbow 45° Standard", "Belokan", 0.40),
    ("Bend 180° Return", "Belokan", 2.20),
    ("Tee — Aliran Lurus (Line)", "Percabangan", 0.60),
    ("Tee — Aliran Cabang (Branch)", "Percabangan", 1.80),
    ("Gate Valve (Terbuka Penuh)", "Valve", 0.20),
    ("Butterfly Valve (Terbuka Penuh)", "Valve", 0.45),
    ("Ball Valve (Terbuka Penuh)", "Valve", 0.05),
    ("Globe Valve (Terbuka Penuh)", "Valve", 10.00),
    ("Check Valve (Swing)", "Valve", 2.50),
    ("Pipe Entrance — Tajam (Sharp)", "Inlet/Outlet", 0.50),
    ("Pipe Entrance — Membulat (Rounded)", "Inlet/Outlet", 0.10),
    ("Pipe Exit (Submerged)", "Inlet/Outlet", 1.00),
    ("Reducer / Enlargement Mendadak", "Transisi", 0.50),
    ("Water Meter / Strainer", "Aksesoris", 2.50),
];

impl ModalState {
    pub fn k_calc_total(&self) -> f64 {
        let mut total = 0.0_f64;
        for (i, &(_, _, k)) in K_CALC_FITTINGS.iter().enumerate() {
            total += (self.k_calc_counts[i] as f64) * k;
        }
        total += (self.k_calc_custom_qty as f64) * self.k_calc_custom_k.max(0.0);
        total
    }
}

pub fn draw_k_calculator_modal(
    ctx: &egui::Context,
    palette: &Palette,
    model: &mut NetworkModel,
    state: &mut ModalState,
    action: &mut ModalAction,
) {
    if !state.show_k_calc {
        return;
    }
    let mut open = state.show_k_calc;
    Window::new(crate::ui::i18n::tr("K Calculator — Koefisien Minor Headloss", "K Calculator — Minor Headloss Coefficient"))
        .open(&mut open)
        .resizable(true)
        .default_width(540.0_f32)
        .default_height(520.0_f32)
        .min_width(420.0_f32)
        .show(ctx, |ui| {
            let total_k = state.k_calc_total();

            // Header Total K summary bar
            Frame::none()
                .fill(palette.surface_bg)
                .stroke(Stroke::new(1.0_f32, palette.border))
                .rounding(Rounding::same(8.0_f32))
                .inner_margin(Margin::symmetric(12.0_f32, 8.0_f32))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(RichText::new(crate::ui::i18n::tr("Total Koefisien Minor Headloss (ΣK)", "Total Minor Headloss Coefficient (ΣK)")).size(11.0).color(palette.text_secondary));
                            ui.label(
                                RichText::new(format!("{total_k:.3}"))
                                    .size(22.0_f32)
                                    .strong()
                                    .monospace()
                                    .color(palette.accent),
                            );
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Reset (0)").clicked() {
                                state.k_calc_counts = [0; 16];
                                state.k_calc_custom_qty = 0;
                                state.k_calc_custom_k = 0.0;
                            }
                        });
                    });
                });

            ui.add_space(6.0_f32);
            ui.label(
                RichText::new(crate::ui::i18n::tr(
                    "Pilih jumlah aksesoris/fitting pada segmen pipa (standar AWWA / Crane TP-410):",
                    "Select fitting/accessory quantities on the pipe segment (AWWA / Crane TP-410 standard):",
                ))
                .size(11.0_f32)
                .color(palette.text_secondary),
            );
            ui.add_space(4.0_f32);

            let table_h = if state.k_calc_show_list { 200.0_f32 } else { 320.0_f32 };
            ScrollArea::vertical()
                .id_salt("k_calc_fittings_scroll")
                .max_height(table_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    egui::Grid::new("k_calc_grid")
                        .num_columns(5)
                        .striped(true)
                        .spacing([10.0, 5.0])
                        .show(ui, |ui| {
                            ui.label(RichText::new(crate::ui::i18n::tr("Aksesoris / Fitting", "Fitting / Accessory")).strong().size(11.0));
                            ui.label(RichText::new(crate::ui::i18n::tr("Kategori", "Category")).strong().size(11.0));
                            ui.label(RichText::new("K").strong().size(11.0));
                            ui.label(RichText::new(crate::ui::i18n::tr("Jumlah", "Qty")).strong().size(11.0));
                            ui.label(RichText::new("Subtotal").strong().size(11.0));
                            ui.end_row();

                            for (i, &(name, cat, k)) in K_CALC_FITTINGS.iter().enumerate() {
                                let cnt = &mut state.k_calc_counts[i];
                                ui.label(RichText::new(name).size(11.0).color(if *cnt > 0 { palette.text_primary } else { palette.text_secondary }));
                                ui.label(RichText::new(cat).size(10.0).color(palette.text_muted));
                                ui.label(RichText::new(format!("{k:.2}")).monospace().size(11.0));
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 3.0;
                                    if ui.small_button("−").clicked() && *cnt > 0 {
                                        *cnt -= 1;
                                    }
                                    ui.label(RichText::new(format!("{cnt}")).monospace().size(11.0).strong());
                                    if ui.small_button("+").clicked() {
                                        *cnt = cnt.saturating_add(1);
                                    }
                                });
                                let sub = (*cnt as f64) * k;
                                ui.label(
                                    RichText::new(if *cnt > 0 { format!("{sub:.2}") } else { "-".into() })
                                        .monospace()
                                        .size(11.0)
                                        .color(if *cnt > 0 { palette.accent_text } else { palette.text_muted }),
                                );
                                ui.end_row();
                            }

                            // Custom K entry row
                            ui.label(RichText::new("Custom Fitting / Lainnya").size(11.0).strong());
                            ui.label(RichText::new("Custom").size(10.0).color(palette.text_muted));
                            ui.add(egui::DragValue::new(&mut state.k_calc_custom_k).speed(0.05).range(0.0..=500.0).fixed_decimals(2));
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 3.0;
                                if ui.small_button("−").clicked() && state.k_calc_custom_qty > 0 {
                                    state.k_calc_custom_qty -= 1;
                                }
                                ui.label(RichText::new(format!("{}", state.k_calc_custom_qty)).monospace().size(11.0).strong());
                                if ui.small_button("+").clicked() {
                                    state.k_calc_custom_qty = state.k_calc_custom_qty.saturating_add(1);
                                }
                            });
                            let csub = (state.k_calc_custom_qty as f64) * state.k_calc_custom_k.max(0.0);
                            ui.label(
                                RichText::new(if state.k_calc_custom_qty > 0 { format!("{csub:.2}") } else { "-".into() })
                                    .monospace()
                                    .size(11.0),
                            );
                            ui.end_row();
                        });
                });

            ui.add_space(8.0_f32);
            ui.separator();
            ui.add_space(6.0_f32);

            // 3 Primary Action Buttons
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                if ui.button("Copy Value").on_hover_text("Salin nilai Total K ke clipboard").clicked() {
                    ctx.copy_text(format!("{total_k:.3}"));
                    action.status_msg = Some(format!("Nilai Minor Loss K = {total_k:.3} disalin ke clipboard."));
                }
                let pick_btn = egui::Button::new(
                    RichText::new(if state.k_calc_pick_on_map {
                        "Pick on Map (Aktif — Klik Pipa)"
                    } else {
                        "Apply to (Choose on Map)"
                    })
                    .color(if state.k_calc_pick_on_map { Color32::WHITE } else { palette.text_primary }),
                )
                .fill(if state.k_calc_pick_on_map { palette.accent } else { palette.surface_bg });
                if ui.add(pick_btn).clicked() {
                    state.k_calc_pick_on_map = !state.k_calc_pick_on_map;
                    if state.k_calc_pick_on_map {
                        action.status_msg = Some(format!("Klik pipa di peta untuk menerapkan K = {total_k:.3} (Esc untuk batal)."));
                    }
                }
                let list_btn = egui::Button::new(
                    RichText::new("Apply to (Select Segment List)")
                        .color(if state.k_calc_show_list { Color32::WHITE } else { palette.text_primary }),
                )
                .fill(if state.k_calc_show_list { palette.accent } else { palette.surface_bg });
                if ui.add(list_btn).clicked() {
                    state.k_calc_show_list = !state.k_calc_show_list;
                }
            });

            if state.k_calc_show_list {
                ui.add_space(8.0_f32);
                Frame::none()
                    .fill(palette.surface_bg)
                    .stroke(Stroke::new(1.0_f32, palette.border))
                    .rounding(Rounding::same(6.0_f32))
                    .inner_margin(Margin::same(8.0_f32))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Filter Pipa:").size(10.5));
                            ui.add(
                                egui::TextEdit::singleline(&mut state.k_calc_list_filter)
                                    .desired_width(150.0)
                                    .hint_text("ID / Node..."),
                            );
                            if ui.small_button("Pilih Semua").clicked() {
                                let flt = state.k_calc_list_filter.to_lowercase();
                                for (li, l) in model.links.iter().enumerate() {
                                    if l.kind == crate::model::network::LinkKind::Pipe
                                        && (flt.is_empty() || l.id.to_lowercase().contains(&flt))
                                    {
                                        state.k_calc_selected_links.insert(li);
                                    }
                                }
                            }
                            if ui.small_button("Bersihkan").clicked() {
                                state.k_calc_selected_links.clear();
                            }
                        });
                        ui.add_space(4.0);
                        let flt = state.k_calc_list_filter.to_lowercase();
                        ScrollArea::vertical()
                            .id_salt("k_calc_seg_list")
                            .max_height(150.0_f32)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                for (li, l) in model.links.iter().enumerate() {
                                    if l.kind != crate::model::network::LinkKind::Pipe {
                                        continue;
                                    }
                                    if !flt.is_empty()
                                        && !l.id.to_lowercase().contains(&flt)
                                        && !l.from.to_lowercase().contains(&flt)
                                        && !l.to.to_lowercase().contains(&flt)
                                    {
                                        continue;
                                    }
                                    let mut checked = state.k_calc_selected_links.contains(&li);
                                    let lbl = format!(
                                        "{}  ({} → {} · D={:.0} · K={:.2})",
                                        l.id, l.from, l.to, l.diameter, l.minor_loss
                                    );
                                    if ui.checkbox(&mut checked, RichText::new(lbl).monospace().size(10.5)).changed() {
                                        if checked {
                                            state.k_calc_selected_links.insert(li);
                                        } else {
                                            state.k_calc_selected_links.remove(&li);
                                        }
                                    }
                                }
                            });
                        ui.add_space(6.0);
                        let sel_cnt = state.k_calc_selected_links.len();
                        if ui
                            .add_enabled(
                                sel_cnt > 0,
                                egui::Button::new(
                                    RichText::new(format!("Terapkan K = {total_k:.3} ke {sel_cnt} Pipa Terpilih"))
                                        .strong()
                                        .color(Color32::WHITE),
                                )
                                .fill(palette.accent),
                            )
                            .clicked()
                        {
                            let mut applied = 0usize;
                            for &li in &state.k_calc_selected_links {
                                if let Some(l) = model.links.get_mut(li) {
                                    l.minor_loss = total_k;
                                    applied += 1;
                                }
                            }
                            if applied > 0 {
                                action.model_mutated = true;
                                action.status_msg = Some(format!(
                                    "Minor Loss K = {total_k:.3} berhasil diterapkan ke {applied} segmen pipa."
                                ));
                            }
                        }
                    });
            }
        });
    state.show_k_calc = open;
    if !open {
        state.k_calc_pick_on_map = false;
    }
}

pub fn draw_fullscreen_chart_modal(
    ctx: &egui::Context,
    palette: &Palette,
    results: Option<&SimulationResults>,
    current_step: &mut usize,
    state: &mut ModalState,
    action: &mut ModalAction,
) {
    let Some(mut target) = state.fullscreen_chart.clone() else {
        return;
    };
    let Some(res) = results else {
        state.fullscreen_chart = None;
        return;
    };
    let units = res.units;
    let mut open = true;

    let win_title = match &target {
        crate::ui::inspector::FullscreenChartTarget::Node { node_id, kind_label, .. } => {
            format!("Grafik Detail — {kind_label} {node_id}")
        }
        crate::ui::inspector::FullscreenChartTarget::Link { link_id, .. } => {
            format!("Grafik Detail — Link {link_id}")
        }
        crate::ui::inspector::FullscreenChartTarget::SystemDemand { .. } => {
            "Grafik Detail — Total Actual Demand".to_string()
        }
    };

    Window::new(win_title)
        .id(egui::Id::new("fullscreen_asset_chart_modal_v16"))
        .open(&mut open)
        .resizable(true)
        .default_size(vec2(920.0_f32, 560.0_f32))
        .min_size(vec2(640.0_f32, 420.0_f32))
        .show(ctx, |ui| {
            let mut export_fmt: Option<ExportFormat> = None;

            // Top Toolbar: Parameter Selector + Export Buttons
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Parameter:").size(12.0).strong().color(palette.text_secondary));
                match &mut target {
                    crate::ui::inspector::FullscreenChartTarget::Node { metric, .. } => {
                        use crate::ui::inspector::NodeChartMetric;
                        ui.selectable_value(metric, NodeChartMetric::Pressure, NodeChartMetric::Pressure.label());
                        ui.selectable_value(metric, NodeChartMetric::Head, NodeChartMetric::Head.label());
                        ui.selectable_value(metric, NodeChartMetric::Demand, NodeChartMetric::Demand.label());
                        if res.quality_type != QualityType::None {
                            ui.selectable_value(metric, NodeChartMetric::Quality, res.quality_type.label());
                        }
                    }
                    crate::ui::inspector::FullscreenChartTarget::Link { is_valve, metric, .. } => {
                        use crate::ui::inspector::LinkChartMetric;
                        if *is_valve {
                            ui.selectable_value(
                                metric,
                                LinkChartMetric::ValvePressureBeforeAfter,
                                LinkChartMetric::ValvePressureBeforeAfter.label(),
                            );
                        }
                        ui.selectable_value(metric, LinkChartMetric::Flow, LinkChartMetric::Flow.label());
                        ui.selectable_value(metric, LinkChartMetric::Velocity, LinkChartMetric::Velocity.label());
                        ui.selectable_value(metric, LinkChartMetric::Headloss, LinkChartMetric::Headloss.label());
                    }
                    crate::ui::inspector::FullscreenChartTarget::SystemDemand { .. } => {
                        ui.label(RichText::new("Total Actual Demand (Seluruh Jaringan)").size(11.5).strong().color(palette.success));
                    }
                }

                ui.separator();
                ui.label(RichText::new("Grid:").size(11.5).color(palette.text_secondary));
                ui.add(egui::DragValue::new(&mut state.fullscreen_chart_grid_x).range(2..=24).prefix("X: "));
                ui.add(egui::DragValue::new(&mut state.fullscreen_chart_grid_y).range(2..=24).prefix("Y: "));

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Export PDF...").size(11.5).strong().color(Color32::WHITE))
                                .fill(palette.accent)
                                .rounding(Rounding::same(5.0)),
                        )
                        .clicked()
                    {
                        export_fmt = Some(ExportFormat::Pdf);
                    }
                    if ui.button("Export PNG...").clicked() {
                        export_fmt = Some(ExportFormat::Png);
                    }
                    if ui.button("Export JPEG...").clicked() {
                        export_fmt = Some(ExportFormat::Jpeg);
                    }
                });
            });

            ui.add_space(6.0);
            ui.separator();
            ui.add_space(6.0);

            // Build series data & render 1:1 WYSIWYG Preview Texture (exact match with JPEG/PNG/PDF export!)
            let gx = state.fullscreen_chart_grid_x.clamp(2, 24);
            let gy = state.fullscreen_chart_grid_y.clamp(2, 24);
            let (full_title, sub_title, unit_str, lbl_a, col_a, pts_a, opt_b, file_stem) = match &target {
                crate::ui::inspector::FullscreenChartTarget::Node { node_id, kind_label, metric } => {
                    use crate::ui::inspector::NodeChartMetric;
                    let (title, unit, col) = match *metric {
                        NodeChartMetric::Pressure => ("Pressure", units.pressure_unit(), palette.accent),
                        NodeChartMetric::Head => ("Total Head", units.head_unit(), palette.hgl_path),
                        NodeChartMetric::Demand => ("Actual Demand", units.flow_unit(), palette.success),
                        NodeChartMetric::Quality => (res.quality_type.label(), res.quality_type.unit(), palette.valve),
                    };
                    let pts: Vec<crate::ui::chart::SeriesPoint> = res
                        .steps
                        .iter()
                        .filter_map(|st| {
                            st.nodes.get(node_id).map(|nr| crate::ui::chart::SeriesPoint {
                                time_sec: st.time_sec,
                                value: match *metric {
                                    NodeChartMetric::Pressure => nr.pressure,
                                    NodeChartMetric::Head => nr.head,
                                    NodeChartMetric::Demand => nr.demand,
                                    NodeChartMetric::Quality => nr.quality,
                                },
                            })
                        })
                        .collect();
                    (
                        format!("{kind_label} {node_id} — {title} ({unit})"),
                        format!("Durasi {} langkah · Satuan: {} · Grid {}×{}", pts.len(), units.inp_code(), gx, gy),
                        unit.to_string(),
                        title.to_string(),
                        col,
                        pts,
                        None,
                        format!("chart_{node_id}_{}", title.to_lowercase().replace(' ', "_")),
                    )
                }
                crate::ui::inspector::FullscreenChartTarget::Link {
                    link_id,
                    from_id,
                    to_id,
                    is_valve,
                    valve_type,
                    metric,
                } => {
                    use crate::ui::inspector::LinkChartMetric;
                    if *is_valve && *metric == LinkChartMetric::ValvePressureBeforeAfter {
                        let mut pa = Vec::with_capacity(res.steps.len());
                        let mut pb = Vec::with_capacity(res.steps.len());
                        for st in &res.steps {
                            if let (Some(na), Some(nb)) = (st.nodes.get(from_id), st.nodes.get(to_id)) {
                                pa.push(crate::ui::chart::SeriesPoint { time_sec: st.time_sec, value: na.pressure });
                                pb.push(crate::ui::chart::SeriesPoint { time_sec: st.time_sec, value: nb.pressure });
                            }
                        }
                        let la = format!("Before ({from_id})");
                        let lb = format!("After ({to_id})");
                        let unit = units.pressure_unit();
                        (
                            format!("{valve_type} {link_id} — Pressure Before vs After ({unit})"),
                            format!("{la} vs {lb} · Grid {gx}×{gy}"),
                            unit.to_string(),
                            la,
                            palette.warning,
                            pa,
                            Some((lb, palette.accent, pb)),
                            format!("chart_{link_id}_pressure"),
                        )
                    } else {
                        let (title, unit, col) = match *metric {
                            LinkChartMetric::Flow | LinkChartMetric::ValvePressureBeforeAfter => ("Flow |Q|", units.flow_unit(), palette.success),
                            LinkChartMetric::Velocity => ("Velocity", units.velocity_unit(), palette.accent),
                            LinkChartMetric::Headloss => ("Unit Headloss", units.headloss_unit(), palette.warning),
                        };
                        let pts: Vec<crate::ui::chart::SeriesPoint> = res
                            .steps
                            .iter()
                            .filter_map(|st| {
                                st.links.get(link_id).map(|lr| crate::ui::chart::SeriesPoint {
                                    time_sec: st.time_sec,
                                    value: match *metric {
                                        LinkChartMetric::Flow | LinkChartMetric::ValvePressureBeforeAfter => lr.flow.abs(),
                                        LinkChartMetric::Velocity => lr.velocity,
                                        LinkChartMetric::Headloss => lr.headloss.abs(),
                                    },
                                })
                            })
                            .collect();
                        (
                            format!("Link {link_id} ({from_id} → {to_id}) — {title} ({unit})"),
                            format!("Durasi {} langkah · Satuan: {} · Grid {}×{}", pts.len(), units.inp_code(), gx, gy),
                            unit.to_string(),
                            title.to_string(),
                            col,
                            pts,
                            None,
                            format!("chart_{link_id}_{}", title.to_lowercase().replace([' ', '|'], "_")),
                        )
                    }
                }
                crate::ui::inspector::FullscreenChartTarget::SystemDemand { points } => {
                    let unit = units.flow_unit();
                    (
                        format!("Total Actual Demand ({unit})"),
                        format!("Seluruh Junction Aktif · {} langkah · Satuan: {} · Grid {}×{}", points.len(), units.inp_code(), gx, gy),
                        unit.to_string(),
                        "Total Demand".to_string(),
                        palette.success,
                        points.clone(),
                        None,
                        "chart_total_actual_demand".to_string(),
                    )
                }
            };

            // Compact KPI strip
            if !pts_a.is_empty() {
                let mn = pts_a.iter().map(|p| p.value).fold(f64::INFINITY, f64::min);
                let mx = pts_a.iter().map(|p| p.value).fold(f64::NEG_INFINITY, f64::max);
                let avg = pts_a.iter().map(|p| p.value).sum::<f64>() / pts_a.len() as f64;
                let cur_v = pts_a.get(*current_step).map(|p| p.value).unwrap_or(avg);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("Min: {mn:.2} {unit_str}")).monospace().size(11.5).color(palette.text_secondary));
                    ui.separator();
                    ui.label(RichText::new(format!("Avg: {avg:.2} {unit_str}")).monospace().size(11.5).color(palette.text_secondary));
                    ui.separator();
                    ui.label(RichText::new(format!("Max: {mx:.2} {unit_str}")).monospace().size(11.5).color(palette.text_secondary));
                    ui.separator();
                    ui.label(RichText::new(format!("Jam Aktif: {cur_v:.2} {unit_str}")).monospace().size(11.5).strong().color(col_a));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new("Preview 1:1 WYSIWYG · Klik grafik untuk scrub jam").size(10.0).color(palette.text_muted));
                    });
                });
                ui.add_space(4.0);
            }

            // Hash key to re-render 1:1 preview texture only when state changes (~6 ms)
            let cache_key: u64 = {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                full_title.hash(&mut h);
                sub_title.hash(&mut h);
                gx.hash(&mut h);
                gy.hash(&mut h);
                (*current_step).hash(&mut h);
                pts_a.len().hash(&mut h);
                if let Some(p) = pts_a.first() { p.value.to_bits().hash(&mut h); }
                if let Some(p) = pts_a.last() { p.value.to_bits().hash(&mut h); }
                h.finish()
            };
            if state.fullscreen_chart_tex.is_none() || state.fullscreen_chart_cache_key != cache_key {
                let b_ref = opt_b.as_ref().map(|(l, c, p)| (l.as_str(), *c, p.as_slice()));
                let rgba = crate::io::export::render_timeseries_chart_rgba(
                    &full_title,
                    &sub_title,
                    &unit_str,
                    (&lbl_a, col_a, &pts_a),
                    b_ref,
                    *current_step,
                    gx,
                    gy,
                    1280,
                );
                let cimg = egui::ColorImage::from_rgba_unmultiplied(
                    [rgba.width() as usize, rgba.height() as usize],
                    rgba.as_raw(),
                );
                state.fullscreen_chart_tex = Some(ctx.load_texture(
                    "fullscreen_chart_1to1_preview",
                    cimg,
                    egui::TextureOptions::LINEAR,
                ));
                state.fullscreen_chart_cache_key = cache_key;
            }

            // Fit 1:1 preview image cleanly inside available space & allow click/drag scrubbing on plot area!
            if let Some(tex) = state.fullscreen_chart_tex.as_ref() {
                let avail = ui.available_size();
                let aspect = 2200.0_f32 / 1260.0_f32;
                let (dw, dh) = if avail.x / avail.y.max(1.0) > aspect {
                    (avail.y * aspect, avail.y)
                } else {
                    (avail.x, avail.x / aspect)
                };
                let (img_rect, resp) = ui.allocate_exact_size(vec2(dw.max(200.0), dh.max(120.0)), Sense::click_and_drag());
                ui.painter().image(
                    tex.id(),
                    img_rect,
                    egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
                ui.painter().rect_stroke(img_rect, Rounding::same(4.0_f32), Stroke::new(1.0_f32, palette.border));

                if (resp.clicked() || resp.dragged()) && pts_a.len() > 1 {
                    if let Some(ptr) = resp.interact_pointer_pos() {
                        // Exact plot X bounds in normalized 2200px coordinates: pl = (48+140)/2200, pr = (2200-48-46)/2200
                        let pl_frac = 188.0_f32 / 2200.0_f32;
                        let pr_frac = 2106.0_f32 / 2200.0_f32;
                        let u = ((ptr.x - img_rect.left()) / img_rect.width().max(1.0) - pl_frac)
                            / (pr_frac - pl_frac);
                        if (-0.02..=1.02).contains(&u) {
                            let idx = (u.clamp(0.0, 1.0) * (pts_a.len() - 1) as f32).round() as usize;
                            *current_step = idx.min(pts_a.len() - 1);
                        }
                    }
                }
            }

            if let Some(fmt) = export_fmt {
                let (lbl, ext) = match fmt {
                    ExportFormat::Pdf => ("PDF Document", "pdf"),
                    ExportFormat::Png => ("PNG Image (Lossless)", "png"),
                    ExportFormat::Jpeg => ("JPEG Image", "jpg"),
                };
                if let Some(path) = crate::platform::FileDialog::new()
                    .add_filter(lbl, &[ext])
                    .set_file_name(format!("{file_stem}.{ext}"))
                    .save_file()
                {
                    let p_str = path.to_string_lossy().to_string();
                    let b_ref = opt_b.as_ref().map(|(l, c, p)| (l.as_str(), *c, p.as_slice()));
                    match crate::io::export::export_timeseries_chart_image_or_pdf(
                        &p_str,
                        fmt,
                        &full_title,
                        &sub_title,
                        &unit_str,
                        (&lbl_a, col_a, &pts_a),
                        b_ref,
                        *current_step,
                        gx,
                        gy,
                    ) {
                        Ok(()) => action.status_msg = Some(format!("Grafik berhasil diekspor ke {p_str}")),
                        Err(e) => action.status_msg = Some(e),
                    }
                }
            }
        });

    if open {
        state.fullscreen_chart = Some(target);
    } else {
        state.fullscreen_chart = None;
    }
}
