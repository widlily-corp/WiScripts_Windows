//! Registry dispatching all 25 native Liquid Glass views.

use egui::Ui;

use crate::nav::TabId;
use crate::view_ctx::ViewContext;

pub mod activation;
pub mod app_uninstaller;
pub mod audio_manager;
pub mod autoruns;
pub mod dashboard;
pub mod diagnostics;
pub mod dns_context;
pub mod driver_backup;
pub mod gaming_latency;
pub mod governor;
pub mod hardware_health;
pub mod network_shield;
pub mod odt;
pub mod optimization;
pub mod package_manager;
pub mod presets;
pub mod restore_points;
pub mod scheduler;
pub mod script_runner;
pub mod settings;
pub mod smart_ram;
pub mod startup;
pub mod state_engine;
pub mod storage_utilities;
pub mod system_cleaner;

/// Holds persistent per-tab view state for all 25 tabs across frames.
#[derive(Default)]
pub struct Views {
    pub dashboard: dashboard::DashboardView,
    pub hardware_health: hardware_health::HardwareHealthView,
    pub diagnostics: diagnostics::DiagnosticsView,
    pub state_engine: state_engine::StateEngineView,
    pub settings: settings::SettingsView,
    pub optimization: optimization::OptimizationView,
    pub governor: governor::GovernorView,
    pub gaming_latency: gaming_latency::GamingLatencyView,
    pub smart_ram: smart_ram::SmartRamView,
    pub audio_manager: audio_manager::AudioManagerView,
    pub storage_utilities: storage_utilities::StorageUtilitiesView,
    pub system_cleaner: system_cleaner::SystemCleanerView,
    pub network_shield: network_shield::NetworkShieldView,
    pub dns_context: dns_context::DnsContextView,
    pub restore_points: restore_points::RestorePointsView,
    pub script_runner: script_runner::ScriptRunnerView,
    pub package_manager: package_manager::PackageManagerView,
    pub app_uninstaller: app_uninstaller::AppUninstallerView,
    pub startup: startup::StartupView,
    pub scheduler: scheduler::SchedulerView,
    pub autoruns: autoruns::AutorunsView,
    pub driver_backup: driver_backup::DriverBackupView,
    pub presets: presets::PresetsView,
    pub odt: odt::OdtView,
    pub activation: activation::ActivationView,
}

impl Views {
    /// Renders the currently active tab view inside the scrollable main glass stage.
    pub fn render_active(&mut self, tab: TabId, ui: &mut Ui, ctx: &mut ViewContext<'_>) {
        match tab {
            TabId::Dashboard => self.dashboard.render(ui, ctx),
            TabId::HardwareHealth => self.hardware_health.render(ui, ctx),
            TabId::Diagnostics => self.diagnostics.render(ui, ctx),
            TabId::StateEngine => self.state_engine.render(ui, ctx),
            TabId::Settings => self.settings.render(ui, ctx),
            TabId::Optimization => self.optimization.render(ui, ctx),
            TabId::Governor => self.governor.render(ui, ctx),
            TabId::GamingLatency => self.gaming_latency.render(ui, ctx),
            TabId::SmartRam => self.smart_ram.render(ui, ctx),
            TabId::AudioManager => self.audio_manager.render(ui, ctx),
            TabId::StorageUtilities => self.storage_utilities.render(ui, ctx),
            TabId::SystemCleaner => self.system_cleaner.render(ui, ctx),
            TabId::NetworkShield => self.network_shield.render(ui, ctx),
            TabId::DnsContext => self.dns_context.render(ui, ctx),
            TabId::RestorePoints => self.restore_points.render(ui, ctx),
            TabId::ScriptRunner => self.script_runner.render(ui, ctx),
            TabId::PackageManager => self.package_manager.render(ui, ctx),
            TabId::AppUninstaller => self.app_uninstaller.render(ui, ctx),
            TabId::Startup => self.startup.render(ui, ctx),
            TabId::Scheduler => self.scheduler.render(ui, ctx),
            TabId::Autoruns => self.autoruns.render(ui, ctx),
            TabId::DriverBackup => self.driver_backup.render(ui, ctx),
            TabId::Presets => self.presets.render(ui, ctx),
            TabId::Odt => self.odt.render(ui, ctx),
            TabId::Activation => self.activation.render(ui, ctx),
        }
    }
}
