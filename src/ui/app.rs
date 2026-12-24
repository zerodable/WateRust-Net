use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use eframe::glow::HasContext;
use std::time::{Duration, Instant};

use egui::{
    pos2, vec2, Area, Color32, Frame, Id, Key, Margin, Order, Rect, RichText, Rounding, Sense,
    Stroke, Ui,
};

use crate::engine::solver::{is_stub_engine, run_inp_simulation};
use crate::io::backdrop::{prepare_backdrop_with_progress, BackdropLayer, PreparedBackdrop};
use crate::io::basemap::TileManager;
use crate::io::dem::{peek_raster_dimensions, prepare_dem_with_progress, DemLayer, PreparedDem};
use crate::io::gis::{export_csv_bundle, export_geojson};
use crate::io::inp::{load_inp_file, save_inp_file};
use crate::io::net::load_net_file;
use crate::io::project::{
    autosave_backup_path, load_full_project_file, save_full_project_file, FullProjectFile,
    SavedBackdropMeta, SavedCamera2D, SavedCamera3D, SavedExportKop, SavedLabelConfig,
    SavedWorkspaceState,
};
use crate::model::analysis::{
    allocate_customer_points, apply_review_fix, build_hgl_profile, evaluate_hydraulic_alarms,
    run_network_review, HglProfileData, ReviewFix, ReviewIssue,
};
use crate::model::network::{
    AlarmMetric, AlarmRuleSummary, NetworkModel, ProjectDocument, ScenarioBranch,
    SimulationCompletion, SimulationError, SimulationResults,
};
use crate::model::sample::demo_network;
use crate::ui::canvas::{
    draw_canvas, ActiveTool, CanvasDisplayOptions, CanvasState, GroupSelection, LabelColorMode,
    LabelRotationMode, LabelSizeMode, LinkLabelConfig, LinkLabelMetric, LinkSymbology,
    ModelAttrBounds, NodeLabelConfig, NodeLabelMetric, NodeSymbology, Selection,
    ToolCreationDefaults,
};
use crate::io::export::{
    export_canvas_image_or_pdf, export_hgl_profile_image_or_pdf, export_viewport_3d_image_or_pdf,
    render_canvas_rgba, render_hgl_profile_rgba, render_viewport_3d_rgba, ExportFormat,
    LayoutTemplate, PaperOrientation, PaperSize,
};
use crate::ui::chart::{draw_hgl_profile_chart, ProfileDisplayOptions, ProfileScaleMode};
use crate::ui::icons::{draw_icon, ToolIcon};
use crate::ui::inspector::{draw_side_panel, GroupEditState, SideTab};
use crate::ui::modals::{
    draw_export_canvas_modal, draw_export_profile_modal, draw_fetch_confirm_modal,
    draw_fullscreen_chart_modal, draw_gis_wizard_modal, draw_k_calculator_modal,
    draw_operational_data_modal,
    draw_orphan_confirm_modal, draw_pipe_split_confirm_modal, draw_quick_search_modal,
    draw_raster_import_options_modal,
    draw_report_modal, draw_sim_notification_modal, draw_unsaved_changes_modal,
    draw_welcome_modal, FetchConfirmKind, ModalAction, ModalState, OpDataTab,
    PendingDiscardAction, PendingRasterImport, PipeSplitChoice, RasterImportKind,
    RasterScalePreset, SimPopupKind, UnsavedChoice,
};
use crate::ui::review_panel::{draw_network_review_panel, ReviewFilter};
use crate::ui::tables_panel::{draw_data_tables_panel, DataTableState};
use crate::ui::theme::{apply_theme, ease_out_cubic, fmt_num_sep, ramp_color, Palette, ThemeMode};
use crate::ui::view3d::{draw_viewport_3d, has_canvas_background, Camera3D, Surface3DMode};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SimState {
    NotSimulated,
    Running,
    Success,
    Truncated,
    Outdated,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BottomDrawer {
    None,
    DataTables,
    HglProfile,
}

struct ToastBanner {
    text: String,
    is_error: bool,
    created_at: Instant,
}


enum RasterJobMsg {
    Progress(f32, String),
    DemReady(PreparedDem),
    BackdropReady(PreparedBackdrop),
    BatchDone(usize),
    Failed(String),
}

struct ActiveRasterJob {
    title: String,
    progress: f32,
    stage: String,
    rx: Receiver<RasterJobMsg>,
}

pub struct EpanetApp {
    theme: ThemeMode,
    doc: ProjectDocument,
    results: Option<SimulationResults>,
    last_error: Option<SimulationError>,
    sim_state: SimState,
    current_step: usize,
    playing: bool,
    play_speed: f32,
    last_tick: Instant,

    tool: ActiveTool,
    create_defaults: ToolCreationDefaults,
    selection: Selection,
    group: GroupSelection,
    group_edit: GroupEditState,
    side_tab: SideTab,
    display: CanvasDisplayOptions,
    canvas_state: CanvasState,
    right_panel_open: bool,

    dem: Option<DemLayer>,
    zones: Vec<crate::model::analysis::HydraulicZone>,
    can_revert_elev: bool,
    can_revert_dist: bool,
    view_3d: bool,
    camera_3d: Camera3D,
    backdrops: Vec<BackdropLayer>,
    next_backdrop_id: usize,
    tile_mgr: TileManager,
    gpu_name: String,
    gpu_max_tex: u32,
    raster_job: Option<ActiveRasterJob>,

    review_open: bool,
    review_issues: Vec<ReviewIssue>,
    review_selected: Option<usize>,
    review_filter: ReviewFilter,
    review_dirty_at: Option<Instant>,
    near_miss_tol: f64,
    alarm_summaries: Vec<AlarmRuleSummary>,
    new_alarm_metric: AlarmMetric,
    model_version: u64,
    cached_attr_bounds: (u64, ModelAttrBounds),

    bottom_drawer: BottomDrawer,
    drawer_height: f32,
    table_state: DataTableState,
    hgl_waypoints: Vec<usize>,
    hgl_profile: Option<HglProfileData>,
    profile_opts: ProfileDisplayOptions,
    map_hover_node: Option<String>,
    profile_hover_node: Option<String>,

    new_scenario_name: String,
    new_scenario_desc: String,

    modals: ModalState,
    startup_sim_silent: bool,
    toast: Option<ToastBanner>,

    file_label: String,
    current_file_path: Option<String>,
    dirty: bool,
    undo_stack: VecDeque<std::sync::Arc<NetworkModel>>,
    redo_stack: VecDeque<std::sync::Arc<NetworkModel>>,
    undo_baseline: std::sync::Arc<NetworkModel>,
    last_mutation_at: Option<Instant>,
    last_autosave_at: Instant,
    autosave_in_progress: bool,
    autosave_rx: Option<Receiver<()>>,
    recovery_backup_available: bool,
    allow_close: bool,
    last_window_title: String,
    show_legend: bool,
    status_msg: String,
    sim_rx: Option<Receiver<Result<SimulationResults, SimulationError>>>,
    canvas_preview_gen: u64,
    canvas_preview_rx: Option<Receiver<(u64, Result<image::RgbaImage, String>, u128)>>,
    profile_preview_gen: u64,
    profile_preview_rx: Option<Receiver<(u64, Result<image::RgbaImage, String>, u128)>>,
    export_job_rx: Option<Receiver<(String, String, Result<(), String>)>>,
}

impl EpanetApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let theme = ThemeMode::Light;
        apply_theme(&cc.egui_ctx, theme);

        let (gpu_name, gpu_max_tex) = if let Some(gl) = cc.gl.as_ref() {
            // SAFETY: eframe guarantees the OpenGL context is current during CreationContext::new.
            let renderer = unsafe { gl.get_parameter_string(eframe::glow::RENDERER) };
            // SAFETY: same active OpenGL context; MAX_TEXTURE_SIZE is a standard GL integer query.
            let max_tex = unsafe { gl.get_parameter_i32(eframe::glow::MAX_TEXTURE_SIZE) }.max(2048) as u32;
            let clean = if renderer.trim().is_empty() {
                "Hardware GPU".to_string()
            } else {
                renderer.trim().to_string()
            };
            (clean, max_tex)
        } else {
            ("Hardware GPU".to_string(), 4096)
        };

        let model = demo_network();
        let review_issues = run_network_review(&model, None, 0.5);
        let init_ab = ModelAttrBounds::compute(&model);
        let undo_baseline = std::sync::Arc::new(model.clone());
        let doc = ProjectDocument::from_model(model);

        let mut app = Self {
            theme,
            doc,
            results: None,
            last_error: None,
            sim_state: SimState::NotSimulated,
            current_step: 0,
            playing: false,
            play_speed: 1.0_f32,
            last_tick: Instant::now(),
            tool: ActiveTool::Select,
            create_defaults: ToolCreationDefaults::default(),
            selection: Selection::None,
            group: GroupSelection::default(),
            group_edit: GroupEditState::default(),
            side_tab: SideTab::Asset,
            display: CanvasDisplayOptions::default(),
            canvas_state: CanvasState::default(),
            right_panel_open: true,
            dem: None,
            zones: Vec::new(),
            can_revert_elev: false,
            can_revert_dist: false,
            view_3d: false,
            camera_3d: Camera3D::default(),
            backdrops: Vec::new(),
            next_backdrop_id: 1,
            tile_mgr: TileManager::default(),
            gpu_name,
            gpu_max_tex,
            raster_job: None,
            review_open: false,
            review_issues,
            review_selected: None,
            review_filter: ReviewFilter::All,
            review_dirty_at: None,
            near_miss_tol: 0.5,
            alarm_summaries: Vec::new(),
            new_alarm_metric: AlarmMetric::Pressure,
            model_version: 1,
            cached_attr_bounds: (1, init_ab),
            bottom_drawer: BottomDrawer::None,
            drawer_height: 280.0_f32,
            table_state: DataTableState::default(),
            hgl_waypoints: Vec::new(),
            hgl_profile: None,
            profile_opts: ProfileDisplayOptions::default(),
            map_hover_node: None,
            profile_hover_node: None,
            new_scenario_name: String::new(),
            new_scenario_desc: String::new(),
            modals: ModalState {
                show_welcome: true,
                ..Default::default()
            },
            startup_sim_silent: true,
            toast: None,
            file_label: "untitled.epj".into(),
            current_file_path: None,
            dirty: false,
            undo_stack: VecDeque::new(),
            redo_stack: VecDeque::new(),
            undo_baseline,
            last_mutation_at: None,
            last_autosave_at: Instant::now(),
            autosave_in_progress: false,
            autosave_rx: None,
            recovery_backup_available: autosave_backup_path().exists(),
            allow_close: false,
            last_window_title: String::new(),
            show_legend: true,
            status_msg: "Siap — tekan Shift+Enter untuk menjalankan simulasi".into(),
            sim_rx: None,
            canvas_preview_gen: 0,
            canvas_preview_rx: None,
            profile_preview_gen: 0,
            profile_preview_rx: None,
            export_job_rx: None,
        };

        if !is_stub_engine() {
            app.trigger_simulation(true);
        } else {
            app.status_msg = "Mode Stub: salin native/epanet/ dari build lama lalu cargo build --release".into();
        }
        app
    }

    fn show_toast(&mut self, text: String, is_error: bool) {
        self.toast = Some(ToastBanner {
            text,
            is_error,
            created_at: Instant::now(),
        });
    }

    fn attr_bounds(&mut self) -> ModelAttrBounds {
        if self.cached_attr_bounds.0 != self.model_version {
            let ab = ModelAttrBounds::compute(self.doc.active_model());
            self.cached_attr_bounds = (self.model_version, ab);
        }
        self.cached_attr_bounds.1
    }

    fn mark_mutated(&mut self) {
        self.dirty = true;
        self.model_version = self.model_version.wrapping_add(1);
        let cur_model = self.doc.active_model();
        let structural_change = cur_model.nodes.len() != self.undo_baseline.nodes.len()
            || cur_model.links.len() != self.undo_baseline.links.len()
            || cur_model.customers.len() != self.undo_baseline.customers.len();
        if structural_change {
            self.undo_stack.push_back(std::sync::Arc::clone(&self.undo_baseline));
            if self.undo_stack.len() > 40 {
                self.undo_stack.pop_front();
            }
            self.redo_stack.clear();
            self.undo_baseline = std::sync::Arc::new(self.doc.active_model().clone());
            self.last_mutation_at = None;
        } else {
            let should_push = self
                .last_mutation_at
                .map(|t| t.elapsed() > Duration::from_millis(450))
                .unwrap_or(true);
            if should_push {
                self.undo_stack.push_back(std::sync::Arc::clone(&self.undo_baseline));
                if self.undo_stack.len() > 40 {
                    self.undo_stack.pop_front();
                }
                self.redo_stack.clear();
            }
            self.last_mutation_at = Some(Instant::now());
        }
        if matches!(self.sim_state, SimState::Success | SimState::Truncated) {
            self.sim_state = SimState::Outdated;
        }
        if self.review_open {
            self.review_dirty_at = Some(Instant::now());
        }
        if !self.hgl_waypoints.is_empty() {
            self.rebuild_hgl();
        }
    }

    fn flush_undo_baseline(&mut self) {
        if let Some(t) = self.last_mutation_at {
            if t.elapsed() > Duration::from_millis(450) {
                self.undo_baseline = std::sync::Arc::new(self.doc.active_model().clone());
                self.last_mutation_at = None;
            }
        }
    }

    fn reset_undo_history(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.undo_baseline = std::sync::Arc::new(self.doc.active_model().clone());
        self.last_mutation_at = None;
        self.model_version = self.model_version.wrapping_add(1);
    }

    fn perform_undo(&mut self) {
        if let Some(prev) = self.undo_stack.pop_back() {
            let cur = std::sync::Arc::new(self.doc.active_model().clone());
            self.redo_stack.push_back(cur);
            if self.redo_stack.len() > 40 {
                self.redo_stack.pop_front();
            }
            *self.doc.active_model_mut() = (*prev).clone();
            self.undo_baseline = prev;
            self.last_mutation_at = None;
            self.selection = Selection::None;
            self.group.clear();
            self.dirty = true;
            self.model_version = self.model_version.wrapping_add(1);
            if matches!(self.sim_state, SimState::Success | SimState::Truncated) {
                self.sim_state = SimState::Outdated;
            }
            if self.review_open {
                self.refresh_review();
            }
            if !self.hgl_waypoints.is_empty() {
                self.rebuild_hgl();
            }
            let msg = format!("Undo berhasil ({} langkah tersisa).", self.undo_stack.len());
            self.status_msg = msg.clone();
            self.show_toast(msg, false);
        }
    }

    fn perform_redo(&mut self) {
        if let Some(next) = self.redo_stack.pop_back() {
            let cur = std::sync::Arc::new(self.doc.active_model().clone());
            self.undo_stack.push_back(cur);
            if self.undo_stack.len() > 40 {
                self.undo_stack.pop_front();
            }
            *self.doc.active_model_mut() = (*next).clone();
            self.undo_baseline = next;
            self.last_mutation_at = None;
            self.selection = Selection::None;
            self.group.clear();
            self.dirty = true;
            self.model_version = self.model_version.wrapping_add(1);
            if matches!(self.sim_state, SimState::Success | SimState::Truncated) {
                self.sim_state = SimState::Outdated;
            }
            if self.review_open {
                self.refresh_review();
            }
            if !self.hgl_waypoints.is_empty() {
                self.rebuild_hgl();
            }
            let msg = format!("Redo berhasil ({} langkah tersisa).", self.redo_stack.len());
            self.status_msg = msg.clone();
            self.show_toast(msg, false);
        }
    }

    fn refresh_review(&mut self) {
        let model = self.doc.active_model();
        let res_ref = self.results.as_ref();
        self.review_issues = run_network_review(model, res_ref, self.near_miss_tol);
        self.alarm_summaries = if let Some(res) = res_ref {
            evaluate_hydraulic_alarms(model, res).1
        } else {
            Vec::new()
        };
        if let Some(sel) = self.review_selected {
            if sel >= self.review_issues.len() {
                self.review_selected = if self.review_issues.is_empty() { None } else { Some(0) };
            }
        }
        self.canvas_state.review_highlight = self
            .review_selected
            .and_then(|i| self.review_issues.get(i))
            .map(|iss| (iss.x, iss.y));
    }

    fn open_review_for_alarm(&mut self, rule_id: usize) {
        self.review_open = true;
        self.review_filter = ReviewFilter::AlarmRule(rule_id);
        self.refresh_review();
        if let Some(first_idx) = self
            .review_issues
            .iter()
            .position(|iss| iss.alarm_rule_id == Some(rule_id))
        {
            self.focus_review_issue(first_idx);
        }
    }

    fn rebuild_hgl(&mut self) {
        self.hgl_profile = build_hgl_profile(
            self.doc.active_model(),
            self.results.as_ref(),
            self.current_step,
            &self.hgl_waypoints,
        );
    }

    fn trigger_simulation(&mut self, silent_popup: bool) {
        if self.sim_rx.is_some() {
            return;
        }
        self.startup_sim_silent = silent_popup;
        let temp_inp_dir = match tempfile::Builder::new()
            .prefix("waterust_inp_")
            .tempdir_in(crate::platform::app_temp_dir())
        {
            Ok(d) => d,
            Err(e) => {
                let err = SimulationError {
                    summary: format!("Gagal membuat direktori sementara .inp: {e}"),
                    details: Vec::new(),
                    raw_report: String::new(),
                };
                self.sim_state = SimState::Failed;
                self.status_msg = err.summary.clone();
                self.last_error = Some(err.clone());
                self.modals.sim_popup_kind = Some(SimPopupKind::Error(err));
                self.modals.show_sim_popup = true;
                return;
            }
        };
        let temp_str = temp_inp_dir.path().join("active.inp").to_string_lossy().to_string();
        let quality_type = self.doc.active_model().options.quality_type;

        if let Err(e) = save_inp_file(&temp_str, self.doc.active_model(), true) {
            let err = SimulationError {
                summary: e.clone(),
                details: vec![e],
                raw_report: String::new(),
            };
            self.sim_state = SimState::Failed;
            self.status_msg = err.summary.clone();
            self.last_error = Some(err.clone());
            self.modals.sim_popup_kind = Some(SimPopupKind::Error(err));
            self.modals.show_sim_popup = true;
            return;
        }

        let (tx, rx) = mpsc::channel();
        self.sim_rx = Some(rx);
        self.sim_state = SimState::Running;
        self.status_msg = "Menjalankan OWA-EPANET 2.3 di background worker...".into();

        std::thread::spawn(move || {
            // Keep `temp_inp_file` alive for the duration of the run; auto-deletes on drop
            let res = run_inp_simulation(&temp_str, quality_type);
            drop(temp_inp_dir);
            let _ = tx.send(res);
        });
    }

    fn poll_simulation(&mut self, ctx: &egui::Context) {
        if self.sim_rx.is_none() {
            return;
        }
        let outcome_opt = self.sim_rx.as_ref().and_then(|rx| rx.try_recv().ok());
        if let Some(outcome) = outcome_opt {
            self.sim_rx = None;
            match outcome {
                Ok(res) => {
                    let steps = res.steps.len();
                    let ms = res.elapsed_ms;
                    let warns = res.warnings.len();
                    let is_truncated = res.completion == SimulationCompletion::Truncated;
                    self.current_step = self.current_step.min(steps.saturating_sub(1));
                    let summary = res.to_summary(self.doc.active_model());
                    let sc_idx = self.doc.active_scenario;
                    if let Some(sc) = self.doc.scenarios.get_mut(sc_idx) {
                        sc.last_summary = Some(summary);
                    }
                    self.results = Some(res);
                    self.last_error = None;
                    self.sim_state = if is_truncated {
                        SimState::Truncated
                    } else {
                        SimState::Success
                    };
                    if let Some(r) = self.results.as_ref() {
                        self.zones = crate::model::analysis::compute_hydraulic_zones(self.doc.active_model(), r);
                    }
                    self.refresh_review();
                    let msg = if is_truncated {
                        format!("Simulasi TERPOTONG pada batas {steps} langkah ({ms} ms) — hasil tidak lengkap!")
                    } else if warns > 0 {
                        format!("Simulation was successful ({steps} steps · {ms} ms · {warns} warnings)")
                    } else {
                        format!("Simulation was successful ({steps} steps · {ms} ms)")
                    };
                    self.status_msg = msg.clone();
                    if !self.hgl_waypoints.is_empty() {
                        self.rebuild_hgl();
                    }
                    if is_truncated {
                        self.show_toast(msg, true);
                    } else if !self.startup_sim_silent {
                        if self.modals.sim_popup_enabled {
                            self.modals.sim_popup_kind = Some(SimPopupKind::Success);
                            self.modals.show_sim_popup = true;
                        } else {
                            self.show_toast(format!("[OK] {msg}"), false);
                        }
                    }
                    self.startup_sim_silent = false;
                }
                Err(err) => {
                    self.sim_state = SimState::Failed;
                    self.status_msg = format!("Simulation failed: {}", err.summary);
                    self.last_error = Some(err.clone());
                    self.modals.sim_popup_kind = Some(SimPopupKind::Error(err));
                    self.modals.show_sim_popup = true;
                    self.startup_sim_silent = false;
                }
            }
        } else {
            ctx.request_repaint_after(Duration::from_millis(24));
        }
    }

    fn is_discrete_gpu(&self) -> bool {
        let up = self.gpu_name.to_uppercase();
        up.contains("NVIDIA") || up.contains("RTX") || up.contains("GTX") || up.contains("QUADRO") || up.contains("RADEON RX") || up.contains("ARC")
    }

    fn preferred_dem_tex_cap(&self) -> usize {
        let cap = if self.is_discrete_gpu() { 3072 } else { 1536 };
        cap.min(self.gpu_max_tex.max(1024) as usize)
    }

    fn add_backdrop_dialog(&mut self, _ctx: &egui::Context) {
        if self.raster_job.is_some() {
            self.show_toast("Sedang memuat raster lain, mohon tunggu sebentar...".into(), true);
            return;
        }
        if let Some(paths) = crate::platform::FileDialog::new()
            .add_filter(
                "Backdrop Images & GeoPDF",
                &["jpg", "jpeg", "png", "tif", "tiff", "pdf"],
            )
            .pick_files()
        {
            let p_strs: Vec<String> = paths.into_iter().map(|p| p.to_string_lossy().to_string()).collect();
            self.prompt_raster_import(RasterImportKind::Backdrop, p_strs);
        }
    }

    fn prompt_raster_import(&mut self, kind: RasterImportKind, paths: Vec<String>) {
        if paths.is_empty() {
            return;
        }
        let orig_dims = peek_raster_dimensions(&paths[0]);
        self.modals.pending_raster_import = Some(PendingRasterImport {
            kind,
            paths,
            orig_dims,
            preset: RasterScalePreset::Res1080p,
            custom_max_px: 1920,
        });
    }

    fn start_load_backdrops_async(&mut self, paths: Vec<String>, max_dim: Option<usize>) {
        if paths.is_empty() || self.raster_job.is_some() {
            return;
        }
        let fallback_bounds = self.doc.active_model().bounds();
        let geo = self.doc.active_model().geo;
        let start_id = self.next_backdrop_id;
        self.next_backdrop_id += paths.len();
        let max_tex = max_dim.map(|d| d as u32);

        let title = if paths.len() == 1 {
            let fname = std::path::Path::new(&paths[0])
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "Backdrop".into());
            format!("Loading Backdrop: {fname}")
        } else {
            format!("Loading {} Backdrop Layers...", paths.len())
        };

        let (tx, rx) = mpsc::channel();
        self.raster_job = Some(ActiveRasterJob {
            title,
            progress: 0.04_f32,
            stage: "Memulai pembacaan file di background...".into(),
            rx,
        });

        std::thread::spawn(move || {
            let total = paths.len();
            let mut ok_count = 0usize;
            let mut last_err: Option<String> = None;
            for (idx, p_str) in paths.into_iter().enumerate() {
                let id = start_id + idx;
                let tx_p = tx.clone();
                let res = prepare_backdrop_with_progress(
                    id,
                    &p_str,
                    fallback_bounds,
                    &geo,
                    max_tex,
                    |frac, msg| {
                        let overall = (idx as f32 + frac) / (total.max(1) as f32);
                        let _ = tx_p.send(RasterJobMsg::Progress(overall, format!("[{}/{}] {msg}", idx + 1, total)));
                    },
                );
                match res {
                    Ok(prep) => {
                        ok_count += 1;
                        let _ = tx.send(RasterJobMsg::BackdropReady(prep));
                    }
                    Err(e) => last_err = Some(e),
                }
            }
            if ok_count > 0 {
                let _ = tx.send(RasterJobMsg::BatchDone(ok_count));
            } else if let Some(err) = last_err {
                let _ = tx.send(RasterJobMsg::Failed(err));
            }
        });
    }

    fn load_dem_dialog(&mut self, _ctx: &egui::Context) {
        if self.raster_job.is_some() {
            self.show_toast("Sedang memuat raster lain, mohon tunggu sebentar...".into(), true);
            return;
        }
        if let Some(path) = crate::platform::FileDialog::new()
            .add_filter("DEM Elevation (GeoTIFF / ASCII Grid)", &["tif", "tiff", "asc", "grd"])
            .pick_file()
        {
            self.prompt_raster_import(RasterImportKind::Dem, vec![path.to_string_lossy().to_string()]);
        }
    }

    fn start_load_dem_async(&mut self, path: String, max_grid_dim: Option<usize>) {
        if self.raster_job.is_some() {
            return;
        }
        let fb = self.doc.active_model().bounds();
        let max_tex = self.preferred_dem_tex_cap().min(2048);
        let fname = std::path::Path::new(&path)
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "DEM".into());

        let (tx, rx) = mpsc::channel();
        self.raster_job = Some(ActiveRasterJob {
            title: format!("Loading DEM: {fname}"),
            progress: 0.04_f32,
            stage: "Memulai pembacaan DEM di background...".into(),
            rx,
        });

        std::thread::spawn(move || {
            let tx_p = tx.clone();
            match prepare_dem_with_progress(&path, fb, max_grid_dim, max_tex, |frac, msg| {
                let _ = tx_p.send(RasterJobMsg::Progress(frac, msg.to_string()));
            }) {
                Ok(prep) => {
                    let _ = tx.send(RasterJobMsg::DemReady(prep));
                }
                Err(e) => {
                    let _ = tx.send(RasterJobMsg::Failed(e));
                }
            }
        });
    }

    fn poll_export_jobs(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.canvas_preview_rx {
            match rx.try_recv() {
                Ok((gen, res, ms)) => {
                    self.canvas_preview_rx = None;
                    if gen == self.canvas_preview_gen {
                        self.modals.canvas_preview_busy = false;
                        if let Ok(rgba) = res {
                            self.modals.export_last_render_ms = ms;
                            self.modals.export_canvas_rendered_w = rgba.width();
                            let cimg = egui::ColorImage::from_rgba_unmultiplied(
                                [rgba.width() as usize, rgba.height() as usize],
                                rgba.as_raw(),
                            );
                            self.modals.canvas_preview_tex = Some(ctx.load_texture(
                                "canvas_print_preview",
                                cimg,
                                egui::TextureOptions::LINEAR,
                            ));
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(30));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.canvas_preview_rx = None;
                    self.modals.canvas_preview_busy = false;
                }
            }
        }
        if let Some(rx) = &self.profile_preview_rx {
            match rx.try_recv() {
                Ok((gen, res, ms)) => {
                    self.profile_preview_rx = None;
                    if gen == self.profile_preview_gen {
                        self.modals.profile_preview_busy = false;
                        if let Ok(rgba) = res {
                            self.modals.export_last_render_ms = ms;
                            self.modals.export_profile_rendered_w = rgba.width();
                            let cimg = egui::ColorImage::from_rgba_unmultiplied(
                                [rgba.width() as usize, rgba.height() as usize],
                                rgba.as_raw(),
                            );
                            self.modals.profile_preview_tex = Some(ctx.load_texture(
                                "profile_print_preview",
                                cimg,
                                egui::TextureOptions::LINEAR,
                            ));
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(30));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.profile_preview_rx = None;
                    self.modals.profile_preview_busy = false;
                }
            }
        }
        if let Some(rx) = &self.export_job_rx {
            match rx.try_recv() {
                Ok((kind_lbl, path, res)) => {
                    self.export_job_rx = None;
                    self.modals.export_busy_label = None;
                    match res {
                        Ok(()) => {
                            self.modals.last_exported_path = Some(path.clone());
                            self.show_toast(format!("{kind_lbl} berhasil diekspor ke {path}"), false);
                        }
                        Err(e) => self.show_toast(e, true),
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(30));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.export_job_rx = None;
                    self.modals.export_busy_label = None;
                }
            }
        }
    }

    fn poll_autosave(&mut self) {
        if let Some(rx) = &self.autosave_rx {
            match rx.try_recv() {
                Ok(()) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.autosave_rx = None;
                    self.autosave_in_progress = false;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if self.dirty
            && !self.autosave_in_progress
            && self.last_autosave_at.elapsed() >= Duration::from_secs(120)
        {
            self.last_autosave_at = Instant::now();
            self.autosave_in_progress = true;
            let snap = FullProjectFile {
                format_version: crate::io::project::CURRENT_PROJECT_FORMAT_VERSION,
                doc: self.doc.clone(),
                workspace: None,
            };
            let bpath = autosave_backup_path().to_string_lossy().to_string();
            let (tx, rx) = mpsc::channel();
            self.autosave_rx = Some(rx);
            thread::spawn(move || {
                let _ = save_full_project_file(&bpath, &snap);
                let _ = tx.send(());
            });
        }
    }

    fn poll_raster_job(&mut self, ctx: &egui::Context) {
        if self.raster_job.is_none() {
            return;
        }
        let mut msgs = Vec::new();
        let mut disconnected = false;
        if let Some(job) = &self.raster_job {
            loop {
                match job.rx.try_recv() {
                    Ok(m) => msgs.push(m),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }

        let mut finish_job = false;
        for msg in msgs {
            match msg {
                RasterJobMsg::Progress(p, st) => {
                    if let Some(job) = self.raster_job.as_mut() {
                        job.progress = p.clamp(0.0_f32, 1.0_f32);
                        job.stage = st;
                    }
                }
                RasterJobMsg::DemReady(prep) => {
                    let mut layer = DemLayer::from_prepared(ctx, prep);
                    let model_empty = self.doc.active_model().nodes.is_empty();
                    layer.sync_with_model_geo(&mut self.doc.active_model_mut().geo, model_empty);
                    if layer.geo_detected && self.canvas_state.last_rect.width() > 60.0 {
                        self.canvas_state.camera.cancel_anim();
                        self.canvas_state.camera.fit_bounds(
                            self.canvas_state.last_rect,
                            layer.min_x,
                            layer.min_y,
                            layer.max_x,
                            layer.max_y,
                        );
                    }
                    self.dirty = true;
                    let msg = format!(
                        "DEM '{}' dimuat ({}x{} · Elev {:.1}..{:.1} {})",
                        layer.name,
                        layer.width,
                        layer.height,
                        layer.min_elev,
                        layer.max_elev,
                        self.doc.active_model().options.units.head_unit()
                    );
                    self.dem = Some(layer);
                    self.create_defaults.use_dem_elev = true;
                    self.side_tab = SideTab::Map;
                    self.right_panel_open = true;
                    self.status_msg = msg.clone();
                    self.show_toast(msg, false);
                    finish_job = true;
                }
                RasterJobMsg::BackdropReady(prep) => {
                    let mut layer = BackdropLayer::from_prepared(ctx, prep);
                    let model_empty = self.doc.active_model().nodes.is_empty();
                    layer.sync_with_model_geo(&mut self.doc.active_model_mut().geo, model_empty);
                    if layer.geo_source != crate::io::backdrop::GeoSourceKind::Manual
                        && self.canvas_state.last_rect.width() > 60.0
                    {
                        self.canvas_state.camera.cancel_anim();
                        self.canvas_state.camera.fit_bounds(
                            self.canvas_state.last_rect,
                            layer.min_x,
                            layer.min_y,
                            layer.max_x,
                            layer.max_y,
                        );
                    }
                    self.dirty = true;
                    self.backdrops.push(layer);
                    self.side_tab = SideTab::Map;
                    self.right_panel_open = true;
                }
                RasterJobMsg::BatchDone(cnt) => {
                    let msg = format!("{cnt} backdrop layer berhasil ditambahkan.");
                    self.status_msg = msg.clone();
                    self.show_toast(msg, false);
                    finish_job = true;
                }
                RasterJobMsg::Failed(err) => {
                    self.status_msg = err.clone();
                    self.show_toast(err, true);
                    finish_job = true;
                }
            }
        }

        if finish_job || disconnected {
            self.raster_job = None;
        } else {
            ctx.request_repaint_after(Duration::from_millis(24));
        }
    }

    fn draw_raster_progress_modal(&self, ctx: &egui::Context, palette: &Palette) {
        let Some(job) = &self.raster_job else {
            return;
        };
        egui::Window::new(&job.title)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, vec2(0.0_f32, 0.0_f32))
            .fixed_size(vec2(420.0_f32, 0.0_f32))
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(&job.stage)
                        .size(12.0_f32)
                        .strong()
                        .color(palette.text_primary),
                );
                ui.add_space(8.0_f32);
                let smooth_p = ctx.animate_value_with_time(
                    Id::new("raster_progress_smooth"),
                    job.progress.clamp(0.0_f32, 1.0_f32),
                    0.22_f32,
                );
                ui.add(
                    egui::ProgressBar::new(smooth_p)
                        .show_percentage()
                        .animate(smooth_p < 0.99_f32)
                        .fill(palette.accent),
                );
                ui.add_space(6.0_f32);
                ui.label(
                    RichText::new(format!(
                        "Diproses di background thread agar UI tetap responsif · GPU: {}",
                        self.gpu_name
                    ))
                    .size(10.0_f32)
                    .color(palette.text_secondary),
                );
            });
    }

    fn execute_fetch_elev_from_dem(&mut self) {
        let Some(dem) = self.dem.as_ref() else {
            self.show_toast("Muat file DEM terlebih dahulu di tab Map.".into(), true);
            return;
        };
        let mut node_cnt = 0usize;
        let mut cust_cnt = 0usize;
        let model = self.doc.active_model_mut();
        for n in &mut model.nodes {
            if !n.auto_elev_dem || n.saved_manual_elevation.is_none() {
                n.saved_manual_elevation = Some(n.elevation);
            }
            n.auto_elev_dem = true;
            if let Some(e) = dem.sample(n.x, n.y) {
                n.elevation = e;
                node_cnt += 1;
            }
        }
        for c in &mut model.customers {
            if !c.auto_elev_dem || c.saved_manual_elevation.is_none() {
                c.saved_manual_elevation = Some(c.elevation);
            }
            c.auto_elev_dem = true;
            if let Some(e) = dem.sample(c.x, c.y) {
                c.elevation = e;
                cust_cnt += 1;
            }
        }
        self.can_revert_elev = true;
        let msg = format!("Fetch DEM selesai: {node_cnt} node & {cust_cnt} customer diperbarui (atribut DEM ON).");
        self.status_msg = msg.clone();
        self.show_toast(msg, false);
        self.mark_mutated();
    }

    fn revert_elev_to_manual(&mut self) {
        let mut restored = 0usize;
        let model = self.doc.active_model_mut();
        for n in &mut model.nodes {
            if let Some(prev) = n.saved_manual_elevation.take() {
                n.elevation = prev;
                restored += 1;
            }
            n.auto_elev_dem = false;
        }
        for c in &mut model.customers {
            if let Some(prev) = c.saved_manual_elevation.take() {
                c.elevation = prev;
                restored += 1;
            }
            c.auto_elev_dem = false;
        }
        self.can_revert_elev = false;
        let msg = format!("Revert selesai: {restored} elevasi dikembalikan ke nilai manual terakhir.");
        self.status_msg = msg.clone();
        self.show_toast(msg, false);
        self.mark_mutated();
    }

    fn execute_fetch_dist_from_map(&mut self) {
        let model = self.doc.active_model_mut();
        let node_map = model.node_index_map();
        let is_si = model.options.units.is_si();
        let geo = model.geo;
        let coords: Vec<(f64, f64)> = model.nodes.iter().map(|n| (n.x, n.y)).collect();
        let mut updated = 0usize;
        for l in &mut model.links {
            if l.kind != crate::model::network::LinkKind::Pipe {
                continue;
            }
            if !l.auto_length_map || l.saved_manual_length.is_none() {
                l.saved_manual_length = Some(l.length);
            }
            l.auto_length_map = true;
            if let (Some(&ai), Some(&bi)) = (node_map.get(&l.from), node_map.get(&l.to)) {
                let mut pts = Vec::with_capacity(l.vertices.len() + 2);
                pts.push(coords[ai]);
                pts.extend_from_slice(&l.vertices);
                pts.push(coords[bi]);
                let len = geo.polyline_length_in_units(&pts, is_si);
                if len.is_finite() && len > 0.1_f64 {
                    l.length = len;
                    updated += 1;
                }
            }
        }
        self.can_revert_dist = true;
        let msg = format!("Fetch Distance selesai: panjang {updated} pipa dihitung dari peta GIS (atribut Map ON).");
        self.status_msg = msg.clone();
        self.show_toast(msg, false);
        self.mark_mutated();
    }

    fn revert_dist_to_manual(&mut self) {
        let mut restored = 0usize;
        let model = self.doc.active_model_mut();
        for l in &mut model.links {
            if l.kind != crate::model::network::LinkKind::Pipe {
                continue;
            }
            if let Some(prev) = l.saved_manual_length.take() {
                l.length = prev;
                restored += 1;
            }
            l.auto_length_map = false;
        }
        self.can_revert_dist = false;
        let msg = format!("Revert selesai: panjang {restored} pipa dikembalikan ke nilai manual terakhir.");
        self.status_msg = msg.clone();
        self.show_toast(msg, false);
        self.mark_mutated();
    }

    fn update_window_title(&mut self, ctx: &egui::Context) {
        let star = if self.dirty { "*" } else { "" };
        let title = format!("WateRust Net : v1.0.2 - {}{}", self.file_label, star);
        if title != self.last_window_title {
            self.last_window_title = title.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }
    }

    fn build_full_project(&self) -> FullProjectFile {
        let ns_idx = match self.display.node_symbology {
            NodeSymbology::None => 0,
            NodeSymbology::Pressure => 1,
            NodeSymbology::Head => 2,
            NodeSymbology::Demand => 3,
            NodeSymbology::Quality => 4,
            NodeSymbology::Elevation => 5,
            NodeSymbology::BaseDemand => 6,
            NodeSymbology::InitQuality => 7,
            NodeSymbology::Emitter => 8,
        };
        let ls_idx = match self.display.link_symbology {
            LinkSymbology::None => 0,
            LinkSymbology::Velocity => 1,
            LinkSymbology::Flow => 2,
            LinkSymbology::Headloss => 3,
            LinkSymbology::Diameter => 4,
            LinkSymbology::Length => 5,
            LinkSymbology::Roughness => 6,
            LinkSymbology::MinorLoss => 7,
        };
        let bm_idx = crate::io::basemap::BasemapProvider::all()
            .iter()
            .position(|&p| p == self.display.basemap)
            .unwrap_or(0);

        let ws = SavedWorkspaceState {
            camera_2d: SavedCamera2D {
                center_x: self.canvas_state.camera.center_x,
                center_y: self.canvas_state.camera.center_y,
                px_per_unit: self.canvas_state.camera.px_per_unit,
                rotation_rad: self.canvas_state.camera.rotation_rad,
            },
            camera_3d: SavedCamera3D {
                yaw: self.camera_3d.yaw,
                pitch: self.camera_3d.pitch,
                distance: self.camera_3d.distance,
                target_x: self.camera_3d.target_x,
                target_y: self.camera_3d.target_y,
                target_z: self.camera_3d.target_z,
                z_exaggeration: self.camera_3d.z_exaggeration,
                show_energy_curtain: self.camera_3d.show_energy_curtain,
                show_wireframe: self.camera_3d.show_wireframe,
                show_labels: self.camera_3d.show_labels,
                snap_to_surface: self.camera_3d.snap_to_surface,
                surface_mode_idx: match self.camera_3d.surface_mode {
                    crate::ui::view3d::Surface3DMode::CanvasDraped => 0,
                    crate::ui::view3d::Surface3DMode::SimulatedPlane => 1,
                },
                xray_mode: self.camera_3d.xray_mode,
                z_scale_mult: self.camera_3d.z_scale_mult,
                nav_style_idx: match self.camera_3d.nav_style {
                    crate::ui::view3d::Nav3DStyle::SketchUp => 0,
                    crate::ui::view3d::Nav3DStyle::F3D => 1,
                },
            },
            view_3d: self.view_3d,
            show_legend: self.show_legend,
            node_symbology_idx: ns_idx,
            link_symbology_idx: ls_idx,
            node_range_auto: self.display.node_range_auto,
            node_range_min: self.display.node_range_min,
            node_range_max: self.display.node_range_max,
            link_range_auto: self.display.link_range_auto,
            link_range_min: self.display.link_range_min,
            link_range_max: self.display.link_range_max,
            basemap_idx: bm_idx,
            basemap_opacity: self.display.basemap_opacity,
            show_grid: self.display.show_grid,
            show_arrows: self.display.show_arrows,
            show_customers: self.display.show_customers,
            pipe_width_scale: self.display.pipe_width_scale,
            node_size_scale: self.display.node_size_scale,
            size_mode_idx: match self.display.size_mode {
                LabelSizeMode::Relative => 0,
                LabelSizeMode::Absolute => 1,
            },
            arrow_size_scale: Some(self.display.arrow_size_scale),
            node_labels: Some(encode_node_label_cfg(&self.display.node_labels)),
            link_labels: Some(encode_link_label_cfg(&self.display.link_labels)),
            export_kop: Some(SavedExportKop {
                drawing_title: self.modals.export_canvas_opts.drawing_title.clone(),
                subtitle_agency: self.modals.export_canvas_opts.subtitle_agency.clone(),
                drawn_by: self.modals.export_canvas_opts.drawn_by.clone(),
                checked_by: self.modals.export_canvas_opts.checked_by.clone(),
                revision: self.modals.export_canvas_opts.revision.clone(),
                sheet_no: self.modals.export_canvas_opts.sheet_no.clone(),
                paper_size_idx: PaperSize::all()
                    .iter()
                    .position(|&p| p == self.modals.export_canvas_opts.paper_size)
                    .unwrap_or(1),
                orientation_idx: match self.modals.export_canvas_opts.orientation {
                    PaperOrientation::Landscape => 0,
                    PaperOrientation::Portrait => 1,
                },
                dpi: self.modals.export_canvas_opts.dpi,
                template_idx: match self.modals.export_canvas_opts.template {
                    LayoutTemplate::EngineeringKop => 0,
                    LayoutTemplate::CleanMap => 1,
                },
            }),
            dem_cache: self.dem.as_ref().map(|d| d.to_cache()),
            backdrops: self
                .backdrops
                .iter()
                .map(|b| SavedBackdropMeta {
                    path: b.path.clone(),
                    visible: b.visible,
                    opacity: b.opacity,
                    min_x: b.min_x,
                    min_y: b.min_y,
                    max_x: b.max_x,
                    max_y: b.max_y,
                })
                .collect(),
            backdrop_caches: self.backdrops.iter().map(|b| b.to_cache()).collect(),
        };

        FullProjectFile {
            format_version: crate::io::project::CURRENT_PROJECT_FORMAT_VERSION,
            doc: self.doc.clone(),
            workspace: Some(ws),
        }
    }

    fn save_project_to_path(&mut self, path: &str) -> bool {
        let full = self.build_full_project();
        match save_full_project_file(path, &full) {
            Ok(()) => {
                let fname = std::path::Path::new(path)
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| path.to_string());
                self.current_file_path = Some(path.to_string());
                self.file_label = fname.clone();
                self.dirty = false;
                let _ = std::fs::remove_file(autosave_backup_path());
                self.recovery_backup_available = false;
                let msg = format!("Proyek tersimpan ke '{fname}' (termasuk kamera & cache DEM).");
                self.status_msg = msg.clone();
                self.show_toast(msg, false);
                true
            }
            Err(e) => {
                self.status_msg = e.clone();
                self.show_toast(e, true);
                false
            }
        }
    }

    fn save_current_project(&mut self) -> bool {
        if let Some(p) = self.current_file_path.clone() {
            self.save_project_to_path(&p)
        } else {
            self.save_project_as_dialog()
        }
    }

    fn save_project_as_dialog(&mut self) -> bool {
        let default_name = if self.file_label.ends_with(".epj") {
            self.file_label.clone()
        } else {
            "untitled.epj".into()
        };
        if let Some(path) = crate::platform::FileDialog::new()
            .set_file_name(default_name)
            .add_filter("WateRust Net Project (.epj)", &["epj"])
            .save_file()
        {
            return self.save_project_to_path(&path.to_string_lossy());
        }
        false
    }

    fn request_guarded_action(&mut self, action: PendingDiscardAction, ctx: &egui::Context) {
        if self.dirty {
            self.modals.pending_unsaved_action = Some(action);
        } else {
            self.execute_discard_action(action, ctx);
        }
    }

    fn execute_discard_action(&mut self, action: PendingDiscardAction, ctx: &egui::Context) {
        match action {
            PendingDiscardAction::CloseApp => {
                let _ = std::fs::remove_file(autosave_backup_path());
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            PendingDiscardAction::OpenProject => {
                self.open_model_file_dialog(ctx);
            }
            PendingDiscardAction::NewBlank => {
                self.load_blank_model();
            }
            PendingDiscardAction::LoadDemo => {
                self.load_demo_model();
            }
        }
    }

    /// Open Project (.epj ONLY — Item #6)
    fn open_model_file_dialog(&mut self, ctx: &egui::Context) {
        if let Some(path) = crate::platform::FileDialog::new()
            .add_filter("WateRust Net Project (.epj)", &["epj"])
            .pick_file()
        {
            self.open_project_epj_path(ctx, &path.to_string_lossy());
        }
    }

    fn open_project_epj_path(&mut self, ctx: &egui::Context, p_str: &str) {
        let fname = std::path::Path::new(p_str)
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| p_str.to_string());

        match load_full_project_file(p_str) {
            Ok(full) => {
                self.reset_workspace_state();
                self.doc = full.doc;

                if let Some(ws) = full.workspace {
                    self.canvas_state.camera.cancel_anim();
                    self.canvas_state.camera.center_x = ws.camera_2d.center_x;
                    self.canvas_state.camera.center_y = ws.camera_2d.center_y;
                    self.canvas_state.camera.px_per_unit = ws.camera_2d.px_per_unit;
                    self.canvas_state.camera.rotation_rad = ws.camera_2d.rotation_rad;
                    self.canvas_state.needs_fit = false;

                    self.camera_3d.anim = None;
                    self.camera_3d.yaw = ws.camera_3d.yaw;
                    self.camera_3d.pitch = ws.camera_3d.pitch;
                    self.camera_3d.distance = ws.camera_3d.distance;
                    self.camera_3d.target_x = ws.camera_3d.target_x;
                    self.camera_3d.target_y = ws.camera_3d.target_y;
                    self.camera_3d.target_z = ws.camera_3d.target_z;
                    self.camera_3d.z_exaggeration = ws.camera_3d.z_exaggeration;
                    self.camera_3d.show_energy_curtain = ws.camera_3d.show_energy_curtain;
                    self.camera_3d.show_wireframe = ws.camera_3d.show_wireframe;
                    self.camera_3d.show_labels = ws.camera_3d.show_labels;
                    self.camera_3d.snap_to_surface = ws.camera_3d.snap_to_surface;
                    self.camera_3d.surface_mode = match ws.camera_3d.surface_mode_idx {
                        1 => crate::ui::view3d::Surface3DMode::SimulatedPlane,
                        _ => crate::ui::view3d::Surface3DMode::CanvasDraped,
                    };
                    self.camera_3d.xray_mode = ws.camera_3d.xray_mode;
                    if ws.camera_3d.z_scale_mult.is_finite() && ws.camera_3d.z_scale_mult > 0.0 {
                        self.camera_3d.z_scale_mult = ws.camera_3d.z_scale_mult;
                    }
                    self.camera_3d.nav_style = match ws.camera_3d.nav_style_idx {
                        1 => crate::ui::view3d::Nav3DStyle::F3D,
                        _ => crate::ui::view3d::Nav3DStyle::SketchUp,
                    };
                    self.camera_3d.needs_fit = false;

                    self.view_3d = ws.view_3d;
                    self.show_legend = ws.show_legend;
                    self.display.node_symbology = match ws.node_symbology_idx {
                        0 => NodeSymbology::None,
                        1 => NodeSymbology::Pressure,
                        2 => NodeSymbology::Head,
                        3 => NodeSymbology::Demand,
                        4 => NodeSymbology::Quality,
                        5 => NodeSymbology::Elevation,
                        6 => NodeSymbology::BaseDemand,
                        7 => NodeSymbology::InitQuality,
                        8 => NodeSymbology::Emitter,
                        _ => NodeSymbology::None,
                    };
                    self.display.link_symbology = match ws.link_symbology_idx {
                        0 => LinkSymbology::None,
                        1 => LinkSymbology::Velocity,
                        2 => LinkSymbology::Flow,
                        3 => LinkSymbology::Headloss,
                        4 => LinkSymbology::Diameter,
                        5 => LinkSymbology::Length,
                        6 => LinkSymbology::Roughness,
                        7 => LinkSymbology::MinorLoss,
                        _ => LinkSymbology::None,
                    };
                    self.display.node_range_auto = ws.node_range_auto;
                    self.display.node_range_min = ws.node_range_min;
                    self.display.node_range_max = ws.node_range_max;
                    self.display.link_range_auto = ws.link_range_auto;
                    self.display.link_range_min = ws.link_range_min;
                    self.display.link_range_max = ws.link_range_max;
                    if let Some(&bm) = crate::io::basemap::BasemapProvider::all().get(ws.basemap_idx) {
                        self.display.basemap = bm;
                    }
                    self.display.basemap_opacity = ws.basemap_opacity;
                    self.display.show_grid = ws.show_grid;
                    self.display.show_arrows = ws.show_arrows;
                    self.display.show_customers = ws.show_customers;
                    self.display.pipe_width_scale = ws.pipe_width_scale;
                    self.display.node_size_scale = ws.node_size_scale;
                    self.display.size_mode = match ws.size_mode_idx {
                        1 => LabelSizeMode::Absolute,
                        _ => LabelSizeMode::Relative,
                    };
                    if let Some(ascl) = ws.arrow_size_scale {
                        self.display.arrow_size_scale = ascl.clamp(0.4, 3.0);
                    }
                    if let Some(nl) = ws.node_labels {
                        self.display.node_labels = decode_node_label_cfg(nl);
                    }
                    if let Some(ll) = ws.link_labels {
                        self.display.link_labels = decode_link_label_cfg(ll);
                    }
                    if let Some(kop) = ws.export_kop {
                        let o = &mut self.modals.export_canvas_opts;
                        o.drawing_title = kop.drawing_title;
                        o.subtitle_agency = kop.subtitle_agency;
                        o.drawn_by = kop.drawn_by;
                        o.checked_by = kop.checked_by;
                        o.revision = kop.revision;
                        o.sheet_no = kop.sheet_no;
                        if let Some(&ps) = PaperSize::all().get(kop.paper_size_idx) {
                            o.paper_size = ps;
                        }
                        o.orientation = match kop.orientation_idx {
                            1 => PaperOrientation::Portrait,
                            _ => PaperOrientation::Landscape,
                        };
                        if kop.dpi >= 72 && kop.dpi <= 1200 {
                            o.dpi = kop.dpi;
                        }
                        o.template = match kop.template_idx {
                            1 => LayoutTemplate::CleanMap,
                            _ => LayoutTemplate::EngineeringKop,
                        };
                    }

                    // Instant DEM restore from compressed cache (< 50ms, no heavy GeoTIFF decode!)
                    if let Some(cache) = ws.dem_cache {
                        self.dem = DemLayer::from_cache(ctx, cache);
                    }
                    // Instant Backdrop restore from embedded PNG cache (zero re-render!)
                    if !ws.backdrop_caches.is_empty() {
                        for bc in ws.backdrop_caches {
                            if let Some(layer) = BackdropLayer::from_cache(ctx, bc) {
                                self.next_backdrop_id = self.next_backdrop_id.max(layer.id + 1);
                                self.backdrops.push(layer);
                            }
                        }
                    } else if !ws.backdrops.is_empty() {
                        // Security: never auto-open UNC (\\host\share) or uncached arbitrary external paths from untrusted .epj files
                        let skipped = ws.backdrops.len();
                        self.show_toast(
                            format!("{skipped} backdrop legacy tanpa cache tidak dimuat otomatis demi keamanan; muat ulang lewat tab Map."),
                            false,
                        );
                    }
                } else {
                    self.canvas_state.needs_fit = true;
                    self.camera_3d.needs_fit = true;
                }

                self.current_file_path = Some(p_str.to_string());
                self.file_label = fname;
                self.dirty = false;
                self.reset_undo_history();
                self.refresh_review();
                let dem_tag = if self.dem.is_some() { " · DEM cache dimuat instan" } else { "" };
                let msg = format!(
                    "Proyek dibuka: {} nodes, {} links{dem_tag}",
                    self.doc.active_model().nodes.len(),
                    self.doc.active_model().links.len()
                );
                self.status_msg = msg.clone();
                self.show_toast(msg, false);
            }
            Err(e) => {
                self.status_msg = e.clone();
                self.show_toast(e, true);
            }
        }
    }

    /// Import Network (.inp / .net — supports MULTIPLE files & merges beside existing network! Item #7)
    fn import_network_dialog(&mut self) {
        if let Some(paths) = crate::platform::FileDialog::new()
            .add_filter("EPANET Network (.inp, .net)", &["inp", "net"])
            .pick_files()
        {
            let p_strs: Vec<String> = paths.into_iter().map(|p| p.to_string_lossy().to_string()).collect();
            self.import_network_paths(&p_strs);
        }
    }

    fn import_network_paths(&mut self, paths: &[String]) {
        let mut total_nodes = 0usize;
        let mut total_links = 0usize;
        let mut imported_files = 0usize;
        let mut last_err: Option<String> = None;

        // Ensure any pending coalesced edit is finalized before recording an undo snapshot for this import.
        if self.last_mutation_at.is_some() {
            self.undo_baseline = std::sync::Arc::new(self.doc.active_model().clone());
            self.last_mutation_at = None;
        }

        for p_str in paths {
            let lower = p_str.to_lowercase();
            let loaded = if lower.ends_with(".net") {
                load_net_file(p_str).map(|o| o.model)
            } else {
                load_inp_file(p_str)
            };
            match loaded {
                Ok(mut m) => {
                    if let Some((x0, y0, x1, y1)) = m.bounds() {
                        m.geo.auto_detect_from_bounds(x0, y0, x1, y1);
                    }
                    let (nn, nl) = self.doc.active_model_mut().merge_network(m, true);
                    total_nodes += nn;
                    total_links += nl;
                    imported_files += 1;
                }
                Err(e) => last_err = Some(e),
            }
        }

        if imported_files > 0 {
            self.results = None;
            self.last_error = None;
            self.sim_state = SimState::Outdated;
            self.selection = Selection::None;
            self.group.clear();
            self.canvas_state.needs_fit = true;
            self.camera_3d.needs_fit = true;
            self.mark_mutated();
            // Immediately advance undo baseline so subsequent edits don't coalesce into the import snapshot.
            self.undo_baseline = std::sync::Arc::new(self.doc.active_model().clone());
            self.last_mutation_at = None;
            self.refresh_review();
            let msg = format!(
                "Import Network: {imported_files} file digabungkan (+{total_nodes} nodes, +{total_links} links)."
            );
            self.status_msg = msg.clone();
            self.show_toast(msg, false);
        } else if let Some(err) = last_err {
            self.status_msg = err.clone();
            self.show_toast(err, true);
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<std::path::PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        for path in dropped {
            let p_str = path.to_string_lossy().to_string();
            let ext = path
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_lowercase();
            match ext.as_str() {
                "epj" => {
                    self.open_project_epj_path(ctx, &p_str);
                }
                "inp" | "net" => {
                    self.import_network_paths(&[p_str]);
                }
                "asc" | "grd" => {
                    self.prompt_raster_import(RasterImportKind::Dem, vec![p_str]);
                }
                "jpg" | "jpeg" | "png" | "tif" | "tiff" | "pdf" => {
                    self.prompt_raster_import(RasterImportKind::Backdrop, vec![p_str]);
                }
                "dxf" | "kml" | "kmz" | "gpkg" | "geojson" | "csv" | "tsv" => {
                    match crate::io::gis::inspect_gis_file(&p_str) {
                        Ok(prev) => {
                            self.modals.gis_mapping = crate::io::gis::auto_guess_mapping(&prev);
                            self.modals.gis_preview = Some(prev);
                            self.modals.gis_error = None;
                            self.modals.show_gis_wizard = true;
                        }
                        Err(e) => self.show_toast(e, true),
                    }
                }
                _ => {}
            }
        }
    }

    fn delete_group(&mut self) {
        if self.group.is_empty() {
            return;
        }
        let total = self.group.total_count();
        let mut node_idxs = self.group.nodes.clone();
        let mut link_idxs = self.group.links.clone();
        let mut cust_idxs = self.group.customers.clone();
        node_idxs.sort_unstable();
        node_idxs.dedup();
        node_idxs.reverse();
        link_idxs.sort_unstable();
        link_idxs.dedup();
        link_idxs.reverse();
        cust_idxs.sort_unstable();
        cust_idxs.dedup();
        cust_idxs.reverse();

        let model = self.doc.active_model_mut();
        for li in link_idxs {
            if li < model.links.len() {
                model.links.remove(li);
            }
        }
        let mut removed_node_ids = Vec::new();
        for ni in node_idxs {
            if ni < model.nodes.len() {
                removed_node_ids.push(model.nodes.remove(ni).id);
            }
        }
        if !removed_node_ids.is_empty() {
            model
                .links
                .retain(|l| !removed_node_ids.contains(&l.from) && !removed_node_ids.contains(&l.to));
        }
        for ci in cust_idxs {
            if ci < model.customers.len() {
                model.customers.remove(ci);
            }
        }
        self.group.clear();
        self.selection = Selection::None;
        let msg = format!("{total} aset grup dihapus.");
        self.status_msg = msg.clone();
        self.show_toast(msg, false);
        self.mark_mutated();
    }

    fn delete_selected(&mut self) {
        if !self.group.is_empty() {
            self.delete_group();
            return;
        }
        let model = self.doc.active_model_mut();
        match self.selection {
            Selection::Node(idx) if idx < model.nodes.len() => {
                let removed = model.nodes.remove(idx);
                model.links.retain(|l| l.from != removed.id && l.to != removed.id);
                self.selection = Selection::None;
                self.status_msg = format!("Node {} dihapus", removed.id);
                self.mark_mutated();
            }
            Selection::Link(idx) if idx < model.links.len() => {
                let removed = model.links.remove(idx);
                self.selection = Selection::None;
                self.status_msg = format!("Link {} dihapus", removed.id);
                self.mark_mutated();
            }
            Selection::Customer(idx) if idx < model.customers.len() => {
                let removed = model.customers.remove(idx);
                self.selection = Selection::None;
                self.status_msg = format!("Customer {} dihapus", removed.id);
                self.mark_mutated();
            }
            Selection::Annotation(idx) if idx < model.annotations.len() => {
                let removed = model.annotations.remove(idx);
                self.selection = Selection::None;
                self.status_msg = format!("Text {} dihapus", removed.id);
                self.mark_mutated();
            }
            _ => {}
        }
    }

    fn disconnect_selected_customer(&mut self) {
        if !self.group.customers.is_empty() {
            let mut cnt = 0usize;
            let cidxs = self.group.customers.clone();
            let model = self.doc.active_model_mut();
            for ci in cidxs {
                if let Some(cp) = model.customers.get_mut(ci) {
                    cp.connected_link_id = None;
                    cp.connected_node_id = None;
                    cp.snap_point = None;
                    cnt += 1;
                }
            }
            if cnt > 0 {
                self.status_msg = format!("{cnt} Customer diputus (Disconnected)");
                self.mark_mutated();
            }
            return;
        }
        if let Selection::Customer(idx) = self.selection {
            if let Some(cp) = self.doc.active_model_mut().customers.get_mut(idx) {
                cp.connected_link_id = None;
                cp.connected_node_id = None;
                cp.snap_point = None;
                let cid = cp.id.clone();
                self.status_msg = format!("Customer {cid} diputus (Disconnected)");
                self.mark_mutated();
            }
        }
    }

    fn toggle_active_selected(&mut self) {
        if !self.group.is_empty() {
            let grp = self.group.clone();
            let model = self.doc.active_model_mut();
            for &i in &grp.nodes {
                if let Some(n) = model.nodes.get_mut(i) { n.active = !n.active; }
            }
            for &i in &grp.links {
                if let Some(l) = model.links.get_mut(i) { l.active = !l.active; }
            }
            for &i in &grp.customers {
                if let Some(c) = model.customers.get_mut(i) { c.active = !c.active; }
            }
            self.status_msg = format!("Active Topology di-toggle pada {} aset grup", grp.total_count());
            self.mark_mutated();
            return;
        }
        let model = self.doc.active_model_mut();
        match self.selection {
            Selection::Node(idx) if idx < model.nodes.len() => {
                model.nodes[idx].active = !model.nodes[idx].active;
                let id = model.nodes[idx].id.clone();
                let st = if model.nodes[idx].active { "Active" } else { "Inactive" };
                self.status_msg = format!("Node {id} -> {st}");
                self.mark_mutated();
            }
            Selection::Link(idx) if idx < model.links.len() => {
                model.links[idx].active = !model.links[idx].active;
                let id = model.links[idx].id.clone();
                let st = if model.links[idx].active { "Active" } else { "Inactive" };
                self.status_msg = format!("Link {id} -> {st}");
                self.mark_mutated();
            }
            Selection::Customer(idx) if idx < model.customers.len() => {
                model.customers[idx].active = !model.customers[idx].active;
                let id = model.customers[idx].id.clone();
                let st = if model.customers[idx].active { "Active" } else { "Inactive" };
                self.status_msg = format!("Customer {id} -> {st}");
                self.mark_mutated();
            }
            _ => {}
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let mut open_search = false;
        let mut toggle_review = false;
        let mut run_sim = false;
        let mut do_save = false;
        let mut do_undo = false;
        let mut do_redo = false;

        let wants_kb = ctx.wants_keyboard_input();
        ctx.input(|i| {
            if i.modifiers.command && i.key_pressed(Key::S) {
                do_save = true;
            }
            if !wants_kb && i.modifiers.command && i.key_pressed(Key::Z) {
                if i.modifiers.shift {
                    do_redo = true;
                } else {
                    do_undo = true;
                }
            }
            if !wants_kb && i.modifiers.command && i.key_pressed(Key::Y) {
                do_redo = true;
            }
            if i.modifiers.command && i.key_pressed(Key::K) {
                open_search = true;
            }
            if i.modifiers.command && i.key_pressed(Key::B) {
                toggle_review = true;
            }
            if i.modifiers.shift && i.key_pressed(Key::Enter) {
                run_sim = true;
            }
        });

        if do_save {
            self.save_current_project();
            return;
        }
        if do_undo {
            self.perform_undo();
            return;
        }
        if do_redo {
            self.perform_redo();
            return;
        }
        if open_search {
            self.modals.show_search = !self.modals.show_search;
            self.modals.search_query.clear();
            self.modals.search_cursor = 0;
            self.modals.search_just_opened = true;
            return;
        }
        if toggle_review {
            self.review_open = !self.review_open;
            if self.review_open {
                self.refresh_review();
            } else {
                self.canvas_state.review_highlight = None;
            }
            return;
        }
        if run_sim {
            self.trigger_simulation(false);
            return;
        }

        if ctx.wants_keyboard_input()
            || self.modals.show_search
            || self.modals.show_welcome
            || self.modals.show_sim_popup
            || self.modals.pending_orphan_delete.is_some()
            || self.modals.pending_fetch_confirm.is_some()
            || self.modals.pending_unsaved_action.is_some()
            || self.modals.pending_raster_import.is_some()
            || self.modals.show_export_canvas
            || self.modals.show_export_profile
        {
            return;
        }

        if self.review_open && !self.review_issues.is_empty() {
            let mut move_dir = 0i32;
            let mut do_fix = false;
            ctx.input(|i| {
                if i.key_pressed(Key::ArrowDown) {
                    move_dir = 1;
                } else if i.key_pressed(Key::ArrowUp) {
                    move_dir = -1;
                } else if i.key_pressed(Key::Enter) && !i.modifiers.shift {
                    do_fix = true;
                }
            });
            if move_dir != 0 {
                let len = self.review_issues.len();
                let next = match self.review_selected {
                    None => 0,
                    Some(cur) => {
                        if move_dir > 0 {
                            (cur + 1) % len
                        } else if cur == 0 {
                            len - 1
                        } else {
                            cur - 1
                        }
                    }
                };
                self.focus_review_issue(next);
                return;
            }
            if do_fix {
                if let Some(idx) = self.review_selected {
                    self.request_review_issue_fix(idx);
                    return;
                }
            }
        }

        let mut disconnect_cp = false;
        let mut toggle_active = false;
        let mut delete_sel = false;
        let mut select_all = false;

        ctx.input(|i| {
            if i.modifiers.command && i.key_pressed(Key::A) {
                select_all = true;
            } else if i.key_pressed(Key::Num1) || i.key_pressed(Key::Escape) {
                self.tool = ActiveTool::Select;
                self.canvas_state.drawing_link_from = None;
                if i.key_pressed(Key::Escape) {
                    self.selection = Selection::None;
                    self.group.clear();
                    self.canvas_state.polygon_pts.clear();
                    self.canvas_state.active_trace = None;
                    self.modals.k_calc_pick_on_map = false;
                }
            } else if i.key_pressed(Key::Num9) || (!i.modifiers.command && i.key_pressed(Key::B)) {
                self.tool = ActiveTool::SelectRegion;
                self.canvas_state.drawing_link_from = None;
            } else if i.key_pressed(Key::Num2) {
                self.tool = ActiveTool::AddJunction;
                self.canvas_state.drawing_link_from = None;
            } else if i.key_pressed(Key::Num3) {
                self.tool = ActiveTool::AddReservoir;
                self.canvas_state.drawing_link_from = None;
            } else if i.key_pressed(Key::Num4) {
                self.tool = ActiveTool::AddTank;
                self.canvas_state.drawing_link_from = None;
            } else if i.key_pressed(Key::Num5) {
                self.tool = ActiveTool::AddPipe;
                self.canvas_state.drawing_link_from = None;
            } else if i.key_pressed(Key::Num6) {
                self.tool = ActiveTool::AddPump;
                self.canvas_state.drawing_link_from = None;
            } else if i.key_pressed(Key::Num7) {
                self.tool = ActiveTool::AddValve;
                self.canvas_state.drawing_link_from = None;
            } else if i.key_pressed(Key::Num8) {
                self.tool = ActiveTool::AddCustomer;
                self.canvas_state.drawing_link_from = None;
            } else if i.key_pressed(Key::Num0) {
                self.tool = ActiveTool::AddText;
                self.canvas_state.drawing_link_from = None;
            } else if i.key_pressed(Key::M) {
                self.tool = ActiveTool::MoveItem;
                self.canvas_state.drawing_link_from = None;
            } else if i.key_pressed(Key::T) {
                self.tool = ActiveTool::Trace;
                self.canvas_state.drawing_link_from = None;
            } else if i.key_pressed(Key::F) {
                self.canvas_state.needs_fit = true;
                self.camera_3d.needs_fit = true;
            } else if i.modifiers.shift && i.key_pressed(Key::D) {
                disconnect_cp = true;
            } else if i.modifiers.shift && i.key_pressed(Key::A) {
                toggle_active = true;
            } else if i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace) {
                delete_sel = true;
            }
        });

        if select_all {
            let m = self.doc.active_model();
            self.selection = Selection::None;
            self.group.set_nodes(0..m.nodes.len());
            self.group.set_links(0..m.links.len());
            self.group.set_customers(0..m.customers.len());
            self.side_tab = SideTab::Asset;
            self.right_panel_open = true;
            self.status_msg = format!(
                "Semua aset terpilih ({} node, {} link, {} customer)",
                self.group.nodes.len(),
                self.group.links.len(),
                self.group.customers.len()
            );
        }

        if disconnect_cp {
            self.disconnect_selected_customer();
        }
        if toggle_active {
            self.toggle_active_selected();
        }
        if delete_sel {
            self.delete_selected();
        }
    }

    fn focus_review_issue(&mut self, idx: usize) {
        if let Some(iss) = self.review_issues.get(idx).cloned() {
            self.review_selected = Some(idx);
            self.canvas_state.review_highlight = Some((iss.x, iss.y));
            self.canvas_state.camera.zoom_to_point(iss.x, iss.y, 1.5);
            if let Some(nid) = &iss.node_id {
                if let Some(ni) = self.doc.active_model().nodes.iter().position(|n| &n.id == nid) {
                    self.selection = Selection::Node(ni);
                }
            } else if let Some(lid) = &iss.link_id {
                if let Some(li) = self.doc.active_model().links.iter().position(|l| &l.id == lid) {
                    self.selection = Selection::Link(li);
                }
            }
            if let Some(&(step_idx, _, _)) = iss.alarm_occurrences.first() {
                if let Some(res) = &self.results {
                    if step_idx < res.steps.len() {
                        self.playing = false;
                        self.current_step = step_idx;
                        if !self.hgl_waypoints.is_empty() {
                            self.rebuild_hgl();
                        }
                    }
                }
            }
        }
    }

    fn request_review_issue_fix(&mut self, idx: usize) {
        if let Some(fix) = self.review_issues.get(idx).map(|i| i.fix.clone()) {
            if let ReviewFix::DeleteNode(nid) = fix {
                // Prompt confirmation before deleting orphan node: Y(Enter)/N(Esc)
                self.modals.pending_orphan_delete = Some((idx, nid));
                return;
            }
            self.execute_review_issue_fix(idx);
        }
    }

    fn execute_review_issue_fix(&mut self, idx: usize) {
        if let Some(fix) = self.review_issues.get(idx).map(|i| i.fix.clone()) {
            if let Some(msg) = apply_review_fix(self.doc.active_model_mut(), &fix) {
                self.status_msg = msg.clone();
                self.show_toast(msg, false);
                self.mark_mutated();
                self.refresh_review();
            }
        }
    }

    fn tick_playback(&mut self, ctx: &egui::Context) {
        if !self.playing {
            return;
        }
        let step_count = self.results.as_ref().map(|r| r.steps.len()).unwrap_or(0);
        if step_count <= 1 {
            self.playing = false;
            return;
        }
        let interval = Duration::from_secs_f32((0.65_f32 / self.play_speed).max(0.08_f32));
        if self.last_tick.elapsed() >= interval {
            self.current_step = (self.current_step + 1) % step_count;
            self.last_tick = Instant::now();
            if !self.hgl_waypoints.is_empty() {
                self.rebuild_hgl();
            }
        }
        ctx.request_repaint_after(Duration::from_millis(32));
    }

    fn draw_toast(&mut self, ctx: &egui::Context, canvas_rect: Rect, palette: &Palette) {
        let Some(toast) = &self.toast else {
            return;
        };
        let elapsed = toast.created_at.elapsed().as_secs_f32();
        let total_life = 5.0_f32;
        if elapsed >= total_life {
            self.toast = None;
            return;
        }
        let enter_dur = 0.18_f32;
        let exit_dur = 0.14_f32;
        let (alpha_f, y_shift) = if elapsed < enter_dur {
            let e = ease_out_cubic(elapsed / enter_dur);
            ctx.request_repaint();
            (e, (1.0_f32 - e) * -10.0_f32)
        } else if elapsed > total_life - exit_dur {
            let t = ((total_life - elapsed) / exit_dur).clamp(0.0_f32, 1.0_f32);
            ctx.request_repaint();
            (t * t, (1.0_f32 - t) * -6.0_f32)
        } else {
            let sleep_ms = (((total_life - exit_dur) - elapsed) * 1000.0_f32).max(50.0_f32) as u64;
            ctx.request_repaint_after(Duration::from_millis(sleep_ms));
            (1.0_f32, 0.0_f32)
        };

        if canvas_rect.width() < 260.0 {
            return;
        }
        let base_bg = if toast.is_error { palette.danger } else { palette.success };
        let a = (alpha_f.clamp(0.0_f32, 1.0_f32) * 255.0_f32).round() as u8;
        let bg = Color32::from_rgba_unmultiplied(base_bg.r(), base_bg.g(), base_bg.b(), a);
        let fg = Color32::from_rgba_unmultiplied(255, 255, 255, a);
        let text = toast.text.clone();
        let mut dismiss = false;
        Area::new(Id::new("epanet_toast_banner"))
            .order(Order::Foreground)
            .fixed_pos(pos2(canvas_rect.right() - 340.0_f32, canvas_rect.top() + 14.0_f32 + y_shift))
            .show(ctx, |ui| {
                Frame::none()
                    .fill(bg)
                    .rounding(Rounding::same(9.0_f32))
                    .inner_margin(Margin::symmetric(12.0_f32, 8.0_f32))
                    .show(ui, |ui| {
                        ui.set_max_width(320.0_f32);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(text).size(11.5_f32).strong().color(fg));
                            if ui
                                .add(egui::Button::new(RichText::new("X").strong().color(fg)).frame(false))
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                dismiss = true;
                            }
                        });
                    });
            });
        if dismiss {
            self.toast = None;
        }
    }

    fn draw_top_bar(&mut self, ctx: &egui::Context, palette: &Palette) {
        let top_h = if cfg!(target_os = "android") { 56.0_f32 } else { 50.0_f32 };
        let top_pad = if cfg!(target_os = "android") { 4.0_f32 } else { 0.0_f32 };
        egui::TopBottomPanel::top("top_bar")
            .exact_height(top_h)
            .frame(
                Frame::none()
                    .fill(palette.panel_bg)
                    .stroke(Stroke::new(1.0_f32, palette.border))
                    .inner_margin(Margin {
                        left: 12.0_f32,
                        right: 12.0_f32,
                        top: top_pad,
                        bottom: 0.0_f32,
                    }),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0_f32;

                    crate::ui::icons::draw_app_logo(ui, 24.0_f32);
                    ui.label(RichText::new("WateRust Net").size(14.0_f32).strong().color(palette.text_primary));

                    ui.separator();

                    ui.menu_button(crate::ui::i18n::tr("File", "File"), |ui| {
                        if ui.button(crate::ui::i18n::tr("Dokumen Kosong Baru", "New Blank Document")).clicked() {
                            self.request_guarded_action(PendingDiscardAction::NewBlank, ctx);
                            ui.close_menu();
                        }
                        if ui.button(crate::ui::i18n::tr("Buka Proyek (.epj)...", "Open Project (.epj)...")).clicked() {
                            self.request_guarded_action(PendingDiscardAction::OpenProject, ctx);
                            ui.close_menu();
                        }
                        if ui.button(crate::ui::i18n::tr("Simpan Proyek (Ctrl+S)", "Save Project (Ctrl+S)")).clicked() {
                            self.save_current_project();
                            ui.close_menu();
                        }
                        if ui.button(crate::ui::i18n::tr("Simpan Sebagai (.epj)...", "Save Project As (.epj)...")).clicked() {
                            self.save_project_as_dialog();
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui.button(crate::ui::i18n::tr("Impor Jaringan (.inp / .net — Multi-File)...", "Import Network (.inp / .net — Multi-File Merge)...")).clicked() {
                            self.import_network_dialog();
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui.button(crate::ui::i18n::tr("Muat DEM Elevasi (.tif / .asc)...", "Load DEM Elevation (.tif / .asc)...")).clicked() {
                            self.load_dem_dialog(ctx);
                            ui.close_menu();
                        }
                        if ui.button(crate::ui::i18n::tr("Tambah Layer Backdrop (JPG, PNG, GeoTIFF, GeoPDF)...", "Add Backdrop Layer (JPG, PNG, TIFF/GeoTIFF, PDF/GeoPDF)...")).clicked() {
                            self.add_backdrop_dialog(ctx);
                            ui.close_menu();
                        }
                        if ui.button(crate::ui::i18n::tr("Impor GIS / CAD (DXF, KML/KMZ, GPKG, GeoJSON, CSV)...", "Import GIS / CAD (DXF, KML/KMZ, GPKG, GeoJSON, CSV)...")).clicked() {
                            self.modals.show_gis_wizard = true;
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui.button(crate::ui::i18n::tr("Ekspor EPANET (.inp)...", "Export EPANET (.inp)...")).clicked() {
                            if let Some(path) = crate::platform::FileDialog::new()
                                .set_file_name("model.inp")
                                .add_filter("EPANET INP", &["inp"])
                                .save_file()
                            {
                                let p = path.to_string_lossy().to_string();
                                match save_inp_file(&p, self.doc.active_model(), false) {
                                    Ok(()) => self.status_msg = format!("Diekspor ke {p}"),
                                    Err(e) => self.status_msg = e,
                                }
                            }
                            ui.close_menu();
                        }
                        if ui.button("Export GeoJSON (.geojson)...").clicked() {
                            if let Some(path) = crate::platform::FileDialog::new()
                                .set_file_name("network.geojson")
                                .add_filter("GeoJSON", &["geojson", "json"])
                                .save_file()
                            {
                                let p = path.to_string_lossy().to_string();
                                match export_geojson(&p, self.doc.active_model(), self.results.as_ref(), self.current_step) {
                                    Ok(()) => self.status_msg = format!("GeoJSON diekspor ke {p}"),
                                    Err(e) => self.status_msg = e,
                                }
                            }
                            ui.close_menu();
                        }
                        if ui.button(crate::ui::i18n::tr("Ekspor Kanvas (JPEG / PNG / PDF)...", "Export Canvas (JPEG / PNG / PDF)...")).clicked() {
                            ui.close_menu();
                            self.modals.export_canvas_opts.include_legend = self.show_legend;
                            self.modals.canvas_preview_tex = None;
                            self.modals.show_export_canvas = true;
                        }
                        if ui.button(crate::ui::i18n::tr("Ekspor Tabel CSV (.csv)...", "Export CSV Bundle (.csv)...")).clicked() {
                            if let Some(path) = crate::platform::FileDialog::new()
                                .set_file_name("network_tables.csv")
                                .add_filter("CSV", &["csv"])
                                .save_file()
                            {
                                let p = path.to_string_lossy().to_string();
                                match export_csv_bundle(&p, self.doc.active_model(), self.results.as_ref(), self.current_step) {
                                    Ok(()) => self.status_msg = format!("CSV diekspor ke {p}"),
                                    Err(e) => self.status_msg = e,
                                }
                            }
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui.button(crate::ui::i18n::tr("Muat Jaringan Demo (24j SI)", "Load Demo Network (24h SI)")).clicked() {
                            self.request_guarded_action(PendingDiscardAction::LoadDemo, ctx);
                            ui.close_menu();
                        }
                    });

                    ui.menu_button(crate::ui::i18n::tr("Data", "Data"), |ui| {
                        for (tab, lbl) in [
                            (OpDataTab::Options, crate::ui::i18n::tr("Opsi Simulasi (PDD / FAVAD / Kualitas)", "Simulation Options (PDD / FAVAD / Quality)")),
                            (OpDataTab::Patterns, crate::ui::i18n::tr("Pola Kebutuhan (Demand Patterns)", "Demand Patterns")),
                            (OpDataTab::Curves, crate::ui::i18n::tr("Kurva Pompa & Volume", "Pump & Volume Curves")),
                            (OpDataTab::Controls, crate::ui::i18n::tr("Kontrol Sederhana & Aturan", "Simple & Rule-Based Controls")),
                            (OpDataTab::AllocationRules, crate::ui::i18n::tr("Aturan Alokasi Pelanggan", "Customer Allocation Rules")),
                            (OpDataTab::CustomAttrs, crate::ui::i18n::tr("Atribut Kustom", "Custom Attributes")),
                        ] {
                            if ui.button(lbl).clicked() {
                                self.modals.show_op_data = true;
                                self.modals.op_tab = Some(tab);
                                ui.close_menu();
                            }
                        }
                    });

                    ui.separator();

                    // Scenario Selector with crisp vector Branch icon (no tofu glyph!)
                    let (br_rect, _) = ui.allocate_exact_size(vec2(16.0_f32, 16.0_f32), Sense::hover());
                    draw_icon(ui.painter(), br_rect, ToolIcon::Branch, palette.accent);
                    let cur_sc_name = self
                        .doc
                        .scenarios
                        .get(self.doc.active_scenario)
                        .map(|s| s.name.clone())
                        .unwrap_or_else(|| "Baseline".into());
                    egui::ComboBox::from_id_salt("top_scenario_cb")
                        .width(104.0_f32)
                        .selected_text(cur_sc_name)
                        .show_ui(ui, |ui| {
                            let mut switch_to = None;
                            for (i, sc) in self.doc.scenarios.iter().enumerate() {
                                if ui.selectable_label(i == self.doc.active_scenario, &sc.name).clicked() {
                                    switch_to = Some(i);
                                }
                            }
                            if let Some(idx) = switch_to {
                                self.switch_scenario(idx);
                            }
                        });

                    if icon_button(ui, palette, ToolIcon::Search, self.modals.show_search, "Search Assets (Ctrl+K)").clicked() {
                        self.modals.show_search = true;
                        self.modals.search_query.clear();
                        self.modals.search_cursor = 0;
                        self.modals.search_just_opened = true;
                    }
                    if icon_button(
                        ui,
                        palette,
                        ToolIcon::Calculator,
                        self.modals.show_k_calc,
                        crate::ui::i18n::tr("K Calculator — Koefisien Minor Headloss", "K Calculator — Minor Headloss Coefficient"),
                    )
                    .clicked()
                    {
                        self.modals.show_k_calc = !self.modals.show_k_calc;
                    }

                    if icon_button(
                        ui,
                        palette,
                        ToolIcon::Trace,
                        self.tool == ActiveTool::Trace,
                        crate::ui::i18n::tr("Trace Jaringan Hulu–Hilir (T)", "Upstream–Downstream Network Trace (T)"),
                    )
                    .clicked()
                    {
                        self.tool = if self.tool == ActiveTool::Trace {
                            ActiveTool::Select
                        } else {
                            ActiveTool::Trace
                        };
                        self.canvas_state.drawing_link_from = None;
                    }

                    ui.add_enabled_ui(!self.undo_stack.is_empty(), |ui| {
                        if icon_button(ui, palette, ToolIcon::Undo, false, crate::ui::i18n::tr("Urungkan (Ctrl+Z)", "Undo (Ctrl+Z)")).clicked() {
                            self.perform_undo();
                        }
                    });
                    ui.add_enabled_ui(!self.redo_stack.is_empty(), |ui| {
                        if icon_button(ui, palette, ToolIcon::Redo, false, crate::ui::i18n::tr("Ulangi (Ctrl+Y / Ctrl+Shift+Z)", "Redo (Ctrl+Y / Ctrl+Shift+Z)")).clicked() {
                            self.perform_redo();
                        }
                    });

                    // Compact icon toggles with active shadow feedback
                    let dt_active = self.bottom_drawer == BottomDrawer::DataTables;
                    if icon_button(
                        ui,
                        palette,
                        ToolIcon::Table,
                        dt_active,
                        crate::ui::i18n::tr("Data Tables — Tabel massal siap paste ke Excel", "Data Tables — Bulk Excel-ready attribute tables"),
                    )
                    .clicked()
                    {
                        self.bottom_drawer = if dt_active { BottomDrawer::None } else { BottomDrawer::DataTables };
                    }

                    let hgl_active = self.bottom_drawer == BottomDrawer::HglProfile || self.tool == ActiveTool::HglPicker;
                    if icon_button(
                        ui,
                        palette,
                        ToolIcon::ProfileChart,
                        hgl_active,
                        crate::ui::i18n::tr("EGL / HGL Profile — Profil garis energi hidraulis", "EGL / HGL Profile — Hydraulic energy grade profile"),
                    )
                    .clicked()
                    {
                        if hgl_active {
                            self.bottom_drawer = BottomDrawer::None;
                            self.hgl_waypoints.clear();
                            self.hgl_profile = None;
                            self.profile_hover_node = None;
                            if self.tool == ActiveTool::HglPicker {
                                self.tool = ActiveTool::Select;
                            }
                        } else {
                            self.bottom_drawer = BottomDrawer::HglProfile;
                            self.view_3d = false;
                            self.tool = ActiveTool::HglPicker;
                            self.status_msg = crate::ui::i18n::tr(
                                "EGL/HGL Profile aktif: klik node awal di peta lalu Double-Click node akhir",
                                "EGL/HGL Profile active: click start node on map then Double-Click end node",
                            )
                            .into();
                        }
                    }

                    let rev_word = crate::ui::i18n::tr("Audit", "Review");
                    let rev_lbl = if self.review_issues.is_empty() {
                        format!("{rev_word} (0)")
                    } else {
                        format!("{rev_word} ({})", self.review_issues.len())
                    };
                    if pill_toggle_button(
                        ui,
                        palette,
                        &rev_lbl,
                        self.review_open,
                        crate::ui::i18n::tr("Audit topologi otomatis (Ctrl+B)", "Automated topology audit (Ctrl+B)"),
                    )
                    .clicked()
                    {
                        self.review_open = !self.review_open;
                        if self.review_open {
                            self.refresh_review();
                        } else {
                            self.canvas_state.review_highlight = None;
                        }
                    }

                    ui.separator();

                    // Quick 2D / 3D Viewport Switcher + Auto-Elev DEM & Auto-Dist GIS toggles
                    if icon_button(
                        ui,
                        palette,
                        ToolIcon::Cube3D,
                        self.view_3d,
                        "Toggle 3D Terrain & Hydraulic Viewport (2D / 3D)",
                    )
                    .clicked()
                    {
                        self.view_3d = !self.view_3d;
                        if self.view_3d {
                            self.camera_3d.needs_fit = true;
                        }
                    }

                    if icon_button(
                        ui,
                        palette,
                        ToolIcon::Legend,
                        self.show_legend,
                        "Toggle Floating Symbology Legend",
                    )
                    .clicked()
                    {
                        self.show_legend = !self.show_legend;
                    }

                    // Right-aligned Primary Simulate CTA + Fit + Panel + Language + Theme
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0_f32;
                        let theme_icon = if self.theme == ThemeMode::Light { ToolIcon::Moon } else { ToolIcon::Sun };
                        if icon_button(
                            ui,
                            palette,
                            theme_icon,
                            false,
                            crate::ui::i18n::tr("Ganti Tema Terang / Gelap", "Toggle Light / Dark Theme"),
                        )
                        .clicked()
                        {
                            self.theme = match self.theme {
                                ThemeMode::Light => ThemeMode::Dark,
                                ThemeMode::Dark => ThemeMode::Light,
                            };
                            apply_theme(ctx, self.theme);
                        }

                        // Compact EN / ID language switcher
                        let lang_lbl = match crate::ui::i18n::current_lang() {
                            crate::ui::i18n::Lang::Id => "ID",
                            crate::ui::i18n::Lang::En => "EN",
                        };
                        let lang_btn = egui::Button::new(
                            RichText::new(lang_lbl).size(11.0_f32).strong().color(palette.accent_text),
                        )
                        .fill(palette.surface_bg)
                        .stroke(Stroke::new(1.0_f32, palette.border_strong))
                        .rounding(Rounding::same(6.0_f32))
                        .min_size(vec2(30.0_f32, 26.0_f32));
                        if ui
                            .add(lang_btn)
                            .on_hover_text(crate::ui::i18n::tr(
                                "Ganti Bahasa: Indonesia ↔ English",
                                "Switch Language: English ↔ Bahasa Indonesia",
                            ))
                            .clicked()
                        {
                            crate::ui::i18n::toggle_lang();
                        }

                        if icon_button(
                            ui,
                            palette,
                            ToolIcon::Fit,
                            false,
                            crate::ui::i18n::tr("Fit seluruh jaringan (F)", "Fit entire network (F)"),
                        )
                        .clicked()
                        {
                            self.canvas_state.needs_fit = true;
                            self.camera_3d.needs_fit = true;
                        }

                        let rp_tip = if self.right_panel_open {
                            crate::ui::i18n::tr("Sembunyikan Panel Kanan", "Hide Right Panel")
                        } else {
                            crate::ui::i18n::tr("Tampilkan Panel Kanan", "Show Right Panel")
                        };
                        if icon_button(ui, palette, ToolIcon::PanelRight, self.right_panel_open, rp_tip).clicked() {
                            self.right_panel_open = !self.right_panel_open;
                        }

                        ui.separator();

                        let running = self.sim_rx.is_some();
                        let (btn_lbl, btn_fill) = match self.sim_state {
                            SimState::Running => (crate::ui::i18n::tr("Simulasi...", "Simulating..."), palette.warning),
                            SimState::Outdated => (crate::ui::i18n::tr("Simulasi *", "Simulate *"), palette.accent),
                            SimState::Failed => (crate::ui::i18n::tr("Simulasi !", "Simulate !"), palette.danger),
                            _ => (crate::ui::i18n::tr("Simulasi", "Simulate"), palette.success),
                        };
                        let sim_btn = egui::Button::new(
                            RichText::new(btn_lbl).size(12.0_f32).strong().color(Color32::WHITE),
                        )
                        .fill(btn_fill)
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(8.0_f32))
                        .min_size(vec2(98.0_f32, 30.0_f32));
                        if ui
                            .add_enabled(!running, sim_btn)
                            .on_hover_text(crate::ui::i18n::tr(
                                "Jalankan simulasi OWA-EPANET 2.3 (Shift+Enter)",
                                "Run OWA-EPANET 2.3 simulation (Shift+Enter)",
                            ))
                            .clicked()
                        {
                            self.trigger_simulation(false);
                        }
                    });
                });
            });
    }

    fn draw_bottom_status_bar(&mut self, ctx: &egui::Context, palette: &Palette) {
        egui::TopBottomPanel::bottom("status_bar")
            .exact_height(34.0_f32)
            .frame(
                Frame::none()
                    .fill(palette.panel_bg)
                    .stroke(Stroke::new(1.0_f32, palette.border))
                    .inner_margin(Margin::symmetric(12.0_f32, 0.0_f32)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let (dot_col, state_lbl) = match self.sim_state {
                        SimState::NotSimulated => (palette.text_muted, crate::ui::i18n::tr("Belum disimulasikan", "Not simulated")),
                        SimState::Running => (palette.warning, crate::ui::i18n::tr("Sedang simulasi...", "Simulating...")),
                        SimState::Success => (palette.success, crate::ui::i18n::tr("Simulasi berhasil", "Simulation was successful")),
                        SimState::Truncated => (palette.warning, crate::ui::i18n::tr("Simulasi TERPOTONG (tidak lengkap)", "Simulation TRUNCATED (incomplete)")),
                        SimState::Outdated => (palette.warning, crate::ui::i18n::tr("Simulasi usang (perlu Run ulang)", "Simulation outdated")),
                        SimState::Failed => (palette.danger, crate::ui::i18n::tr("Simulasi gagal", "Simulation failed")),
                    };
                    let (dot_rect, _) = ui.allocate_exact_size(vec2(10.0_f32, 10.0_f32), Sense::hover());
                    ui.painter().circle_filled(dot_rect.center(), 4.2_f32, dot_col);
                    ui.label(RichText::new(state_lbl).size(11.5_f32).strong().color(dot_col));

                    if self.sim_state == SimState::Failed {
                        if let Some(err) = self.last_error.clone() {
                            if ui.small_button(RichText::new("Lihat Detail Error").color(palette.danger)).clicked() {
                                self.modals.sim_popup_kind = Some(SimPopupKind::Error(err));
                                self.modals.show_sim_popup = true;
                            }
                        }
                    } else if self.results.is_some() {
                        if ui.small_button("Summary").clicked() {
                            self.modals.sim_popup_kind = Some(SimPopupKind::Success);
                            self.modals.show_sim_popup = true;
                        }
                        if ui.small_button("View Report").clicked() {
                            self.modals.show_report = true;
                        }
                    }

                    ui.separator();

                    let eps_info = self.results.as_ref().map(|res| {
                        let total = res.steps.len();
                        let cur_time = res
                            .step(self.current_step)
                            .map(|s| SimulationResults::format_time(s.time_sec))
                            .unwrap_or_else(|| "00:00".into());
                        (total, cur_time)
                    });
                    if let Some((total, cur_time)) = eps_info {
                        if total > 1 {
                            let ico = if self.playing { ToolIcon::Pause } else { ToolIcon::Play };
                            if small_icon_button(ui, palette, ico, self.playing, "Play / Pause EPS").clicked() {
                                self.playing = !self.playing;
                                self.last_tick = Instant::now();
                            }
                            if ui.small_button("<").clicked() {
                                self.playing = false;
                                self.current_step = if self.current_step == 0 { total - 1 } else { self.current_step - 1 };
                                if !self.hgl_waypoints.is_empty() {
                                    self.rebuild_hgl();
                                }
                            }
                            if ui.small_button(">").clicked() {
                                self.playing = false;
                                self.current_step = (self.current_step + 1) % total;
                                if !self.hgl_waypoints.is_empty() {
                                    self.rebuild_hgl();
                                }
                            }
                            ui.label(RichText::new(cur_time).size(11.5_f32).strong().monospace().color(palette.accent));
                            let prev_step = self.current_step;
                            ui.add(egui::Slider::new(&mut self.current_step, 0..=(total - 1)).show_value(false));
                            if self.current_step != prev_step && !self.hgl_waypoints.is_empty() {
                                self.rebuild_hgl();
                            }
                            let spd = format!("{}x", self.play_speed as i32);
                            if ui.small_button(spd).clicked() {
                                self.play_speed = if self.play_speed < 1.5 {
                                    2.0_f32
                                } else if self.play_speed < 3.0 {
                                    4.0_f32
                                } else {
                                    1.0_f32
                                };
                            }
                            ui.separator();
                        }
                    }

                    ui.label(RichText::new(&self.status_msg).size(11.0_f32).color(palette.text_secondary));

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let coord_txt = if let Some((x, y)) = self.canvas_state.hover_world {
                            if let Some(dem_z) = self.dem.as_ref().and_then(|d| d.sample(x, y)) {
                                let u = self.doc.active_model().options.units.head_unit();
                                format!("X: {x:.1}  Y: {y:.1}  ·  DEM: {dem_z:.2} {u}")
                            } else {
                                format!("X: {x:.1}  Y: {y:.1}")
                            }
                        } else {
                            self.doc.active_model().geo.projection.label()
                        };
                        ui.label(RichText::new(coord_txt).monospace().size(10.5_f32).color(palette.text_muted));
                        ui.separator();
                        ui.label(RichText::new(&self.file_label).size(10.5_f32).color(palette.text_muted));
                        ui.separator();
                        let short_gpu = if self.gpu_name.chars().count() > 26 {
                            let prefix: String = self.gpu_name.chars().take(25).collect();
                            format!("{prefix}...")
                        } else {
                            self.gpu_name.clone()
                        };
                        ui.label(RichText::new(format!("GPU: {short_gpu}")).size(10.0_f32).color(palette.text_muted)).on_hover_text(&self.gpu_name);
                    });
                });
            });
    }

    fn draw_floating_tool_dock(&mut self, ctx: &egui::Context, canvas_rect: Rect, palette: &Palette) {
        if self.bottom_drawer != BottomDrawer::None || canvas_rect.width() < 120.0 {
            return;
        }
        Area::new(Id::new("floating_tool_dock_v4"))
            .order(Order::Foreground)
            .fixed_pos(pos2(canvas_rect.left() + 14.0_f32, canvas_rect.top() + 14.0_f32))
            .show(ctx, |ui| {
                Frame::none()
                    .fill(palette.panel_bg)
                    .stroke(Stroke::new(1.0_f32, palette.border))
                    .rounding(Rounding::same(11.0_f32))
                    .inner_margin(Margin::same(5.0_f32))
                    .show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing = vec2(3.0_f32, 3.0_f32);
                            let items: [(ActiveTool, ToolIcon, &str, &str); 11] = [
                                (ActiveTool::Select, ToolIcon::Select, "1", crate::ui::i18n::tr("Pilih & Geser (1 / Esc — Klik pilih, Drag geser peta)", "Select & Pan (1 / Esc — Click to select, Drag to pan)")),
                                (ActiveTool::MoveItem, ToolIcon::MoveItem, "M", crate::ui::i18n::tr("Pindah Aset / Grup (M)", "Move Item / Move Group (M)")),
                                (ActiveTool::SelectRegion, ToolIcon::PolygonSelect, "9", crate::ui::i18n::tr("Seleksi Poligon / Edit Grup (9 / B)", "Polygon Region Select / Group Edit (9 / B)")),
                                (ActiveTool::AddJunction, ToolIcon::Junction, "2", crate::ui::i18n::tr("Tambah Junction (2)", "Add Junction (2)")),
                                (ActiveTool::AddReservoir, ToolIcon::Reservoir, "3", crate::ui::i18n::tr("Tambah Reservoir (3)", "Add Reservoir (3)")),
                                (ActiveTool::AddTank, ToolIcon::Tank, "4", crate::ui::i18n::tr("Tambah Tank (4)", "Add Tank (4)")),
                                (ActiveTool::AddPipe, ToolIcon::Pipe, "5", crate::ui::i18n::tr("Tambah Pipa (5 — beruntun)", "Add Pipe (5 — polyline)")),
                                (ActiveTool::AddPump, ToolIcon::Pump, "6", crate::ui::i18n::tr("Tambah Pompa (6)", "Add Pump (6)")),
                                (ActiveTool::AddValve, ToolIcon::Valve, "7", crate::ui::i18n::tr("Tambah Valve (7)", "Add Valve (7)")),
                                (ActiveTool::AddCustomer, ToolIcon::Customer, "8", crate::ui::i18n::tr("Tambah Titik Pelanggan (8)", "Add Customer Point (8)")),
                                (ActiveTool::AddText, ToolIcon::Text, "0", crate::ui::i18n::tr("Tambah Teks Anotasi (0)", "Add Text Annotation (0)")),
                            ];
                            for (i, (t, ico, key_badge, tip)) in items.into_iter().enumerate() {
                                if i == 3 || i == 6 || i == 9 {
                                    ui.separator();
                                }
                                let active = self.tool == t;
                                if tool_dock_button(ui, palette, ico, key_badge, active, tip).clicked() {
                                    self.tool = t;
                                    self.canvas_state.drawing_link_from = None;
                                }
                            }
                        });
                    });
            });
    }



    fn draw_floating_creation_panel(&mut self, ctx: &egui::Context, canvas_rect: Rect, palette: &Palette) {
        if self.view_3d || canvas_rect.width() < 340.0 {
            return;
        }
        let is_creation_tool = matches!(
            self.tool,
            ActiveTool::AddJunction
                | ActiveTool::AddReservoir
                | ActiveTool::AddTank
                | ActiveTool::AddPipe
                | ActiveTool::AddPump
                | ActiveTool::AddValve
                | ActiveTool::AddCustomer
                | ActiveTool::AddText
        );
        if !is_creation_tool {
            return;
        }

        let units = self.doc.active_model().options.units;
        let has_dem = self.dem.is_some();
        let rough_u = units.roughness_unit(&self.doc.active_model().options.headloss);
        let d = &mut self.create_defaults;

        Area::new(Id::new("floating_creation_params_v8"))
            .order(Order::Foreground)
            .fixed_pos(pos2(canvas_rect.left() + 62.0_f32, canvas_rect.top() + 44.0_f32))
            .show(ctx, |ui| {
                Frame::none()
                    .fill(Color32::from_rgba_unmultiplied(palette.panel_bg.r(), palette.panel_bg.g(), palette.panel_bg.b(), 246))
                    .stroke(Stroke::new(1.2_f32, palette.accent))
                    .rounding(Rounding::same(9.0_f32))
                    .inner_margin(Margin::symmetric(10.0_f32, 6.0_f32))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0_f32;
                            match self.tool {
                                ActiveTool::AddJunction => {
                                    ui.label(RichText::new("New Junction:").size(11.5_f32).strong().color(palette.accent_text));
                                    ui.checkbox(&mut d.use_dem_elev, "Use DEM")
                                        .on_hover_text(if has_dem { "Ambil Ground Elevation otomatis dari DEM" } else { "Muat DEM di tab Map agar otomatis" });
                                    ui.add_enabled(
                                        !(d.use_dem_elev && has_dem),
                                        egui::DragValue::new(&mut d.elevation).speed(0.2).prefix("Ground Elev: ").suffix(format!(" {}", units.head_unit())),
                                    );
                                    ui.add(
                                        egui::DragValue::new(&mut d.relative_elevation).speed(0.1).prefix("Rel Elev: ").suffix(format!(" {}", units.head_unit())),
                                    )
                                    .on_hover_text("Relative Elevation / Z Offset terhadap tanah (+ di atas tanah / bertingkat, - tertanam di bawah tanah)");
                                    ui.add(egui::DragValue::new(&mut d.base_demand).speed(0.1).prefix("Demand: ").suffix(format!(" {}", units.flow_unit())));
                                    ui.add(egui::TextEdit::singleline(&mut d.demand_pattern).hint_text("Pat").desired_width(48.0_f32));
                                }
                                ActiveTool::AddReservoir => {
                                    ui.label(RichText::new("New Reservoir:").size(11.5_f32).strong().color(palette.reservoir));
                                    ui.checkbox(&mut d.use_dem_elev, "Use DEM");
                                    ui.add_enabled(
                                        !(d.use_dem_elev && has_dem),
                                        egui::DragValue::new(&mut d.reservoir_head).speed(0.5).prefix("Ground Elev: ").suffix(format!(" {}", units.head_unit())),
                                    );
                                    ui.add(
                                        egui::DragValue::new(&mut d.relative_elevation).speed(0.1).prefix("Rel Elev: ").suffix(format!(" {}", units.head_unit())),
                                    )
                                    .on_hover_text("Relative Elevation / Z Offset terhadap tanah (Total Head = Ground Elevation + Relative Elevation)");
                                }
                                ActiveTool::AddTank => {
                                    ui.label(RichText::new("New Tank:").size(11.5_f32).strong().color(palette.tank));
                                    ui.checkbox(&mut d.use_dem_elev, "Use DEM");
                                    ui.add_enabled(
                                        !(d.use_dem_elev && has_dem),
                                        egui::DragValue::new(&mut d.elevation).speed(0.2).prefix("Ground Elev: ").suffix(format!(" {}", units.head_unit())),
                                    );
                                    ui.add(
                                        egui::DragValue::new(&mut d.relative_elevation).speed(0.1).prefix("Rel Elev: ").suffix(format!(" {}", units.head_unit())),
                                    )
                                    .on_hover_text("Relative Elevation / Z Offset terhadap tanah (+ tangki menara / lantai atas, - tangki tanam)");
                                    ui.add(egui::DragValue::new(&mut d.tank_init_level).speed(0.1).prefix("Init: ").suffix(format!(" {}", units.head_unit())));
                                    ui.add(egui::DragValue::new(&mut d.tank_min_level).speed(0.1).prefix("Min: ").suffix(format!(" {}", units.head_unit())));
                                    ui.add(egui::DragValue::new(&mut d.tank_max_level).speed(0.1).prefix("Max: ").suffix(format!(" {}", units.head_unit())));
                                    ui.add(egui::DragValue::new(&mut d.tank_diameter).speed(0.2).range(0.5..=200.0).prefix("D: ").suffix(format!(" {}", units.head_unit())));
                                }
                                ActiveTool::AddPipe => {
                                    ui.label(RichText::new("New Pipe:").size(11.5_f32).strong().color(palette.accent_text));
                                    ui.checkbox(&mut d.pipe_use_map_length, "Length from Map");
                                    if !d.pipe_use_map_length {
                                        ui.add(egui::DragValue::new(&mut d.pipe_manual_length).speed(1.0).range(0.1..=100000.0).prefix("L: ").suffix(format!(" {}", units.length_unit())));
                                    }
                                    ui.add(egui::DragValue::new(&mut d.pipe_diameter).speed(5.0).range(1.0..=5000.0).prefix("D: ").suffix(format!(" {}", units.diameter_unit())));
                                    ui.add(egui::DragValue::new(&mut d.pipe_roughness).speed(1.0).range(0.001..=500.0).prefix("Rough: ").suffix(format!(" {rough_u}")));
                                }
                                ActiveTool::AddPump => {
                                    ui.label(RichText::new("New Pump:").size(11.5_f32).strong().color(palette.pump));
                                    ui.label("Params:");
                                    ui.add(egui::TextEdit::singleline(&mut d.pump_params).desired_width(110.0_f32));
                                }
                                ActiveTool::AddValve => {
                                    ui.label(RichText::new("New Valve:").size(11.5_f32).strong().color(palette.valve));
                                    egui::ComboBox::from_id_salt("create_valve_type_cb")
                                        .width(172.0_f32)
                                        .selected_text(crate::model::network::valve_type_label(&d.valve_type))
                                        .show_ui(ui, |ui| {
                                            for vt in ["PRV", "PSV", "PBV", "FCV", "TCV", "GPV"] {
                                                ui.selectable_value(
                                                    &mut d.valve_type,
                                                    vt.to_string(),
                                                    crate::model::network::valve_type_label(vt),
                                                );
                                            }
                                        });
                                    ui.add(egui::DragValue::new(&mut d.valve_diameter).speed(5.0).range(1.0..=5000.0).prefix("D: ").suffix(format!(" {}", units.diameter_unit())));
                                    ui.add(egui::DragValue::new(&mut d.valve_setting).speed(0.5).prefix("Set: ").suffix(format!(" {}", units.pressure_unit())));
                                }
                                ActiveTool::AddCustomer => {
                                    ui.label(RichText::new("New Customer:").size(11.5_f32).strong().color(palette.customer));
                                    ui.checkbox(&mut d.use_dem_elev, "Use DEM");
                                    ui.add_enabled(
                                        !(d.use_dem_elev && has_dem),
                                        egui::DragValue::new(&mut d.elevation).speed(0.2).prefix("Elev: ").suffix(format!(" {}", units.head_unit())),
                                    );
                                    ui.add(egui::DragValue::new(&mut d.customer_demand_day).speed(100.0).range(0.0..=1e9).prefix("Q: ").suffix(format!(" {}", units.daily_demand_unit())));
                                }
                                ActiveTool::AddText => {
                                    ui.label(RichText::new("New Text:").size(11.5_f32).strong().color(palette.accent_text));
                                    ui.add(egui::TextEdit::singleline(&mut d.text_content).hint_text("Teks / {id} {pressure}").desired_width(150.0_f32));
                                    ui.add(egui::DragValue::new(&mut d.text_font_size).speed(0.5).range(8.0..=32.0).prefix("Size: ").suffix(" px"));
                                }
                                _ => {}
                            }
                        });
                    });
            });
    }


    fn draw_floating_legend_window(&mut self, ctx: &egui::Context, canvas_rect: Rect, palette: &Palette) {
        if !self.show_legend || canvas_rect.width() < 240.0 || canvas_rect.height() < 130.0 {
            return;
        }
        let ab = self.attr_bounds();
        let model = self.doc.active_model();
        let results = self.results.as_ref();
        let units = results.map(|r| r.units).unwrap_or(model.options.units);

        // Anchor Legend strictly inside `canvas_rect` (bottom-left of active canvas) so opening
        // left panel (Review), right panel (Asset/Map), or bottom drawer (Data Tables / Profile)
        // automatically shifts the Legend without ever overlapping any panel!
        let mut close_clicked = false;
        let max_w = (canvas_rect.width() - 28.0_f32).clamp(180.0_f32, 232.0_f32);
        let bottom_pad = if self.view_3d { 56.0_f32 } else { 14.0_f32 };
        Area::new(Id::new("canvas_anchored_legend_v102"))
            .order(Order::Background)
            .pivot(egui::Align2::LEFT_BOTTOM)
            .fixed_pos(pos2(canvas_rect.left() + 14.0_f32, canvas_rect.bottom() - bottom_pad))
            .show(ctx, |ui| {
                Frame::none()
                    .fill(Color32::from_rgba_unmultiplied(palette.panel_bg.r(), palette.panel_bg.g(), palette.panel_bg.b(), 242))
                    .stroke(Stroke::new(1.0_f32, palette.border_strong))
                    .rounding(Rounding::same(crate::ui::theme::RADIUS_LG))
                    .inner_margin(Margin::symmetric(10.0_f32, 8.0_f32))
                    .show(ui, |ui| {
                        ui.set_width(max_w);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(crate::ui::i18n::tr("Legenda", "Legend"))
                                    .size(11.5_f32)
                                    .strong()
                                    .color(palette.text_primary),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("×").on_hover_text(crate::ui::i18n::tr("Tutup Legenda", "Close Legend")).clicked() {
                                    close_clicked = true;
                                }
                            });
                        });
                        ui.separator();
                        ui.add_space(2.0_f32);

                        let mut any_shown = false;

                        if self.display.node_symbology != NodeSymbology::None {
                            any_shown = true;
                            let (auto_lo, auto_hi, unit_s): (f64, f64, String) = match self.display.node_symbology {
                                NodeSymbology::Pressure => results.map(|r| (r.min_pressure, r.max_pressure, units.pressure_unit().to_string())).unwrap_or((0.0, 50.0, units.pressure_unit().to_string())),
                                NodeSymbology::Head => results.map(|r| (r.min_head, r.max_head, units.head_unit().to_string())).unwrap_or((0.0, 60.0, units.head_unit().to_string())),
                                NodeSymbology::Demand => results.map(|r| (r.min_demand, r.max_demand, units.flow_unit().to_string())).unwrap_or((0.0, 10.0, units.flow_unit().to_string())),
                                NodeSymbology::BaseDemand => (ab.min_base_dem, ab.max_base_dem, units.flow_unit().to_string()),
                                NodeSymbology::Quality => results.map(|r| (r.min_quality, r.max_quality, r.quality_type.unit().to_string())).unwrap_or((0.0, 2.0, "mg/L".to_string())),
                                NodeSymbology::InitQuality => (ab.min_init_q, ab.max_init_q, model.options.quality_type.unit().to_string()),
                                NodeSymbology::Elevation => (ab.min_elev, ab.max_elev, units.head_unit().to_string()),
                                NodeSymbology::Emitter => (ab.min_emitter, ab.max_emitter, units.emitter_unit()),
                                NodeSymbology::None => (0.0, 1.0, String::new()),
                            };
                            let (lo, hi) = if self.display.node_range_auto {
                                (auto_lo, auto_hi)
                            } else {
                                (self.display.node_range_min, self.display.node_range_max)
                            };
                            let mode_tag = if self.display.node_range_auto { "Auto" } else { "Manual" };
                            ui.label(
                                RichText::new(format!("Node: {} ({mode_tag})", self.display.node_symbology.label()))
                                    .size(11.0_f32)
                                    .strong()
                                    .color(palette.text_primary),
                            );
                            draw_legend_ramp(ui, palette, lo, hi, &unit_s);
                            ui.add_space(6.0_f32);
                        }

                        if self.display.link_symbology != LinkSymbology::None {
                            any_shown = true;
                            let (auto_lo, auto_hi, unit_s) = match self.display.link_symbology {
                                LinkSymbology::Velocity => results.map(|r| (r.min_velocity, r.max_velocity, units.velocity_unit())).unwrap_or((0.0, 2.5, units.velocity_unit())),
                                LinkSymbology::Flow => results.map(|r| (r.min_flow, r.max_flow, units.flow_unit())).unwrap_or((0.0, 20.0, units.flow_unit())),
                                LinkSymbology::Headloss => results.map(|r| (r.min_headloss, r.max_headloss, units.headloss_unit())).unwrap_or((0.0, 10.0, units.headloss_unit())),
                                LinkSymbology::Diameter => (ab.min_diam, ab.max_diam, units.diameter_unit()),
                                LinkSymbology::Length => (ab.min_len, ab.max_len, units.length_unit()),
                                LinkSymbology::Roughness => (ab.min_rough, ab.max_rough, units.roughness_unit(&model.options.headloss)),
                                LinkSymbology::MinorLoss => (ab.min_minor, ab.max_minor, "K"),
                                LinkSymbology::None => (0.0, 1.0, ""),
                            };
                            let (lo, hi) = if self.display.link_range_auto {
                                (auto_lo, auto_hi)
                            } else {
                                (self.display.link_range_min, self.display.link_range_max)
                            };
                            let mode_tag = if self.display.link_range_auto { "Auto" } else { "Manual" };
                            ui.label(
                                RichText::new(format!("Pipe: {} ({mode_tag})", self.display.link_symbology.label()))
                                    .size(11.0_f32)
                                    .strong()
                                    .color(palette.text_primary),
                            );
                            draw_legend_ramp(ui, palette, lo, hi, unit_s);
                        }

                        if !any_shown {
                            ui.label(
                                RichText::new(crate::ui::i18n::tr(
                                    "Simbologi Node & Pipe sedang None.",
                                    "Node & Pipe symbology is set to None.",
                                ))
                                .size(11.0_f32)
                                .color(palette.text_muted),
                            );
                        }
                    });
            });
        if close_clicked {
            self.show_legend = false;
        }
    }


    fn draw_floating_rotation_wheel(&mut self, ctx: &egui::Context, canvas_rect: Rect, palette: &Palette) {
        if self.view_3d || canvas_rect.width() < 260.0 || canvas_rect.height() < 180.0 {
            return;
        }
        Area::new(Id::new("floating_2d_rotation_wheel"))
            .order(Order::Background)
            .pivot(egui::Align2::RIGHT_TOP)
            .fixed_pos(pos2(canvas_rect.right() - 14.0_f32, canvas_rect.top() + 14.0_f32))
            .show(ctx, |ui| {
                Frame::none()
                    .fill(Color32::from_rgba_unmultiplied(palette.panel_bg.r(), palette.panel_bg.g(), palette.panel_bg.b(), 242))
                    .stroke(Stroke::new(1.0_f32, palette.border_strong))
                    .rounding(Rounding::same(10.0_f32))
                    .inner_margin(Margin::symmetric(8.0_f32, 6.0_f32))
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            let dial_size = 56.0_f32;
                            let (dial_rect, dial_resp) = ui.allocate_exact_size(vec2(dial_size, dial_size), Sense::click_and_drag());
                            let center = dial_rect.center();
                            let radius = dial_size * 0.44_f32;

                            if dial_resp.double_clicked() {
                                self.canvas_state.camera.rotation_rad = 0.0_f64;
                            } else if dial_resp.dragged() {
                                if let Some(ptr) = dial_resp.interact_pointer_pos() {
                                    let v = ptr - center;
                                    if v.length_sq() > 9.0_f32 {
                                        // 0 rad = North (straight up: 0, -1)
                                        let ang = (v.x as f64).atan2(-(v.y as f64));
                                        self.canvas_state.camera.rotation_rad = ang;
                                    }
                                }
                            }

                            let p = ui.painter();
                            p.circle_filled(center, radius, palette.surface_bg);
                            p.circle_stroke(center, radius, Stroke::new(1.2_f32, if dial_resp.hovered() || dial_resp.dragged() { palette.accent } else { palette.border_strong }));

                            // Compass tick marks (N, E, S, W)
                            let ang = self.canvas_state.camera.rotation_rad as f32;
                            let (sa, ca) = (ang.sin(), ang.cos());
                            let north_dir = vec2(sa, -ca);
                            let n_tip = center + north_dir * (radius - 3.0_f32);
                            let s_tip = center - north_dir * (radius - 6.0_f32);
                            p.line_segment([center, s_tip], Stroke::new(2.0_f32, palette.text_muted));
                            p.line_segment([center, n_tip], Stroke::new(2.6_f32, palette.danger));
                            p.circle_filled(n_tip, 3.0_f32, palette.danger);
                            p.circle_filled(center, 2.5_f32, palette.text_primary);
                            p.text(
                                center + north_dir * (radius - 11.0_f32),
                                egui::Align2::CENTER_CENTER,
                                "N",
                                egui::FontId::proportional(9.0_f32),
                                palette.danger,
                            );

                            let deg = self.canvas_state.camera.rotation_rad.to_degrees().rem_euclid(360.0);
                            let deg_lbl = if deg > 359.95 || deg < 0.05 { "0°".to_string() } else { format!("{deg:.0}°") };
                            ui.add_space(2.0_f32);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 3.0_f32;
                                if ui.small_button("-15°").on_hover_text(crate::ui::i18n::tr("Putar -15°", "Rotate -15°")).clicked() {
                                    self.canvas_state.camera.rotation_rad -= 15.0_f64.to_radians();
                                }
                                if ui.small_button(RichText::new(&deg_lbl).monospace().size(10.0_f32)).on_hover_text(crate::ui::i18n::tr("Reset Utara (0°)", "Reset North (0°)")).clicked() {
                                    self.canvas_state.camera.rotation_rad = 0.0_f64;
                                }
                                if ui.small_button("+15°").on_hover_text(crate::ui::i18n::tr("Putar +15°", "Rotate +15°")).clicked() {
                                    self.canvas_state.camera.rotation_rad += 15.0_f64.to_radians();
                                }
                            });
                        });
                    });
            });
    }

    fn draw_floating_3d_controls(&mut self, ctx: &egui::Context, canvas_rect: Rect, palette: &Palette) {
        if canvas_rect.width() < 260.0 {
            return;
        }
        Area::new(Id::new("floating_3d_controls"))
            .order(Order::Foreground)
            .pivot(egui::Align2::LEFT_BOTTOM)
            .fixed_pos(pos2(canvas_rect.left() + 14.0_f32, canvas_rect.bottom() - 12.0_f32))
            .show(ctx, |ui| {
                Frame::none()
                    .fill(Color32::from_rgba_unmultiplied(palette.panel_bg.r(), palette.panel_bg.g(), palette.panel_bg.b(), 246))
                    .stroke(Stroke::new(1.0_f32, palette.border_strong))
                    .rounding(Rounding::same(9.0_f32))
                    .inner_margin(Margin::symmetric(10.0_f32, 6.0_f32))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().slider_width = 96.0_f32;
                            ui.label(RichText::new("Z:").size(11.0_f32).strong().color(palette.text_secondary));
                            if ui
                                .add(egui::Slider::new(&mut self.camera_3d.z_scale_mult, 0.0_f64..=2.0_f64).show_value(false))
                                .on_hover_text(format!("Skala Z: {:.0}% (tengah = 100%)", self.camera_3d.z_scale_mult * 100.0))
                                .changed()
                            {
                                self.camera_3d.z_exaggeration = self.camera_3d.z_base_scale * self.camera_3d.z_scale_mult;
                            }
                            ui.separator();
                            if ui.small_button("Iso").clicked() { self.camera_3d.set_isometric(); }
                            if ui.small_button("Top").clicked() { self.camera_3d.set_top_down(); }
                            if ui.small_button("Side").clicked() { self.camera_3d.set_side(); }
                            if ui.small_button("Reset").clicked() {
                                self.camera_3d.set_isometric();
                                self.camera_3d.fit_scene(self.doc.active_model(), self.dem.as_ref(), &self.backdrops);
                            }
                            ui.separator();
                            let has_bg = has_canvas_background(&self.display, self.dem.as_ref(), &self.backdrops);
                            let active_surface = if has_bg { self.camera_3d.surface_mode } else { Surface3DMode::SimulatedPlane };
                            ui.add_enabled_ui(has_bg, |ui| {
                                if ui.selectable_label(active_surface == Surface3DMode::CanvasDraped, "Canvas 3D")
                                    .on_disabled_hover_text("Aktifkan Basemap, Backdrop, atau DEM di tab Map untuk memakai Canvas 3D")
                                    .clicked()
                                {
                                    self.camera_3d.surface_mode = Surface3DMode::CanvasDraped;
                                }
                            });
                            if ui.selectable_label(active_surface == Surface3DMode::SimulatedPlane, "Simulated").clicked() {
                                self.camera_3d.surface_mode = Surface3DMode::SimulatedPlane;
                            }
                            ui.separator();
                            ui.checkbox(&mut self.camera_3d.snap_to_surface, "Snap Map")
                                .on_hover_text(crate::ui::i18n::tr(
                                    "ON: Node & pipa menempel presisi di permukaan terrain 3D · OFF: Elevasi mentah node dengan pin kontak tanah",
                                    "ON: Nodes & pipes drape flush onto 3D terrain surface · OFF: Raw node elevation with ground contact pins",
                                ));
                            ui.checkbox(&mut self.camera_3d.xray_mode, "X-Ray")
                                .on_hover_text(crate::ui::i18n::tr(
                                    "ON: Pipa & node tembus pandang terrain · OFF: Terhalang permukaan terrain 3D",
                                    "ON: Pipes & nodes visible through terrain · OFF: Occluded by 3D terrain surface",
                                ));
                            ui.checkbox(&mut self.camera_3d.show_energy_curtain, "HGL");
                            ui.checkbox(&mut self.camera_3d.show_wireframe, "Grid");
                            ui.checkbox(&mut self.camera_3d.show_labels, "Labels");
                        });
                    });
            });
    }

    fn reset_workspace_state(&mut self) {
        self.results = None;
        self.last_error = None;
        self.sim_state = SimState::NotSimulated;
        self.current_step = 0;
        self.playing = false;
        self.selection = Selection::None;
        self.group.clear();
        self.map_hover_node = None;
        self.profile_hover_node = None;
        self.hgl_waypoints.clear();
        self.hgl_profile = None;
        self.dem = None;
        self.zones.clear();
        self.backdrops.clear();
        self.display = CanvasDisplayOptions::default();
        self.view_3d = false;
        self.camera_3d = Camera3D::default();
        self.canvas_state = CanvasState::default();
        self.can_revert_elev = false;
        self.can_revert_dist = false;
        self.review_open = false;
        self.review_selected = None;
        self.alarm_summaries.clear();
        self.bottom_drawer = BottomDrawer::None;
        self.tool = ActiveTool::Select;
    }

    fn load_demo_model(&mut self) {
        self.reset_workspace_state();
        let model = demo_network();
        self.doc = ProjectDocument::from_model(model);
        self.file_label = "untitled.epj".into();
        self.current_file_path = None;
        self.dirty = false;
        self.reset_undo_history();
        self.refresh_review();
        if !is_stub_engine() {
            self.trigger_simulation(false);
        }
    }

    fn load_blank_model(&mut self) {
        self.reset_workspace_state();
        self.doc = ProjectDocument::from_model(NetworkModel::default());
        self.file_label = "untitled.epj".into();
        self.current_file_path = None;
        self.dirty = false;
        self.reset_undo_history();
        self.refresh_review();
        self.status_msg = "Kanvas baru — seluruh DEM, Basemap, dan layer di-reset bersih.".into();
    }

    fn switch_scenario(&mut self, idx: usize) {
        if idx < self.doc.scenarios.len() {
            self.doc.active_scenario = idx;
            self.results = None;
            self.last_error = None;
            self.sim_state = SimState::NotSimulated;
            self.selection = Selection::None;
            self.group.clear();
            self.map_hover_node = None;
            self.profile_hover_node = None;
            self.hgl_waypoints.clear();
            self.hgl_profile = None;
            self.reset_undo_history();
            self.refresh_review();
            let name = self.doc.scenarios[idx].name.clone();
            self.status_msg = format!("Beralih ke skenario '{name}' — tekan Shift+Enter untuk simulasi");
        }
    }
}

