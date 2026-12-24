use egui::{vec2, Color32, Frame, Margin, RichText, Rounding, ScrollArea, Stroke, Ui};

use crate::model::analysis::{ReviewCategory, ReviewFix, ReviewIssue};
use crate::model::network::{AlarmMetric, AlarmRule, FlowUnits, QualityType, SimulationResults};
use crate::ui::theme::Palette;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewFilter {
    All,
    AlarmsOnly,
    AlarmRule(usize),
    TopologyOnly,
}

impl Default for ReviewFilter {
    fn default() -> Self {
        Self::All
    }
}

#[derive(Default)]
pub struct ReviewPanelAction {
    pub rerun_audit: bool,
    pub focus_issue: Option<usize>,
    pub jump_to_step: Option<(usize, usize)>, // (issue_idx, step_idx)
    pub apply_fix: Option<usize>,
    pub close_panel: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn draw_network_review_panel(
    ui: &mut Ui,
    palette: &Palette,
    issues: &[ReviewIssue],
    selected_idx: &mut Option<usize>,
    near_miss_tol: &mut f64,
    alarm_rules: &mut Vec<AlarmRule>,
    new_alarm_metric: &mut AlarmMetric,
    filter: &mut ReviewFilter,
    units: FlowUnits,
    qtype: QualityType,
) -> ReviewPanelAction {
    let mut act = ReviewPanelAction::default();

    ui.horizontal(|ui| {
        ui.label(
            RichText::new(crate::ui::i18n::tr("Audit Jaringan & Alarm", "Network Review & Alarms"))
                .size(14.0_f32)
                .strong()
                .color(palette.text_primary),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.small_button("X").clicked() { act.close_panel = true; }
            if ui.small_button(crate::ui::i18n::tr("Pindai Ulang", "Re-Scan")).clicked() { act.rerun_audit = true; }
        });
    });

    ui.label(
        RichText::new(crate::ui::i18n::tr(
            "Up/Down pilih & zoom · Enter Auto-Fix (Orphan minta konfirmasi Y/N)",
            "Up/Down select & zoom · Enter Auto-Fix (Orphans ask Y/N confirmation)",
        ))
        .size(crate::ui::theme::TEXT_CAPTION)
        .color(palette.text_secondary),
    );
    ui.add_space(6.0_f32);

    let active_alarms_cnt = alarm_rules.iter().filter(|r| r.enabled || r.is_negative_pressure).count();
    egui::CollapsingHeader::new(
        RichText::new(format!(
            "{} ({active_alarms_cnt} ON)",
            crate::ui::i18n::tr("Pengaturan Alarm Hidraulis", "Hydraulic Alarm Settings"),
        ))
        .size(crate::ui::theme::TEXT_BODY)
        .strong()
        .color(palette.accent_text),
    )
    .id_salt("review_alarm_settings")
    .default_open(true)
    .show(ui, |ui| {
        let mut del_idx: Option<usize> = None;

        for (i, rule) in alarm_rules.iter_mut().enumerate() {
            rule.enforce_invariants();
            let unit_str = rule.metric.unit(units, qtype);

            Frame::none()
                .fill(if rule.enabled { palette.surface_bg } else { palette.panel_bg })
                .stroke(Stroke::new(
                    1.0_f32,
                    if rule.is_negative_pressure {
                        palette.danger
                    } else if rule.enabled {
                        palette.accent
                    } else {
                        palette.border
                    },
                ))
                .rounding(Rounding::same(7.0_f32))
                .inner_margin(Margin::same(6.0_f32))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        if rule.is_negative_pressure {
                            let mut locked_on = true;
                            ui.add_enabled(false, egui::Checkbox::new(&mut locked_on, ""));
                            ui.label(
                                RichText::new("Negative Pressure (Wajib ON)")
                                    .size(11.0_f32)
                                    .strong()
                                    .color(palette.danger),
                            );
                        } else {
                            if ui.checkbox(&mut rule.enabled, "").changed() {
                                act.rerun_audit = true;
                            }
                            if ui.add(egui::TextEdit::singleline(&mut rule.name).desired_width(126.0_f32)).changed() {
                                act.rerun_audit = true;
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button(RichText::new("X").color(palette.danger)).clicked() {
                                    del_idx = Some(i);
                                }
                            });
                        }
                    });

