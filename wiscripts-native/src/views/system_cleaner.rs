//! System Cleaner & GPU Shader Cache Nuker view — Windows 11 Pure Mica.
//!
//! Backed 100% by `wiscripts_windows_lib::cleaner` and `cleaner::shader_nuker`.
//! Uses authentic WinUI 3 `settings_card` rows with `fluent_checkbox` toggles,
//! `unified_kpi_strip`, and compact `fluent_info_bar`.

use std::collections::BTreeSet;
use std::time::Duration;

use egui::{Align, CornerRadius, Id, Layout, RichText, Sense, Ui, Vec2};
use wiscripts_windows_lib::cleaner::shader_nuker::{
    nuke_shader_caches, scan_shader_caches, ShaderNukeResult, ShaderScanSummary,
};
use wiscripts_windows_lib::cleaner::{
    clean_items, scan_system, CleanerCleanResult, CleanerScanResult,
};

use crate::backend::PolledSlot;
use crate::fonts;
use crate::icons::{self, Icon};
use crate::theme::with_alpha;
use crate::view_ctx::ViewContext;
use crate::widgets::{
    empty_state, fluent_checkbox, fluent_info_bar, glass_badge, glass_button,
    glass_button_enabled, glass_modal_frame, glass_switch, loading_shimmer, settings_card,
    unified_kpi_strip, BadgeTone, ButtonVariant, KpiCell,
};

#[derive(Clone, Debug)]
struct CleanConfirm {
    system_ids: Vec<String>,
    shader_ids: Vec<String>,
    estimated_bytes: u64,
    estimated_files: u64,
}

#[derive(Clone, Debug)]
struct LastCleanSummary {
    bytes_freed: u64,
    files_removed: u64,
    skipped_locked: u64,
    error_count: usize,
}

pub struct SystemCleanerView {
    scan_slot: PolledSlot<CleanerScanResult>,
    clean_slot: PolledSlot<CleanerCleanResult>,
    shader_scan_slot: PolledSlot<ShaderScanSummary>,
    shader_nuke_slot: PolledSlot<ShaderNukeResult>,
    selected_categories: BTreeSet<String>,
    selected_shaders: BTreeSet<String>,
    pending_confirm: Option<CleanConfirm>,
    last_summary: Option<LastCleanSummary>,
    dry_run: bool,
    initialized: bool,
}

impl Default for SystemCleanerView {
    fn default() -> Self {
        Self {
            scan_slot: PolledSlot::new(),
            clean_slot: PolledSlot::new(),
            shader_scan_slot: PolledSlot::new(),
            shader_nuke_slot: PolledSlot::new(),
            selected_categories: BTreeSet::new(),
            selected_shaders: BTreeSet::new(),
            pending_confirm: None,
            last_summary: None,
            dry_run: false,
            initialized: false,
        }
    }
}

