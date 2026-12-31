pub mod app_bridge;
pub mod audio;
pub mod autoruns;
pub mod cleaner;
#[cfg(feature = "tauri-app")]
pub mod commands;
pub mod diagnostics;
pub mod dns_context;
pub mod driver_backup;
pub mod error;
pub mod gaming;
pub mod governor;
pub mod hardware_health;
pub mod logger;
pub mod mas;
pub mod memory;
pub mod metrics;
pub mod network_shield;
pub mod odt;
pub mod optimization;
pub mod packages;
pub mod profiles;
pub mod runner;
pub mod scheduler;
pub mod script_runner;
pub mod startup;
pub mod state_engine;
pub mod storage;
pub mod system_restore;
pub mod uninstaller;
pub mod winapi;

pub use app_bridge::{AppHandle, Emitter};

#[cfg(feature = "tauri-app")]
use std::sync::{Arc, Mutex};

#[cfg(feature = "tauri-app")]
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    if let Err(err) = logger::init_logger() {
        eprintln!("Failed to initialize logger: {}", err);
    }

    // Startup Crash Recovery: Check for orphaned daemon session and restore state
    if let Err(err) = gaming::daemon::check_and_recover_daemon_session() {
        log::error!("Failed to check daemon session recovery: {}", err);
    }

    let metrics_collector = Arc::new(Mutex::new(metrics::MetricsCollector::new()));

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(metrics_collector)
        .invoke_handler(tauri::generate_handler![
            commands::get_app_version,
            commands::is_elevated,
            commands::log_frontend_event,
            commands::get_system_info,
            commands::get_system_metrics,
            commands::get_system_temperatures,
            commands::get_temperatures,
            commands::get_startup_items,
            commands::toggle_startup_item,
            commands::remove_startup_item,
            commands::get_scheduled_tasks,
            commands::toggle_scheduled_task,
            commands::run_scheduled_task,
            commands::scan_autorun_entries,
            commands::verify_file_authenticode,
            commands::toggle_autorun_entry,
            commands::quarantine_autorun_entry,
            commands::get_rule_catalog,
            commands::get_rules_by_category,
            commands::preview_optimizations,
            commands::get_optimizations_status,
            commands::execute_optimizations,
            commands::generate_odt_xml,
            commands::execute_odt_install,
            commands::execute_odt_regional_bypass,
            commands::execute_activation,
            commands::run_diagnostics,
            commands::winget_search,
            commands::winget_install,
            commands::winget_update,
            commands::get_uwp_apps,
            commands::remove_uwp_app,
            commands::get_optimization_profiles,
            commands::apply_optimization_profile,
            commands::set_dns_server,
            commands::get_classic_context_menu_status,
            commands::toggle_classic_context_menu,
            commands::backup_drivers,
            commands::create_restore_point,
            commands::get_restore_points,
            commands::restore_system_point,
            commands::get_installed_apps,
            commands::uninstall_app,
            commands::remove_installed_app_entry,
            commands::scan_system_cleaner,
            commands::clean_system_items,
            commands::scan_shader_caches,
            commands::nuke_shader_caches,
            commands::scan_duplicate_files,
            commands::scan_large_files,
            commands::delete_files,
            commands::get_disk_drives,
            commands::scan_disk_space,
            commands::cancel_disk_scan,
            commands::delete_filesystem_items,
            commands::check_path_protection,
            commands::open_in_file_explorer,
            commands::export_diagnostic_dump,
            commands::create_github_issue,
            commands::get_audio_devices,
            commands::set_global_audio_device,
            commands::get_app_audio_sessions,
            commands::set_app_audio_device,
            commands::set_app_volume,
            commands::create_state_snapshot,
            commands::create_preflight_snapshot,
            commands::rollback_state_snapshot,
            commands::list_state_snapshots,
            commands::delete_state_snapshot,
            commands::apply_process_governor_rule,
            commands::trim_process_working_set,
            commands::get_governor_status,
            commands::list_active_rules,
            commands::delete_governor_rule,
            script_runner::execute_custom_script,
            script_runner::run_script_elevated,
            script_runner::cancel_running_script,
            script_runner::sync::sync_scripts_library,
            script_runner::sync::get_cached_scripts_library,
            script_runner::sync::read_library_script,
            gaming::get_latency_metrics,
            gaming::set_timer_resolution,
            gaming::toggle_game_boost,
            gaming::get_game_boost_status,
            gaming::get_running_processes_for_selector,
            gaming::optimize_game_process,
            gaming::restore_game_process,
            gaming::get_daemon_status,
            gaming::set_daemon_auto_detect,
            memory::get_memory_breakdown,
            memory::purge_standby_memory,
            memory::purge_working_sets,
            memory::configure_ram_auto_trimmer,
            memory::get_ram_auto_trimmer_config,
            network_shield::get_active_network_connections,
            network_shield::get_firewall_rules,
            network_shield::block_process_firewall,
            network_shield::unblock_process_firewall,
            hardware_health::get_storage_devices_health,
            hardware_health::get_battery_health_analytics,
            hardware_health::get_power_schemes,
            hardware_health::set_active_power_scheme,
            hardware_health::enable_ultimate_performance_scheme,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

