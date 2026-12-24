use std::collections::{HashMap, HashSet};
use egui::{pos2, vec2, Align, Color32, Frame, Layout, Margin, RichText, Rounding, ScrollArea, Sense, Stroke, Ui};

use crate::model::network::{
    nat_cmp, valve_type_label, LinkKind, NetworkModel, NodeKind, SimulationResults,
};
use crate::ui::canvas::Selection;
use crate::ui::theme::Palette;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TableKind {
    Junctions,
    Pipes,
    Pumps,
    Valves,
    Tanks,
    Reservoirs,
    Customers,
}

impl TableKind {
    pub fn all() -> &'static [TableKind] {
        &[
            Self::Junctions,
            Self::Pipes,
            Self::Pumps,
            Self::Valves,
            Self::Tanks,
            Self::Reservoirs,
            Self::Customers,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Junctions => "Junctions",
            Self::Pipes => "Pipes",
            Self::Pumps => "Pumps",
            Self::Valves => "Valves",
            Self::Tanks => "Tanks",
            Self::Reservoirs => "Reservoirs",
            Self::Customers => "Customers",
        }
    }
}

pub struct DataTableState {
    pub active_table: TableKind,
    pub filter_text: String,
    pub sort_col: usize,
    pub sort_asc: bool,
    pub checked_rows: HashSet<String>,
    pub excel_comma_decimal: bool,
    pub show_bulk_paste: bool,
    pub paste_column: String,
    pub paste_buffer: String,
    pub col_widths: HashMap<(TableKind, usize), f32>,
    pub last_synced_selection: Selection,
    pub pending_scroll_selection: Option<Selection>,
    pub editing_id: Option<(String, String)>,
    pub cached_order_key: u64,
    pub cached_order: Vec<usize>,
    pub scroll_x: f32,
}

impl Default for DataTableState {
    fn default() -> Self {
        Self {
            active_table: TableKind::Junctions,
            filter_text: String::new(),
            sort_col: 0,
            sort_asc: true,
            checked_rows: HashSet::new(),
            excel_comma_decimal: false,
            show_bulk_paste: false,
            paste_column: "Ground Elevation".into(),
            paste_buffer: String::new(),
            col_widths: HashMap::new(),
            last_synced_selection: Selection::None,
            pending_scroll_selection: None,
            editing_id: None,
            cached_order_key: 0,
            cached_order: Vec::new(),
            scroll_x: 0.0_f32,
        }
    }
}

impl DataTableState {
    pub fn col_w(&self, tk: TableKind, col: usize, default_w: f32) -> f32 {
        *self.col_widths.get(&(tk, col)).unwrap_or(&default_w)
    }

    pub fn sync_from_canvas_selection(&mut self, model: &NetworkModel, sel: Selection) {
        if sel == Selection::None || sel == self.last_synced_selection {
            return;
        }
        self.last_synced_selection = sel;
        let target_tab = match sel {
            Selection::Node(ni) => model.nodes.get(ni).map(|n| match n.kind {
                NodeKind::Junction => TableKind::Junctions,
                NodeKind::Reservoir => TableKind::Reservoirs,
                NodeKind::Tank => TableKind::Tanks,
            }),
            Selection::Link(li) => model.links.get(li).map(|l| match l.kind {
                LinkKind::Pipe => TableKind::Pipes,
                LinkKind::Pump => TableKind::Pumps,
                LinkKind::Valve => TableKind::Valves,
            }),
            Selection::Customer(_) => Some(TableKind::Customers),
            _ => None,
        };
        if let Some(tk) = target_tab {
            self.active_table = tk;
            self.pending_scroll_selection = Some(sel);
        }
    }
}

#[derive(Default)]
pub struct TableAction {
    pub model_mutated: bool,
    pub focus_world: Option<(f64, f64)>,
    pub status_msg: Option<String>,
    pub close_panel: bool,
}

