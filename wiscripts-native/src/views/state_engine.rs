//! Windows 11 Pure Mica State Engine view (`StateEngineView`) —
//! registry & service delta snapshots with clean `settings_card` rows and modal confirmation.

use egui::{vec2, Align, Id, Layout, RichText, Ui};
use wiscripts_windows_lib::state_engine::{self, RollbackResult, SystemSnapshot};

use crate::backend::{self, PolledSlot};
use crate::fonts;
use crate::icons::Icon;
use crate::view_ctx::ViewContext;
use crate::widgets::{
    empty_state, glass_badge, glass_button, glass_button_enabled, glass_card, glass_modal_frame,
    loading_shimmer, settings_card, BadgeTone, ButtonVariant, CardOptions,
};

#[derive(Clone, Debug)]
enum PendingModal {
    Rollback { id: String, label: String },
    Delete { id: String, label: String },
}

/// Manages local registry & service state snapshots for instant rollback.
pub struct StateEngineView {
    list_slot: PolledSlot<Vec<SystemSnapshot>>,
    create_slot: PolledSlot<SystemSnapshot>,
    rollback_slot: PolledSlot<RollbackResult>,
    delete_slot: PolledSlot<bool>,
    new_label: String,
    modal: Option<PendingModal>,
    initialized: bool,
}

impl Default for StateEngineView {
    fn default() -> Self {
        Self {
            list_slot: PolledSlot::new(),
            create_slot: PolledSlot::new(),
            rollback_slot: PolledSlot::new(),
            delete_slot: PolledSlot::new(),
            new_label: String::new(),
            modal: None,
            initialized: false,
        }
    }
}

impl StateEngineView {
    fn refresh(&mut self) {
        self.list_slot.start(state_engine::list_snapshots);
    }