impl eframe::App for EpanetApp {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        let _ = std::fs::remove_file(autosave_backup_path());
        #[cfg(not(target_os = "android"))]
        std::process::exit(0);
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.flush_undo_baseline();
        self.update_window_title(ctx);
        if ctx.input(|i| i.viewport().close_requested()) {
            if self.dirty && !self.allow_close {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.modals.pending_unsaved_action = Some(PendingDiscardAction::CloseApp);
            } else {
                let _ = std::fs::remove_file(autosave_backup_path());
            }
        }
        self.poll_simulation(ctx);
        self.poll_raster_job(ctx);
        self.poll_export_jobs(ctx);
        self.poll_autosave();
        self.tile_mgr.poll(ctx);
        if let Some(dirty_at) = self.review_dirty_at {
            if dirty_at.elapsed() >= Duration::from_millis(350) {
                self.review_dirty_at = None;
                if self.review_open {
                    self.refresh_review();
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(60));
            }
        }
        self.handle_dropped_files(ctx);
        self.handle_shortcuts(ctx);
        self.tick_playback(ctx);

        let palette = Palette::for_mode(self.theme);

        #[cfg(target_os = "android")]
        {
            // Responsive tablet UI scale: slightly larger text & icons so everything is crisp & easy to tap
            let cur_zoom = ctx.zoom_factor().max(0.5_f32);
            let dp_w = (ctx.screen_rect().width() * cur_zoom).max(320.0_f32);
            let target_zoom = if dp_w >= 1200.0_f32 {
                1.28_f32
            } else if dp_w >= 900.0_f32 {
                1.22_f32
            } else if dp_w >= 680.0_f32 {
                1.14_f32
            } else {
                1.06_f32
            };
            if (cur_zoom - target_zoom).abs() > 0.01_f32 {
                ctx.set_zoom_factor(target_zoom);
            }
        }