pub fn draw_data_tables_panel(
    ui: &mut Ui,
    palette: &Palette,
    model: &mut NetworkModel,
    results: Option<&SimulationResults>,
    current_step: usize,
    selection: &mut Selection,
    state: &mut DataTableState,
) -> TableAction {
    let mut act = TableAction::default();
    state.sync_from_canvas_selection(model, *selection);
    let step = results.and_then(|r| r.step(current_step));

    ui.horizontal(|ui| {
        for &tk in TableKind::all() {
            let count = count_for_table(model, tk);
            let lbl = format!("{} ({count})", tk.label());
            let active = state.active_table == tk;
            let btn = egui::Button::new(
                RichText::new(lbl)
                    .size(11.5_f32)
                    .strong()
                    .color(if active { Color32::WHITE } else { palette.text_primary }),
            )
            .fill(if active { palette.accent } else { palette.surface_bg })
            .stroke(Stroke::new(1.0_f32, if active { palette.accent } else { palette.border }))
            .rounding(Rounding::same(6.0_f32));
            if ui.add(btn).clicked() {
                state.active_table = tk;
                state.sort_col = 0;
                state.sort_asc = true;
                state.checked_rows.clear();
                state.editing_id = None;
                state.paste_column = default_paste_col(tk).into();
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .small_button(crate::ui::i18n::tr("Tutup", "Close"))
                .on_hover_text(crate::ui::i18n::tr("Tutup panel Data Tables", "Close Data Tables panel"))
                .clicked()
            {
                act.close_panel = true;
            }
        });
    });

    ui.add_space(4.0_f32);

    Frame::none()
        .fill(palette.surface_bg)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .rounding(Rounding::same(7.0_f32))
        .inner_margin(Margin::symmetric(8.0_f32, 5.0_f32))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut state.filter_text)
                        .hint_text(crate::ui::i18n::tr("Filter ID / atribut...", "Filter ID / attribute..."))
                        .desired_width(140.0_f32),
                );
                ui.separator();

                let copy_btn = egui::Button::new(
                    RichText::new(crate::ui::i18n::tr("Salin Tabel (Excel)", "Copy Table (Excel)")).size(11.0_f32).strong().color(Color32::WHITE),
                )
                .fill(palette.success)
                .stroke(Stroke::NONE)
                .rounding(Rounding::same(6.0_f32));
                if ui.add(copy_btn).clicked() {
                    let tsv = build_table_tsv(model, results, current_step, state.active_table, state.excel_comma_decimal);
                    ui.output_mut(|o| o.copied_text = tsv);
                    act.status_msg = Some(format!(
                        "{} {} {}",
                        crate::ui::i18n::tr("Tabel", "Table"),
                        state.active_table.label(),
                        crate::ui::i18n::tr("disalin ke clipboard (siap Paste ke Excel).", "copied to clipboard (ready to Paste in Excel)."),
                    ));
                }

                ui.checkbox(&mut state.excel_comma_decimal, crate::ui::i18n::tr("Koma (ID)", "Comma (ID)"));
                ui.separator();

                if ui.selectable_label(state.show_bulk_paste, crate::ui::i18n::tr("Tempel Massal", "Bulk Paste")).clicked() {
                    state.show_bulk_paste = !state.show_bulk_paste;
                }
                ui.label(
                    RichText::new(crate::ui::i18n::tr(
                        "Tip: Dobel-klik ID untuk rename · Drag batas header untuk resize kolom",
                        "Tip: Double-click ID to rename · Drag column header border to resize",
                    ))
                    .size(10.0_f32)
                    .color(palette.text_muted),
                );
            });
        });

    if state.show_bulk_paste {
        ui.add_space(4.0_f32);
        Frame::none()
            .fill(palette.surface_bg)
            .stroke(Stroke::new(1.0_f32, palette.accent))
            .rounding(Rounding::same(7.0_f32))
            .inner_margin(Margin::same(7.0_f32))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Target Kolom:").size(11.0_f32).strong());
                    egui::ComboBox::from_id_salt("paste_col_cb")
                        .selected_text(&state.paste_column)
                        .show_ui(ui, |ui| {
                            for &col in paste_columns_for(state.active_table) {
                                ui.selectable_value(&mut state.paste_column, col.to_string(), col);
                            }
                        });
                    if ui.button(RichText::new("Apply Paste").strong().color(palette.accent_text)).clicked() {
                        let applied = apply_bulk_paste(model, state.active_table, &state.paste_column, &state.paste_buffer);
                        if applied > 0 {
                            act.model_mutated = true;
                            act.status_msg = Some(format!("Bulk Paste: {applied} baris diperbarui pada kolom {}.", state.paste_column));
                            state.paste_buffer.clear();
                            state.show_bulk_paste = false;
                        }
                    }
                });
                ui.add(
                    egui::TextEdit::multiline(&mut state.paste_buffer)
                        .desired_rows(3)
                        .desired_width(f32::INFINITY)
                        .hint_text("Tempel 1 nilai per baris dari Excel (urutan sesuai tabel)..."),
                );
            });
    }

    ui.add_space(4.0_f32);

    let pattern_ids: Vec<String> = model.patterns.iter().map(|p| p.id.clone()).collect();
    let curve_ids: Vec<String> = model.curves.iter().map(|c| c.id.clone()).collect();
    let q_lbl = if model.options.quality_type.unit() == "-" {
        "Quality".to_string()
    } else {
        format!("Quality ({})", model.options.quality_type.unit())
    };
    let tk = state.active_table;

    let headers: Vec<(&str, f32)> = match tk {
        TableKind::Junctions => vec![
            ("ID", 96.0), ("Act", 38.0), ("Ground Elev", 78.0), ("Rel Elev", 66.0), ("Base Dem", 72.0), ("Pattern", 92.0),
            ("Emitter", 62.0), ("Init Q", 60.0), ("X", 84.0), ("Y", 84.0),
            ("Pressure", 74.0), ("Head", 70.0), ("Act Dem", 74.0), ("Quality", 68.0),
        ],
        TableKind::Pipes => vec![
            ("ID", 96.0), ("Act", 38.0), ("From", 72.0), ("To", 72.0), ("Length", 72.0),
            ("Diam", 64.0), ("Rough", 64.0), ("MinLoss", 62.0), ("Status", 74.0),
            ("Flow |Q|", 74.0), ("Vel", 68.0), ("Headloss", 76.0),
        ],
        TableKind::Pumps => vec![
            ("ID", 96.0), ("Act", 38.0), ("From", 72.0), ("To", 72.0), ("Curve / Params", 128.0),
            ("Status", 74.0), ("Flow |Q|", 78.0), ("Headloss", 78.0),
        ],
        TableKind::Valves => vec![
            ("ID", 96.0), ("Act", 38.0), ("From", 72.0), ("To", 72.0), ("Type", 148.0),
            ("Diam", 64.0), ("Setting / Curve", 110.0), ("MinLoss", 62.0), ("Status", 74.0),
            ("Flow |Q|", 74.0), ("Vel", 68.0), ("Headloss", 74.0),
        ],
        TableKind::Tanks => vec![
            ("ID", 96.0), ("Act", 38.0), ("Ground Elev", 78.0), ("Rel Elev", 66.0), ("Init Lvl", 66.0), ("Min Lvl", 66.0),
            ("Max Lvl", 66.0), ("Diam", 66.0), ("Min Vol", 66.0), ("Vol Curve", 96.0),
            ("Init Q", 60.0), ("Pressure", 72.0), ("Head", 70.0),
        ],
        TableKind::Reservoirs => vec![
            ("ID", 96.0), ("Act", 38.0), ("Ground Elev", 82.0), ("Rel Elev", 66.0), ("Head Pattern", 96.0),
            ("Init Q", 62.0), ("X", 84.0), ("Y", 84.0), ("Head", 74.0), ("Demand", 74.0),
        ],
        TableKind::Customers => vec![
            ("ID", 96.0), ("Act", 38.0), ("Dem/day", 78.0), ("Pattern", 92.0), ("Elev", 68.0),
            ("Node", 78.0), ("Link", 78.0), ("X", 84.0), ("Y", 84.0),
        ],
    };

    let filter = state.filter_text.trim().to_lowercase();
    let div_stroke = Stroke::new(1.0_f32, palette.border);

    // Item #6: Frozen Header Row (stays pinned at top while body scrolls vertically; synced horizontally!)
    ScrollArea::horizontal()
        .id_salt("tbl_frozen_header_scroll")
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .horizontal_scroll_offset(state.scroll_x)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0_f32, 0.0_f32);
            Frame::none()
                .fill(palette.surface_bg)
                .stroke(div_stroke)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (ci, &(raw_lbl, def_w)) in headers.iter().enumerate() {
                            let w = state.col_w(tk, ci, def_w);
                            let lbl = if raw_lbl == "Quality" { q_lbl.as_str() } else { raw_lbl };
                            let arrow = if state.sort_col == ci {
                                if state.sort_asc { " ^" } else { " v" }
                            } else {
                                ""
                            };
                            let (rect, resp) = ui.allocate_exact_size(vec2(w, 25.0_f32), Sense::click());
                            if resp.clicked() {
                                if state.sort_col == ci {
                                    state.sort_asc = !state.sort_asc;
                                } else {
                                    state.sort_col = ci;
                                    state.sort_asc = true;
                                }
                            }
                            let col_fg = if state.sort_col == ci { palette.accent_text } else { palette.text_primary };
                            ui.painter().text(
                                pos2(rect.left() + 6.0_f32, rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                format!("{lbl}{arrow}"),
                                egui::FontId::proportional(11.0_f32),
                                col_fg,
                            );
                            let (sep_rect, sep_resp) = ui.allocate_exact_size(vec2(5.0_f32, 25.0_f32), Sense::drag());
                            let sep_resp = sep_resp.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
                            let sep_col = if sep_resp.hovered() || sep_resp.dragged() { palette.accent } else { palette.border };
                            ui.painter().line_segment(
                                [pos2(sep_rect.center().x, sep_rect.top() + 2.0), pos2(sep_rect.center().x, sep_rect.bottom() - 2.0)],
                                Stroke::new(1.0_f32, sep_col),
                            );
                            if sep_resp.dragged() {
                                let nw = (w + sep_resp.drag_delta().x).clamp(34.0_f32, 340.0_f32);
                                state.col_widths.insert((tk, ci), nw);
                            }
                        }
                    });
                });
        });

    ScrollArea::both().id_salt("tbl_body_scroll").auto_shrink([false, false]).show_viewport(ui, |ui, viewport| {
        const ROW_H: f32 = 28.0_f32;
        let header_h: f32 = 0.0_f32;
        state.scroll_x = viewport.min.x;
        ui.spacing_mut().item_spacing = vec2(0.0_f32, 0.0_f32);

        let cell = |ui: &mut Ui, w: f32, add_contents: &mut dyn FnMut(&mut Ui)| -> bool {
            let (cell_rect, cell_resp) = ui.allocate_exact_size(vec2(w, 27.0_f32), Sense::click());
            let inner_rect = cell_rect.shrink2(vec2(4.0_f32, 2.5_f32));
            let mut child_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(inner_rect)
                    .layout(Layout::left_to_right(Align::Center)),
            );
            child_ui.set_clip_rect(cell_rect.intersect(ui.clip_rect()));
            child_ui.spacing_mut().interact_size = vec2((w - 10.0_f32).clamp(24.0_f32, 76.0_f32), 18.0_f32);
            child_ui.spacing_mut().button_padding = vec2(4.0_f32, 1.5_f32);
            add_contents(&mut child_ui);

            let (sr, _) = ui.allocate_exact_size(vec2(5.0_f32, 27.0_f32), Sense::hover());
            ui.painter().line_segment(
                [pos2(sr.center().x, sr.top()), pos2(sr.center().x, sr.bottom())],
                div_stroke,
            );
            cell_resp.clicked()
        };

        let row_colors = |is_sel: bool, row_i: usize| -> (Color32, Color32) {
            if is_sel {
                (palette.accent, Color32::WHITE)
            } else if row_i % 2 == 1 {
                (palette.surface_bg, palette.text_primary)
            } else {
                (palette.panel_bg, palette.text_primary)
            }
        };

        match tk {
            TableKind::Junctions | TableKind::Tanks | TableKind::Reservoirs => {
                let target_kind = match tk {
                    TableKind::Junctions => NodeKind::Junction,
                    TableKind::Tanks => NodeKind::Tank,
                    _ => NodeKind::Reservoir,
                };
                let order_key = compute_table_order_key(tk, state.sort_col, state.sort_asc, &filter, model.nodes.len(), current_step, results.is_some());
                if state.cached_order_key != order_key {
                    let mut idx_list: Vec<usize> = model
                        .nodes
                        .iter()
                        .enumerate()
                        .filter(|(_, n)| {
                            n.kind == target_kind
                                && (filter.is_empty()
                                    || n.id.to_lowercase().contains(&filter)
                                    || n.demand_pattern.to_lowercase().contains(&filter))
                        })
                        .map(|(i, _)| i)
                        .collect();
                    idx_list.sort_by(|&a, &b| {
                        let (na, nb) = (&model.nodes[a], &model.nodes[b]);
                        let ra = step.and_then(|s| s.nodes.get(&na.id));
                        let rb = step.and_then(|s| s.nodes.get(&nb.id));
                        let ord = match (tk, state.sort_col) {
                            (_, 0) => nat_cmp(&na.id, &nb.id),
                            (_, 1) => na.active.cmp(&nb.active),
                            (_, 2) => na.elevation.total_cmp(&nb.elevation),
                            (_, 3) => na.relative_elevation.total_cmp(&nb.relative_elevation),
                            (TableKind::Junctions, 4) => na.base_demand.total_cmp(&nb.base_demand),
                            (TableKind::Junctions, 5) => nat_cmp(&na.demand_pattern, &nb.demand_pattern),
                            (TableKind::Junctions, 6) => na.emitter_coeff.total_cmp(&nb.emitter_coeff),
                            (TableKind::Junctions, 7) => na.init_quality.total_cmp(&nb.init_quality),
                            (TableKind::Junctions, 10) => ra.map(|r| r.pressure).unwrap_or(f64::NEG_INFINITY).total_cmp(&rb.map(|r| r.pressure).unwrap_or(f64::NEG_INFINITY)),
                            (TableKind::Junctions, 11) => ra.map(|r| r.head).unwrap_or(f64::NEG_INFINITY).total_cmp(&rb.map(|r| r.head).unwrap_or(f64::NEG_INFINITY)),
                            (TableKind::Junctions, 12) => ra.map(|r| r.demand).unwrap_or(f64::NEG_INFINITY).total_cmp(&rb.map(|r| r.demand).unwrap_or(f64::NEG_INFINITY)),
                            (TableKind::Tanks, 4) => na.init_level.total_cmp(&nb.init_level),
                            (TableKind::Tanks, 7) => na.tank_diameter.total_cmp(&nb.tank_diameter),
                            _ => nat_cmp(&na.id, &nb.id),
                        };
                        if state.sort_asc { ord } else { ord.reverse() }
                    });
                    state.cached_order = idx_list;
                    state.cached_order_key = order_key;
                }
                let total_rows = state.cached_order.len();
                let mut vis_start = (((viewport.min.y - header_h).max(0.0_f32) / ROW_H).floor() as usize).saturating_sub(2);
                let mut vis_end = ((((viewport.max.y - header_h).max(0.0_f32) / ROW_H).ceil() as usize) + 3).min(total_rows);
                if let Some(Selection::Node(target_ni)) = state.pending_scroll_selection {
                    if let Some(pos) = state.cached_order.iter().position(|&idx| idx == target_ni) {
                        vis_start = pos.saturating_sub(4);
                        vis_end = (pos + 12).min(total_rows);
                    }
                }
                if vis_start > total_rows { vis_start = total_rows; }
                if vis_end < vis_start { vis_end = vis_start; }
                // Copy only the ~25-40 visible indices so the immutable borrow of `state.cached_order` ends before the row closure mutably borrows `state`.
                let visible_indices: Vec<usize> = state.cached_order[vis_start..vis_end].to_vec();
                if vis_start > 0 {
                    ui.allocate_space(vec2(1.0_f32, vis_start as f32 * ROW_H));
                }

                let mut pending_rename: Option<(usize, String)> = None;

                for (offset, &nidx) in visible_indices.iter().enumerate() {
                    let row_i = vis_start + offset;
                    let is_sel = *selection == Selection::Node(nidx);
                    let (row_bg, row_fg) = row_colors(is_sel, row_i);
                    let nid_snapshot = model.nodes[nidx].id.clone();
                    let row_key = format!("N_{nidx}");
                    let nr = step.and_then(|s| s.nodes.get(&nid_snapshot)).cloned();

                    let row_resp = Frame::none()
                        .fill(row_bg)
                        .stroke(Stroke::new(0.5_f32, palette.border))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let w0 = state.col_w(tk, 0, headers[0].1);
                                cell(ui, w0, &mut |ui| {
                                    let is_editing = state.editing_id.as_ref().map(|(k, _)| k == &row_key).unwrap_or(false);
                                    if is_editing {
                                        if let Some((_, buf)) = &mut state.editing_id {
                                            let r = ui.add(egui::TextEdit::singleline(buf).desired_width((w0 - 12.0).max(40.0)));
                                            if r.lost_focus() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                                pending_rename = Some((nidx, buf.clone()));
                                                state.editing_id = None;
                                            }
                                        }
                                    } else {
                                        let r = ui.add(
                                            egui::Button::new(RichText::new(&nid_snapshot).strong().size(11.0_f32).color(row_fg))
                                                .frame(false),
                                        );
                                        if r.double_clicked() {
                                            state.editing_id = Some((row_key.clone(), nid_snapshot.clone()));
                                        } else if r.clicked() {
                                            *selection = Selection::Node(nidx);
                                            state.last_synced_selection = Selection::Node(nidx);
                                            act.focus_world = Some((model.nodes[nidx].x, model.nodes[nidx].y));
                                        }
                                    }
                                });

                                let node = &mut model.nodes[nidx];
                                cell(ui, state.col_w(tk, 1, headers[1].1), &mut |ui| {
                                    if ui.checkbox(&mut node.active, "").changed() { act.model_mutated = true; }
                                });
                                cell(ui, state.col_w(tk, 2, headers[2].1), &mut |ui| {
                                    if ui.add(egui::DragValue::new(&mut node.elevation).speed(0.2)).changed() { act.model_mutated = true; }
                                });
                                cell(ui, state.col_w(tk, 3, headers[3].1), &mut |ui| {
                                    if ui.add(egui::DragValue::new(&mut node.relative_elevation).speed(0.1)).changed() { act.model_mutated = true; }
                                });

                                match tk {
                                    TableKind::Junctions => {
                                        cell(ui, state.col_w(tk, 4, headers[4].1), &mut |ui| {
                                            if ui.add(egui::DragValue::new(&mut node.base_demand).speed(0.1)).changed() { act.model_mutated = true; }
                                        });
                                        let wp = state.col_w(tk, 5, headers[5].1);
                                        cell(ui, wp, &mut |ui| {
                                            let pdisp = if node.demand_pattern.is_empty() { "No Pattern" } else { node.demand_pattern.as_str() };
                                            egui::ComboBox::from_id_salt(("tbl_j_pat", nidx))
                                                .width((wp - 10.0).max(52.0))
                                                .selected_text(pdisp)
                                                .show_ui(ui, |ui| {
                                                    if ui.selectable_label(node.demand_pattern.is_empty(), "No Pattern").clicked() {
                                                        node.demand_pattern.clear();
                                                        act.model_mutated = true;
                                                    }
                                                    for pid in &pattern_ids {
                                                        if ui.selectable_label(node.demand_pattern == *pid, pid).clicked() {
                                                            node.demand_pattern = pid.clone();
                                                            act.model_mutated = true;
                                                        }
                                                    }
                                                });
                                        });
                                        cell(ui, state.col_w(tk, 6, headers[6].1), &mut |ui| {
                                            if ui.add(egui::DragValue::new(&mut node.emitter_coeff).speed(0.01).range(0.0..=100.0)).changed() { act.model_mutated = true; }
                                        });
                                        cell(ui, state.col_w(tk, 7, headers[7].1), &mut |ui| {
                                            if ui.add(egui::DragValue::new(&mut node.init_quality).speed(0.05).range(0.0..=1000.0)).changed() { act.model_mutated = true; }
                                        });
                                        cell(ui, state.col_w(tk, 8, headers[8].1), &mut |ui| {
                                            if ui.add(egui::DragValue::new(&mut node.x).speed(0.5)).changed() { act.model_mutated = true; }
                                        });
                                        cell(ui, state.col_w(tk, 9, headers[9].1), &mut |ui| {
                                            if ui.add(egui::DragValue::new(&mut node.y).speed(0.5)).changed() { act.model_mutated = true; }
                                        });
                                        cell(ui, state.col_w(tk, 10, headers[10].1), &mut |ui| {
                                            let s = nr.as_ref().map(|r| format!("{:.2}", r.pressure)).unwrap_or_else(|| "-".into());
                                            let c = if !is_sel && nr.as_ref().map(|r| r.pressure < 0.0).unwrap_or(false) { palette.danger } else { row_fg };
                                            ui.label(RichText::new(s).monospace().size(11.0_f32).color(c));
                                        });
                                        cell(ui, state.col_w(tk, 11, headers[11].1), &mut |ui| {
                                            ui.label(RichText::new(nr.as_ref().map(|r| format!("{:.2}", r.head)).unwrap_or_else(|| "-".into())).monospace().size(11.0_f32).color(row_fg));
                                        });
                                        cell(ui, state.col_w(tk, 12, headers[12].1), &mut |ui| {
                                            ui.label(RichText::new(nr.as_ref().map(|r| format!("{:.2}", r.demand)).unwrap_or_else(|| "-".into())).monospace().size(11.0_f32).color(row_fg));
                                        });
                                        cell(ui, state.col_w(tk, 13, headers[13].1), &mut |ui| {
                                            ui.label(RichText::new(nr.as_ref().map(|r| format!("{:.2}", r.quality)).unwrap_or_else(|| "-".into())).monospace().size(11.0_f32).color(row_fg));
                                        });
                                    }
                                    TableKind::Tanks => {
                                        cell(ui, state.col_w(tk, 4, headers[4].1), &mut |ui| { if ui.add(egui::DragValue::new(&mut node.init_level).speed(0.1)).changed() { act.model_mutated = true; } });
                                        cell(ui, state.col_w(tk, 5, headers[5].1), &mut |ui| { if ui.add(egui::DragValue::new(&mut node.min_level).speed(0.1)).changed() { act.model_mutated = true; } });
                                        cell(ui, state.col_w(tk, 6, headers[6].1), &mut |ui| { if ui.add(egui::DragValue::new(&mut node.max_level).speed(0.1)).changed() { act.model_mutated = true; } });
                                        cell(ui, state.col_w(tk, 7, headers[7].1), &mut |ui| { if ui.add(egui::DragValue::new(&mut node.tank_diameter).speed(0.2).range(0.0..=500.0)).changed() { act.model_mutated = true; } });
                                        cell(ui, state.col_w(tk, 8, headers[8].1), &mut |ui| { if ui.add(egui::DragValue::new(&mut node.min_volume).speed(1.0).range(0.0..=1e7)).changed() { act.model_mutated = true; } });
                                        let wvc = state.col_w(tk, 9, headers[9].1);
                                        cell(ui, wvc, &mut |ui| {
                                            let disp = if node.vol_curve.is_empty() { "None" } else { node.vol_curve.as_str() };
                                            egui::ComboBox::from_id_salt(("tbl_t_vc", nidx))
                                                .width((wvc - 10.0).max(52.0))
                                                .selected_text(disp)
                                                .show_ui(ui, |ui| {
                                                    if ui.selectable_label(node.vol_curve.is_empty(), "None").clicked() {
                                                        node.vol_curve.clear();
                                                        act.model_mutated = true;
                                                    }
                                                    for cid in &curve_ids {
                                                        if ui.selectable_label(node.vol_curve == *cid, cid).clicked() {
                                                            node.vol_curve = cid.clone();
                                                            act.model_mutated = true;
                                                        }
                                                    }
                                                });
                                        });
                                        cell(ui, state.col_w(tk, 10, headers[10].1), &mut |ui| { if ui.add(egui::DragValue::new(&mut node.init_quality).speed(0.05)).changed() { act.model_mutated = true; } });
                                        cell(ui, state.col_w(tk, 11, headers[11].1), &mut |ui| { ui.label(RichText::new(nr.as_ref().map(|r| format!("{:.2}", r.pressure)).unwrap_or_else(|| "-".into())).monospace().size(11.0_f32).color(row_fg)); });
                                        cell(ui, state.col_w(tk, 12, headers[12].1), &mut |ui| { ui.label(RichText::new(nr.as_ref().map(|r| format!("{:.2}", r.head)).unwrap_or_else(|| "-".into())).monospace().size(11.0_f32).color(row_fg)); });
                                    }
                                    _ => {
                                        let whp = state.col_w(tk, 4, headers[4].1);
                                        cell(ui, whp, &mut |ui| {
                                            let pdisp = if node.head_pattern.is_empty() { "No Pattern" } else { node.head_pattern.as_str() };
                                            egui::ComboBox::from_id_salt(("tbl_r_pat", nidx))
                                                .width((whp - 10.0).max(52.0))
                                                .selected_text(pdisp)
                                                .show_ui(ui, |ui| {
                                                    if ui.selectable_label(node.head_pattern.is_empty(), "No Pattern").clicked() {
                                                        node.head_pattern.clear();
                                                        act.model_mutated = true;
                                                    }
                                                    for pid in &pattern_ids {
                                                        if ui.selectable_label(node.head_pattern == *pid, pid).clicked() {
                                                            node.head_pattern = pid.clone();
                                                            act.model_mutated = true;
                                                        }
                                                    }
                                                });
                                        });
                                        cell(ui, state.col_w(tk, 5, headers[5].1), &mut |ui| { if ui.add(egui::DragValue::new(&mut node.init_quality).speed(0.05)).changed() { act.model_mutated = true; } });
                                        cell(ui, state.col_w(tk, 6, headers[6].1), &mut |ui| { if ui.add(egui::DragValue::new(&mut node.x).speed(0.5)).changed() { act.model_mutated = true; } });
                                        cell(ui, state.col_w(tk, 7, headers[7].1), &mut |ui| { if ui.add(egui::DragValue::new(&mut node.y).speed(0.5)).changed() { act.model_mutated = true; } });
                                        cell(ui, state.col_w(tk, 8, headers[8].1), &mut |ui| { ui.label(RichText::new(nr.as_ref().map(|r| format!("{:.2}", r.head)).unwrap_or_else(|| "-".into())).monospace().size(11.0_f32).color(row_fg)); });
                                        cell(ui, state.col_w(tk, 9, headers[9].1), &mut |ui| { ui.label(RichText::new(nr.as_ref().map(|r| format!("{:.2}", r.demand)).unwrap_or_else(|| "-".into())).monospace().size(11.0_f32).color(row_fg)); });
                                    }
                                }
                            });
                        })
                        .response;

                    let ptr_click = ui.input(|i| if i.pointer.primary_clicked() { i.pointer.interact_pos() } else { None });
                    if ptr_click.map(|p| row_resp.rect.contains(p)).unwrap_or(false) {
                        *selection = Selection::Node(nidx);
                        state.last_synced_selection = Selection::Node(nidx);
                        act.focus_world = Some((model.nodes[nidx].x, model.nodes[nidx].y));
                    }
                    if state.pending_scroll_selection == Some(Selection::Node(nidx)) {
                        row_resp.scroll_to_me(Some(Align::Center));
                        state.pending_scroll_selection = None;
                    }
                }

                if vis_end < total_rows {
                    ui.allocate_space(vec2(1.0_f32, (total_rows - vis_end) as f32 * ROW_H));
                }

                if let Some((ni, new_id)) = pending_rename {
                    match model.rename_node(ni, &new_id) {
                        Ok(()) => { act.model_mutated = true; state.cached_order_key = 0; }
                        Err(e) => { act.status_msg = Some(e); }
                    }
                }
            }
            TableKind::Pipes | TableKind::Pumps | TableKind::Valves => {
                let target_kind = match tk {
                    TableKind::Pipes => LinkKind::Pipe,
                    TableKind::Pumps => LinkKind::Pump,
                    _ => LinkKind::Valve,
                };
                let node_map: std::collections::HashMap<&str, usize> = model
                    .nodes
                    .iter()
                    .enumerate()
                    .map(|(i, n)| (n.id.as_str(), i))
                    .collect();
                let order_key = compute_table_order_key(tk, state.sort_col, state.sort_asc, &filter, model.links.len(), current_step, results.is_some());
                if state.cached_order_key != order_key {
                    let mut idx_list: Vec<usize> = model
                        .links
                        .iter()
                        .enumerate()
                        .filter(|(_, l)| {
                            l.kind == target_kind
                                && (filter.is_empty()
                                    || l.id.to_lowercase().contains(&filter)
                                    || l.from.to_lowercase().contains(&filter)
                                    || l.to.to_lowercase().contains(&filter)
                                    || l.valve_type.to_lowercase().contains(&filter))
                        })
                        .map(|(i, _)| i)
                        .collect();
                    idx_list.sort_by(|&a, &b| {
                        let (la, lb) = (&model.links[a], &model.links[b]);
                        let ra = step.and_then(|s| s.links.get(&la.id));
                        let rb = step.and_then(|s| s.links.get(&lb.id));
                        let ord = match (tk, state.sort_col) {
                            (_, 0) => nat_cmp(&la.id, &lb.id),
                            (_, 1) => la.active.cmp(&lb.active),
                            (_, 2) => nat_cmp(&la.from, &lb.from),
                            (_, 3) => nat_cmp(&la.to, &lb.to),
                            (TableKind::Pipes, 4) => la.length.total_cmp(&lb.length),
                            (TableKind::Pipes, 5) => la.diameter.total_cmp(&lb.diameter),
                            (TableKind::Pipes, 6) => la.roughness.total_cmp(&lb.roughness),
                            (TableKind::Pipes, 7) => la.minor_loss.total_cmp(&lb.minor_loss),
                            (TableKind::Pipes, 9) => ra.map(|r| r.flow.abs()).unwrap_or(-1.0).total_cmp(&rb.map(|r| r.flow.abs()).unwrap_or(-1.0)),
                            (TableKind::Pipes, 10) => ra.map(|r| r.velocity.abs()).unwrap_or(-1.0).total_cmp(&rb.map(|r| r.velocity.abs()).unwrap_or(-1.0)),
                            (TableKind::Pipes, 11) => ra.map(|r| r.headloss.abs()).unwrap_or(-1.0).total_cmp(&rb.map(|r| r.headloss.abs()).unwrap_or(-1.0)),
                            _ => nat_cmp(&la.id, &lb.id),
                        };
                        if state.sort_asc { ord } else { ord.reverse() }
                    });
                    state.cached_order = idx_list;
                    state.cached_order_key = order_key;
                }
                let total_rows = state.cached_order.len();
                let mut vis_start = (((viewport.min.y - header_h).max(0.0_f32) / ROW_H).floor() as usize).saturating_sub(2);
                let mut vis_end = ((((viewport.max.y - header_h).max(0.0_f32) / ROW_H).ceil() as usize) + 3).min(total_rows);
                if let Some(Selection::Link(target_li)) = state.pending_scroll_selection {
                    if let Some(pos) = state.cached_order.iter().position(|&idx| idx == target_li) {
                        vis_start = pos.saturating_sub(4);
                        vis_end = (pos + 12).min(total_rows);
                    }
                }
                if vis_start > total_rows { vis_start = total_rows; }
                if vis_end < vis_start { vis_end = vis_start; }
                let visible_indices: Vec<usize> = state.cached_order[vis_start..vis_end].to_vec();
                if vis_start > 0 {
                    ui.allocate_space(vec2(1.0_f32, vis_start as f32 * ROW_H));
                }

                let mut pending_rename: Option<(usize, String)> = None;

                for (offset, &lidx) in visible_indices.iter().enumerate() {
                    let row_i = vis_start + offset;
                    let is_sel = *selection == Selection::Link(lidx);
                    let (row_bg, row_fg) = row_colors(is_sel, row_i);
                    let lid_snap = model.links[lidx].id.clone();
                    let row_key = format!("L_{lidx}");
                    let lr = step.and_then(|s| s.links.get(&lid_snap)).cloned();
                    let focus_pt = node_map.get(model.links[lidx].from.as_str()).and_then(|&ai| {
                        node_map.get(model.links[lidx].to.as_str()).map(|&bi| {
                            ((model.nodes[ai].x + model.nodes[bi].x) * 0.5, (model.nodes[ai].y + model.nodes[bi].y) * 0.5)
                        })
                    });

                    let row_resp = Frame::none()
                        .fill(row_bg)
                        .stroke(Stroke::new(0.5_f32, palette.border))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let w0 = state.col_w(tk, 0, headers[0].1);
                                cell(ui, w0, &mut |ui| {
                                    let is_editing = state.editing_id.as_ref().map(|(k, _)| k == &row_key).unwrap_or(false);
                                    if is_editing {
                                        if let Some((_, buf)) = &mut state.editing_id {
                                            let r = ui.add(egui::TextEdit::singleline(buf).desired_width((w0 - 12.0).max(40.0)));
                                            if r.lost_focus() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                                pending_rename = Some((lidx, buf.clone()));
                                                state.editing_id = None;
                                            }
                                        }
                                    } else {
                                        let r = ui.add(
                                            egui::Button::new(RichText::new(&lid_snap).strong().size(11.0_f32).color(row_fg))
                                                .frame(false),
                                        );
                                        if r.double_clicked() {
                                            state.editing_id = Some((row_key.clone(), lid_snap.clone()));
                                        } else if r.clicked() {
                                            *selection = Selection::Link(lidx);
                                            state.last_synced_selection = Selection::Link(lidx);
                                            act.focus_world = focus_pt;
                                        }
                                    }
                                });

                                let link = &mut model.links[lidx];
                                cell(ui, state.col_w(tk, 1, headers[1].1), &mut |ui| { if ui.checkbox(&mut link.active, "").changed() { act.model_mutated = true; } });
                                cell(ui, state.col_w(tk, 2, headers[2].1), &mut |ui| { ui.label(RichText::new(&link.from).size(11.0_f32).color(row_fg)); });
                                cell(ui, state.col_w(tk, 3, headers[3].1), &mut |ui| { ui.label(RichText::new(&link.to).size(11.0_f32).color(row_fg)); });

                                match tk {
                                    TableKind::Pipes => {
                                        cell(ui, state.col_w(tk, 4, headers[4].1), &mut |ui| { if ui.add(egui::DragValue::new(&mut link.length).speed(1.0).range(0.1..=1e6)).changed() { act.model_mutated = true; } });
                                        cell(ui, state.col_w(tk, 5, headers[5].1), &mut |ui| { if ui.add(egui::DragValue::new(&mut link.diameter).speed(5.0).range(1.0..=5000.0)).changed() { act.model_mutated = true; } });
                                        cell(ui, state.col_w(tk, 6, headers[6].1), &mut |ui| { if ui.add(egui::DragValue::new(&mut link.roughness).speed(1.0).range(0.001..=500.0)).changed() { act.model_mutated = true; } });
                                        cell(ui, state.col_w(tk, 7, headers[7].1), &mut |ui| { if ui.add(egui::DragValue::new(&mut link.minor_loss).speed(0.1).range(0.0..=500.0)).changed() { act.model_mutated = true; } });
                                        let ws = state.col_w(tk, 8, headers[8].1);
                                        cell(ui, ws, &mut |ui| {
                                            egui::ComboBox::from_id_salt(("tbl_p_st", lidx))
                                                .width((ws - 10.0).max(52.0))
                                                .selected_text(&link.status)
                                                .show_ui(ui, |ui| {
                                                    for st in ["Open", "Closed", "CV"] {
                                                        if ui.selectable_label(link.status == st, st).clicked() {
                                                            link.status = st.to_string();
                                                            act.model_mutated = true;
                                                        }
                                                    }
                                                });
                                        });
                                        cell(ui, state.col_w(tk, 9, headers[9].1), &mut |ui| { ui.label(RichText::new(lr.as_ref().map(|r| format!("{:.2}", r.flow.abs())).unwrap_or_else(|| "-".into())).monospace().size(11.0_f32).color(row_fg)); });
                                        cell(ui, state.col_w(tk, 10, headers[10].1), &mut |ui| { ui.label(RichText::new(lr.as_ref().map(|r| format!("{:.2}", r.velocity)).unwrap_or_else(|| "-".into())).monospace().size(11.0_f32).color(row_fg)); });
                                        cell(ui, state.col_w(tk, 11, headers[11].1), &mut |ui| { ui.label(RichText::new(lr.as_ref().map(|r| format!("{:.2}", r.headloss.abs())).unwrap_or_else(|| "-".into())).monospace().size(11.0_f32).color(row_fg)); });
                                    }
                                    TableKind::Pumps => {
                                        let wc = state.col_w(tk, 4, headers[4].1);
                                        cell(ui, wc, &mut |ui| {
                                            let cur = if link.pump_params.trim().is_empty() { "No Curve" } else { link.pump_params.as_str() };
                                            egui::ComboBox::from_id_salt(("tbl_pu_cv", lidx))
                                                .width((wc - 10.0).max(60.0))
                                                .selected_text(cur)
                                                .show_ui(ui, |ui| {
                                                    for cid in &curve_ids {
                                                        let target = format!("HEAD {cid}");
                                                        if ui.selectable_label(link.pump_params.eq_ignore_ascii_case(&target), &target).clicked() {
                                                            link.pump_params = target;
                                                            act.model_mutated = true;
                                                        }
                                                    }
                                                });
                                        });
                                        let ws = state.col_w(tk, 5, headers[5].1);
                                        cell(ui, ws, &mut |ui| {
                                            egui::ComboBox::from_id_salt(("tbl_pu_st", lidx))
                                                .width((ws - 10.0).max(52.0))
                                                .selected_text(&link.status)
                                                .show_ui(ui, |ui| {
                                                    for st in ["Open", "Closed"] {
                                                        if ui.selectable_label(link.status == st, st).clicked() {
                                                            link.status = st.to_string();
                                                            act.model_mutated = true;
                                                        }
                                                    }
                                                });
                                        });
                                        cell(ui, state.col_w(tk, 6, headers[6].1), &mut |ui| { ui.label(RichText::new(lr.as_ref().map(|r| format!("{:.2}", r.flow.abs())).unwrap_or_else(|| "-".into())).monospace().size(11.0_f32).color(row_fg)); });
                                        cell(ui, state.col_w(tk, 7, headers[7].1), &mut |ui| { ui.label(RichText::new(lr.as_ref().map(|r| format!("{:.2}", r.headloss.abs())).unwrap_or_else(|| "-".into())).monospace().size(11.0_f32).color(row_fg)); });
                                    }
                                    _ => {
                                        let wvt = state.col_w(tk, 4, headers[4].1);
                                        cell(ui, wvt, &mut |ui| {
                                            egui::ComboBox::from_id_salt(("tbl_v_tp", lidx))
                                                .width((wvt - 10.0).max(70.0))
                                                .selected_text(valve_type_label(&link.valve_type))
                                                .show_ui(ui, |ui| {
                                                    for vt in ["PRV", "PSV", "PBV", "FCV", "TCV", "GPV"] {
                                                        if ui.selectable_label(link.valve_type.eq_ignore_ascii_case(vt), valve_type_label(vt)).clicked() {
                                                            link.valve_type = vt.to_string();
                                                            act.model_mutated = true;
                                                        }
                                                    }
                                                });
                                        });
                                        cell(ui, state.col_w(tk, 5, headers[5].1), &mut |ui| { if ui.add(egui::DragValue::new(&mut link.diameter).speed(5.0).range(1.0..=5000.0)).changed() { act.model_mutated = true; } });
                                        let wset = state.col_w(tk, 6, headers[6].1);
                                        cell(ui, wset, &mut |ui| {
                                            if link.valve_type.eq_ignore_ascii_case("GPV") {
                                                let cur = if link.valve_curve.is_empty() { "Pilih Curve" } else { link.valve_curve.as_str() };
                                                egui::ComboBox::from_id_salt(("tbl_v_gpv", lidx))
                                                    .width((wset - 10.0).max(60.0))
                                                    .selected_text(cur)
                                                    .show_ui(ui, |ui| {
                                                        for cid in &curve_ids {
                                                            if ui.selectable_label(link.valve_curve == *cid, cid).clicked() {
                                                                link.valve_curve = cid.clone();
                                                                act.model_mutated = true;
                                                            }
                                                        }
                                                    });
                                            } else if ui.add(egui::DragValue::new(&mut link.valve_setting).speed(0.5)).changed() {
                                                act.model_mutated = true;
                                            }
                                        });
                                        cell(ui, state.col_w(tk, 7, headers[7].1), &mut |ui| { if ui.add(egui::DragValue::new(&mut link.minor_loss).speed(0.1).range(0.0..=500.0)).changed() { act.model_mutated = true; } });
                                        let ws = state.col_w(tk, 8, headers[8].1);
                                        cell(ui, ws, &mut |ui| {
                                            egui::ComboBox::from_id_salt(("tbl_v_st", lidx))
                                                .width((ws - 10.0).max(52.0))
                                                .selected_text(&link.status)
                                                .show_ui(ui, |ui| {
                                                    for st in ["Open", "Closed", "Active"] {
                                                        if ui.selectable_label(link.status == st, st).clicked() {
                                                            link.status = st.to_string();
                                                            act.model_mutated = true;
                                                        }
                                                    }
                                                });
                                        });
                                        cell(ui, state.col_w(tk, 9, headers[9].1), &mut |ui| { ui.label(RichText::new(lr.as_ref().map(|r| format!("{:.2}", r.flow.abs())).unwrap_or_else(|| "-".into())).monospace().size(11.0_f32).color(row_fg)); });
                                        cell(ui, state.col_w(tk, 10, headers[10].1), &mut |ui| { ui.label(RichText::new(lr.as_ref().map(|r| format!("{:.2}", r.velocity)).unwrap_or_else(|| "-".into())).monospace().size(11.0_f32).color(row_fg)); });
                                        cell(ui, state.col_w(tk, 11, headers[11].1), &mut |ui| { ui.label(RichText::new(lr.as_ref().map(|r| format!("{:.2}", r.headloss.abs())).unwrap_or_else(|| "-".into())).monospace().size(11.0_f32).color(row_fg)); });
                                    }
                                }
                            });
                        })
                        .response;

                    let ptr_click = ui.input(|i| if i.pointer.primary_clicked() { i.pointer.interact_pos() } else { None });
                    if ptr_click.map(|p| row_resp.rect.contains(p)).unwrap_or(false) {
                        *selection = Selection::Link(lidx);
                        state.last_synced_selection = Selection::Link(lidx);
                        act.focus_world = focus_pt;
                    }
                    if state.pending_scroll_selection == Some(Selection::Link(lidx)) {
                        row_resp.scroll_to_me(Some(Align::Center));
                        state.pending_scroll_selection = None;
                    }
                }

                if vis_end < total_rows {
                    ui.allocate_space(vec2(1.0_f32, (total_rows - vis_end) as f32 * ROW_H));
                }

                if let Some((li, new_id)) = pending_rename {
                    match model.rename_link(li, &new_id) {
                        Ok(()) => { act.model_mutated = true; state.cached_order_key = 0; }
                        Err(e) => { act.status_msg = Some(e); }
                    }
                }
            }
            TableKind::Customers => {
                let mut indices: Vec<usize> = model
                    .customers
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| filter.is_empty() || c.id.to_lowercase().contains(&filter))
                    .map(|(i, _)| i)
                    .collect();
                indices.sort_by(|&a, &b| {
                    let (ca, cb) = (&model.customers[a], &model.customers[b]);
                    let ord = match state.sort_col {
                        0 => nat_cmp(&ca.id, &cb.id),
                        1 => ca.active.cmp(&cb.active),
                        2 => ca.demand_per_day.total_cmp(&cb.demand_per_day),
                        3 => nat_cmp(&ca.pattern, &cb.pattern),
                        4 => ca.elevation.total_cmp(&cb.elevation),
                        _ => nat_cmp(&ca.id, &cb.id),
                    };
                    if state.sort_asc { ord } else { ord.reverse() }
                });

                let total_rows = indices.len();
                let mut vis_start = (((viewport.min.y - header_h).max(0.0_f32) / ROW_H).floor() as usize).saturating_sub(2);
                let mut vis_end = ((((viewport.max.y - header_h).max(0.0_f32) / ROW_H).ceil() as usize) + 3).min(total_rows);
                if let Some(Selection::Customer(target_ci)) = state.pending_scroll_selection {
                    if let Some(pos) = indices.iter().position(|&idx| idx == target_ci) {
                        vis_start = pos.saturating_sub(4);
                        vis_end = (pos + 12).min(total_rows);
                    }
                }
                if vis_start > total_rows { vis_start = total_rows; }
                if vis_end < vis_start { vis_end = vis_start; }
                if vis_start > 0 {
                    ui.allocate_space(vec2(1.0_f32, vis_start as f32 * ROW_H));
                }

                let mut pending_rename: Option<(usize, String)> = None;
                for row_i in vis_start..vis_end {
                    let cidx = indices[row_i];
                    let is_sel = *selection == Selection::Customer(cidx);
                    let (row_bg, row_fg) = row_colors(is_sel, row_i);
                    let cid_snap = model.customers[cidx].id.clone();
                    let row_key = format!("C_{cidx}");
                    let row_resp = Frame::none()
                        .fill(row_bg)
                        .stroke(Stroke::new(0.5_f32, palette.border))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let w0 = state.col_w(tk, 0, headers[0].1);
                                cell(ui, w0, &mut |ui| {
                                    let is_editing = state.editing_id.as_ref().map(|(k, _)| k == &row_key).unwrap_or(false);
                                    if is_editing {
                                        if let Some((_, buf)) = &mut state.editing_id {
                                            let r = ui.add(egui::TextEdit::singleline(buf).desired_width((w0 - 12.0).max(40.0)));
                                            if r.lost_focus() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                                pending_rename = Some((cidx, buf.clone()));
                                                state.editing_id = None;
                                            }
                                        }
                                    } else {
                                        let r = ui.add(
                                            egui::Button::new(RichText::new(&cid_snap).strong().size(11.0_f32).color(row_fg))
                                                .frame(false),
                                        );
                                        if r.double_clicked() {
                                            state.editing_id = Some((row_key.clone(), cid_snap.clone()));
                                        } else if r.clicked() {
                                            *selection = Selection::Customer(cidx);
                                            state.last_synced_selection = Selection::Customer(cidx);
                                            act.focus_world = Some((model.customers[cidx].x, model.customers[cidx].y));
                                        }
                                    }
                                });
                                let cp = &mut model.customers[cidx];
                                cell(ui, state.col_w(tk, 1, headers[1].1), &mut |ui| { if ui.checkbox(&mut cp.active, "").changed() { act.model_mutated = true; } });
                                cell(ui, state.col_w(tk, 2, headers[2].1), &mut |ui| { if ui.add(egui::DragValue::new(&mut cp.demand_per_day).speed(10.0).range(0.0..=1e9)).changed() { act.model_mutated = true; } });
                                let wp = state.col_w(tk, 3, headers[3].1);
                                cell(ui, wp, &mut |ui| {
                                    let pdisp = if cp.pattern.is_empty() { "No Pattern" } else { cp.pattern.as_str() };
                                    egui::ComboBox::from_id_salt(("tbl_c_pat", cidx))
                                        .width((wp - 10.0).max(52.0))
                                        .selected_text(pdisp)
                                        .show_ui(ui, |ui| {
                                            if ui.selectable_label(cp.pattern.is_empty(), "No Pattern").clicked() {
                                                cp.pattern.clear();
                                                act.model_mutated = true;
                                            }
                                            for pid in &pattern_ids {
                                                if ui.selectable_label(cp.pattern == *pid, pid).clicked() {
                                                    cp.pattern = pid.clone();
                                                    act.model_mutated = true;
                                                }
                                            }
                                        });
                                });
                                cell(ui, state.col_w(tk, 4, headers[4].1), &mut |ui| { if ui.add(egui::DragValue::new(&mut cp.elevation).speed(0.2)).changed() { act.model_mutated = true; } });
                                cell(ui, state.col_w(tk, 5, headers[5].1), &mut |ui| { ui.label(RichText::new(cp.connected_node_id.as_deref().unwrap_or("-")).size(11.0_f32).color(row_fg)); });
                                cell(ui, state.col_w(tk, 6, headers[6].1), &mut |ui| { ui.label(RichText::new(cp.connected_link_id.as_deref().unwrap_or("-")).size(11.0_f32).color(row_fg)); });
                                cell(ui, state.col_w(tk, 7, headers[7].1), &mut |ui| { if ui.add(egui::DragValue::new(&mut cp.x).speed(0.5)).changed() { act.model_mutated = true; } });
                                cell(ui, state.col_w(tk, 8, headers[8].1), &mut |ui| { if ui.add(egui::DragValue::new(&mut cp.y).speed(0.5)).changed() { act.model_mutated = true; } });
                            });
                        })
                        .response;

                    let ptr_click = ui.input(|i| if i.pointer.primary_clicked() { i.pointer.interact_pos() } else { None });
                    if ptr_click.map(|p| row_resp.rect.contains(p)).unwrap_or(false) {
                        *selection = Selection::Customer(cidx);
                        state.last_synced_selection = Selection::Customer(cidx);
                        act.focus_world = Some((model.customers[cidx].x, model.customers[cidx].y));
                    }
                    if state.pending_scroll_selection == Some(Selection::Customer(cidx)) {
                        row_resp.scroll_to_me(Some(Align::Center));
                        state.pending_scroll_selection = None;
                    }
                }
                if vis_end < total_rows {
                    ui.allocate_space(vec2(1.0_f32, (total_rows - vis_end) as f32 * ROW_H));
                }
                if let Some((ci, new_id)) = pending_rename {
                    match model.rename_customer(ci, &new_id) {
                        Ok(()) => { act.model_mutated = true; state.cached_order_key = 0; }
                        Err(e) => { act.status_msg = Some(e); }
                    }
                }
            }
        }
    });

    act
}

