# WiScripts Native Backend API Map (`wiscripts_windows_lib` with `default-features = false`)

Dependency setup in `wiscripts-native/Cargo.toml`:
```toml
wiscripts_windows_lib = { path = "../src-tauri", default-features = false }
```
Zero `tauri`, `tauri-build`, `tauri-plugin-*`, or `webview2` linkage when `default-features = false`.
Existing Tauri desktop builds keep `default = ["tauri-app"]` unchanged.

## Event Bridge (`wiscripts_windows_lib::app_bridge`)
- When `feature = "tauri-app"` is OFF:
  - `pub struct AppHandle` (cloneable callback sink)
    - `AppHandle::with_sink(|event: &str, payload: serde_json::Value| { ... })`
    - `AppHandle::noop()`
  - `pub trait Emitter { fn emit<S: serde::Serialize>(&self, event: &str, payload: S) -> Result<(), String>; }`
  - Re-exported at crate root: `wiscripts_windows_lib::{AppHandle, Emitter}`.
- Functions accepting `app: Option<&AppHandle>` allow passing `None` or `Some(&handle)` for live streaming events:
  - `"task-progress"` -> `optimization::TaskProgressPayload` (`{ currentStep, totalSteps, message, isError }`)
  - `"script-output-line"` -> `script_runner::ScriptOutputLinePayload` (`{ line, stream }`)
  - `"disk-scan-progress"` -> `storage::analyzer::DiskScanProgressPayload`

## Command Runner (`wiscripts_windows_lib::runner`)
- `pub trait CommandRunner: Send + Sync`
- `pub struct RealRunner` (`RealRunner::new()`)
- `pub struct DryRunRunner` (`DryRunRunner::new()`, `get_history()`, `clear_history()`)
- Structs: `CommandOutput { exit_code, stdout, stderr }`, `ExecutedAction`, `ExecutionSummary`

## Core Modules (Non-Tauri / Blocking Entrypoints)

### `winapi`
- `winapi::check_is_elevated() -> bool`
- `winapi::registry::{get_dword, get_string, set_dword, set_string, set_binary, delete_key, delete_value, key_exists, value_exists, has_subkey_with_prefix}`
- `winapi::services::{configure_service, stop_service, start_service, query_service_start_type, is_service_disabled, query_service_status}`

### `metrics`
- `metrics::MetricsCollector::new() -> Self`
- `MetricsCollector::collect(&mut self) -> Result<SystemMetricsPayload, AppError>`
- `metrics::collect_temperatures() -> Result<SystemTemperaturesPayload, AppError>`
- Sensor helpers: `query_lhm_wmi_sensors`, `query_ohm_wmi_sensors`, `query_nvml_sensors`, `query_nvidia_smi_sensors`, `query_sysinfo_sensors`, `acpi::*`, `adl::*`, `sensors::*`

### `hardware_health` (preserves CrystalDiskInfo attribution & zero-mock policy)
- `get_storage_devices_health_blocking() -> Result<Vec<StorageDeviceHealth>, AppError>`
- `get_battery_health_analytics_blocking() -> Result<BatteryHealthAnalytics, AppError>`
- `get_power_schemes_blocking() -> Result<Vec<PowerSchemeInfo>, AppError>`
- `set_active_power_scheme_blocking(scheme_guid: String) -> Result<bool, AppError>`
- `enable_ultimate_performance_scheme_blocking() -> Result<PowerSchemeInfo, AppError>`

### `diagnostics`
- `validate_dump_path(target_path: &Path, allowed_base_dir: &Path) -> Result<PathBuf, AppError>`
- `run_diagnostics(app: Option<&AppHandle>, runner: &dyn CommandRunner, action: &str, dry_run: bool) -> Result<ExecutionSummary, AppError>`

### `state_engine`
- `get_snapshots_dir() -> PathBuf`
- `create_snapshot(label: String, trigger_source: Option<String>) -> Result<SystemSnapshot, String>`
- `list_snapshots() -> Result<Vec<SystemSnapshot>, String>`
- `delete_snapshot(snapshot_id: &str) -> Result<bool, String>`
- `rollback_snapshot(snapshot_id: &str) -> Result<RollbackResult, String>`