        let android_print_page = cfg!(target_os = "android")
            && (self.modals.show_export_canvas || self.modals.show_export_profile);
        let mut canvas_rect = self.canvas_state.last_rect;

        if !android_print_page {
            self.draw_top_bar(ctx, &palette);
        if self.modals.k_calc_pick_on_map {
            let total_k = self.modals.k_calc_total();
            egui::TopBottomPanel::top("k_calc_pick_banner")
                .exact_height(30.0_f32)
                .frame(
                    Frame::none()
                        .fill(palette.accent_soft)
                        .stroke(Stroke::new(1.0_f32, palette.accent))
                        .inner_margin(Margin::symmetric(12.0, 4.0)),
                )
                .show(ctx, |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "{}{total_k:.3}{}",
                                crate::ui::i18n::tr(
                                    "K Calculator (Pilih di Peta): Klik segmen pipa untuk menerapkan Minor Loss K = ",
                                    "K Calculator (Pick on Map): Click a pipe segment to apply Minor Loss K = ",
                                ),
                                crate::ui::i18n::tr(" · Esc untuk batal", " · Esc to cancel"),
                            ))
                            .size(crate::ui::theme::TEXT_BODY)
                            .strong()
                            .color(palette.accent_text),
                        );
                        if ui.small_button(crate::ui::i18n::tr("Selesai", "Done")).clicked() {
                            self.modals.k_calc_pick_on_map = false;
                        }
                    });
                });
        }
        if self.recovery_backup_available {
            egui::TopBottomPanel::top("autosave_recovery_banner")
                .exact_height(32.0_f32)
                .frame(
                    Frame::none()
                        .fill(palette.warning_soft)
                        .stroke(Stroke::new(1.0_f32, palette.warning))
                        .inner_margin(Margin::symmetric(12.0, 4.0)),
                )
                .show(ctx, |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.label(
                            RichText::new(crate::ui::i18n::tr(
                                "⚠ Ditemukan backup otomatis dari sesi sebelumnya (Crash Recovery).",
                                "⚠ Auto-backup found from a previous session (Crash Recovery).",
                            ))
                            .size(crate::ui::theme::TEXT_BODY)
                            .strong()
                            .color(palette.text_primary),
                        );
                        ui.add_space(8.0);
                        if ui.small_button(crate::ui::i18n::tr("Pulihkan Proyek", "Recover Project")).clicked() {
                            let bpath = autosave_backup_path();
                            let p_str = bpath.to_string_lossy().to_string();
                            self.open_project_epj_path(ctx, &p_str);
                            self.current_file_path = None;
                            self.file_label = "recovered.epj".into();
                            self.dirty = true;
                            let _ = std::fs::remove_file(bpath);
                            self.recovery_backup_available = false;
                            self.show_toast(
                                crate::ui::i18n::tr(
                                    "Proyek berhasil dipulihkan dari backup otomatis — silakan Simpan (Ctrl+S).",
                                    "Project recovered from auto-backup — please Save (Ctrl+S).",
                                )
                                .into(),
                                false,
                            );
                        }
                        if ui.small_button(crate::ui::i18n::tr("Abaikan", "Dismiss")).clicked() {
                            let _ = std::fs::remove_file(autosave_backup_path());
                            self.recovery_backup_available = false;
                        }
                    });
                });
        }
        self.draw_bottom_status_bar(ctx, &palette);

        if self.bottom_drawer != BottomDrawer::HglProfile {
            self.profile_hover_node = None;
        }
        if self.bottom_drawer != BottomDrawer::None {
            let max_drawer_h = (ctx.screen_rect().height() * 0.78_f32).max(320.0_f32);
            self.drawer_height = self.drawer_height.clamp(150.0_f32, max_drawer_h);
            egui::TopBottomPanel::bottom("bottom_drawer")
                .resizable(false)
                .exact_height(self.drawer_height)
                .frame(
                    Frame::none()
                        .fill(palette.panel_bg)
                        .stroke(Stroke::new(1.0_f32, palette.border))
                        .inner_margin(Margin { left: 10.0, right: 10.0, top: 2.0, bottom: 8.0 }),
                )
                .show(ctx, |ui| {
                    // Explicit 7px top drag handle so drawer resizes smoothly without ever snapping back!
                    let (grip_rect, grip_resp) = ui.allocate_exact_size(vec2(ui.available_width(), 7.0_f32), Sense::drag());
                    let grip_resp = grip_resp.on_hover_cursor(egui::CursorIcon::ResizeVertical);
                    let bar_col = if grip_resp.hovered() || grip_resp.dragged() { palette.accent } else { palette.border_strong };
                    let cx_g = grip_rect.center().x;
                    let cy_g = grip_rect.center().y;
                    ui.painter().line_segment(
                        [pos2(cx_g - 26.0_f32, cy_g), pos2(cx_g + 26.0_f32, cy_g)],
                        Stroke::new(2.2_f32, bar_col),
                    );
                    if grip_resp.dragged() {
                        self.drawer_height = (self.drawer_height - grip_resp.drag_delta().y).clamp(150.0_f32, max_drawer_h);
                    }
                    ui.add_space(3.0_f32);
                    match self.bottom_drawer {
                    BottomDrawer::DataTables => {
                        let act = draw_data_tables_panel(
                            ui,
                            &palette,
                            self.doc.active_model_mut(),
                            self.results.as_ref(),
                            self.current_step,
                            &mut self.selection,
                            &mut self.table_state,
                        );
                        if act.close_panel {
                            self.bottom_drawer = BottomDrawer::None;
                        }
                        if act.model_mutated {
                            self.mark_mutated();
                        }
                        if let Some((wx, wy)) = act.focus_world {
                            self.canvas_state.camera.zoom_to_point(wx, wy, 1.0);
                        }
                        if let Some(msg) = act.status_msg {
                            self.status_msg = msg.clone();
                            self.show_toast(msg, false);
                        }
                    }
                    BottomDrawer::HglProfile => {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("EGL / HGL Profile")
                                    .size(13.0_f32)
                                    .strong()
                                    .color(palette.text_primary),
                            );
                            ui.separator();
                            ui.checkbox(&mut self.profile_opts.show_hgl, RichText::new("HGL").strong().color(palette.hgl_path));
                            ui.checkbox(&mut self.profile_opts.show_egl, RichText::new("EGL").strong().color(Color32::from_rgb(234, 88, 12)));
                            ui.checkbox(&mut self.profile_opts.show_ground, "Ground/Elev");
                            ui.checkbox(&mut self.profile_opts.show_eps_band, "EPS Band");
                            ui.checkbox(&mut self.profile_opts.show_pressure_bars, "Pressure Bars");
                            ui.separator();
                            let prev_sm = self.profile_opts.scale_mode;
                            ui.selectable_value(&mut self.profile_opts.scale_mode, ProfileScaleMode::Auto, "Auto");
                            ui.selectable_value(&mut self.profile_opts.scale_mode, ProfileScaleMode::Manual, "Manual");
                            if self.profile_opts.scale_mode == ProfileScaleMode::Manual && prev_sm != ProfileScaleMode::Manual {
                                if let Some(prof) = &self.hgl_profile {
                                    let (mut mn, mut mx) = (f64::INFINITY, f64::NEG_INFINITY);
                                    for st in &prof.stations {
                                        mn = mn.min(st.elevation); mx = mx.max(st.elevation);
                                        if let Some(h) = st.hgl { mn = mn.min(h); mx = mx.max(h); }
                                        if let Some(e) = st.egl { mn = mn.min(e); mx = mx.max(e); }
                                    }
                                    if mn.is_finite() && mx.is_finite() {
                                        let pad = (mx - mn).max(2.0) * 0.12;
                                        self.profile_opts.manual_y_min = (mn - pad).floor();
                                        self.profile_opts.manual_y_max = (mx + pad).ceil();
                                    }
                                }
                            }
                            if self.profile_opts.scale_mode == ProfileScaleMode::Manual {
                                ui.add(egui::DragValue::new(&mut self.profile_opts.manual_y_min).speed(0.5).prefix("Ymin:"));
                                ui.add(egui::DragValue::new(&mut self.profile_opts.manual_y_max).speed(0.5).prefix("Ymax:"));
                            }

                            if let Some(prof) = &self.hgl_profile {
                                let u = self
                                    .results
                                    .as_ref()
                                    .map(|r| r.units)
                                    .unwrap_or(self.doc.active_model().options.units);
                                ui.separator();
                                ui.label(
                                    RichText::new(format!(
                                        "{} st · {:.0} {}",
                                        prof.stations.len(),
                                        prof.total_length,
                                        u.length_unit()
                                    ))
                                    .size(11.0_f32)
                                    .color(palette.text_secondary),
                                );
                            }

                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("Close").clicked() {
                                    self.bottom_drawer = BottomDrawer::None;
                                    self.hgl_waypoints.clear();
                                    self.hgl_profile = None;
                                    self.profile_hover_node = None;
                                    if self.tool == ActiveTool::HglPicker {
                                        self.tool = ActiveTool::Select;
                                    }
                                }
                                if ui.small_button("Clear Path").clicked() {
                                    self.hgl_waypoints.clear();
                                    self.hgl_profile = None;
                                    self.profile_hover_node = None;
                                    self.tool = ActiveTool::HglPicker;
                                }
                                if ui
                                    .add_enabled(self.hgl_profile.is_some(), egui::Button::new(RichText::new("Export JPG/PDF").size(11.0_f32).color(palette.accent_text)))
                                    .clicked()
                                {
                                    self.modals.profile_preview_tex = None;
                                    self.modals.show_export_profile = true;
                                }
                                if ui.small_button("Pick New Path").clicked() {
                                    self.hgl_waypoints.clear();
                                    self.hgl_profile = None;
                                    self.profile_hover_node = None;
                                    self.tool = ActiveTool::HglPicker;
                                    self.status_msg = "Klik node awal -> Double-Click node tujuan di peta".into();
                                }
                            });
                        });
                        ui.add_space(4.0_f32);
                        let units = self
                            .results
                            .as_ref()
                            .map(|r| r.units)
                            .unwrap_or(self.doc.active_model().options.units);
                        let empty = HglProfileData::default();
                        let chart_ev = draw_hgl_profile_chart(
                            ui,
                            &palette,
                            self.hgl_profile.as_ref().unwrap_or(&empty),
                            units,
                            &self.profile_opts,
                            self.map_hover_node.as_deref(),
                        );
                        self.profile_hover_node = chart_ev.hovered_node_id;
                        if let Some(clicked_id) = chart_ev.clicked_node_id {
                            if let Some(ni) = self.doc.active_model().nodes.iter().position(|n| n.id == clicked_id) {
                                let (nx, ny) = (self.doc.active_model().nodes[ni].x, self.doc.active_model().nodes[ni].y);
                                self.group.clear();
                                self.selection = Selection::Node(ni);
                                self.side_tab = SideTab::Asset;
                                self.right_panel_open = true;
                                self.canvas_state.camera.zoom_to_point(nx, ny, 1.2);
                            }
                        }
                    }
                    BottomDrawer::None => {}
                }
                });
        }

        if self.review_open {
            egui::SidePanel::left("network_review_panel")
                .resizable(true)
                .default_width(290.0_f32)
                .min_width(240.0_f32)
                .max_width(400.0_f32)
                .frame(
                    Frame::none()
                        .fill(palette.panel_bg)
                        .stroke(Stroke::new(1.0_f32, palette.border))
                        .inner_margin(Margin::same(12.0_f32)),
                )
                .show(ctx, |ui| {
                    let rev_units = self.results.as_ref().map(|r| r.units).unwrap_or(self.doc.active_model().options.units);
                    let rev_qtype = self.doc.active_model().options.quality_type;
                    let act = draw_network_review_panel(
                        ui,
                        &palette,
                        &self.review_issues,
                        &mut self.review_selected,
                        &mut self.near_miss_tol,
                        &mut self.doc.active_model_mut().alarm_rules,
                        &mut self.new_alarm_metric,
                        &mut self.review_filter,
                        rev_units,
                        rev_qtype,
                    );
                    if act.close_panel {
                        self.review_open = false;
                        self.canvas_state.review_highlight = None;
                    }
                    if act.rerun_audit {
                        self.refresh_review();
                    }
                    if let Some(i) = act.focus_issue {
                        self.focus_review_issue(i);
                    }
                    if let Some((i, step_idx)) = act.jump_to_step {
                        self.focus_review_issue(i);
                        if let Some(res) = &self.results {
                            if step_idx < res.steps.len() {
                                self.playing = false;
                                self.current_step = step_idx;
                                if !self.hgl_waypoints.is_empty() {
                                    self.rebuild_hgl();
                                }
                            }
                        }
                    }
                    if let Some(i) = act.apply_fix {
                        self.request_review_issue_fix(i);
                    }
                });
        }

        if self.right_panel_open {
            let cached_tiles = self.tile_mgr.cached_count();
            egui::SidePanel::right("right_panel")
                .resizable(true)
                .default_width(342.0_f32)
                .min_width(285.0_f32)
                .max_width(460.0_f32)
                .frame(
                    Frame::none()
                        .fill(palette.panel_bg)
                        .stroke(Stroke::new(1.0_f32, palette.border))
                        .inner_margin(Margin::same(12.0_f32)),
                )
                .show(ctx, |ui| {
                    let act = draw_side_panel(
                        ui,
                        &palette,
                        &mut self.side_tab,
                        &mut self.doc,
                        self.results.as_ref(),
                        &self.alarm_summaries,
                        self.current_step,
                        &mut self.selection,
                        &mut self.group,
                        &mut self.group_edit,
                        &mut self.display,
                        &mut self.dem,
                        self.can_revert_elev,
                        self.can_revert_dist,
                        &mut self.backdrops,
                        &mut self.zones,
                        cached_tiles,
                        &mut self.new_scenario_name,
                        &mut self.new_scenario_desc,
                    );
                    if let Some(fc) = act.open_fullscreen_chart {
                        self.modals.fullscreen_chart = Some(fc);
                    }
                    if act.model_mutated {
                        self.mark_mutated();
                    }
                    if act.delete_group {
                        self.delete_group();
                    }
                    if act.delete_selection {
                        self.delete_selected();
                    }
                    if let Some(msg) = act.status_msg {
                        self.status_msg = msg.clone();
                        self.show_toast(msg, false);
                    }
                    if act.disconnect_customer {
                        self.disconnect_selected_customer();
                    }
                    if act.run_allocation {
                        let count = allocate_customer_points(self.doc.active_model_mut());
                        self.status_msg = format!("Auto-Allocation selesai: {count} Customer Points terhubung.");
                        self.mark_mutated();
                    }
                    if let Some((wx, wy)) = act.focus_world {
                        self.canvas_state.camera.zoom_to_point(wx, wy, 1.2);
                    }
                    if let Some((x0, y0, x1, y1)) = act.fit_bounds {
                        let r = self.canvas_state.last_rect;
                        if r.width() > 60.0 {
                            self.canvas_state.camera.fit_bounds(r, x0, y0, x1, y1);
                        }
                    }
                    if let Some(step) = act.scrub_step {
                        self.playing = false;
                        self.current_step = step;
                        if !self.hgl_waypoints.is_empty() {
                            self.rebuild_hgl();
                        }
                    }
                    if let Some(idx) = act.switch_scenario {
                        self.switch_scenario(idx);
                    }
                    if let Some((name, desc)) = act.create_scenario {
                        let cloned = self.doc.active_model().clone();
                        self.doc.scenarios.push(ScenarioBranch {
                            name: name.clone(),
                            description: desc,
                            model: cloned,
                            last_summary: None,
                        });
                        let new_idx = self.doc.scenarios.len() - 1;
                        self.switch_scenario(new_idx);
                        self.status_msg = format!("Skenario baru '{name}' dibuat & diaktifkan.");
                    }
                    if let Some(idx) = act.delete_scenario {
                        if idx > 0 && idx < self.doc.scenarios.len() {
                            self.doc.scenarios.remove(idx);
                            if self.doc.active_scenario >= self.doc.scenarios.len() {
                                self.doc.active_scenario = 0;
                            }
                            self.switch_scenario(self.doc.active_scenario);
                        }
                    }
                    if let Some(idx) = act.promote_scenario {
                        if idx > 0 && idx < self.doc.scenarios.len() {
                            let promoted = self.doc.scenarios[idx].model.clone();
                            self.doc.scenarios[0].model = promoted;
                            self.doc.scenarios[0].last_summary = self.doc.scenarios[idx].last_summary.clone();
                            self.status_msg = "Skenario dipromosikan menjadi Baseline utama.".into();
                        }
                    }
                    if act.open_custom_attrs {
                        self.modals.show_op_data = true;
                        self.modals.op_tab = Some(OpDataTab::CustomAttrs);
                    }
                    if let Some(pat_id) = act.open_edit_pattern {
                        if let Some(pidx) = self.doc.active_model().patterns.iter().position(|p| p.id == pat_id) {
                            self.modals.selected_pattern = pidx;
                        }
                        self.modals.show_op_data = true;
                        self.modals.op_tab = Some(OpDataTab::Patterns);
                    }
                    if let Some(curve_id) = act.open_edit_curve {
                        if let Some(cidx) = self.doc.active_model().curves.iter().position(|c| c.id == curve_id) {
                            self.modals.selected_curve = cidx;
                        }
                        self.modals.show_op_data = true;
                        self.modals.op_tab = Some(OpDataTab::Curves);
                    }
                    if act.add_backdrop {
                        self.add_backdrop_dialog(ctx);
                    }
                    if act.load_dem {
                        self.load_dem_dialog(ctx);
                    }
                    if act.remove_dem {
                        self.dem = None;
                        self.show_toast("Layer DEM dihapus.".into(), false);
                    }
                    if act.rebuild_dem_texture {
                        if let Some(d) = self.dem.as_mut() {
                            d.rebuild_texture(ctx);
                        }
                    }
                    if act.request_fetch_elev_dem {
                        self.modals.pending_fetch_confirm = Some(FetchConfirmKind::ElevationFromDem);
                    }
                    if act.revert_elev_manual {
                        self.revert_elev_to_manual();
                    }
                    if act.request_fetch_dist_map {
                        self.modals.pending_fetch_confirm = Some(FetchConfirmKind::DistanceFromMap);
                    }
                    if act.revert_dist_manual {
                        self.revert_dist_to_manual();
                    }
                    if act.refresh_basemap_tiles {
                        self.tile_mgr.clear_failed();
                    }
                    if let Some(rule_id) = act.open_review_alarm {
                        self.open_review_for_alarm(rule_id);
                    }
                });
        }

        canvas_rect = Rect::NOTHING;
        egui::CentralPanel::default()
            .frame(Frame::none().fill(palette.canvas_bg))
            .show(ctx, |ui| {
                let prev_sel = self.selection;
                let frame_ab = self.attr_bounds();
                if self.view_3d {
                    let synced_profile_node = if self.bottom_drawer == BottomDrawer::HglProfile {
                        self.profile_hover_node.as_deref()
                    } else {
                        None
                    };
                    let ev3 = draw_viewport_3d(
                        ui,
                        &palette,
                        self.doc.active_model(),
                        self.results.as_ref(),
                        self.current_step,
                        &mut self.selection,
                        &mut self.group,
                        &self.display,
                        self.dem.as_ref(),
                        &self.backdrops,
                        &mut self.tile_mgr,
                        self.hgl_profile.as_ref(),
                        synced_profile_node,
                        &self.zones,
                        &frame_ab,
                        &self.gpu_name,
                        &mut self.camera_3d,
                    );
                    canvas_rect = ui.min_rect();
                    self.map_hover_node = ev3.hovered_node_id;
                    if self.selection != prev_sel && self.selection != Selection::None {
                        self.side_tab = SideTab::Asset;
                    }
                } else {
                    let synced_profile_node = if self.bottom_drawer == BottomDrawer::HglProfile {
                        self.profile_hover_node.as_deref()
                    } else {
                        None
                    };
                    let ev = draw_canvas(
                        ui,
                        &palette,
                        self.doc.active_model_mut(),
                        self.results.as_ref(),
                        self.current_step,
                        self.tool,
                        &mut self.selection,
                        &mut self.group,
                        &self.display,
                        self.dem.as_ref(),
                        &self.create_defaults,
                        &self.backdrops,
                        &mut self.tile_mgr,
                        &self.hgl_waypoints,
                        self.hgl_profile.as_ref(),
                        synced_profile_node,
                        &self.zones,
                        &frame_ab,
                        &mut self.canvas_state,
                    );
                    canvas_rect = self.canvas_state.last_rect;
                    self.map_hover_node = ev.hovered_node_id;
                    if self.modals.k_calc_pick_on_map && self.selection != prev_sel {
                        if let Selection::Link(lidx) = self.selection {
                            let total_k = self.modals.k_calc_total();
                            if let Some(link) = self.doc.active_model_mut().links.get_mut(lidx) {
                                let lid = link.id.clone();
                                link.minor_loss = total_k;
                                self.mark_mutated();
                                let msg = format!("Minor Loss K = {total_k:.3} diterapkan ke {lid}.");
                                self.status_msg = msg.clone();
                                self.show_toast(msg, false);
                            }
                        }
                    }
                    if (self.selection != prev_sel && self.selection != Selection::None) || ev.group_changed {
                        self.side_tab = SideTab::Asset;
                        if ev.group_changed {
                            self.right_panel_open = true;
                        }
                    }
                    if ev.model_mutated {
                        self.mark_mutated();
                    }
                    if let Some(hint) = ev.status_hint {
                        self.status_msg = hint;
                    }
                    if let Some(pending_split) = ev.pending_pipe_split {
                        self.modals.pending_pipe_split = Some(pending_split);
                    }
                    if let Some((nidx, is_dbl)) = ev.hgl_clicked_node {
                        if !self.hgl_waypoints.last().copied().map(|last| last == nidx).unwrap_or(false) {
                            self.hgl_waypoints.push(nidx);
                        }
                        if self.hgl_waypoints.len() >= 2 {
                            self.rebuild_hgl();
                            self.bottom_drawer = BottomDrawer::HglProfile;
                        }
                        if is_dbl && self.hgl_waypoints.len() >= 2 {
                            self.tool = ActiveTool::Select;
                            self.status_msg = "EGL/HGL Profile selesai dibangun (mengikuti aliran terbesar)".into();
                        }
                    }
                }
            });

        if self.view_3d {
            self.draw_floating_3d_controls(ctx, canvas_rect, &palette);
        } else {
            self.draw_floating_tool_dock(ctx, canvas_rect, &palette);
            self.draw_floating_rotation_wheel(ctx, canvas_rect, &palette);
            self.draw_floating_creation_panel(ctx, canvas_rect, &palette);
        }
            self.draw_floating_legend_window(ctx, canvas_rect, &palette);
            self.draw_toast(ctx, canvas_rect, &palette);
        } else {
            self.draw_toast(ctx, ctx.screen_rect(), &palette);
        }

        let mut mact = ModalAction::default();
        draw_welcome_modal(ctx, &palette, self.doc.active_model_mut(), &mut self.modals, &mut mact);
        draw_sim_notification_modal(
            ctx,
            &palette,
            self.doc.active_model(),
            self.results.as_ref(),
            &self.alarm_summaries,
            &mut self.modals,
            &mut mact,
        );
        self.draw_raster_progress_modal(ctx, &palette);
        draw_quick_search_modal(ctx, &palette, self.doc.active_model(), &mut self.modals, &mut mact);
        draw_gis_wizard_modal(ctx, &palette, self.doc.active_model_mut(), &mut self.modals, &mut mact);
        draw_operational_data_modal(ctx, &palette, self.doc.active_model_mut(), &mut self.modals, &mut mact);
        draw_orphan_confirm_modal(ctx, &palette, &mut self.modals, &mut mact);
        let cur_units = self.doc.active_model().options.units;
        draw_pipe_split_confirm_modal(ctx, &palette, cur_units, &mut self.modals, &mut mact);
        draw_fetch_confirm_modal(ctx, &palette, &mut self.modals, &mut mact);
        draw_unsaved_changes_modal(ctx, &palette, &self.file_label, &mut self.modals, &mut mact);
        draw_raster_import_options_modal(ctx, &palette, &mut self.modals, &mut mact);
        let vp_aspect = if canvas_rect.height() > 20.0 {
            (canvas_rect.width() / canvas_rect.height()).clamp(0.5_f32, 3.0_f32)
        } else {
            16.0_f32 / 9.0_f32
        };
        let rot_deg = self.canvas_state.camera.rotation_rad.to_degrees().rem_euclid(360.0);
        draw_k_calculator_modal(ctx, &palette, self.doc.active_model_mut(), &mut self.modals, &mut mact);
        draw_fullscreen_chart_modal(ctx, &palette, self.results.as_ref(), &mut self.current_step, &mut self.modals, &mut mact);
        draw_export_canvas_modal(
            ctx,
            &palette,
            self.show_legend,
            self.results.is_some(),
            self.view_3d,
            rot_deg,
            vp_aspect,
            &mut self.modals,
            &mut mact,
        );
        draw_export_profile_modal(ctx, &palette, &mut self.profile_opts, &mut self.modals, &mut mact);
        #[cfg(not(target_os = "android"))]
        if self.modals.show_export_canvas || self.modals.show_export_profile {
            // Transparent click-blocker on the main window so user cannot accidentally edit while Print Studio is open (never blanks the canvas!)
            let sr = ctx.screen_rect();
            Area::new(Id::new("main_window_print_studio_lock"))
                .order(Order::Tooltip)
                .fixed_pos(sr.min)
                .interactable(true)
                .show(ctx, |ui| {
                    let _ = ui.allocate_exact_size(sr.size(), Sense::click_and_drag());
                });
        }

        let report_str = self
            .results
            .as_ref()
            .map(|r| r.report_text.as_str())
            .or_else(|| self.last_error.as_ref().map(|e| e.raw_report.as_str()));
        draw_report_modal(ctx, &palette, report_str, &mut self.modals);

        if mact.model_mutated {
            self.mark_mutated();
        }
        if mact.open_model_dialog {
            self.request_guarded_action(PendingDiscardAction::OpenProject, ctx);
        }
        if mact.import_network_dialog {
            self.import_network_dialog();
        }
        if mact.load_demo {
            self.request_guarded_action(PendingDiscardAction::LoadDemo, ctx);
        }
        if mact.new_blank {
            self.request_guarded_action(PendingDiscardAction::NewBlank, ctx);
        }
        if let Some((pending, choice)) = mact.unsaved_choice {
            match choice {
                UnsavedChoice::Save => {
                    if self.save_current_project() {
                        self.execute_discard_action(pending, ctx);
                    }
                }
                UnsavedChoice::DontSave => {
                    self.dirty = false;
                    self.execute_discard_action(pending, ctx);
                }
                UnsavedChoice::Cancel => {}
            }
        }
        if mact.open_gis_wizard {
            self.modals.show_gis_wizard = true;
        }
        if mact.gis_import_completed {
            self.canvas_state.needs_fit = true;
            self.review_open = true;
            self.refresh_review();
        }
        if mact.run_allocation {
            let cnt = allocate_customer_points(self.doc.active_model_mut());
            self.status_msg = format!("Auto-Allocation: {cnt} Customer Points terhubung.");
            self.mark_mutated();
        }
        if mact.apply_quick_symbology {
            self.display.node_symbology = NodeSymbology::Pressure;
            self.display.link_symbology = LinkSymbology::Velocity;
            self.display.node_labels.enabled = true;
            self.display.node_labels.show_value = true;
            self.display.link_labels.enabled = true;
            self.display.link_labels.show_value = true;
            self.side_tab = SideTab::Map;
        }
        if mact.open_network_review {
            self.review_open = true;
            self.review_filter = ReviewFilter::All;
            self.refresh_review();
        }
        if let Some(rule_id) = mact.open_review_alarm {
            self.open_review_for_alarm(rule_id);
        }
        if mact.open_report {
            self.modals.show_report = true;
        }
        if let Some(idx) = mact.confirm_orphan_delete {
            self.execute_review_issue_fix(idx);
        }
        if let Some((pending, choice)) = mact.pipe_split_choice {
            match choice {
                PipeSplitChoice::Split | PipeSplitChoice::PlaceWithoutSplit => {
                    let do_split = choice == PipeSplitChoice::Split;
                    let (wx, wy) = if do_split { pending.snap_world } else { pending.raw_world };
                    let cd = self.create_defaults.clone();
                    let dem_elev = if cd.use_dem_elev {
                        self.dem.as_ref().and_then(|d| d.sample(wx, wy))
                    } else {
                        None
                    };
                    let model = self.doc.active_model_mut();
                    let (id, mut node) = match pending.kind {
                        crate::model::network::NodeKind::Reservoir => {
                            let id = model.next_node_id("R");
                            let mut n = crate::model::network::Node::new_reservoir(id.clone(), wx, wy);
                            n.elevation = cd.reservoir_head;
                            (id, n)
                        }
                        crate::model::network::NodeKind::Tank => {
                            let id = model.next_node_id("T");
                            let mut n = crate::model::network::Node::new_tank(id.clone(), wx, wy);
                            n.elevation = cd.elevation;
                            n.init_level = cd.tank_init_level;
                            n.min_level = cd.tank_min_level;
                            n.max_level = cd.tank_max_level;
                            n.tank_diameter = cd.tank_diameter;
                            (id, n)
                        }
                        crate::model::network::NodeKind::Junction => {
                            let id = model.next_node_id("J");
                            let mut n = crate::model::network::Node::new_junction(id.clone(), wx, wy);
                            n.elevation = cd.elevation;
                            n.base_demand = cd.base_demand;
                            n.demand_pattern = cd.demand_pattern.clone();
                            (id, n)
                        }
                    };
                    node.relative_elevation = cd.relative_elevation;
                    node.auto_elev_dem = cd.use_dem_elev;
                    if let Some(e) = dem_elev {
                        node.elevation = e;
                    }
                    model.nodes.push(node);
                    let new_nidx = model.nodes.len() - 1;
                    let len_u = model.options.units.length_unit();
                    let msg = if do_split {
                        match model.split_pipe_at_node(pending.link_idx, &id, wx, wy) {
                            Ok((s1, s2, l1, l2)) => format!(
                                "Node {id} ditambahkan & pipa {} di-split menjadi {s1} ({l1:.1} {len_u}) + {s2} ({l2:.1} {len_u}).",
                                pending.link_id
                            ),
                            Err(e) => format!("Node {id} ditambahkan, gagal split pipa: {e}"),
                        }
                    } else {
                        format!("Node {id} ditambahkan tanpa split pipa.")
                    };
                    self.selection = Selection::Node(new_nidx);
                    self.group.clear();
                    self.mark_mutated();
                    self.status_msg = msg.clone();
                    self.show_toast(msg, false);
                }
                PipeSplitChoice::Cancel => {}
            }
        }
        if let Some(kind) = mact.confirm_fetch {
            match kind {
                FetchConfirmKind::ElevationFromDem => self.execute_fetch_elev_from_dem(),
                FetchConfirmKind::DistanceFromMap => self.execute_fetch_dist_from_map(),
            }
        }
        if let Some((rkind, paths, max_dim)) = mact.confirm_raster_import {
            match rkind {
                RasterImportKind::Dem => {
                    if let Some(p) = paths.into_iter().next() {
                        self.start_load_dem_async(p, max_dim);
                    }
                }
                RasterImportKind::Backdrop => {
                    self.start_load_backdrops_async(paths, max_dim);
                }
            }
        }
        if let Some((sel, wx, wy)) = mact.select_and_focus {
            self.group.clear();
            self.selection = sel;
            self.side_tab = SideTab::Asset;
            self.right_panel_open = true;
            self.canvas_state.camera.zoom_to_point(wx, wy, 1.4);
        }
        if let Some(t) = self.modals.canvas_preview_dirty_at {
            if t.elapsed() >= Duration::from_millis(90) {
                self.modals.canvas_preview_dirty_at = None;
                mact.refresh_canvas_preview = true;
            } else {
                ctx.request_repaint_after(Duration::from_millis(45));
            }
        }
        if let Some(t) = self.modals.profile_preview_dirty_at {
            if t.elapsed() >= Duration::from_millis(90) {
                self.modals.profile_preview_dirty_at = None;
                mact.refresh_profile_preview = true;
            } else {
                ctx.request_repaint_after(Duration::from_millis(45));
            }
        }
        if mact.refresh_canvas_preview {
            let popts = self.modals.export_canvas_opts.clone();
            let proj_name = self.file_label.strip_suffix(".epj").unwrap_or(&self.file_label);
            let proj_title = if proj_name.eq_ignore_ascii_case("untitled") {
                self.doc.active_model().title.clone()
            } else {
                proj_name.to_string()
            };
            let max_prev_w = popts.width.clamp(640, 4096);
            let preview_target_w = self.modals.export_canvas_desired_w.clamp(640, max_prev_w);
            let is_3d = self.view_3d;
            let model = self.doc.active_model().clone();
            let results = self.results.clone();
            let alarms = self.alarm_summaries.clone();
            let step = self.current_step;
            let display = self.display.clone();
            let dem_ref = self.dem.as_ref().map(|d| d.to_export_ref());
            let bd_refs: Vec<_> = self.backdrops.iter().map(|b| b.to_export_ref()).collect();
            let zones_snap = self.zones.clone();
            let cam3d = self.camera_3d.clone();
            let vp_bounds = if self.canvas_state.last_rect.width() > 40.0 && self.canvas_state.last_rect.height() > 40.0 {
                let hw = (self.canvas_state.last_rect.width() as f64 * 0.5) / self.canvas_state.camera.px_per_unit;
                let hh = (self.canvas_state.last_rect.height() as f64 * 0.5) / self.canvas_state.camera.px_per_unit;
                Some((
                    self.canvas_state.camera.center_x - hw,
                    self.canvas_state.camera.center_y - hh,
                    self.canvas_state.camera.center_x + hw,
                    self.canvas_state.camera.center_y + hh,
                ))
            } else {
                None
            };
            let vp_w = self.canvas_state.last_rect.width().max(900.0_f32);
            let rot = self.canvas_state.camera.rotation_rad;

            self.canvas_preview_gen = self.canvas_preview_gen.wrapping_add(1);
            let gen = self.canvas_preview_gen;
            let (tx, rx) = mpsc::channel();
            self.canvas_preview_rx = Some(rx);
            self.modals.canvas_preview_busy = true;
            let ctx_rep = ctx.clone();

            thread::spawn(move || {
                let t0 = Instant::now();
                let res = if is_3d {
                    render_viewport_3d_rgba(
                        &proj_title,
                        &model,
                        results.as_ref(),
                        &alarms,
                        step,
                        &display,
                        dem_ref.as_ref(),
                        &bd_refs,
                        &zones_snap,
                        &cam3d,
                        &palette,
                        &popts,
                        preview_target_w,
                    )
                } else {
                    render_canvas_rgba(
                        &proj_title,
                        &model,
                        results.as_ref(),
                        &alarms,
                        step,
                        vp_bounds,
                        vp_w,
                        rot,
                        &display,
                        dem_ref.as_ref(),
                        &bd_refs,
                        &zones_snap,
                        &palette,
                        &popts,
                        preview_target_w,
                    )
                };
                let _ = tx.send((gen, res, t0.elapsed().as_millis()));
                ctx_rep.request_repaint();
            });
        }
        if mact.refresh_profile_preview {
            if let Some(prof) = self.hgl_profile.clone() {
                let popts = self.modals.export_profile_opts.clone();
                let proj_name = self.file_label.strip_suffix(".epj").unwrap_or(&self.file_label);
                let proj_title = if proj_name.eq_ignore_ascii_case("untitled") {
                    self.doc.active_model().title.clone()
                } else {
                    proj_name.to_string()
                };
                let sim_time_lbl = self
                    .results
                    .as_ref()
                    .and_then(|r| r.step(self.current_step))
                    .map(|s| format!("Jam Simulasi: {}", SimulationResults::format_time(s.time_sec)))
                    .unwrap_or_else(|| "Belum Disimulasikan".to_string());
                let units = self.results.as_ref().map(|r| r.units).unwrap_or(self.doc.active_model().options.units);
                let max_prof_w = popts.width.clamp(800, 4096);
                let prof_prev_w = self.modals.export_profile_desired_w.clamp(800, max_prof_w);
                let prof_opts = self.profile_opts.clone();

                self.profile_preview_gen = self.profile_preview_gen.wrapping_add(1);
                let gen = self.profile_preview_gen;
                let (tx, rx) = mpsc::channel();
                self.profile_preview_rx = Some(rx);
                self.modals.profile_preview_busy = true;
                let ctx_rep = ctx.clone();

                thread::spawn(move || {
                    let t0 = Instant::now();
                    let res = render_hgl_profile_rgba(
                        &proj_title,
                        &sim_time_lbl,
                        &prof,
                        units,
                        &prof_opts,
                        &palette,
                        &popts,
                        prof_prev_w,
                    );
                    let _ = tx.send((gen, res, t0.elapsed().as_millis()));
                    ctx_rep.request_repaint();
                });
            }
        }
        if mact.execute_export_canvas && self.export_job_rx.is_none() {
            let opts = self.modals.export_canvas_opts.clone();
            let (lbl, ext) = match opts.format {
                ExportFormat::Pdf => ("PDF Document", "pdf"),
                ExportFormat::Png => ("PNG Image (Lossless)", "png"),
                ExportFormat::Jpeg => ("JPEG Image", "jpg"),
            };
            if let Some(path) = crate::platform::FileDialog::new()
                .add_filter(lbl, &[ext])
                .set_file_name(format!("waterust_canvas.{ext}"))
                .save_file()
            {
                let p_str = path.to_string_lossy().to_string();
                let proj_name = self.file_label.strip_suffix(".epj").unwrap_or(&self.file_label);
                let proj_title = if proj_name.eq_ignore_ascii_case("untitled") {
                    self.doc.active_model().title.clone()
                } else {
                    proj_name.to_string()
                };
                let is_3d = self.view_3d;
                let model = self.doc.active_model().clone();
                let results = self.results.clone();
                let alarms = self.alarm_summaries.clone();
                let step = self.current_step;
                let display = self.display.clone();
                let dem_ref = self.dem.as_ref().map(|d| d.to_export_ref());
                let bd_refs: Vec<_> = self.backdrops.iter().map(|b| b.to_export_ref()).collect();
                let cam3d = self.camera_3d.clone();
                let vp_bounds = if self.canvas_state.last_rect.width() > 40.0 && self.canvas_state.last_rect.height() > 40.0 {
                    let hw = (self.canvas_state.last_rect.width() as f64 * 0.5) / self.canvas_state.camera.px_per_unit;
                    let hh = (self.canvas_state.last_rect.height() as f64 * 0.5) / self.canvas_state.camera.px_per_unit;
                    let cx = self.canvas_state.camera.center_x;
                    let cy = self.canvas_state.camera.center_y;
                    Some((cx - hw, cy - hh, cx + hw, cy + hh))
                } else {
                    None
                };
                let vp_w = self.canvas_state.last_rect.width().max(900.0_f32);
                let rot = self.canvas_state.camera.rotation_rad;
                let zones_snap = self.zones.clone();

                let (tx, rx) = mpsc::channel();
                self.export_job_rx = Some(rx);
                self.modals.last_exported_path = None;
                self.modals.export_busy_label = Some(format!("Mengekspor {} ({} DPI)...", ext.to_uppercase(), opts.dpi));
                let ctx_rep = ctx.clone();

                thread::spawn(move || {
                    let exp_res = if is_3d {
                        export_viewport_3d_image_or_pdf(
                            &p_str,
                            &proj_title,
                            &model,
                            results.as_ref(),
                            &alarms,
                            step,
                            &display,
                            dem_ref.as_ref(),
                            &bd_refs,
                            &zones_snap,
                            &cam3d,
                            &palette,
                            &opts,
                        )
                    } else {
                        export_canvas_image_or_pdf(
                            &p_str,
                            &proj_title,
                            &model,
                            results.as_ref(),
                            &alarms,
                            step,
                            vp_bounds,
                            vp_w,
                            rot,
                            &display,
                            dem_ref.as_ref(),
                            &bd_refs,
                            &zones_snap,
                            &palette,
                            &opts,
                        )
                    };
                    let _ = tx.send(("Canvas".to_string(), p_str, exp_res));
                    ctx_rep.request_repaint();
                });
            }
        }
        if mact.execute_export_profile && self.export_job_rx.is_none() {
            if let Some(prof) = self.hgl_profile.clone() {
                let opts = self.modals.export_profile_opts.clone();
                let (lbl, ext) = match opts.format {
                    ExportFormat::Pdf => ("PDF Document", "pdf"),
                    ExportFormat::Png => ("PNG Image (Lossless)", "png"),
                    ExportFormat::Jpeg => ("JPEG Image", "jpg"),
                };
                if let Some(path) = crate::platform::FileDialog::new()
                    .add_filter(lbl, &[ext])
                    .set_file_name(format!("waterust_hgl_profile.{ext}"))
                    .save_file()
                {
                    let p_str = path.to_string_lossy().to_string();
                    let units = self.results.as_ref().map(|r| r.units).unwrap_or(self.doc.active_model().options.units);
                    let proj_name = self.file_label.strip_suffix(".epj").unwrap_or(&self.file_label);
                    let proj_title = if proj_name.eq_ignore_ascii_case("untitled") {
                        self.doc.active_model().title.clone()
                    } else {
                        proj_name.to_string()
                    };
                    let sim_time_lbl = self
                        .results
                        .as_ref()
                        .and_then(|r| r.step(self.current_step))
                        .map(|s| format!("Jam Simulasi: {}", SimulationResults::format_time(s.time_sec)))
                        .unwrap_or_else(|| "Belum Disimulasikan".to_string());
                    let prof_opts = self.profile_opts.clone();

                    let (tx, rx) = mpsc::channel();
                    self.export_job_rx = Some(rx);
                    self.modals.last_exported_path = None;
                    self.modals.export_busy_label = Some(format!("Mengekspor Profile {} ({} DPI)...", ext.to_uppercase(), opts.dpi));
                    let ctx_rep = ctx.clone();

                    thread::spawn(move || {
                        let exp_res = export_hgl_profile_image_or_pdf(
                            &p_str,
                            &proj_title,
                            &sim_time_lbl,
                            &prof,
                            units,
                            &prof_opts,
                            &palette,
                            &opts,
                        );
                        let _ = tx.send(("EGL/HGL Profile".to_string(), p_str, exp_res));
                        ctx_rep.request_repaint();
                    });
                }
            }
        }
        if let Some(msg) = mact.status_msg {
            self.status_msg = msg.clone();
            self.show_toast(msg, false);
        }
    }
}