fn count_for_table(model: &NetworkModel, tk: TableKind) -> usize {
    match tk {
        TableKind::Junctions => model.nodes.iter().filter(|n| n.kind == NodeKind::Junction).count(),
        TableKind::Pipes => model.links.iter().filter(|l| l.kind == LinkKind::Pipe).count(),
        TableKind::Pumps => model.links.iter().filter(|l| l.kind == LinkKind::Pump).count(),
        TableKind::Valves => model.links.iter().filter(|l| l.kind == LinkKind::Valve).count(),
        TableKind::Tanks => model.nodes.iter().filter(|n| n.kind == NodeKind::Tank).count(),
        TableKind::Reservoirs => model.nodes.iter().filter(|n| n.kind == NodeKind::Reservoir).count(),
        TableKind::Customers => model.customers.len(),
    }
}

fn default_paste_col(tk: TableKind) -> &'static str {
    match tk {
        TableKind::Junctions | TableKind::Tanks | TableKind::Reservoirs => "Ground Elevation",
        TableKind::Pipes | TableKind::Valves => "Diameter",
        TableKind::Pumps => "Status",
        TableKind::Customers => "Demand/day",
    }
}

fn paste_columns_for(tk: TableKind) -> &'static [&'static str] {
    match tk {
        TableKind::Junctions => &["Ground Elevation", "Relative Elevation", "Base Demand", "Emitter", "Init Quality"],
        TableKind::Pipes => &["Length", "Diameter", "Roughness", "Minor Loss"],
        TableKind::Pumps => &["Status"],
        TableKind::Valves => &["Diameter", "Setting", "Minor Loss"],
        TableKind::Tanks => &["Ground Elevation", "Relative Elevation", "Init Level", "Min Level", "Max Level", "Diameter"],
        TableKind::Reservoirs => &["Ground Elevation", "Relative Elevation", "Init Quality"],
        TableKind::Customers => &["Demand/day", "Elevation"],
    }
}