impl SystemCleanerView {
    pub fn render(&mut self, ui: &mut Ui, ctx: &mut ViewContext<'_>) {
        let ru = ctx.is_ru();
        let theme = ctx.theme.clone();

        if !self.initialized {
            self.initialized = true;
            self.start_full_scan();
        }

        self.poll_slots(ctx);

        if self.any_in_flight() {
            ui.ctx().request_repaint_after(Duration::from_millis(80));
        }

        let mut do_scan = false;
        let mut do_relaunch_admin = false;
        let mut do_execute_clean: Option<CleanConfirm> = None;

        let (sel_sys_bytes, sel_sys_files, total_sys_bytes) = self.system_totals();
        let (sel_shd_bytes, sel_shd_files, total_shd_bytes) = self.shader_totals();
        let selected_bytes = sel_sys_bytes.saturating_add(sel_shd_bytes);
        let selected_files = sel_sys_files.saturating_add(sel_shd_files);
        let total_reclaimable = total_sys_bytes.saturating_add(total_shd_bytes);
        let is_scanning = self.scan_slot.in_flight || self.shader_scan_slot.in_flight;
        let is_cleaning = self.clean_slot.in_flight || self.shader_nuke_slot.in_flight;

        if !ctx.is_elevated {
            if fluent_info_bar(
                ui,
                &theme,
                BadgeTone::Warning,
                if ru { "Обычный режим" } else { "Standard Mode" },
                if ru {
                    "Для полной очистки C:\\Windows\\Temp и кэша обновлений требуются права администратора."
                } else {
                    "Administrator rights are required to clean C:\\Windows\\Temp and Windows Update cache."
                },
                Some(if ru { "Повысить права" } else { "Relaunch Admin" }),
            ) {
                do_relaunch_admin = true;
            }
            ui.add_space(10.0);
        }

        // Unified Pure Mica KPI strip
        let hero_val = format_bytes(total_reclaimable, ru);
        let sel_val = format_bytes(selected_bytes, ru);
        let sel_sub = if ru {
            format!(
                "{selected_files} {} выбрано",
                plural_files(selected_files)
            )
        } else {
            format!("{selected_files} files selected")
        };
        let shd_val = format_bytes(total_shd_bytes, ru);
        let last_val = self
            .last_summary
            .as_ref()
            .map(|s| format_bytes(s.bytes_freed, ru))
            .unwrap_or_else(|| "—".to_string());
        let last_sub = self
            .last_summary
            .as_ref()
            .map(|s| {
                if ru {
                    format!("удалено {}, занято {}", s.files_removed, s.skipped_locked)
                } else {
                    format!("removed {}, locked {}", s.files_removed, s.skipped_locked)
                }
            })
            .unwrap_or_else(|| {
                if ru {
                    "очистка не запускалась"
                } else {
                    "no cleanup run yet"
                }
                .to_string()
            });
        let sel_frac = if total_reclaimable > 0 {
            Some(selected_bytes as f32 / total_reclaimable as f32)
        } else {
            None
        };

        let cells = [
            KpiCell {
                label: if ru { "Можно освободить" } else { "Reclaimable" },
                top_right: if is_scanning {
                    if ru { "Сканирование" } else { "Scanning" }
                } else {
                    ""
                },
                value: &hero_val,
                unit: "",
                sub: if ru { "система и шейдеры" } else { "system and shaders" },
                progress: None,
                accent: true,
            },
            KpiCell {
                label: if ru { "Выбрано" } else { "Selected" },
                top_right: "",
                value: &sel_val,
                unit: "",
                sub: &sel_sub,
                progress: sel_frac,
                accent: true,
            },
            KpiCell {
                label: if ru { "Кэш шейдеров" } else { "Shader Cache" },
                top_right: "GPU",
                value: &shd_val,
                unit: "",
                sub: "DirectX, NVIDIA, AMD, Intel",
                progress: None,
                accent: false,
            },
            KpiCell {
                label: if ru { "Освобождено" } else { "Last Freed" },
                top_right: "",
                value: &last_val,
                unit: "",
                sub: &last_sub,
                progress: None,
                accent: false,
            },
        ];
        unified_kpi_strip(ui, &theme, &cells);

        ui.add_space(10.0);

        // Clean action toolbar
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(if ru { "Категории системы" } else { "System Categories" })
                    .font(fonts::semibold(14.5))
                    .color(theme.text_primary()),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let clean_label = if ru {
                    format!("Очистить выбранное ({})", format_bytes(selected_bytes, ru))
                } else {
                    format!("Clean selected ({})", format_bytes(selected_bytes, ru))
                };
                if glass_button_enabled(
                    ui,
                    &theme,
                    &clean_label,
                    Some(Icon::Eraser),
                    ButtonVariant::Primary,
                    !is_scanning
                        && !is_cleaning
                        && (!self.selected_categories.is_empty()
                            || !self.selected_shaders.is_empty()),
                )
                .clicked()
                {
                    self.pending_confirm = Some(CleanConfirm {
                        system_ids: self.selected_categories.iter().cloned().collect(),
                        shader_ids: self.selected_shaders.iter().cloned().collect(),
                        estimated_bytes: selected_bytes,
                        estimated_files: selected_files,
                    });
                }
                if glass_button_enabled(
                    ui,
                    &theme,
                    if ru { "Пересканировать" } else { "Rescan" },
                    Some(Icon::Refresh),
                    ButtonVariant::Secondary,
                    !is_scanning && !is_cleaning,
                )
                .clicked()
                {
                    do_scan = true;
                }
                if glass_button(
                    ui,
                    &theme,
                    if ru { "Выбрать все" } else { "Select all" },
                    None,
                    ButtonVariant::Secondary,
                )
                .clicked()
                {
                    if let Some(ref res) = self.scan_slot.data {
                        for c in &res.categories {
                            if c.total_size_bytes > 0 {
                                self.selected_categories.insert(c.id.clone());
                            }
                        }
                    }
                    if let Some(ref shd) = self.shader_scan_slot.data {
                        for e in &shd.entries {
                            if e.exists && e.size_bytes > 0 {
                                self.selected_shaders.insert(e.id.clone());
                            }
                        }
                    }
                }
                if glass_button(
                    ui,
                    &theme,
                    if ru { "Снять все" } else { "Clear" },
                    None,
                    ButtonVariant::Secondary,
                )
                .clicked()
                {
                    self.selected_categories.clear();
                    self.selected_shaders.clear();
                }
                ui.add_space(10.0);
                glass_switch(ui, &theme, &mut self.dry_run);
                ui.add_space(8.0);
                ui.label(
                    RichText::new("Dry-Run")
                        .font(fonts::semibold(12.0))
                        .color(theme.text_secondary()),
                );
            });
        });

        if is_scanning || is_cleaning {
            ui.add_space(6.0);
            loading_shimmer(ui, &theme, 6.0, 3);
        }

        ui.add_space(6.0);

        // System categories as WinUI 3 SettingsCards with checkboxes
        if let Some(ref res) = self.scan_slot.data.clone() {
            for cat in &res.categories {
                let mut enabled = self.selected_categories.contains(&cat.id);
                let size_txt = format_bytes(cat.total_size_bytes, ru);
                let desc = if ru {
                    format!(
                        "{} ({} {})",
                        localize_category_desc(&cat.id, &cat.description, ru),
                        cat.file_count,
                        plural_files(cat.file_count)
                    )
                } else {
                    format!("{} ({} files)", cat.description, cat.file_count)
                };
                let (_, changed) = settings_card(
                    ui,
                    &theme,
                    category_icon(&cat.id),
                    localize_category(&cat.id, &cat.name, ru),
                    &desc,
                    |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(&size_txt)
                                    .font(fonts::mono(12.5))
                                    .color(if cat.total_size_bytes > 0 {
                                        theme.text_primary()
                                    } else {
                                        theme.text_muted()
                                    }),
                            );
                            ui.add_space(8.0);
                            fluent_checkbox(ui, &theme, &mut enabled).changed()
                        })
                        .inner
                    },
                );
                if changed {
                    if enabled {
                        self.selected_categories.insert(cat.id.clone());
                    } else {
                        self.selected_categories.remove(&cat.id);
                    }
                }
                ui.add_space(4.0);
            }
        } else if !self.scan_slot.in_flight {
            empty_state(
                ui,
                &theme,
                Icon::Eraser,
                if ru { "Нет данных сканирования" } else { "No scan results" },
                self.scan_slot.error.as_deref().unwrap_or(""),
            );
        }

        ui.add_space(12.0);

        // GPU Shader Cache section
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(if ru { "Кэш шейдеров GPU" } else { "GPU Shader Caches" })
                    .font(fonts::semibold(14.5))
                    .color(theme.text_primary()),
            );
            glass_badge(ui, &theme, "DirectX / NVIDIA / AMD / Intel", BadgeTone::Neutral);
        });
        ui.add_space(6.0);

        if let Some(ref shd) = self.shader_scan_slot.data.clone() {
            for entry in &shd.entries {
                let mut enabled = self.selected_shaders.contains(&entry.id);
                let tone = match entry.vendor.as_str() {
                    "NVIDIA" => BadgeTone::Success,
                    "AMD" => BadgeTone::Danger,
                    "Intel" => BadgeTone::Info,
                    _ => BadgeTone::Warning,
                };
                let desc = if entry.exists {
                    if ru {
                        format!(
                            "{} ({} {})",
                            entry.path,
                            entry.file_count,
                            plural_files(entry.file_count)
                        )
                    } else {
                        format!("{} ({} files)", entry.path, entry.file_count)
                    }
                } else if ru {
                    "Каталог отсутствует".to_string()
                } else {
                    "Directory not found".to_string()
                };
                let size_txt = format_bytes(entry.size_bytes, ru);
                let (_, changed) = settings_card(
                    ui,
                    &theme,
                    Icon::Flame,
                    &entry.name,
                    &desc,
                    |ui| {
                        ui.horizontal(|ui| {
                            glass_badge(ui, &theme, &entry.vendor, tone);
                            ui.add_space(6.0);
                            if entry.exists {
                                ui.label(
                                    RichText::new(&size_txt)
                                        .font(fonts::mono(12.0))
                                        .color(theme.text_primary()),
                                );
                                ui.add_space(8.0);
                                fluent_checkbox(ui, &theme, &mut enabled).changed()
                            } else {
                                glass_badge(
                                    ui,
                                    &theme,
                                    if ru { "Пусто" } else { "N/A" },
                                    BadgeTone::Neutral,
                                );
                                false
                            }
                        })
                        .inner
                    },
                );
                if changed {
                    if enabled {
                        self.selected_shaders.insert(entry.id.clone());
                    } else {
                        self.selected_shaders.remove(&entry.id);
                    }
                }
                ui.add_space(4.0);
            }
        }

        // Confirmation modal
        if let Some(confirm) = self.pending_confirm.clone() {
            let mut close = false;
            let mut confirmed = false;
            if let Some(outcome) = glass_modal_frame(
                ui.ctx(),
                &theme,
                Id::new("cleaner_confirm_modal"),
                460.0,
                true,
                |ui| {
                    ui.horizontal(|ui| {
                        let accent = theme.warning();
                        let (ic, _) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
                        ui.painter()
                            .rect_filled(ic, CornerRadius::same(6), with_alpha(accent, 30));
                        icons::draw(ui.painter(), ic.shrink(7.0), Icon::Eraser, accent);
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(if ru {
                                    "Подтвердить очистку"
                                } else {
                                    "Confirm Cleanup"
                                })
                                .font(fonts::bold(16.0))
                                .color(theme.text_primary()),
                            );
                            ui.label(
                                RichText::new(if ru {
                                    format!(
                                        "{}   {} {}",
                                        format_bytes(confirm.estimated_bytes, ru),
                                        confirm.estimated_files,
                                        plural_files(confirm.estimated_files)
                                    )
                                } else {
                                    format!(
                                        "{}   {} files",
                                        format_bytes(confirm.estimated_bytes, ru),
                                        confirm.estimated_files
                                    )
                                })
                                .font(fonts::mono(12.0))
                                .color(theme.text_secondary()),
                            );
                        });
                    });
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(if ru {
                            format!(
                                "Категорий: {}   Кэшей шейдеров: {}\nЗанятые файлы пропускаются безопасно. Игровые шейдеры пересоберутся автоматически при запуске.",
                                confirm.system_ids.len(),
                                confirm.shader_ids.len()
                            )
                        } else {
                            format!(
                                "Categories: {}   Shader caches: {}\nLocked files are safely skipped. GPU shaders rebuild automatically on next launch.",
                                confirm.system_ids.len(),
                                confirm.shader_ids.len()
                            )
                        })
                        .font(fonts::regular(12.5))
                        .color(theme.text_secondary()),
                    );
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        fluent_checkbox(ui, &theme, &mut self.dry_run);
                        ui.label(
                            RichText::new(if ru {
                                "Режим Dry-Run (только предпросмотр без удаления)"
                            } else {
                                "Dry-Run mode (preview only, delete nothing)"
                            })
                            .font(fonts::regular(12.0))
                            .color(theme.text_secondary()),
                        );
                    });
                    ui.add_space(12.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if glass_button(
                            ui,
                            &theme,
                            if self.dry_run {
                                if ru { "Проверить" } else { "Preview" }
                            } else if ru {
                                "Очистить"
                            } else {
                                "Clean Now"
                            },
                            Some(Icon::Eraser),
                            ButtonVariant::Primary,
                        )
                        .clicked()
                        {
                            confirmed = true;
                        }
                        if glass_button(
                            ui,
                            &theme,
                            if ru { "Отмена" } else { "Cancel" },
                            None,
                            ButtonVariant::Secondary,
                        )
                        .clicked()
                        {
                            close = true;
                        }
                    });
                },
            ) {
                if outcome.dismissed {
                    close = true;
                }
            }
            if confirmed {
                do_execute_clean = Some(confirm);
                self.pending_confirm = None;
            } else if close {
                self.pending_confirm = None;
            }
        }

        if do_scan {
            self.start_full_scan();
        }
        if do_relaunch_admin {
            ctx.request_relaunch_admin();
        }
        if let Some(job) = do_execute_clean {
            if self.dry_run {
                ctx.toast(
                    if ru {
                        "Очистка (Dry-Run)"
                    } else {
                        "Cleanup (Dry-Run)"
                    },
                    if ru {
                        format!(
                            "Предпросмотр: {} категорий, {} кэшей шейдеров, ~{} ({} {}). Ничего не удалено.",
                            job.system_ids.len(),
                            job.shader_ids.len(),
                            format_bytes(job.estimated_bytes, ru),
                            job.estimated_files,
                            plural_files(job.estimated_files)
                        )
                    } else {
                        format!(
                            "Preview: {} categories, {} shader caches, ~{} ({} files). Nothing deleted.",
                            job.system_ids.len(),
                            job.shader_ids.len(),
                            format_bytes(job.estimated_bytes, ru),
                            job.estimated_files
                        )
                    },
                    BadgeTone::Info,
                );
            } else {
                self.last_summary = Some(LastCleanSummary {
                    bytes_freed: 0,
                    files_removed: 0,
                    skipped_locked: 0,
                    error_count: 0,
                });
                if !job.system_ids.is_empty() {
                    let ids = job.system_ids;
                    self.clean_slot
                        .start(move || clean_items(ids).map_err(|e| e.to_string()));
                }
                if !job.shader_ids.is_empty() {
                    let ids = job.shader_ids;
                    self.shader_nuke_slot
                        .start(move || nuke_shader_caches(Some(ids)).map_err(|e| e.to_string()));
                }
            }
        }
    }

    fn start_full_scan(&mut self) {
        self.scan_slot
            .start(|| scan_system().map_err(|e| e.to_string()));
        self.shader_scan_slot
            .start(|| scan_shader_caches().map_err(|e| e.to_string()));
    }

    fn poll_slots(&mut self, ctx: &mut ViewContext<'_>) {
        let ru = ctx.is_ru();
        if self.scan_slot.poll() {
            if let Some(ref res) = self.scan_slot.data {
                self.selected_categories.clear();
                for c in &res.categories {
                    if c.total_size_bytes > 0 {
                        self.selected_categories.insert(c.id.clone());
                    }
                }
            } else if let Some(ref err) = self.scan_slot.error {
                ctx.toast(
                    if ru { "Ошибка сканирования" } else { "Scan Failed" },
                    err.clone(),
                    BadgeTone::Danger,
                );
            }
        }
        if self.shader_scan_slot.poll() {
            if let Some(ref shd) = self.shader_scan_slot.data {
                self.selected_shaders.clear();
                for e in &shd.entries {
                    if e.exists && e.size_bytes > 0 {
                        self.selected_shaders.insert(e.id.clone());
                    }
                }
            }
        }
        let mut finished_clean = false;
        if self.clean_slot.poll() {
            finished_clean = true;
            if let Some(res) = self.clean_slot.data.take() {
                let s = self.last_summary.get_or_insert(LastCleanSummary {
                    bytes_freed: 0,
                    files_removed: 0,
                    skipped_locked: 0,
                    error_count: 0,
                });
                s.bytes_freed = s.bytes_freed.saturating_add(res.bytes_freed);
                s.files_removed = s.files_removed.saturating_add(res.files_removed);
                s.skipped_locked = s.skipped_locked.saturating_add(res.skipped_files_count);
                s.error_count += res.errors.len();
            } else if let Some(err) = self.clean_slot.error.take() {
                ctx.toast(
                    if ru { "Ошибка очистки" } else { "Cleanup Error" },
                    err,
                    BadgeTone::Danger,
                );
            }
        }
        if self.shader_nuke_slot.poll() {
            finished_clean = true;
            if let Some(res) = self.shader_nuke_slot.data.take() {
                let s = self.last_summary.get_or_insert(LastCleanSummary {
                    bytes_freed: 0,
                    files_removed: 0,
                    skipped_locked: 0,
                    error_count: 0,
                });
                s.bytes_freed = s.bytes_freed.saturating_add(res.bytes_freed);
                s.files_removed = s.files_removed.saturating_add(res.files_removed);
                s.skipped_locked = s.skipped_locked.saturating_add(res.skipped_locked_count);
                s.error_count += res.errors.len();
            } else if let Some(err) = self.shader_nuke_slot.error.take() {
                ctx.toast(
                    if ru { "Ошибка очистки шейдеров" } else { "Shader Cleanup Error" },
                    err,
                    BadgeTone::Danger,
                );
            }
        }
        if finished_clean && !self.clean_slot.in_flight && !self.shader_nuke_slot.in_flight {
            if let Some(ref s) = self.last_summary {
                ctx.toast(
                    if ru { "Очистка завершена" } else { "Cleanup Complete" },
                    if ru {
                        format!(
                            "Освобождено {}   удалено {}   пропущено {}",
                            format_bytes(s.bytes_freed, ru),
                            s.files_removed,
                            s.skipped_locked
                        )
                    } else {
                        format!(
                            "Freed {}   removed {}   skipped {}",
                            format_bytes(s.bytes_freed, ru),
                            s.files_removed,
                            s.skipped_locked
                        )
                    },
                    if s.error_count == 0 {
                        BadgeTone::Success
                    } else {
                        BadgeTone::Warning
                    },
                );
            }
            self.start_full_scan();
        }
    }

    fn system_totals(&self) -> (u64, u64, u64) {
        let Some(ref res) = self.scan_slot.data else {
            return (0, 0, 0);
        };
        let mut sel_b = 0u64;
        let mut sel_f = 0u64;
        for c in &res.categories {
            if self.selected_categories.contains(&c.id) {
                sel_b = sel_b.saturating_add(c.total_size_bytes);
                sel_f = sel_f.saturating_add(c.file_count);
            }
        }
        (sel_b, sel_f, res.total_bytes)
    }

    fn shader_totals(&self) -> (u64, u64, u64) {
        let Some(ref res) = self.shader_scan_slot.data else {
            return (0, 0, 0);
        };
        let mut sel_b = 0u64;
        let mut sel_f = 0u64;
        for e in &res.entries {
            if self.selected_shaders.contains(&e.id) {
                sel_b = sel_b.saturating_add(e.size_bytes);
                sel_f = sel_f.saturating_add(e.file_count);
            }
        }
        (sel_b, sel_f, res.total_bytes)
    }

    fn any_in_flight(&self) -> bool {
        self.scan_slot.in_flight
            || self.clean_slot.in_flight
            || self.shader_scan_slot.in_flight
            || self.shader_nuke_slot.in_flight
    }
}