fn icon_button(ui: &mut Ui, palette: &Palette, icon: ToolIcon, active: bool, tooltip: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(30.0_f32, 30.0_f32), Sense::click());
    let enabled = ui.is_enabled();
    let bg = if active {
        palette.accent_soft
    } else if enabled && response.hovered() {
        palette.surface_hover
    } else {
        Color32::TRANSPARENT
    };
    let fg = if !enabled {
        palette.text_muted
    } else if active {
        palette.accent
    } else if response.hovered() {
        palette.text_primary
    } else {
        palette.text_secondary
    };
    if active {
        // Subtle elevated drop shadow when toggle is ON
        let sh = egui::epaint::Shadow {
            offset: vec2(0.0_f32, 2.0_f32),
            blur: 6.0_f32,
            spread: 0.0_f32,
            color: Color32::from_rgba_unmultiplied(palette.accent.r(), palette.accent.g(), palette.accent.b(), 65),
        };
        ui.painter().add(sh.as_shape(rect, Rounding::same(7.0_f32)));
    }
    ui.painter().rect_filled(rect, Rounding::same(7.0_f32), bg);
    if active {
        ui.painter().rect_stroke(rect, Rounding::same(7.0_f32), Stroke::new(1.2_f32, palette.accent));
    }
    draw_icon(ui.painter(), rect.shrink(6.0_f32), icon, fg);
    response.on_hover_text(tooltip)
}