fn apply_bulk_paste(model: &mut NetworkModel, tk: TableKind, col: &str, buf: &str) -> usize {
    let vals: Vec<f64> = buf
        .lines()
        .filter_map(|l| l.trim().replace(',', ".").parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .collect();
    if vals.is_empty() { return 0; }
    let mut n = 0usize;
    match tk {
        TableKind::Junctions | TableKind::Tanks | TableKind::Reservoirs => {
            let kind = match tk {
                TableKind::Junctions => NodeKind::Junction,
                TableKind::Tanks => NodeKind::Tank,
                _ => NodeKind::Reservoir,
            };
            for (node, &v) in model.nodes.iter_mut().filter(|x| x.kind == kind).zip(vals.iter()) {
                match col {
                    "Ground Elevation" | "Elevation" => node.elevation = v,
                    "Relative Elevation" => node.relative_elevation = v,
                    "Base Demand" => node.base_demand = v,
                    "Emitter" => node.emitter_coeff = v.max(0.0),
                    "Init Quality" => node.init_quality = v.max(0.0),
                    "Init Level" => node.init_level = v,
                    "Min Level" => node.min_level = v,
                    "Max Level" => node.max_level = v,
                    "Diameter" => node.tank_diameter = v.max(0.0),
                    _ => continue,
                }
                n += 1;
            }
        }
        TableKind::Pipes | TableKind::Valves => {
            let kind = if tk == TableKind::Pipes { LinkKind::Pipe } else { LinkKind::Valve };
            for (link, &v) in model.links.iter_mut().filter(|x| x.kind == kind).zip(vals.iter()) {
                match col {
                    "Length" => link.length = v.max(0.1),
                    "Diameter" => link.diameter = v.max(1.0),
                    "Roughness" => link.roughness = v.max(0.001),
                    "Minor Loss" => link.minor_loss = v.max(0.0),
                    "Setting" => link.valve_setting = v,
                    _ => continue,
                }
                n += 1;
            }
        }
        TableKind::Customers => {
            for (cp, &v) in model.customers.iter_mut().zip(vals.iter()) {
                match col {
                    "Demand/day" => cp.demand_per_day = v.max(0.0),
                    "Elevation" => cp.elevation = v,
                    _ => continue,
                }
                n += 1;
            }
        }
        TableKind::Pumps => {}
    }
    n
}

fn build_table_tsv(
    model: &NetworkModel,
    results: Option<&SimulationResults>,
    current_step: usize,
    tk: TableKind,
    comma_dec: bool,
) -> String {
    use std::fmt::Write as _;
    let push_num = |out: &mut String, v: f64| {
        let start = out.len();
        let _ = write!(out, "{v:.3}");
        if comma_dec {
            // SAFETY: replacing single-byte ASCII '.' with single-byte ASCII ',' preserves UTF-8.
            let bytes = unsafe { out.as_bytes_mut() };
            for b in &mut bytes[start..] {
                if *b == b'.' {
                    *b = b',';
                }
            }
        }
    };
    let push_opt = |out: &mut String, v: Option<f64>| {
        if let Some(val) = v {
            push_num(out, val);
        }
    };
    let step = results.and_then(|r| r.step(current_step));
    let est_rows = match tk {
        TableKind::Pipes | TableKind::Pumps | TableKind::Valves => model.links.len(),
        TableKind::Customers => model.customers.len(),
        _ => model.nodes.len(),
    };
    let mut out = String::with_capacity(est_rows * 96 + 256);
    match tk {
        TableKind::Junctions => {
            out.push_str("ID\tActive\tGroundElevation\tRelativeElevation\tBaseDemand\tPattern\tEmitter\tInitQuality\tX\tY\tPressure\tHead\tActualDemand\tQuality\n");
            for n in model.nodes.iter().filter(|n| n.kind == NodeKind::Junction) {
                let nr = step.and_then(|s| s.nodes.get(&n.id));
                let _ = write!(out, "{}\t{}\t", n.id, n.active);
                push_num(&mut out, n.elevation); out.push('\t');
                push_num(&mut out, n.relative_elevation); out.push('\t');
                push_num(&mut out, n.base_demand); out.push('\t');
                out.push_str(&n.demand_pattern); out.push('\t');
                push_num(&mut out, n.emitter_coeff); out.push('\t');
                push_num(&mut out, n.init_quality); out.push('\t');
                push_num(&mut out, n.x); out.push('\t');
                push_num(&mut out, n.y); out.push('\t');
                push_opt(&mut out, nr.map(|r| r.pressure)); out.push('\t');
                push_opt(&mut out, nr.map(|r| r.head)); out.push('\t');
                push_opt(&mut out, nr.map(|r| r.demand)); out.push('\t');
                push_opt(&mut out, nr.map(|r| r.quality)); out.push('\n');
            }
        }
        TableKind::Pipes => {
            out.push_str("ID\tActive\tFrom\tTo\tLength\tDiameter\tRoughness\tMinorLoss\tStatus\tFlow\tVelocity\tHeadloss\n");
            for l in model.links.iter().filter(|l| l.kind == LinkKind::Pipe) {
                let lr = step.and_then(|s| s.links.get(&l.id));
                let _ = write!(out, "{}\t{}\t{}\t{}\t", l.id, l.active, l.from, l.to);
                push_num(&mut out, l.length); out.push('\t');
                push_num(&mut out, l.diameter); out.push('\t');
                push_num(&mut out, l.roughness); out.push('\t');
                push_num(&mut out, l.minor_loss); out.push('\t');
                out.push_str(&l.status); out.push('\t');
                push_opt(&mut out, lr.map(|r| r.flow.abs())); out.push('\t');
                push_opt(&mut out, lr.map(|r| r.velocity)); out.push('\t');
                push_opt(&mut out, lr.map(|r| r.headloss.abs())); out.push('\n');
            }
        }
        TableKind::Pumps => {
            out.push_str("ID\tActive\tFrom\tTo\tParams\tStatus\tFlow\tHeadloss\n");
            for l in model.links.iter().filter(|l| l.kind == LinkKind::Pump) {
                let lr = step.and_then(|s| s.links.get(&l.id));
                let _ = write!(out, "{}\t{}\t{}\t{}\t{}\t{}\t", l.id, l.active, l.from, l.to, l.pump_params, l.status);
                push_opt(&mut out, lr.map(|r| r.flow.abs())); out.push('\t');
                push_opt(&mut out, lr.map(|r| r.headloss.abs())); out.push('\n');
            }
        }
        TableKind::Valves => {
            out.push_str("ID\tActive\tFrom\tTo\tType\tDiameter\tSetting\tCurve\tMinorLoss\tStatus\tFlow\tVelocity\tHeadloss\n");
            for l in model.links.iter().filter(|l| l.kind == LinkKind::Valve) {
                let lr = step.and_then(|s| s.links.get(&l.id));
                let _ = write!(out, "{}\t{}\t{}\t{}\t{}\t", l.id, l.active, l.from, l.to, l.valve_type);
                push_num(&mut out, l.diameter); out.push('\t');
                push_num(&mut out, l.valve_setting); out.push('\t');
                out.push_str(&l.valve_curve); out.push('\t');
                push_num(&mut out, l.minor_loss); out.push('\t');
                out.push_str(&l.status); out.push('\t');
                push_opt(&mut out, lr.map(|r| r.flow.abs())); out.push('\t');
                push_opt(&mut out, lr.map(|r| r.velocity)); out.push('\t');
                push_opt(&mut out, lr.map(|r| r.headloss.abs())); out.push('\n');
            }
        }
        TableKind::Tanks => {
            out.push_str("ID\tActive\tGroundElevation\tRelativeElevation\tInitLvl\tMinLvl\tMaxLvl\tDiameter\tMinVol\tVolCurve\tInitQuality\n");
            for n in model.nodes.iter().filter(|n| n.kind == NodeKind::Tank) {
                let _ = write!(out, "{}\t{}\t", n.id, n.active);
                push_num(&mut out, n.elevation); out.push('\t');
                push_num(&mut out, n.relative_elevation); out.push('\t');
                push_num(&mut out, n.init_level); out.push('\t');
                push_num(&mut out, n.min_level); out.push('\t');
                push_num(&mut out, n.max_level); out.push('\t');
                push_num(&mut out, n.tank_diameter); out.push('\t');
                push_num(&mut out, n.min_volume); out.push('\t');
                out.push_str(&n.vol_curve); out.push('\t');
                push_num(&mut out, n.init_quality); out.push('\n');
            }
        }
        TableKind::Reservoirs => {
            out.push_str("ID\tActive\tGroundElevation\tRelativeElevation\tHeadPattern\tInitQuality\tX\tY\n");
            for n in model.nodes.iter().filter(|n| n.kind == NodeKind::Reservoir) {
                let _ = write!(out, "{}\t{}\t", n.id, n.active);
                push_num(&mut out, n.elevation); out.push('\t');
                push_num(&mut out, n.relative_elevation); out.push('\t');
                out.push_str(&n.head_pattern); out.push('\t');
                push_num(&mut out, n.init_quality); out.push('\t');
                push_num(&mut out, n.x); out.push('\t');
                push_num(&mut out, n.y); out.push('\n');
            }
        }
        TableKind::Customers => {
            out.push_str("ID\tActive\tDemandPerDay\tPattern\tElevation\tNode\tLink\tX\tY\n");
            for c in &model.customers {
                let _ = write!(out, "{}\t{}\t", c.id, c.active);
                push_num(&mut out, c.demand_per_day); out.push('\t');
                out.push_str(&c.pattern); out.push('\t');
                push_num(&mut out, c.elevation); out.push('\t');
                out.push_str(c.connected_node_id.as_deref().unwrap_or("")); out.push('\t');
                out.push_str(c.connected_link_id.as_deref().unwrap_or("")); out.push('\t');
                push_num(&mut out, c.x); out.push('\t');
                push_num(&mut out, c.y); out.push('\n');
            }
        }
    }
    out
}


fn compute_table_order_key(
    tk: TableKind,
    sort_col: usize,
    sort_asc: bool,
    filter: &str,
    len: usize,
    step: usize,
    has_res: bool,
) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    tk.hash(&mut h);
    sort_col.hash(&mut h);
    sort_asc.hash(&mut h);
    filter.hash(&mut h);
    len.hash(&mut h);
    step.hash(&mut h);
    has_res.hash(&mut h);
    h.finish().max(1)
}