                    if rule.is_negative_pressure {
                        ui.label(
                            RichText::new(format!("Min >= 0.00 {unit_str} (tekanan negatif selalu terdeteksi)"))
                                .size(10.0_f32)
                                .color(palette.text_secondary),
                        );
                    } else if rule.enabled {
                        ui.add_space(3.0_f32);
                        ui.horizontal(|ui| {
                            if ui.checkbox(&mut rule.check_min, "Min").changed() { act.rerun_audit = true; }
                            let min_floor = if rule.metric == AlarmMetric::Pressure { 0.0_f64 } else { -100_000.0_f64 };
                            if ui
                                .add_enabled(
                                    rule.check_min,
                                    egui::DragValue::new(&mut rule.min_val)
                                        .speed(0.2)
                                        .range(min_floor..=100_000.0_f64)
                                        .suffix(format!(" {unit_str}")),
                                )
                                .changed()
                            {
                                rule.enforce_invariants();
                                act.rerun_audit = true;
                            }
                        });
                        ui.horizontal(|ui| {
                            if ui.checkbox(&mut rule.check_max, "Max").changed() { act.rerun_audit = true; }
                            if ui
                                .add_enabled(
                                    rule.check_max,
                                    egui::DragValue::new(&mut rule.max_val)
                                        .speed(0.5)
                                        .range(-100_000.0_f64..=100_000.0_f64)
                                        .suffix(format!(" {unit_str}")),
                                )
                                .changed()
                            {
                                act.rerun_audit = true;
                            }
                        });
                    } else {
                        ui.label(
                            RichText::new(format!(
                                "{} · {}",
                                rule.metric.label(),
                                crate::ui::i18n::tr("OFF (centang untuk aktifkan)", "OFF (check to enable)"),
                            ))
                            .size(10.0_f32)
                            .color(palette.text_muted),
                        );
                    }
                });
            ui.add_space(3.0_f32);
        }

        if let Some(di) = del_idx {
            alarm_rules.remove(di);
            act.rerun_audit = true;
        }

        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("new_alarm_metric_cb")
                .width(138.0_f32)
                .selected_text(new_alarm_metric.label())
                .show_ui(ui, |ui| {
                    for &m in AlarmMetric::all() {
                        ui.selectable_value(new_alarm_metric, m, m.label());
                    }
                });
            let plus_btn = egui::Button::new(RichText::new(crate::ui::i18n::tr("+ Tambah", "+ Add")).size(11.0_f32).strong().color(Color32::WHITE))
                .fill(palette.accent)
                .stroke(Stroke::NONE)
                .rounding(Rounding::same(6.0_f32))
                .min_size(vec2(58.0_f32, 22.0_f32));
            if ui.add(plus_btn).on_hover_text(crate::ui::i18n::tr("Tambah rule alarm baru", "Add new alarm rule")).clicked() {
                let next_id = alarm_rules.iter().map(|r| r.id).max().unwrap_or(0) + 1;
                let mut rule = AlarmRule::new_custom(next_id, *new_alarm_metric);
                rule.enabled = true;
                alarm_rules.push(rule);
                act.rerun_audit = true;
            }
        });
    });

    ui.add_space(4.0_f32);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Near-miss tol:").size(11.0_f32).color(palette.text_secondary));
        if ui
            .add(egui::DragValue::new(near_miss_tol).speed(0.1).range(0.05..=50.0).suffix(format!(" {}", units.length_unit())))
            .changed()
        {
            act.rerun_audit = true;
        }
    });

    ui.add_space(4.0_f32);
    let alarm_cnt = issues.iter().filter(|i| i.category == ReviewCategory::Alarm).count();
    let topo_cnt = issues.len().saturating_sub(alarm_cnt);
    ui.horizontal_wrapped(|ui| {
        if ui.selectable_label(*filter == ReviewFilter::All, format!("{} ({})", crate::ui::i18n::tr("Semua", "All"), issues.len())).clicked() {
            *filter = ReviewFilter::All;
        }
        if ui.selectable_label(*filter == ReviewFilter::AlarmsOnly, format!("Alarms ({alarm_cnt})")).clicked() {
            *filter = ReviewFilter::AlarmsOnly;
        }
        if ui.selectable_label(*filter == ReviewFilter::TopologyOnly, format!("Topology ({topo_cnt})")).clicked() {
            *filter = ReviewFilter::TopologyOnly;
        }
        if matches!(*filter, ReviewFilter::AlarmRule(_)) {
            if ui.small_button("Reset Filter").clicked() {
                *filter = ReviewFilter::All;
            }
        }
    });

    ui.separator();

    let matches_filter = |iss: &ReviewIssue| -> bool {
        match *filter {
            ReviewFilter::All => true,
            ReviewFilter::AlarmsOnly => iss.category == ReviewCategory::Alarm,
            ReviewFilter::AlarmRule(rid) => iss.category == ReviewCategory::Alarm && iss.alarm_rule_id == Some(rid),
            ReviewFilter::TopologyOnly => iss.category != ReviewCategory::Alarm,
        }
    };

    let visible_total = issues.iter().filter(|i| matches_filter(i)).count();

    if visible_total == 0 {
        Frame::none()
            .fill(palette.success_soft)
            .stroke(Stroke::new(1.0_f32, palette.success))
            .rounding(Rounding::same(8.0_f32))
            .inner_margin(Margin::same(12.0_f32))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("Bersih — tidak ada temuan!").size(12.5_f32).strong().color(palette.success));
                ui.label(RichText::new("Tidak ditemukan pelanggaran alarm maupun error topologi pada filter ini.").size(11.0_f32).color(palette.text_secondary));
            });
        return act;
    }

    ScrollArea::vertical()
        .id_salt("network_review_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let categories = [
                ReviewCategory::Alarm,
                ReviewCategory::OrphanAsset,
                ReviewCategory::Connectivity,
                ReviewCategory::NearMiss,
                ReviewCategory::Crossing,
                ReviewCategory::Attribute,
            ];

            for cat in categories {
                let matching: Vec<(usize, &ReviewIssue)> = issues
                    .iter()
                    .enumerate()
                    .filter(|(_, iss)| iss.category == cat && matches_filter(iss))
                    .collect();
                if matching.is_empty() { continue; }

                ui.add_space(4.0_f32);
                let cat_col = if cat == ReviewCategory::Alarm { palette.danger } else { palette.text_secondary };
                ui.label(RichText::new(format!("{} ({})", cat.label(), matching.len())).size(11.5_f32).strong().color(cat_col));

                for (idx, issue) in matching {
                    let is_sel = *selected_idx == Some(idx);
                    Frame::none()
                        .fill(if is_sel { palette.danger_soft } else { palette.surface_bg })
                        .stroke(Stroke::new(
                            if is_sel { 1.4_f32 } else { 1.0_f32 },
                            if is_sel { palette.danger } else { palette.border },
                        ))
                        .rounding(Rounding::same(8.0_f32))
                        .inner_margin(Margin::same(8.0_f32))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let title_resp = ui.selectable_label(
                                is_sel,
                                RichText::new(&issue.title)
                                    .size(11.5_f32)
                                    .strong()
                                    .color(if is_sel { Color32::WHITE } else { palette.text_primary }),
                            );
                            if title_resp.clicked() {
                                *selected_idx = Some(idx);
                                act.focus_issue = Some(idx);
                            }
                            ui.label(RichText::new(&issue.detail).size(10.5_f32).color(palette.text_secondary));
                            if !issue.alarm_occurrences.is_empty() {
                                ui.add_space(3.0_f32);
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = vec2(3.0_f32, 3.0_f32);
                                    for &(step_idx, tsec, val) in issue.alarm_occurrences.iter().take(24) {
                                        let t_lbl = SimulationResults::format_time(tsec);
                                        let chip = egui::Button::new(
                                            RichText::new(&t_lbl)
                                                .monospace()
                                                .size(9.5_f32)
                                                .color(palette.danger),
                                        )
                                        .fill(palette.danger_soft)
                                        .stroke(Stroke::new(0.8_f32, palette.danger))
                                        .rounding(Rounding::same(4.0_f32))
                                        .min_size(vec2(34.0_f32, 17.0_f32));
                                        if ui
                                            .add(chip)
                                            .on_hover_text(format!(
                                                "Klik untuk loncat ke jam {t_lbl} (nilai: {:.2} {})",
                                                val, issue.alarm_unit
                                            ))
                                            .clicked()
                                        {
                                            *selected_idx = Some(idx);
                                            act.jump_to_step = Some((idx, step_idx));
                                        }
                                    }
                                    if issue.alarm_occurrences.len() > 24 {
                                        ui.label(
                                            RichText::new(format!("+{}", issue.alarm_occurrences.len() - 24))
                                                .size(9.5_f32)
                                                .color(palette.text_muted),
                                        );
                                    }
                                });
                            }
                            if !matches!(issue.fix, ReviewFix::None) {
                                if let Some(fl) = &issue.fix_label {
                                    ui.add_space(3.0_f32);
                                    if ui.small_button(RichText::new(format!("Fix (Enter): {fl}")).color(palette.accent_text)).clicked() {
                                        act.apply_fix = Some(idx);
                                    }
                                }
                            }
                        });
                    ui.add_space(4.0_f32);
                }
            }
        });

    act
}