fn small_icon_button(ui: &mut Ui, palette: &Palette, icon: ToolIcon, active: bool, tooltip: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(24.0_f32, 24.0_f32), Sense::click());
    let bg = if active {
        palette.accent_soft
    } else if response.hovered() {
        palette.surface_hover
    } else {
        Color32::TRANSPARENT
    };
    let fg = if active { palette.accent } else { palette.text_primary };
    ui.painter().rect_filled(rect, Rounding::same(5.0_f32), bg);
    draw_icon(ui.painter(), rect.shrink(5.0_f32), icon, fg);
    response.on_hover_text(tooltip)
}

fn tool_dock_button(
    ui: &mut Ui,
    palette: &Palette,
    icon: ToolIcon,
    shortcut: &str,
    active: bool,
    tooltip: &str,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(34.0_f32, 34.0_f32), Sense::click());
    let bg = if active {
        palette.accent_soft
    } else if response.hovered() {
        palette.surface_hover
    } else {
        Color32::TRANSPARENT
    };
    let fg = if active {
        palette.accent
    } else if response.hovered() {
        palette.text_primary
    } else {
        palette.text_secondary
    };
    ui.painter().rect_filled(rect, Rounding::same(7.0_f32), bg);
    if active {
        ui.painter().rect_stroke(rect, Rounding::same(7.0_f32), Stroke::new(1.2_f32, palette.accent));
    }
    draw_icon(ui.painter(), rect.shrink(7.0_f32), icon, fg);
    ui.painter().text(
        pos2(rect.right() - 2.5_f32, rect.bottom() - 1.5_f32),
        egui::Align2::RIGHT_BOTTOM,
        shortcut,
        egui::FontId::monospace(8.0_f32),
        if active { palette.accent } else { palette.text_muted },
    );
    response.on_hover_text(tooltip)
}