    pub fn render(&mut self, ui: &mut Ui, ctx: &mut ViewContext<'_>) {
        let ru = ctx.is_ru();
        let theme = ctx.theme.clone();

        if !self.initialized {
            self.initialized = true;
            self.refresh();
        }

        let mut dirty = false;
        dirty |= self.list_slot.poll();
        if self.create_slot.poll() {
            dirty = true;
            if let Some(snap) = self.create_slot.data.take() {
                ctx.toast(
                    if ru {
                        "Снимок создан"
                    } else {
                        "Snapshot created"
                    },
                    format!("{} ({})", snap.label, snap.id),
                    BadgeTone::Success,
                );
                self.new_label.clear();
                self.refresh();
            } else if let Some(err) = self.create_slot.error.take() {
                ctx.toast(
                    if ru { "Ошибка снимка" } else { "Snapshot error" },
                    err,
                    BadgeTone::Danger,
                );
            }
        }
        if self.rollback_slot.poll() {
            dirty = true;
            if let Some(res) = self.rollback_slot.data.take() {
                ctx.toast(
                    if ru {
                        "Откат выполнен"
                    } else {
                        "Rollback finished"
                    },
                    if ru {
                        format!(
                            "Ключей: {}  Служб: {}  Ошибок: {}",
                            res.restored_keys_count,
                            res.restored_services_count,
                            res.errors.len()
                        )
                    } else {
                        format!(
                            "Keys {}  Services {}  Errors {}",
                            res.restored_keys_count,
                            res.restored_services_count,
                            res.errors.len()
                        )
                    },
                    if res.success {
                        BadgeTone::Success
                    } else {
                        BadgeTone::Warning
                    },
                );
                self.refresh();
            } else if let Some(err) = self.rollback_slot.error.take() {
                ctx.toast(
                    if ru { "Ошибка отката" } else { "Rollback error" },
                    err,
                    BadgeTone::Danger,
                );
            }
        }
        if self.delete_slot.poll() {
            dirty = true;
            if self.delete_slot.data.take().is_some() {
                ctx.toast(
                    if ru {
                        "Снимок удалён"
                    } else {
                        "Snapshot deleted"
                    },
                    if ru {
                        "Файл снимка удалён с диска"
                    } else {
                        "Snapshot removed from disk"
                    },
                    BadgeTone::Info,
                );
                self.refresh();
            } else if let Some(err) = self.delete_slot.error.take() {
                ctx.toast(
                    if ru { "Ошибка удаления" } else { "Delete error" },
                    err,
                    BadgeTone::Danger,
                );
            }
        }
        if dirty {
            ui.ctx().request_repaint();
        }

        // Compact toolbar (parent shell renders title + SelectorBar)
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(if ru {
                    "Локальные снимки ключей реестра и служб Windows"
                } else {
                    "Local snapshots of Windows registry keys and services"
                })
                .font(fonts::regular(12.5))
                .color(theme.text_secondary()),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if glass_button_enabled(
                    ui,
                    &theme,
                    if ru { "Обновить" } else { "Refresh" },
                    Some(Icon::Refresh),
                    ButtonVariant::Secondary,
                    !self.list_slot.in_flight,
                )
                .clicked()
                {
                    self.refresh();
                }
                if glass_button(
                    ui,
                    &theme,
                    if ru { "Папка" } else { "Open folder" },
                    Some(Icon::Folder),
                    ButtonVariant::Ghost,
                )
                .clicked()
                {
                    let dir = state_engine::get_snapshots_dir();
                    let _ = backend::open_path_in_explorer(&dir.to_string_lossy());
                }
            });
        });
        ui.add_space(10.0);

        // Create Snapshot Card
        glass_card(
            ui,
            &theme,
            CardOptions::elevated().with_padding(16.0, 12.0),
            |ui| {
                ui.horizontal(|ui| {
                    let edit_w = (ui.available_width() - 170.0).max(160.0);
                    ui.add_sized(
                        vec2(edit_w, 32.0),
                        egui::TextEdit::singleline(&mut self.new_label).hint_text(if ru {
                            "Название нового снимка (напр. До оптимизации)"
                        } else {
                            "New snapshot label (e.g. Before tweaks)"
                        }),
                    );
                    if glass_button_enabled(
                        ui,
                        &theme,
                        if ru { "Создать снимок" } else { "Create snapshot" },
                        Some(Icon::Plus),
                        ButtonVariant::Primary,
                        !self.create_slot.in_flight,
                    )
                    .clicked()
                    {
                        let lbl = if self.new_label.trim().is_empty() {
                            if ru {
                                "Ручной снимок".to_string()
                            } else {
                                "Manual snapshot".to_string()
                            }
                        } else {
                            self.new_label.trim().to_string()
                        };
                        self.create_slot.start(move || {
                            state_engine::create_snapshot(lbl, Some("user_manual".to_string()))
                        });
                    }
                });
            },
        );

        ui.add_space(12.0);

        // Snapshots List
        if self.list_slot.in_flight && self.list_slot.data.is_none() {
            loading_shimmer(ui, &theme, 58.0, 8);
            ui.add_space(6.0);
            loading_shimmer(ui, &theme, 58.0, 8);
        } else if let Some(err) = self.list_slot.error.as_deref() {
            empty_state(
                ui,
                &theme,
                Icon::AlertTriangle,
                if ru {
                    "Ошибка загрузки снимков"
                } else {
                    "Failed to load snapshots"
                },
                err,
            );
        } else if let Some(snaps) = self.list_slot.data.as_ref() {
            if snaps.is_empty() {
                empty_state(
                    ui,
                    &theme,
                    Icon::History,
                    if ru {
                        "Снимков пока нет"
                    } else {
                        "No snapshots yet"
                    },
                    if ru {
                        "Создайте снимок перед применением оптимизаций для безопасного отката."
                    } else {
                        "Create a snapshot before applying tweaks for safe rollback."
                    },
                );
            } else {
                for s in snaps {
                    let desc = if ru {
                        format!(
                            "{}  {} реестр  {} служб",
                            s.id,
                            s.registry_deltas.len(),
                            s.service_deltas.len()
                        )
                    } else {
                        format!(
                            "{}  {} reg  {} svc",
                            s.id,
                            s.registry_deltas.len(),
                            s.service_deltas.len()
                        )
                    };
                    let display_label = if ru {
                        s.label.replace("Pre-flight safety snapshot:", "Снимок перед запуском:")
                    } else {
                        s.label.clone()
                    };
                    let (badge_lbl, tone) = match s.trigger_source.as_str() {
                        "pre_optimization" => (
                            if ru { "До оптимизации" } else { "Pre-opt" },
                            BadgeTone::Info,
                        ),
                        "scheduled" => (
                            if ru { "По расписанию" } else { "Scheduled" },
                            BadgeTone::Neutral,
                        ),
                        _ => (
                            if ru { "Снимок" } else { "Manual" },
                            BadgeTone::Success,
                        ),
                    };
                    settings_card(ui, &theme, Icon::History, &display_label, &desc, |ui| {
                        // Note: settings_card renders right controls in RTL, so rightmost CTA goes FIRST.
                        if glass_button_enabled(
                            ui,
                            &theme,
                            if ru { "Удалить" } else { "Delete" },
                            Some(Icon::Trash),
                            ButtonVariant::Danger,
                            !self.delete_slot.in_flight,
                        )
                        .clicked()
                        {
                            self.modal = Some(PendingModal::Delete {
                                id: s.id.clone(),
                                label: display_label.clone(),
                            });
                        }
                        ui.add_space(6.0);
                        if glass_button_enabled(
                            ui,
                            &theme,
                            if ru { "Откатить" } else { "Rollback" },
                            Some(Icon::RotateCcw),
                            ButtonVariant::Secondary,
                            !self.rollback_slot.in_flight,
                        )
                        .clicked()
                        {
                            self.modal = Some(PendingModal::Rollback {
                                id: s.id.clone(),
                                label: display_label.clone(),
                            });
                        }
                        ui.add_space(8.0);
                        glass_badge(ui, &theme, badge_lbl, tone);
                    });
                    ui.add_space(5.0);
                }
            }
        }

        // Confirmation Modal
        let modal_open = self.modal.is_some();
        let active_modal = self.modal.clone();
        let mut close_modal = false;
        if let Some(m) = active_modal {
            let outcome = glass_modal_frame(
                ui.ctx(),
                &theme,
                Id::new("state_engine_confirm_modal"),
                430.0,
                modal_open,
                |ui| {
                    let (title, body, confirm_label, variant) = match &m {
                        PendingModal::Rollback { label, id } => (
                            if ru {
                                "Подтвердить откат"
                            } else {
                                "Confirm rollback"
                            },
                            if ru {
                                format!("Восстановить ключи реестра и службы из снимка «{label}» ({id})?")
                            } else {
                                format!("Restore registry keys and services from snapshot \"{label}\" ({id})?")
                            },
                            if ru { "Откатить" } else { "Rollback" },
                            ButtonVariant::Primary,
                        ),
                        PendingModal::Delete { label, id } => (
                            if ru {
                                "Удалить снимок"
                            } else {
                                "Delete snapshot"
                            },
                            if ru {
                                format!("Безвозвратно удалить снимок «{label}» ({id})?")
                            } else {
                                format!("Permanently delete snapshot \"{label}\" ({id})?")
                            },
                            if ru { "Удалить" } else { "Delete" },
                            ButtonVariant::Danger,
                        ),
                    };

                    ui.label(
                        RichText::new(title)
                            .font(fonts::semibold(17.0))
                            .color(theme.text_primary()),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(body)
                            .font(fonts::regular(13.0))
                            .color(theme.text_secondary()),
                    );
                    ui.add_space(16.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if glass_button(ui, &theme, confirm_label, None, variant).clicked() {
                                match m {
                                    PendingModal::Rollback { id, .. } => {
                                        self.rollback_slot
                                            .start(move || state_engine::rollback_snapshot(&id));
                                    }
                                    PendingModal::Delete { id, .. } => {
                                        self.delete_slot
                                            .start(move || state_engine::delete_snapshot(&id));
                                    }
                                }
                                close_modal = true;
                            }
                            if glass_button(
                                ui,
                                &theme,
                                if ru { "Отмена" } else { "Cancel" },
                                None,
                                ButtonVariant::Ghost,
                            )
                            .clicked()
                            {
                                close_modal = true;
                            }
                        });
                    });
                },
            );
            if close_modal || outcome.map(|o| o.dismissed).unwrap_or(false) {
                self.modal = None;
            }
        }
    }
}