### `optimization`
- `get_rule_catalog() -> Vec<OptimizationItem>`
- `get_rules_by_category(category: &str) -> Vec<OptimizationItem>`
- `preview(selected_keys: &[String]) -> Result<Vec<OptimizationItem>, AppError>`
- `check_status(runner: &dyn CommandRunner) -> Result<HashMap<String, bool>, AppError>`
- `execute_native_rule(rule_id: &str) -> Option<Result<String, String>>`
- `execute(app: Option<&AppHandle>, runner: &dyn CommandRunner, selected_keys: &[String], create_restore_point: bool) -> Result<ExecutionSummary, AppError>`

### `profiles`
- `get_optimization_profiles() -> Vec<OptimizationProfile>`
- `apply_optimization_profile(app: Option<&AppHandle>, runner: &dyn CommandRunner, profile_id: &str, dry_run: bool) -> Result<ExecutionSummary, AppError>`
- `apply_optimization_profile_with_options(app: Option<&AppHandle>, runner: &dyn CommandRunner, profile_id: &str, dry_run: bool, create_restore_point: bool) -> Result<ExecutionSummary, AppError>`

### `governor`
- `get_governor_status() -> Result<GovernorStatus, String>`
- `list_active_rules() -> Result<Vec<ResourceGovernorRule>, String>`
- `apply_process_governor_rule(rule: ResourceGovernorRule) -> Result<bool, String>`
- `delete_governor_rule(process_name: String) -> Result<bool, String>`
- `trim_process_working_set(pid: u32) -> Result<u64, String>`
- `set_process_priority(pid: u32, priority_str: &str) -> Result<(), String>`
- `set_process_affinity(pid: u32, mask_str: &str) -> Result<(), String>`

### `gaming`
- `get_latency_metrics_blocking() -> Result<LatencyMetrics, AppError>`
- `set_timer_resolution(resolution_100ns: u32) -> Result<TimerResolutionInfo, AppError>`
- `toggle_game_boost_blocking(target_pid: Option<u32>, enable: bool) -> Result<GameBoostStatus, AppError>`
- `get_game_boost_status() -> Result<GameBoostStatus, AppError>`
- `get_daemon_status() -> Result<daemon::DaemonStatus, AppError>`
- `set_daemon_auto_detect(enabled: bool) -> Result<daemon::DaemonStatus, AppError>`
- `daemon::get_running_processes_for_selector() -> Result<Vec<daemon::ProcessSelectorItem>, AppError>`
- `daemon::optimize_game_process(config: daemon::GameOptimizationConfig) -> Result<daemon::DaemonStatus, AppError>`
- `daemon::restore_game_process() -> Result<daemon::DaemonStatus, AppError>`

### `memory`
- `get_memory_breakdown_blocking() -> Result<MemoryBreakdown, AppError>`
- `purge_standby_memory_blocking(mode: StandbyPurgeMode) -> Result<PurgeResult, AppError>`
- `purge_working_sets_blocking(excluded_pids: Vec<u32>) -> Result<PurgeResult, AppError>`
- `configure_ram_auto_trimmer(config: AutoTrimmerConfig) -> Result<AutoTrimmerConfig, AppError>`
- `get_ram_auto_trimmer_config() -> Result<AutoTrimmerConfig, AppError>`

### `audio`
- `get_audio_devices() -> Result<AudioDevicesPayload, AppError>`
- `set_global_audio_device(device_id: &str, flow: AudioFlow) -> Result<(), AppError>`
- `get_app_audio_sessions() -> Result<Vec<AppAudioSession>, AppError>`
- `set_app_audio_device(pid: u32, device_id: &str, flow: AudioFlow) -> Result<(), AppError>`
- `set_app_volume(pid: u32, volume: f32, muted: bool) -> Result<(), AppError>`

### `storage`
- `drives::get_all_disk_drives() -> Vec<DiskDriveInfo>`
- `analyzer::scan_directory_tree(app: Option<&AppHandle>, target_path: String, scan_id_opt: Option<String>) -> Result<DiskScanResult, AppError>`
- `analyzer::scan_directory_tree_with_options(app: Option<&AppHandle>, target_path: String, scan_id_opt: Option<String>, fast_drilldown: bool) -> Result<DiskScanResult, AppError>`
- `analyzer::cancel_scan(scan_id: Option<&str>) -> bool`
- `deletion::delete_filesystem_items(paths: Vec<String>, permanent: bool) -> Result<DeletionResult, AppError>`
- `guardrails::check_path_protection_status(path) -> PathProtectionStatus`
- `scan_duplicate_files(target_dir: Option<String>) -> Result<Vec<DuplicateGroup>, AppError>`
- `scan_large_files(target_dir: Option<String>, limit: Option<usize>) -> Result<Vec<LargeFileItem>, AppError>`
- `delete_target_files(paths: Vec<String>) -> Result<DeleteResult, AppError>`