fn category_icon(id: &str) -> Icon {
    match id {
        "user_temp" | "system_temp" => Icon::Eraser,
        "software_distribution" => Icon::Download,
        "system_logs" => Icon::Activity,
        "browser_cache" => Icon::Globe,
        _ => Icon::Folder,
    }
}

fn localize_category<'a>(id: &str, fallback: &'a str, ru: bool) -> &'a str {
    if !ru {
        return fallback;
    }
    match id {
        "user_temp" => "Временные файлы пользователя",
        "system_temp" => "Системный каталог Temp",
        "software_distribution" => "Кэш обновлений Windows",
        "system_logs" => "Системные логи и дампы",
        "browser_cache" => "Кэш браузеров",
        _ => fallback,
    }
}

fn localize_category_desc<'a>(id: &str, fallback: &'a str, ru: bool) -> &'a str {
    if !ru {
        return fallback;
    }
    match id {
        "user_temp" => "Временные файлы приложений и сеансов пользователя (%TEMP%)",
        "system_temp" => "Системные временные файлы и рабочие буферы (C:\\Windows\\Temp)",
        "software_distribution" => "Загруженные файлы и кэш Центра обновления Windows",
        "system_logs" => "Журналы Windows, отчёты об ошибках WER и дампы сбоев",
        "browser_cache" => "Временный веб-кэш браузеров Chrome, Edge и Firefox",
        _ => fallback,
    }
}

fn plural_files(n: u64) -> &'static str {
    let m100 = n % 100;
    let m10 = n % 10;
    if (11..=14).contains(&m100) {
        "файлов"
    } else if m10 == 1 {
        "файл"
    } else if (2..=4).contains(&m10) {
        "файла"
    } else {
        "файлов"
    }
}

fn format_bytes(bytes: u64, ru: bool) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if ru {
        if b >= GB {
            format!("{:.2} ГБ", b / GB)
        } else if b >= MB {
            format!("{:.1} МБ", b / MB)
        } else if b >= KB {
            format!("{:.0} КБ", b / KB)
        } else {
            format!("{bytes} Б")
        }
    } else if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}