fn pill_toggle_button(
    ui: &mut Ui,
    palette: &Palette,
    label: &str,
    active: bool,
    tooltip: &str,
) -> egui::Response {
    let fg = if active { Color32::WHITE } else { palette.text_primary };
    let bg = if active { palette.accent } else { palette.surface_bg };
    let border = if active {
        Stroke::new(1.0_f32, palette.accent)
    } else {
        Stroke::new(1.0_f32, palette.border)
    };
    let btn = egui::Button::new(RichText::new(label).size(11.5_f32).strong().color(fg))
        .fill(bg)
        .stroke(border)
        .rounding(Rounding::same(7.0_f32))
        .min_size(vec2(0.0_f32, 28.0_f32));
    ui.add(btn).on_hover_text(tooltip)
}


fn draw_legend_ramp(ui: &mut Ui, palette: &Palette, lo: f64, hi: f64, unit: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width().max(120.0_f32), 26.0_f32), Sense::hover());
    let bar = Rect::from_min_size(rect.min, vec2(rect.width(), 9.0_f32));
    let steps = 28usize;
    let sw = bar.width() / steps as f32;
    for i in 0..steps {
        let t = i as f32 / (steps - 1) as f32;
        let seg = Rect::from_min_size(pos2(bar.left() + i as f32 * sw, bar.top()), vec2(sw + 0.6_f32, bar.height()));
        ui.painter().rect_filled(seg, Rounding::ZERO, ramp_color(t));
    }
    ui.painter().rect_stroke(bar, Rounding::same(3.0_f32), Stroke::new(1.0_f32, palette.border));
    let font = egui::FontId::monospace(9.5_f32);
    ui.painter().text(pos2(bar.left(), bar.bottom() + 2.0_f32), egui::Align2::LEFT_TOP, fmt_num_sep(lo, 1), font.clone(), palette.text_muted);
    ui.painter().text(pos2(bar.center().x, bar.bottom() + 2.0_f32), egui::Align2::CENTER_TOP, format!("{} {unit}", fmt_num_sep((lo + hi) * 0.5_f64, 1)), font.clone(), palette.text_muted);
    ui.painter().text(pos2(bar.right(), bar.bottom() + 2.0_f32), egui::Align2::RIGHT_TOP, fmt_num_sep(hi, 1), font, palette.text_muted);
}

