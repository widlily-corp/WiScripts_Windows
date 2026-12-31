//! Storage Utilities view — Windows 11 Pure Mica Storage Sense, Disk Space Analyzer,
//! Large Files, and Duplicates backed 100% by `wiscripts_windows_lib::storage`.

use std::collections::{BTreeSet, HashMap};
use std::time::{Duration, Instant};

use egui::{vec2, Align, CornerRadius, Id, Layout, RichText, Sense, Stroke, TextEdit, Ui, Vec2};
use wiscripts_windows_lib::storage::analyzer::{
    cancel_scan, scan_directory_tree, DiskScanProgressPayload, DiskScanResult, RankedFsItem,
};
use wiscripts_windows_lib::storage::deletion::{delete_filesystem_items, DeletionResult};
use wiscripts_windows_lib::storage::drives::{get_all_disk_drives, DiskDriveInfo};
use wiscripts_windows_lib::storage::guardrails::{check_path_protection_status, PathProtectionStatus};
use wiscripts_windows_lib::storage::{
    delete_target_files, scan_duplicate_files, scan_large_files, DeleteResult, DuplicateGroup,
    LargeFileItem,
};

use crate::backend::{open_path_in_explorer, PolledSlot};
use crate::fonts;
use crate::icons::{self, Icon};
use crate::theme::{with_alpha, GlassElevation, GlassTheme};
use crate::view_ctx::ViewContext;
use crate::widgets::{
    empty_state, fluent_checkbox, fluent_info_bar, glass_badge, glass_button,
    glass_button_enabled, glass_card, glass_icon_button, glass_list_row, glass_modal_frame,
    glass_pill_toggle, glass_search_input, glass_table_header, loading_shimmer, progress_bar,
    segmented_control, segmented_storage_bar, unified_kpi_strip, BadgeTone, ButtonVariant,
    CardOptions, KpiCell, StorageSegment,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum StorageTab {
    #[default]
    Analyzer,
    LargeFiles,
    Duplicates,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum AnalyzerListMode {
    #[default]
    Folders,
    Files,
}

#[derive(Clone, Debug)]
struct DeleteTarget {
    paths: Vec<String>,
    total_bytes: u64,
    permanent: bool,
    use_profile_delete: bool,
}

pub struct StorageUtilitiesView {
    active_tab: StorageTab,
    analyzer_mode: AnalyzerListMode,
    drives_slot: PolledSlot<Vec<DiskDriveInfo>>,
    analyzer_slot: PolledSlot<DiskScanResult>,
    large_files_slot: PolledSlot<Vec<LargeFileItem>>,
    duplicates_slot: PolledSlot<Vec<DuplicateGroup>>,
    delete_slot: PolledSlot<DeletionResult>,
    delete_files_slot: PolledSlot<DeleteResult>,
    selected_drive: String,
    scan_path_input: String,
    current_scan_id: Option<String>,
    live_progress: Option<DiskScanProgressPayload>,
    search_query: String,
    large_limit: usize,
    selected_paths: BTreeSet<String>,
    protection_cache: HashMap<String, PathProtectionStatus>,
    pending_delete: Option<DeleteTarget>,
    permanent_delete_choice: bool,
    dry_run: bool,
    initialized: bool,
    scan_counter: u64,
}

impl Default for StorageUtilitiesView {
    fn default() -> Self {
        Self {
            active_tab: StorageTab::Analyzer,
            analyzer_mode: AnalyzerListMode::Folders,
            drives_slot: PolledSlot::new(),
            analyzer_slot: PolledSlot::new(),
            large_files_slot: PolledSlot::new(),
            duplicates_slot: PolledSlot::new(),
            delete_slot: PolledSlot::new(),
            delete_files_slot: PolledSlot::new(),
            selected_drive: String::new(),
            scan_path_input: String::new(),
            current_scan_id: None,
            live_progress: None,
            search_query: String::new(),
            large_limit: 50,
            selected_paths: BTreeSet::new(),
            protection_cache: HashMap::new(),
            pending_delete: None,
            permanent_delete_choice: false,
            dry_run: false,
            initialized: false,
            scan_counter: 0,
        }
    }
}

impl StorageUtilitiesView {
    pub fn render(&mut self, ui: &mut Ui, ctx: &mut ViewContext<'_>) {
        let ru = ctx.is_ru();
        let theme = ctx.theme.clone();

        if !self.initialized {
            self.initialized = true;
            self.start_drives_refresh();
        }

        self.poll_slots(ctx);
        self.ingest_progress_events(ctx);

        if self.any_in_flight() {
            ui.ctx().request_repaint_after(Duration::from_millis(80));
        }

        let mut pending_toast: Option<(String, String, BadgeTone)> = None;
        let mut do_refresh_drives = false;
        let mut do_start_analyzer: Option<String> = None;
        let mut do_cancel_analyzer = false;
        let mut do_start_large = false;
        let mut do_start_duplicates = false;
        let mut do_open_path: Option<String> = None;
        let mut do_confirm_delete: Option<DeleteTarget> = None;

        // 1. Storage Sense drives hero cards
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(if ru { "Локальные тома" } else { "Storage Volumes" })
                    .font(fonts::semibold(14.5))
                    .color(theme.text_primary()),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if glass_button_enabled(
                    ui,
                    &theme,
                    if ru { "Обновить" } else { "Refresh" },
                    Some(Icon::Refresh),
                    ButtonVariant::Secondary,
                    !self.drives_slot.in_flight,
                )
                .clicked()
                {
                    do_refresh_drives = true;
                }
            });
        });
        ui.add_space(6.0);

        self.render_drives_strip(ui, &theme, ru, &mut do_open_path);

        ui.add_space(14.0);

        // 2. Mode selector + search + contextual delete button
        ui.horizontal_wrapped(|ui| {
            let tabs = [
                (
                    StorageTab::Analyzer,
                    if ru { "Анализ места" } else { "Space Analyzer" },
                ),
                (
                    StorageTab::LargeFiles,
                    if ru { "Крупные файлы" } else { "Large Files" },
                ),
                (
                    StorageTab::Duplicates,
                    if ru { "Дубликаты" } else { "Duplicates" },
                ),
            ];
            if segmented_control(
                ui,
                &theme,
                Id::new("storage_sub_tabs"),
                &tabs,
                &mut self.active_tab,
            ) {
                self.selected_paths.clear();
            }

            ui.add_space(8.0);
            glass_search_input(
                ui,
                &theme,
                &mut self.search_query,
                if ru {
                    "Фильтр по имени или пути..."
                } else {
                    "Filter by name or path..."
                },
                None,
                220.0,
            );

            if !self.selected_paths.is_empty() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let count = self.selected_paths.len();
                    let label = if ru {
                        format!("Удалить ({count})")
                    } else {
                        format!("Delete ({count})")
                    };
                    if glass_button_enabled(
                        ui,
                        &theme,
                        &label,
                        Some(Icon::Trash),
                        ButtonVariant::Danger,
                        !self.delete_slot.in_flight && !self.delete_files_slot.in_flight,
                    )
                    .clicked()
                    {
                        let paths: Vec<String> = self.selected_paths.iter().cloned().collect();
                        let total_bytes = self.estimate_selected_bytes(&paths);
                        self.pending_delete = Some(DeleteTarget {
                            paths,
                            total_bytes,
                            permanent: self.permanent_delete_choice,
                            use_profile_delete: matches!(
                                self.active_tab,
                                StorageTab::LargeFiles | StorageTab::Duplicates
                            ),
                        });
                    }
                    if glass_button(
                        ui,
                        &theme,
                        if ru { "Снять выбор" } else { "Clear" },
                        Some(Icon::X),
                        ButtonVariant::Ghost,
                    )
                    .clicked()
                    {
                        self.selected_paths.clear();
                    }
                });
            }
        });

        ui.add_space(10.0);

        // 3. Active tab body
        match self.active_tab {
            StorageTab::Analyzer => self.render_analyzer_tab(
                ui,
                &theme,
                ru,
                &mut do_start_analyzer,
                &mut do_cancel_analyzer,
                &mut do_open_path,
            ),
            StorageTab::LargeFiles => self.render_large_files_tab(
                ui,
                &theme,
                ru,
                &mut do_start_large,
                &mut do_open_path,
            ),
            StorageTab::Duplicates => self.render_duplicates_tab(
                ui,
                &theme,
                ru,
                &mut do_start_duplicates,
                &mut do_open_path,
            ),
        }

        // 4. Confirmation modal
        if let Some(target) = self.pending_delete.clone() {
            let mut close_modal = false;
            let mut confirmed = false;
            let mut protected_hits = 0usize;
            for p in &target.paths {
                if self.check_protection(p).is_protected {
                    protected_hits += 1;
                }
            }
            let all_protected = protected_hits == target.paths.len();

            if let Some(outcome) = glass_modal_frame(
                ui.ctx(),
                &theme,
                Id::new("storage_delete_modal"),
                480.0,
                true,
                |ui| {
                    ui.horizontal(|ui| {
                        let danger = theme.danger();
                        let (ic, _) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
                        ui.painter()
                            .rect_filled(ic, CornerRadius::same(6), with_alpha(danger, 30));
                        icons::draw(ui.painter(), ic.shrink(7.0), Icon::AlertTriangle, danger);
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(if ru {
                                    "Подтверждение удаления"
                                } else {
                                    "Confirm Deletion"
                                })
                                .font(fonts::bold(16.0))
                                .color(theme.text_primary()),
                            );
                            ui.label(
                                RichText::new(if ru {
                                    format!(
                                        "{} объект(ов)   {}",
                                        target.paths.len(),
                                        format_bytes(target.total_bytes, ru)
                                    )
                                } else {
                                    format!(
                                        "{} item(s)   {}",
                                        target.paths.len(),
                                        format_bytes(target.total_bytes, ru)
                                    )
                                })
                                .font(fonts::mono(12.0))
                                .color(theme.text_secondary()),
                            );
                        });
                    });

                    ui.add_space(10.0);
                    if protected_hits > 0 {
                        fluent_info_bar(
                            ui,
                            &theme,
                            BadgeTone::Warning,
                            if ru { "Защита Windows" } else { "Windows Guardrail" },
                            &if ru {
                                format!("{protected_hits} путь(ей) защищены и будут пропущены.")
                            } else {
                                format!("{protected_hits} path(s) are protected and will be blocked.")
                            },
                            None,
                        );
                        ui.add_space(8.0);
                    }

                    egui::ScrollArea::vertical()
                        .max_height(160.0)
                        .id_salt("storage_del_preview")
                        .show(ui, |ui| {
                            for p in target.paths.iter().take(24) {
                                let status = self.check_protection(p);
                                ui.horizontal(|ui| {
                                    protection_badge(ui, &theme, &status, ru);
                                    ui.label(
                                        RichText::new(shorten_path(p, 52))
                                            .font(fonts::mono(11.0))
                                            .color(theme.text_secondary()),
                                    )
                                    .on_hover_text(p);
                                });
                            }
                            if target.paths.len() > 24 {
                                ui.label(
                                    RichText::new(if ru {
                                        format!("И ещё {}", target.paths.len() - 24)
                                    } else {
                                        format!("And {} more", target.paths.len() - 24)
                                    })
                                    .font(fonts::regular(11.5))
                                    .color(theme.text_muted()),
                                );
                            }
                        });

                    if !target.use_profile_delete {
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            fluent_checkbox(ui, &theme, &mut self.permanent_delete_choice);
                            ui.label(
                                RichText::new(if ru {
                                    "Удалить безвозвратно (мимо Корзины)"
                                } else {
                                    "Delete permanently (bypass Recycle Bin)"
                                })
                                .font(fonts::regular(12.5))
                                .color(theme.text_secondary()),
                            );
                        });
                    } else {
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(if ru {
                                "Удаление ограничено файлами внутри каталога USERPROFILE."
                            } else {
                                "Deletion is restricted safely to files inside USERPROFILE."
                            })
                            .font(fonts::regular(11.5))
                            .color(theme.text_muted()),
                        );
                    }

                    ui.add_space(8.0);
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
                        if glass_button_enabled(
                            ui,
                            &theme,
                            if self.dry_run {
                                if ru { "Проверить" } else { "Preview" }
                            } else if ru {
                                "Удалить"
                            } else {
                                "Delete"
                            },
                            Some(Icon::Trash),
                            if self.dry_run {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Danger
                            },
                            !all_protected,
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
                            close_modal = true;
                        }
                    });
                },
            ) {
                if outcome.dismissed {
                    close_modal = true;
                }
            }

            if confirmed {
                let mut exec_target = target;
                exec_target.permanent = self.permanent_delete_choice;
                do_confirm_delete = Some(exec_target);
                self.pending_delete = None;
            } else if close_modal {
                self.pending_delete = None;
            }
        }

        // Apply queued side effects
        if do_refresh_drives {
            self.start_drives_refresh();
        }
        if let Some(path) = do_start_analyzer {
            let scan_id = self.next_scan_id();
            self.current_scan_id = Some(scan_id.clone());
            self.live_progress = None;
            let app_handle = ctx.event_handle();
            self.analyzer_slot.start(move || {
                scan_directory_tree(Some(&app_handle), path, Some(scan_id))
                    .map_err(|e| e.to_string())
            });
        }
        if do_cancel_analyzer {
            if let Some(id) = self.current_scan_id.as_deref() {
                cancel_scan(Some(id));
                pending_toast = Some((
                    if ru { "Сканирование" } else { "Disk Scan" }.to_string(),
                    if ru {
                        "Запрос на остановку отправлен"
                    } else {
                        "Cancellation requested"
                    }
                    .to_string(),
                    BadgeTone::Warning,
                ));
            }
        }
        if do_start_large {
            let limit = self.large_limit;
            self.large_files_slot
                .start(move || scan_large_files(None, Some(limit)).map_err(|e| e.to_string()));
        }
        if do_start_duplicates {
            self.duplicates_slot
                .start(move || scan_duplicate_files(None).map_err(|e| e.to_string()));
        }
        if let Some(p) = do_open_path {
            if let Err(err) = open_path_in_explorer(&p) {
                pending_toast = Some((
                    if ru { "Проводник" } else { "Explorer" }.to_string(),
                    err,
                    BadgeTone::Danger,
                ));
            }
        }
        if let Some(target) = do_confirm_delete {
            if self.dry_run {
                ctx.toast(
                    if ru {
                        "Удаление (Dry-Run)"
                    } else {
                        "Deletion (Dry-Run)"
                    },
                    if ru {
                        format!(
                            "Предпросмотр: {} объект(ов), ~{}. Файлы не удалены.",
                            target.paths.len(),
                            format_bytes(target.total_bytes, ru)
                        )
                    } else {
                        format!(
                            "Preview: {} item(s), ~{}. No files were deleted.",
                            target.paths.len(),
                            format_bytes(target.total_bytes, ru)
                        )
                    },
                    BadgeTone::Info,
                );
            } else if target.use_profile_delete {
                self.delete_files_slot.start(move || {
                    delete_target_files(target.paths).map_err(|e| e.to_string())
                });
            } else {
                self.delete_slot.start(move || {
                    delete_filesystem_items(target.paths, target.permanent)
                        .map_err(|e| e.to_string())
                });
            }
        }
        if let Some((title, body, tone)) = pending_toast {
            ctx.toast(title, body, tone);
        }
    }

    fn render_drives_strip(
        &mut self,
        ui: &mut Ui,
        theme: &GlassTheme,
        ru: bool,
        do_open_path: &mut Option<String>,
    ) {
        if self.drives_slot.in_flight && self.drives_slot.data.is_none() {
            loading_shimmer(ui, theme, 98.0, 8);
            return;
        }

        let Some(drives) = self.drives_slot.data.clone() else {
            return;
        };

        if drives.is_empty() {
            empty_state(
                ui,
                theme,
                Icon::HardDrive,
                if ru { "Диски не найдены" } else { "No drives detected" },
                if ru {
                    "Не удалось перечислить логические тома Windows."
                } else {
                    "Could not enumerate Windows logical volumes."
                },
            );
            return;
        }

        let free_color = theme.track_bg();

        for d in &drives {
            let selected = self.selected_drive == d.mount_point;
            let pct = (d.usage_percentage as f32 / 100.0).clamp(0.0, 1.0);
            let used_color = if pct >= 0.90 {
                theme.danger()
            } else if pct >= 0.78 {
                theme.warning()
            } else {
                theme.accent
            };

            let used_label = format_bytes(d.used_bytes, ru);
            let free_label = format_bytes(d.available_bytes, ru);
            let total_label = format_bytes(d.total_bytes, ru);

            let opts = if selected {
                CardOptions::elevated()
                    .with_accent(theme.accent, 0.04)
                    .with_padding(18.0, 15.0)
            } else {
                CardOptions::elevated().with_padding(18.0, 15.0)
            };

            let inner = glass_card(ui, theme, opts, |ui| {
                ui.horizontal(|ui| {
                    let (ic_r, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                    icons::draw(ui.painter(), ic_r, Icon::HardDrive, theme.text_primary());
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(&d.name)
                                    .font(fonts::semibold(14.0))
                                    .color(theme.text_primary()),
                            );
                            if d.is_system_drive {
                                glass_badge(ui, theme, if ru { "Система" } else { "OS" }, BadgeTone::Info);
                            } else if d.is_removable {
                                glass_badge(
                                    ui,
                                    theme,
                                    if ru { "Съёмный" } else { "USB" },
                                    BadgeTone::Warning,
                                );
                            }
                        });
                        ui.label(
                            RichText::new(format!("{}   {}", d.mount_point, d.file_system))
                                .font(fonts::mono(11.0))
                                .color(theme.text_muted()),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if glass_icon_button(
                            ui,
                            theme,
                            Icon::ExternalLink,
                            28.0,
                            if ru { "Открыть в проводнике" } else { "Open in Explorer" },
                            None,
                        )
                        .clicked()
                        {
                            *do_open_path = Some(d.mount_point.clone());
                        }
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(if ru {
                                format!("{used_label} из {total_label}")
                            } else {
                                format!("{used_label} of {total_label}")
                            })
                            .font(fonts::semibold(12.5))
                            .color(theme.text_primary()),
                        );
                    });
                });

                ui.add_space(12.0);
                let segments = [
                    StorageSegment {
                        label: if ru { "Занято" } else { "Used" },
                        value_text: &used_label,
                        amount: d.used_bytes as f32,
                        color: used_color,
                    },
                    StorageSegment {
                        label: if ru { "Свободно" } else { "Free" },
                        value_text: &free_label,
                        amount: d.available_bytes as f32,
                        color: free_color,
                    },
                ];
                segmented_storage_bar(ui, theme, &segments, d.total_bytes.max(1) as f32);
            });

            if inner.response.interact(Sense::click()).clicked() {
                self.selected_drive = d.mount_point.clone();
                self.scan_path_input = d.mount_point.clone();
            }
            ui.add_space(8.0);
        }
    }

    fn render_analyzer_tab(
        &mut self,
        ui: &mut Ui,
        theme: &GlassTheme,
        ru: bool,
        do_start: &mut Option<String>,
        do_cancel: &mut bool,
        do_open_path: &mut Option<String>,
    ) {
        glass_card(ui, theme, CardOptions::base().with_padding(16.0, 12.0), |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(if ru { "Путь:" } else { "Path:" })
                        .font(fonts::semibold(12.5))
                        .color(theme.text_secondary()),
                );
                let input_frame = egui::Frame::new()
                    .fill(theme.well_fill())
                    .corner_radius(CornerRadius::same(4))
                    .stroke(Stroke::new(1.0, theme.outer_border(GlassElevation::Base)))
                    .inner_margin(egui::Margin::symmetric(10, 6));
                input_frame.show(ui, |ui| {
                    ui.add(
                        TextEdit::singleline(&mut self.scan_path_input)
                            .frame(false)
                            .desired_width((ui.available_width() * 0.42).clamp(180.0, 290.0))
                            .font(fonts::mono(12.0))
                            .text_color(theme.text_primary())
                            .hint_text(r"C:\Users\..."),
                    );
                });

                let scan_path_snapshot = self.scan_path_input.clone();
                let status = self.check_protection(&scan_path_snapshot);
                protection_badge(ui, theme, &status, ru);

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.analyzer_slot.in_flight {
                        if glass_button(
                            ui,
                            theme,
                            if ru { "Остановить" } else { "Cancel" },
                            Some(Icon::Stop),
                            ButtonVariant::Danger,
                        )
                        .clicked()
                        {
                            *do_cancel = true;
                        }
                    } else if glass_button_enabled(
                        ui,
                        theme,
                        if ru { "Сканировать" } else { "Scan Tree" },
                        Some(Icon::FolderSearch),
                        ButtonVariant::Primary,
                        !self.scan_path_input.trim().is_empty(),
                    )
                    .clicked()
                    {
                        *do_start = Some(self.scan_path_input.trim().to_string());
                    }
                });
            });

            if self.analyzer_slot.in_flight {
                ui.add_space(10.0);
                loading_shimmer(ui, theme, 6.0, 3);
                ui.add_space(6.0);
                if let Some(ref prog) = self.live_progress {
                    ui.horizontal_wrapped(|ui| {
                        glass_badge(
                            ui,
                            theme,
                            &format!(
                                "{} {}",
                                prog.files_scanned,
                                if ru { "файлов" } else { "files" }
                            ),
                            BadgeTone::Info,
                        );
                        glass_badge(ui, theme, &format_bytes(prog.total_bytes_scanned, ru), BadgeTone::Success);
                        ui.label(
                            RichText::new(shorten_path(&prog.current_path, 70))
                                .font(fonts::mono(11.0))
                                .color(theme.text_muted()),
                        );
                    });
                } else {
                    ui.label(
                        RichText::new(if ru {
                            "Выполняется обход файловой системы (NTFS / Win32)..."
                        } else {
                            "Scanning filesystem tree (NTFS / Win32)..."
                        })
                        .font(fonts::regular(12.0))
                        .color(theme.text_muted()),
                    );
                }
            }
        });

        if let Some(ref err) = self.analyzer_slot.error {
            ui.add_space(8.0);
            fluent_info_bar(
                ui,
                theme,
                BadgeTone::Danger,
                if ru { "Ошибка сканирования" } else { "Scan Error" },
                err,
                None,
            );
        }

        ui.add_space(10.0);

        let Some(result) = self.analyzer_slot.data.clone() else {
            if !self.analyzer_slot.in_flight {
                empty_state(
                    ui,
                    theme,
                    Icon::FolderSearch,
                    if ru {
                        "Выберите диск или папку и запустите анализ"
                    } else {
                        "Select a drive or folder and start scanning"
                    },
                    if ru {
                        "Анализатор строит рейтинг самых объёмных каталогов и файлов."
                    } else {
                        "The analyzer ranks the largest folders and files without blocking the UI."
                    },
                );
            }
            return;
        };

        let total_str = format_bytes(result.total_bytes, ru);
        let root_short = shorten_path(&result.root_path, 26);
        let files_str = format!("{}", result.total_files);
        let dirs_str = format!("{}", result.total_dirs);
        let dur_str = format!("{:.2}", result.scan_duration_ms as f64 / 1000.0);

        let cells = [
            KpiCell {
                label: if ru { "Просканировано" } else { "Total Size" },
                top_right: if result.is_cancelled {
                    if ru { "Прервано" } else { "Partial" }
                } else {
                    ""
                },
                value: &total_str,
                unit: "",
                sub: &root_short,
                progress: None,
                accent: true,
            },
            KpiCell {
                label: if ru { "Файлы" } else { "Files" },
                top_right: "",
                value: &files_str,
                unit: "",
                sub: if ru { "проиндексировано" } else { "indexed" },
                progress: None,
                accent: false,
            },
            KpiCell {
                label: if ru { "Каталоги" } else { "Folders" },
                top_right: "",
                value: &dirs_str,
                unit: "",
                sub: if ru { "в дереве" } else { "in tree" },
                progress: None,
                accent: false,
            },
            KpiCell {
                label: if ru { "Время" } else { "Duration" },
                top_right: "",
                value: &dur_str,
                unit: if ru { "с" } else { "s" },
                sub: if ru { "параллельный обход" } else { "parallel scan" },
                progress: None,
                accent: false,
            },
        ];
        unified_kpi_strip(ui, theme, &cells);

        ui.add_space(10.0);

        ui.horizontal(|ui| {
            if glass_pill_toggle(
                ui,
                theme,
                if ru { "Топ папок" } else { "Top Folders" },
                self.analyzer_mode == AnalyzerListMode::Folders,
                Some(Icon::Folder),
            )
            .clicked()
            {
                self.analyzer_mode = AnalyzerListMode::Folders;
            }
            if glass_pill_toggle(
                ui,
                theme,
                if ru { "Топ файлов" } else { "Top Files" },
                self.analyzer_mode == AnalyzerListMode::Files,
                Some(Icon::Layers),
            )
            .clicked()
            {
                self.analyzer_mode = AnalyzerListMode::Files;
            }
        });

        ui.add_space(8.0);

        let items: &[RankedFsItem] = match self.analyzer_mode {
            AnalyzerListMode::Folders => &result.top_folders,
            AnalyzerListMode::Files => &result.top_files,
        };
        let q = self.search_query.trim().to_lowercase();
        let filtered: Vec<RankedFsItem> = items
            .iter()
            .filter(|it| {
                q.is_empty()
                    || it.name.to_lowercase().contains(&q)
                    || it.path.to_lowercase().contains(&q)
            })
            .cloned()
            .collect();

        glass_card(ui, theme, CardOptions::base().with_padding(10.0, 10.0), |ui| {
            glass_table_header(
                ui,
                theme,
                &[
                    (if ru { "Элемент" } else { "Item" }, 0.48),
                    (if ru { "Защита" } else { "Guardrail" }, 0.16),
                    (if ru { "Размер" } else { "Size" }, 0.22),
                    (if ru { "Действия" } else { "Actions" }, 0.14),
                ],
            );
            ui.add_space(4.0);
            if filtered.is_empty() {
                empty_state(
                    ui,
                    theme,
                    Icon::Search,
                    if ru { "Нет совпадений" } else { "No matching items" },
                    if ru {
                        "Попробуйте изменить поисковый запрос."
                    } else {
                        "Try clearing or broadening the filter."
                    },
                );
                return;
            }
            for (idx, item) in filtered.iter().take(60).enumerate() {
                let status = self.check_protection(&item.path);
                let checked = self.selected_paths.contains(&item.path);
                glass_list_row(ui, theme, idx, 50.0, |ui| {
                    let row_w = ui.available_width().max(260.0);
                    let w0 = row_w * 0.48;
                    let w1 = row_w * 0.16;
                    let w2 = row_w * 0.22;
                    let w3 = (row_w - w0 - w1 - w2).max(68.0);
                    let (row_rect, _) = ui.allocate_exact_size(vec2(row_w, 40.0), Sense::hover());
                    let x0 = row_rect.left();
                    let x1 = x0 + w0;
                    let x2 = x1 + w1;
                    let x3 = x2 + w2;
                    let y0 = row_rect.top();
                    let h = row_rect.height();
                    let col_rect = |l: f32, w: f32| {
                        egui::Rect::from_min_size(egui::pos2(l, y0), vec2((w - 8.0).max(24.0), h))
                    };

                    // Col 0: Checkbox + icon + name/path
                    {
                        let r = col_rect(x0, w0);
                        let mut cui = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(r)
                                .layout(Layout::left_to_right(Align::Center)),
                        );
                        cui.set_clip_rect(r.intersect(ui.clip_rect()));
                        if !status.is_protected {
                            let mut c = checked;
                            if fluent_checkbox(&mut cui, theme, &mut c).changed() {
                                if c {
                                    self.selected_paths.insert(item.path.clone());
                                } else {
                                    self.selected_paths.remove(&item.path);
                                }
                            }
                            cui.add_space(4.0);
                        } else {
                            cui.add_space(24.0);
                        }
                        icons::widget(
                            &mut cui,
                            if item.is_dir { Icon::Folder } else { Icon::Layers },
                            15.0,
                            theme.text_secondary(),
                        );
                        cui.add_space(2.0);
                        cui.vertical(|ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&item.name)
                                        .font(fonts::semibold(12.5))
                                        .color(theme.text_primary()),
                                )
                                .truncate(),
                            )
                            .on_hover_text(&item.path);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&item.path)
                                        .font(fonts::mono(10.5))
                                        .color(theme.text_muted()),
                                )
                                .truncate(),
                            );
                        });
                    }

                    // Col 1: Guardrail badge
                    {
                        let r = col_rect(x1, w1);
                        let mut cui = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(r)
                                .layout(Layout::left_to_right(Align::Center)),
                        );
                        cui.set_clip_rect(r.intersect(ui.clip_rect()));
                        protection_badge(&mut cui, theme, &status, ru);
                    }

                    // Col 2: Size + progress bar
                    {
                        let r = col_rect(x2, w2);
                        let mut cui = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(r)
                                .layout(Layout::top_down(Align::Min)),
                        );
                        cui.set_clip_rect(r.intersect(ui.clip_rect()));
                        cui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format_bytes(item.size_bytes, ru))
                                    .font(fonts::mono(12.0))
                                    .color(theme.text_primary()),
                            );
                            ui.label(
                                RichText::new(format!("{:.1}%", item.percentage_of_total))
                                    .font(fonts::mono(10.5))
                                    .color(theme.text_muted()),
                            );
                        });
                        progress_bar(
                            &mut cui,
                            theme,
                            (item.percentage_of_total as f32 / 100.0).clamp(0.0, 1.0),
                            4.0,
                            Some(if status.is_protected {
                                theme.warning()
                            } else {
                                theme.accent
                            }),
                        );
                    }

                    // Col 3: Actions
                    {
                        let r = egui::Rect::from_min_size(egui::pos2(x3, y0), vec2(w3, h));
                        let mut cui = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(r)
                                .layout(Layout::right_to_left(Align::Center)),
                        );
                        if !status.is_protected
                            && glass_icon_button(
                                &mut cui,
                                theme,
                                Icon::Trash,
                                26.0,
                                if ru { "Удалить" } else { "Delete" },
                                Some(theme.danger()),
                            )
                            .clicked()
                        {
                            self.pending_delete = Some(DeleteTarget {
                                paths: vec![item.path.clone()],
                                total_bytes: item.size_bytes,
                                permanent: self.permanent_delete_choice,
                                use_profile_delete: false,
                            });
                        }
                        if glass_icon_button(
                            &mut cui,
                            theme,
                            Icon::ExternalLink,
                            26.0,
                            if ru { "Открыть в проводнике" } else { "Open in Explorer" },
                            None,
                        )
                        .clicked()
                        {
                            *do_open_path = Some(item.path.clone());
                        }
                        if item.is_dir
                            && glass_icon_button(
                                &mut cui,
                                theme,
                                Icon::FolderSearch,
                                26.0,
                                if ru { "Сканировать глубже" } else { "Drill down" },
                                Some(theme.accent_text()),
                            )
                            .clicked()
                        {
                            self.scan_path_input = item.path.clone();
                            *do_start = Some(item.path.clone());
                        }
                    }
                });
            }
        });
    }

    fn render_large_files_tab(
        &mut self,
        ui: &mut Ui,
        theme: &GlassTheme,
        ru: bool,
        do_start: &mut bool,
        do_open_path: &mut Option<String>,
    ) {
        glass_card(ui, theme, CardOptions::base().with_padding(16.0, 12.0), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(if ru {
                        "Крупнейшие файлы внутри USERPROFILE"
                    } else {
                        "Largest files inside USERPROFILE"
                    })
                    .font(fonts::regular(12.5))
                    .color(theme.text_secondary()),
                );
                for lim in [25usize, 50, 100] {
                    if glass_pill_toggle(
                        ui,
                        theme,
                        &format!("Top {lim}"),
                        self.large_limit == lim,
                        None,
                    )
                    .clicked()
                    {
                        self.large_limit = lim;
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if glass_button_enabled(
                        ui,
                        theme,
                        if ru { "Найти крупные" } else { "Scan Large Files" },
                        Some(Icon::Search),
                        ButtonVariant::Primary,
                        !self.large_files_slot.in_flight,
                    )
                    .clicked()
                    {
                        *do_start = true;
                    }
                });
            });
            if self.large_files_slot.in_flight {
                ui.add_space(8.0);
                loading_shimmer(ui, theme, 6.0, 3);
            }
        });

        if let Some(ref err) = self.large_files_slot.error {
            ui.add_space(8.0);
            fluent_info_bar(
                ui,
                theme,
                BadgeTone::Danger,
                if ru { "Ошибка сканирования" } else { "Scan Error" },
                err,
                None,
            );
        }

        ui.add_space(10.0);

        let Some(files) = self.large_files_slot.data.clone() else {
            if !self.large_files_slot.in_flight {
                empty_state(
                    ui,
                    theme,
                    Icon::HardDrive,
                    if ru { "Крупные файлы ещё не искались" } else { "No large-file scan yet" },
                    if ru {
                        "Нажмите «Найти крупные», чтобы проиндексировать профиль."
                    } else {
                        "Click Scan Large Files to index the biggest files in your profile."
                    },
                );
            }
            return;
        };

        let q = self.search_query.trim().to_lowercase();
        let filtered: Vec<&LargeFileItem> = files
            .iter()
            .filter(|f| {
                q.is_empty()
                    || f.name.to_lowercase().contains(&q)
                    || f.path.to_lowercase().contains(&q)
                    || f.extension.to_lowercase().contains(&q)
            })
            .collect();

        glass_card(ui, theme, CardOptions::base().with_padding(10.0, 10.0), |ui| {
            glass_table_header(
                ui,
                theme,
                &[
                    (if ru { "Файл" } else { "File" }, 0.54),
                    (if ru { "Тип" } else { "Type" }, 0.12),
                    (if ru { "Размер" } else { "Size" }, 0.18),
                    (if ru { "Действия" } else { "Actions" }, 0.16),
                ],
            );
            ui.add_space(4.0);
            if filtered.is_empty() {
                empty_state(
                    ui,
                    theme,
                    Icon::Check,
                    if ru { "Файлы не найдены" } else { "No files found" },
                    "",
                );
                return;
            }
            for (idx, file) in filtered.iter().enumerate() {
                let checked = self.selected_paths.contains(&file.path);
                let status = self.check_protection(&file.path);
                glass_list_row(ui, theme, idx, 48.0, |ui| {
                    let row_w = ui.available_width().max(260.0);
                    let w0 = row_w * 0.54;
                    let w1 = row_w * 0.12;
                    let w2 = row_w * 0.18;
                    let w3 = (row_w - w0 - w1 - w2).max(56.0);
                    let (row_rect, _) = ui.allocate_exact_size(vec2(row_w, 38.0), Sense::hover());
                    let x0 = row_rect.left();
                    let x1 = x0 + w0;
                    let x2 = x1 + w1;
                    let x3 = x2 + w2;
                    let y0 = row_rect.top();
                    let h = row_rect.height();
                    let col_rect = |l: f32, w: f32| {
                        egui::Rect::from_min_size(egui::pos2(l, y0), vec2((w - 8.0).max(24.0), h))
                    };

                    {
                        let r = col_rect(x0, w0);
                        let mut cui = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(r)
                                .layout(Layout::left_to_right(Align::Center)),
                        );
                        cui.set_clip_rect(r.intersect(ui.clip_rect()));
                        if !status.is_protected {
                            let mut c = checked;
                            if fluent_checkbox(&mut cui, theme, &mut c).changed() {
                                if c {
                                    self.selected_paths.insert(file.path.clone());
                                } else {
                                    self.selected_paths.remove(&file.path);
                                }
                            }
                            cui.add_space(4.0);
                        }
                        cui.vertical(|ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&file.name)
                                        .font(fonts::semibold(12.5))
                                        .color(theme.text_primary()),
                                )
                                .truncate(),
                            )
                            .on_hover_text(&file.path);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&file.path)
                                        .font(fonts::mono(10.5))
                                        .color(theme.text_muted()),
                                )
                                .truncate(),
                            );
                        });
                    }
                    {
                        let r = col_rect(x1, w1);
                        let mut cui = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(r)
                                .layout(Layout::left_to_right(Align::Center)),
                        );
                        let ext = if file.extension.is_empty() {
                            "BIN".to_string()
                        } else {
                            file.extension.to_uppercase()
                        };
                        glass_badge(&mut cui, theme, &ext, BadgeTone::Neutral);
                    }
                    {
                        let r = col_rect(x2, w2);
                        let mut cui = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(r)
                                .layout(Layout::left_to_right(Align::Center)),
                        );
                        cui.label(
                            RichText::new(format_bytes(file.size_bytes, ru))
                                .font(fonts::mono(12.0))
                                .color(theme.text_primary()),
                        );
                    }
                    {
                        let r = egui::Rect::from_min_size(egui::pos2(x3, y0), vec2(w3, h));
                        let mut cui = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(r)
                                .layout(Layout::right_to_left(Align::Center)),
                        );
                        if !status.is_protected
                            && glass_icon_button(
                                &mut cui,
                                theme,
                                Icon::Trash,
                                26.0,
                                if ru { "Удалить" } else { "Delete" },
                                Some(theme.danger()),
                            )
                            .clicked()
                        {
                            self.pending_delete = Some(DeleteTarget {
                                paths: vec![file.path.clone()],
                                total_bytes: file.size_bytes,
                                permanent: true,
                                use_profile_delete: true,
                            });
                        }
                        if glass_icon_button(
                            &mut cui,
                            theme,
                            Icon::ExternalLink,
                            26.0,
                            if ru { "Показать в проводнике" } else { "Reveal in Explorer" },
                            None,
                        )
                        .clicked()
                        {
                            *do_open_path = Some(file.path.clone());
                        }
                    }
                });
            }
        });
    }

    fn render_duplicates_tab(
        &mut self,
        ui: &mut Ui,
        theme: &GlassTheme,
        ru: bool,
        do_start: &mut bool,
        do_open_path: &mut Option<String>,
    ) {
        glass_card(ui, theme, CardOptions::base().with_padding(16.0, 12.0), |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(if ru {
                        "Поиск точных дубликатов по BLAKE3-хешу внутри USERPROFILE"
                    } else {
                        "Finds exact byte-identical duplicates via BLAKE3 hashing inside USERPROFILE"
                    })
                    .font(fonts::regular(12.5))
                    .color(theme.text_secondary()),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if glass_button_enabled(
                        ui,
                        theme,
                        if ru { "Искать дубликаты" } else { "Scan Duplicates" },
                        Some(Icon::Layers),
                        ButtonVariant::Primary,
                        !self.duplicates_slot.in_flight,
                    )
                    .clicked()
                    {
                        *do_start = true;
                    }
                });
            });
            if self.duplicates_slot.in_flight {
                ui.add_space(8.0);
                loading_shimmer(ui, theme, 6.0, 3);
            }
        });

        if let Some(ref err) = self.duplicates_slot.error {
            ui.add_space(8.0);
            fluent_info_bar(
                ui,
                theme,
                BadgeTone::Danger,
                if ru { "Ошибка сканирования" } else { "Scan Error" },
                err,
                None,
            );
        }

        ui.add_space(10.0);

        let Some(groups) = self.duplicates_slot.data.clone() else {
            if !self.duplicates_slot.in_flight {
                empty_state(
                    ui,
                    theme,
                    Icon::Layers,
                    if ru { "Дубликаты ещё не проверялись" } else { "No duplicate scan yet" },
                    if ru {
                        "Запустите сканирование, чтобы найти одинаковые копии файлов."
                    } else {
                        "Start a scan to locate identical file copies and reclaim disk space."
                    },
                );
            }
            return;
        };

        let q = self.search_query.trim().to_lowercase();
        let filtered: Vec<&DuplicateGroup> = groups
            .iter()
            .filter(|g| {
                q.is_empty()
                    || g.files
                        .iter()
                        .any(|f| f.path.to_lowercase().contains(&q))
            })
            .collect();

        if filtered.is_empty() {
            empty_state(
                ui,
                theme,
                Icon::Check,
                if ru { "Дубликатов не найдено" } else { "No duplicates found" },
                if ru { "Профиль чист." } else { "Your profile looks clean." },
            );
            return;
        }

        let wasted_total: u64 = filtered
            .iter()
            .map(|g| g.size_bytes.saturating_mul(g.files.len().saturating_sub(1) as u64))
            .sum();
        fluent_info_bar(
            ui,
            theme,
            BadgeTone::Info,
            &format!("{} {}", filtered.len(), if ru { "групп дубликатов" } else { "duplicate groups" }),
            &if ru {
                format!("Можно освободить {}", format_bytes(wasted_total, ru))
            } else {
                format!("Reclaimable space {}", format_bytes(wasted_total, ru))
            },
            None,
        );
        ui.add_space(8.0);

        for (g_idx, group) in filtered.iter().take(40).enumerate() {
            glass_card(ui, theme, CardOptions::base().with_padding(14.0, 10.0), |ui| {
                ui.horizontal(|ui| {
                    glass_badge(
                        ui,
                        theme,
                        &format!("{} × {}", group.files.len(), format_bytes(group.size_bytes, ru)),
                        BadgeTone::Info,
                    );
                    ui.label(
                        RichText::new(format!(
                            "BLAKE3 {}",
                            &group.hash[..group.hash.len().min(16)]
                        ))
                        .font(fonts::mono(11.0))
                        .color(theme.text_muted()),
                    );
                });
                ui.add_space(6.0);
                for (f_idx, f) in group.files.iter().enumerate() {
                    let checked = self.selected_paths.contains(&f.path);
                    glass_list_row(ui, theme, g_idx * 10 + f_idx, 34.0, |ui| {
                        ui.horizontal(|ui| {
                            let mut c = checked;
                            if fluent_checkbox(ui, theme, &mut c).changed() {
                                if c {
                                    self.selected_paths.insert(f.path.clone());
                                } else {
                                    self.selected_paths.remove(&f.path);
                                }
                            }
                            if f_idx == 0 {
                                glass_badge(
                                    ui,
                                    theme,
                                    if ru { "Оригинал" } else { "Keep" },
                                    BadgeTone::Success,
                                );
                            }
                            ui.label(
                                RichText::new(shorten_path(&f.path, 70))
                                    .font(fonts::mono(11.0))
                                    .color(theme.text_secondary()),
                            )
                            .on_hover_text(&f.path);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if glass_icon_button(
                                    ui,
                                    theme,
                                    Icon::ExternalLink,
                                    24.0,
                                    if ru { "Показать" } else { "Reveal" },
                                    None,
                                )
                                .clicked()
                                {
                                    *do_open_path = Some(f.path.clone());
                                }
                            });
                        });
                    });
                }
            });
            ui.add_space(6.0);
        }
    }

    fn start_drives_refresh(&mut self) {
        self.drives_slot.start(|| Ok(get_all_disk_drives()));
    }

    fn poll_slots(&mut self, ctx: &mut ViewContext<'_>) {
        let ru = ctx.is_ru();
        if self.drives_slot.poll() {
            if let Some(ref drives) = self.drives_slot.data {
                if self.selected_drive.is_empty() {
                    if let Some(first) = drives.first() {
                        self.selected_drive = first.mount_point.clone();
                        self.scan_path_input = first.mount_point.clone();
                    }
                }
            }
        }
        if self.analyzer_slot.poll() {
            self.current_scan_id = None;
            self.live_progress = None;
            if let Some(ref err) = self.analyzer_slot.error {
                ctx.toast(
                    if ru { "Анализ диска" } else { "Disk Analyzer" },
                    err.clone(),
                    BadgeTone::Danger,
                );
            } else if let Some(ref res) = self.analyzer_slot.data {
                ctx.toast(
                    if ru { "Анализ завершён" } else { "Scan Complete" },
                    format!(
                        "{} {}   {}",
                        res.total_files,
                        if ru { "файлов" } else { "files" },
                        format_bytes(res.total_bytes, ru)
                    ),
                    if res.is_cancelled {
                        BadgeTone::Warning
                    } else {
                        BadgeTone::Success
                    },
                );
            }
        }
        if self.large_files_slot.poll() {
            if let Some(ref err) = self.large_files_slot.error {
                ctx.toast(
                    if ru { "Крупные файлы" } else { "Large Files" },
                    err.clone(),
                    BadgeTone::Danger,
                );
            }
        }
        if self.duplicates_slot.poll() {
            if let Some(ref err) = self.duplicates_slot.error {
                ctx.toast(
                    if ru { "Дубликаты" } else { "Duplicates" },
                    err.clone(),
                    BadgeTone::Danger,
                );
            }
        }
        if self.delete_slot.poll() {
            if let Some(res) = self.delete_slot.data.take() {
                self.selected_paths.clear();
                self.start_drives_refresh();
                let tone = if res.errors.is_empty() {
                    BadgeTone::Success
                } else {
                    BadgeTone::Warning
                };
                ctx.toast(
                    if ru { "Удаление завершено" } else { "Deletion Complete" },
                    if ru {
                        format!(
                            "Удалено {}   освобождено {}   ошибок {}",
                            res.items_deleted,
                            format_bytes(res.bytes_freed, ru),
                            res.errors.len()
                        )
                    } else {
                        format!(
                            "Deleted {}   freed {}   errors {}",
                            res.items_deleted,
                            format_bytes(res.bytes_freed, ru),
                            res.errors.len()
                        )
                    },
                    tone,
                );
            } else if let Some(err) = self.delete_slot.error.take() {
                ctx.toast(
                    if ru { "Ошибка удаления" } else { "Delete Failed" },
                    err,
                    BadgeTone::Danger,
                );
            }
        }
        if self.delete_files_slot.poll() {
            if let Some(res) = self.delete_files_slot.data.take() {
                self.selected_paths.clear();
                self.start_drives_refresh();
                let tone = if res.errors.is_empty() {
                    BadgeTone::Success
                } else {
                    BadgeTone::Warning
                };
                ctx.toast(
                    if ru { "Удаление завершено" } else { "Deletion Complete" },
                    if ru {
                        format!(
                            "Удалено {}   освобождено {}   ошибок {}",
                            res.files_deleted,
                            format_bytes(res.bytes_freed, ru),
                            res.errors.len()
                        )
                    } else {
                        format!(
                            "Deleted {}   freed {}   errors {}",
                            res.files_deleted,
                            format_bytes(res.bytes_freed, ru),
                            res.errors.len()
                        )
                    },
                    tone,
                );
            } else if let Some(err) = self.delete_files_slot.error.take() {
                ctx.toast(
                    if ru { "Ошибка удаления" } else { "Delete Failed" },
                    err,
                    BadgeTone::Danger,
                );
            }
        }
    }

    fn ingest_progress_events(&mut self, ctx: &ViewContext<'_>) {
        if !self.analyzer_slot.in_flight {
            return;
        }
        for ev in ctx.recent_events.iter().rev() {
            if ev.event == "disk-scan-progress" {
                if let Ok(payload) =
                    serde_json::from_str::<DiskScanProgressPayload>(&ev.payload_json)
                {
                    if self.current_scan_id.as_deref() == Some(payload.scan_id.as_str()) {
                        self.live_progress = Some(payload);
                        break;
                    }
                }
            }
        }
    }

    fn check_protection(&mut self, path: &str) -> PathProtectionStatus {
        let key = path.trim().to_string();
        if let Some(cached) = self.protection_cache.get(&key) {
            return cached.clone();
        }
        let status = check_path_protection_status(&key);
        if self.protection_cache.len() < 512 {
            self.protection_cache.insert(key, status.clone());
        }
        status
    }

    fn estimate_selected_bytes(&self, paths: &[String]) -> u64 {
        let mut total = 0u64;
        if let Some(ref res) = self.analyzer_slot.data {
            for item in res.top_folders.iter().chain(res.top_files.iter()) {
                if paths.contains(&item.path) {
                    total = total.saturating_add(item.size_bytes);
                }
            }
        }
        if let Some(ref files) = self.large_files_slot.data {
            for f in files {
                if paths.contains(&f.path) {
                    total = total.saturating_add(f.size_bytes);
                }
            }
        }
        if let Some(ref groups) = self.duplicates_slot.data {
            for g in groups {
                for f in &g.files {
                    if paths.contains(&f.path) {
                        total = total.saturating_add(f.size_bytes);
                    }
                }
            }
        }
        total
    }

    fn any_in_flight(&self) -> bool {
        self.drives_slot.in_flight
            || self.analyzer_slot.in_flight
            || self.large_files_slot.in_flight
            || self.duplicates_slot.in_flight
            || self.delete_slot.in_flight
            || self.delete_files_slot.in_flight
    }

    fn next_scan_id(&mut self) -> String {
        self.scan_counter = self.scan_counter.wrapping_add(1);
        format!(
            "native-scan-{}-{}",
            self.scan_counter,
            Instant::now().elapsed().as_nanos()
        )
    }
}