### `cleaner`
- `scan_system() -> Result<CleanerScanResult, AppError>`
- `clean_items(category_ids: Vec<String>) -> Result<CleanerCleanResult, AppError>`
- `shader_nuker::scan_shader_caches() -> Result<ShaderScanSummary, AppError>`
- `shader_nuker::nuke_shader_caches(selected_ids: Option<Vec<String>>) -> Result<ShaderNukeResult, AppError>`

### `script_runner` (enforces AGENTS.md §1 single UTF-8 BOM invariant)
- `execute_custom_script_blocking(app: AppHandle, script_content: String, script_type: String, dry_run: Option<bool>, execution_id: Option<String>, timeout_seconds: Option<u64>, elevate: Option<bool>) -> Result<CommandOutput, AppError>`
- `execute_script_elevated_bridge_blocking(app: AppHandle, script_content: String, norm_type: String, execution_id: Option<String>, timeout_duration: Duration) -> Result<CommandOutput, AppError>`
- `cancel_running_script(execution_id: String)` (async, no tokio required) or `ScriptExecutionRegistry::global().cancel(&id)` (sync)
- `sync::get_cached_scripts_library_blocking() -> Result<Option<ScriptsLibraryManifest>, AppError>`
- `sync::read_local_library_script_blocking(script_id: &str) -> Result<String, AppError>`
- (Note: online GitHub sync `sync_scripts_library` / `get_cached_scripts_library` / `read_library_script` remain gated on `tauri-app` because they use `tauri::async_runtime`.)

### `packages`
- `winget_search(runner: &dyn CommandRunner, query: &str) -> Result<Vec<WingetPackage>, AppError>`
- `winget_install(app: Option<&AppHandle>, runner: &dyn CommandRunner, package_id: &str, dry_run: bool) -> Result<ExecutionSummary, AppError>`
- `winget_update(app: Option<&AppHandle>, runner: &dyn CommandRunner, package_id: &str, dry_run: bool) -> Result<ExecutionSummary, AppError>`
- `get_uwp_apps(runner: &dyn CommandRunner) -> Result<Vec<UwpAppInfo>, AppError>`
- `remove_uwp_app(app: Option<&AppHandle>, runner: &dyn CommandRunner, package_full_name: &str, dry_run: bool) -> Result<ExecutionSummary, AppError>`

### `uninstaller`
- `get_installed_apps() -> Result<Vec<InstalledApp>, AppError>`
- `uninstall_app(app: &InstalledApp, dry_run: bool) -> Result<ExecutionSummary, AppError>`
- `remove_installed_app_entry(registry_path: &str) -> Result<(), AppError>`

### `startup` / `scheduler` / `autoruns`
- `startup::{get_startup_items, toggle_startup_item, remove_startup_item}`
- `scheduler::{get_scheduled_tasks, toggle_scheduled_task, run_scheduled_task}`
- `autoruns::{scan_autorun_entries, verify_file_authenticode, toggle_autorun_entry, quarantine_autorun_entry}`

### `driver_backup` / `network_shield` / `dns_context` / `system_restore` / `odt` / `mas`
- `driver_backup::backup_drivers(app: Option<&AppHandle>, runner: &dyn CommandRunner, output_dir: &str, dry_run: bool) -> Result<ExecutionSummary, AppError>`
- `network_shield::{get_active_network_connections_blocking, get_firewall_rules_blocking, block_process_firewall_blocking, unblock_process_firewall_blocking}`
- `dns_context::{set_dns_server, get_classic_context_menu_status, toggle_classic_context_menu}`
- `system_restore::{create_restore_point, create_restore_point_with_seq, get_restore_points, restore_system_point}`
- `odt::{validate_odt_config, generate_odt_xml, generate_xml, execute_odt_install, execute_install, execute_odt_regional_bypass}`
- `mas::{validate_mas_endpoint, get_activation_script_command, execute_activation, execute}`