fn node_metric_to_idx(m: NodeLabelMetric) -> usize {
    match m {
        NodeLabelMetric::None => 0,
        NodeLabelMetric::FollowSymbology => 1,
        NodeLabelMetric::Pressure => 2,
        NodeLabelMetric::Head => 3,
        NodeLabelMetric::Demand => 4,
        NodeLabelMetric::BaseDemand => 5,
        NodeLabelMetric::Pattern => 6,
        NodeLabelMetric::Quality => 7,
        NodeLabelMetric::InitQuality => 8,
        NodeLabelMetric::Elevation => 9,
        NodeLabelMetric::Emitter => 10,
    }
}

fn idx_to_node_metric(idx: usize) -> NodeLabelMetric {
    match idx {
        0 => NodeLabelMetric::None,
        1 => NodeLabelMetric::FollowSymbology,
        2 => NodeLabelMetric::Pressure,
        3 => NodeLabelMetric::Head,
        4 => NodeLabelMetric::Demand,
        5 => NodeLabelMetric::BaseDemand,
        6 => NodeLabelMetric::Pattern,
        7 => NodeLabelMetric::Quality,
        8 => NodeLabelMetric::InitQuality,
        9 => NodeLabelMetric::Elevation,
        10 => NodeLabelMetric::Emitter,
        _ => NodeLabelMetric::FollowSymbology,
    }
}