fn protection_badge(ui: &mut Ui, theme: &GlassTheme, status: &PathProtectionStatus, ru: bool) {
    if !status.is_protected {
        glass_badge(ui, theme, if ru { "Безопасно" } else { "Safe" }, BadgeTone::Success);
    } else {
        let label = match status.protection_level.as_str() {
            "DriveRoot" => if ru { "Корень" } else { "Drive root" },
            "CriticalSystem" => if ru { "Система" } else { "Critical" },
            _ => if ru { "Защищено" } else { "Protected" },
        };
        let resp = glass_badge(ui, theme, label, BadgeTone::Neutral);
        if let Some(ref reason) = status.reason {
            let _ = resp.on_hover_text(reason);
        }
    }
}

fn format_bytes(bytes: u64, ru: bool) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    const TB: f64 = GB * 1024.0;
    let b = bytes as f64;
    if ru {
        if b >= TB {
            format!("{:.2} ТБ", b / TB)
        } else if b >= GB {
            format!("{:.2} ГБ", b / GB)
        } else if b >= MB {
            format!("{:.1} МБ", b / MB)
        } else if b >= KB {
            format!("{:.0} КБ", b / KB)
        } else {
            format!("{bytes} Б")
        }
    } else if b >= TB {
        format!("{:.2} TB", b / TB)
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

fn shorten_path(path: &str, max_chars: usize) -> String {
    let count = path.chars().count();
    if count <= max_chars || max_chars < 10 {
        return path.to_string();
    }
    let keep = (max_chars - 3) / 2;
    let head: String = path.chars().take(keep).collect();
    let tail: String = path.chars().skip(count - keep).collect();
    format!("{head}...{tail}")
}