fn link_metric_to_idx(m: LinkLabelMetric) -> usize {
    match m {
        LinkLabelMetric::None => 0,
        LinkLabelMetric::FollowSymbology => 1,
        LinkLabelMetric::Velocity => 2,
        LinkLabelMetric::Flow => 3,
        LinkLabelMetric::Headloss => 4,
        LinkLabelMetric::Diameter => 5,
        LinkLabelMetric::Length => 6,
        LinkLabelMetric::Roughness => 7,
        LinkLabelMetric::MinorLoss => 8,
        LinkLabelMetric::Status => 9,
        LinkLabelMetric::ValveType => 10,
        LinkLabelMetric::ValveSetting => 11,
    }
}

fn idx_to_link_metric(idx: usize) -> LinkLabelMetric {
    match idx {
        0 => LinkLabelMetric::None,
        1 => LinkLabelMetric::FollowSymbology,
        2 => LinkLabelMetric::Velocity,
        3 => LinkLabelMetric::Flow,
        4 => LinkLabelMetric::Headloss,
        5 => LinkLabelMetric::Diameter,
        6 => LinkLabelMetric::Length,
        7 => LinkLabelMetric::Roughness,
        8 => LinkLabelMetric::MinorLoss,
        9 => LinkLabelMetric::Status,
        10 => LinkLabelMetric::ValveType,
        11 => LinkLabelMetric::ValveSetting,
        _ => LinkLabelMetric::FollowSymbology,
    }
}

fn encode_node_label_cfg(c: &NodeLabelConfig) -> SavedLabelConfig {
    SavedLabelConfig {
        enabled: c.enabled,
        show_id: c.show_id,
        show_value: c.show_value,
        metric_idx: node_metric_to_idx(c.metric),
        second_metric_idx: node_metric_to_idx(c.second_metric),
        show_unit: c.show_unit,
        decimals: c.decimals,
        font_size: c.font_size,
        size_mode_idx: match c.size_mode { LabelSizeMode::Relative => 0, LabelSizeMode::Absolute => 1 },
        rotation_mode_idx: match c.rotation_mode { LabelRotationMode::Auto => 0, LabelRotationMode::Perpendicular => 1 },
        offset_x: c.offset_x,
        offset_y: c.offset_y,
        color_mode_idx: match c.color_mode {
            LabelColorMode::AutoTheme => 0,
            LabelColorMode::MatchSymbology => 1,
            LabelColorMode::Custom => 2,
        },
        custom_color: c.custom_color.to_array(),
        show_bg: c.show_bg,
        use_custom_bg: c.use_custom_bg,
        custom_bg: c.custom_bg.to_array(),
        bg_opacity: c.bg_opacity,
        prefix_1: c.prefix_1.clone(),
        suffix_1: c.suffix_1.clone(),
        suffix_1_custom: c.suffix_1_custom,
        prefix_2: c.prefix_2.clone(),
        suffix_2: c.suffix_2.clone(),
        suffix_2_custom: c.suffix_2_custom,
        hide_below_px: 0.0,
    }
}

fn decode_node_label_cfg(s: SavedLabelConfig) -> NodeLabelConfig {
    NodeLabelConfig {
        enabled: s.enabled,
        show_id: s.show_id,
        show_value: s.show_value,
        metric: idx_to_node_metric(s.metric_idx),
        second_metric: idx_to_node_metric(s.second_metric_idx),
        show_unit: s.show_unit,
        decimals: s.decimals.min(6),
        font_size: s.font_size.clamp(6.0, 48.0),
        size_mode: if s.size_mode_idx == 1 { LabelSizeMode::Absolute } else { LabelSizeMode::Relative },
        rotation_mode: if s.rotation_mode_idx == 1 { LabelRotationMode::Perpendicular } else { LabelRotationMode::Auto },
        offset_x: s.offset_x,
        offset_y: s.offset_y,
        color_mode: match s.color_mode_idx {
            1 => LabelColorMode::MatchSymbology,
            2 => LabelColorMode::Custom,
            _ => LabelColorMode::AutoTheme,
        },
        custom_color: Color32::from_rgba_unmultiplied(s.custom_color[0], s.custom_color[1], s.custom_color[2], s.custom_color[3]),
        show_bg: s.show_bg,
        use_custom_bg: s.use_custom_bg,
        custom_bg: Color32::from_rgba_unmultiplied(s.custom_bg[0], s.custom_bg[1], s.custom_bg[2], s.custom_bg[3]),
        bg_opacity: s.bg_opacity.clamp(0.0, 1.0),
        prefix_1: s.prefix_1,
        suffix_1: s.suffix_1,
        suffix_1_custom: s.suffix_1_custom,
        prefix_2: s.prefix_2,
        suffix_2: s.suffix_2,
        suffix_2_custom: s.suffix_2_custom,
    }
}

fn encode_link_label_cfg(c: &LinkLabelConfig) -> SavedLabelConfig {
    SavedLabelConfig {
        enabled: c.enabled,
        show_id: c.show_id,
        show_value: c.show_value,
        metric_idx: link_metric_to_idx(c.metric),
        second_metric_idx: link_metric_to_idx(c.second_metric),
        show_unit: c.show_unit,
        decimals: c.decimals,
        font_size: c.font_size,
        size_mode_idx: match c.size_mode { LabelSizeMode::Relative => 0, LabelSizeMode::Absolute => 1 },
        rotation_mode_idx: match c.rotation_mode { LabelRotationMode::Auto => 0, LabelRotationMode::Perpendicular => 1 },
        offset_x: c.offset_x,
        offset_y: c.offset_y,
        color_mode_idx: match c.color_mode {
            LabelColorMode::AutoTheme => 0,
            LabelColorMode::MatchSymbology => 1,
            LabelColorMode::Custom => 2,
        },
        custom_color: c.custom_color.to_array(),
        show_bg: c.show_bg,
        use_custom_bg: c.use_custom_bg,
        custom_bg: c.custom_bg.to_array(),
        bg_opacity: c.bg_opacity,
        prefix_1: c.prefix_1.clone(),
        suffix_1: c.suffix_1.clone(),
        suffix_1_custom: c.suffix_1_custom,
        prefix_2: c.prefix_2.clone(),
        suffix_2: c.suffix_2.clone(),
        suffix_2_custom: c.suffix_2_custom,
        hide_below_px: c.hide_below_px,
    }
}

fn decode_link_label_cfg(s: SavedLabelConfig) -> LinkLabelConfig {
    LinkLabelConfig {
        enabled: s.enabled,
        show_id: s.show_id,
        show_value: s.show_value,
        metric: idx_to_link_metric(s.metric_idx),
        second_metric: idx_to_link_metric(s.second_metric_idx),
        show_unit: s.show_unit,
        decimals: s.decimals.min(6),
        font_size: s.font_size.clamp(6.0, 48.0),
        size_mode: if s.size_mode_idx == 1 { LabelSizeMode::Absolute } else { LabelSizeMode::Relative },
        rotation_mode: if s.rotation_mode_idx == 1 { LabelRotationMode::Perpendicular } else { LabelRotationMode::Auto },
        offset_x: s.offset_x,
        offset_y: s.offset_y,
        color_mode: match s.color_mode_idx {
            1 => LabelColorMode::MatchSymbology,
            2 => LabelColorMode::Custom,
            _ => LabelColorMode::AutoTheme,
        },
        custom_color: Color32::from_rgba_unmultiplied(s.custom_color[0], s.custom_color[1], s.custom_color[2], s.custom_color[3]),
        show_bg: s.show_bg,
        use_custom_bg: s.use_custom_bg,
        custom_bg: Color32::from_rgba_unmultiplied(s.custom_bg[0], s.custom_bg[1], s.custom_bg[2], s.custom_bg[3]),
        bg_opacity: s.bg_opacity.clamp(0.0, 1.0),
        prefix_1: s.prefix_1,
        suffix_1: s.suffix_1,
        suffix_1_custom: s.suffix_1_custom,
        prefix_2: s.prefix_2,
        suffix_2: s.suffix_2,
        suffix_2_custom: s.suffix_2_custom,
        hide_below_px: s.hide_below_px.clamp(0.0, 200.0),
    }
}
