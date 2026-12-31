use crate::error::AppError;
use crate::runner::{CommandOutput, CommandRunner, ExecutedAction, ExecutionSummary};
use serde::{Deserialize, Serialize};

#[cfg(windows)]
mod task_com {
    use windows::core::{BSTR, HRESULT, VARIANT};
    use windows::Win32::Foundation::{RPC_E_CHANGED_MODE, VARIANT_BOOL};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_MULTITHREADED,
    };
    use windows::Win32::System::TaskScheduler::{ITaskService, TaskScheduler};

    struct ComGuard {
        should_uninit: bool,
    }

    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.should_uninit {
                unsafe {
                    CoUninitialize();
                }
            }
        }
    }

    fn init_com_mta() -> Result<ComGuard, String> {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr.is_ok() {
            Ok(ComGuard {
                should_uninit: true,
            })
        } else if hr == RPC_E_CHANGED_MODE {
            Ok(ComGuard {
                should_uninit: false,
            })
        } else {
            Err(format!("CoInitializeEx failed: {:?}", hr))
        }
    }

    fn connect_task_service() -> Result<(ComGuard, ITaskService), String> {
        let guard = init_com_mta()?;
        let service: ITaskService =
            unsafe { CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER) }
                .map_err(|e| format!("CoCreateInstance(TaskScheduler) failed: {:?}", e))?;
        let empty = VARIANT::default();
        unsafe { service.Connect(&empty, &empty, &empty, &empty) }
            .map_err(|e| format!("ITaskService::Connect failed: {:?}", e))?;
        Ok((guard, service))
    }

    fn is_not_found_hresult(code: HRESULT) -> bool {
        code == HRESULT::from_win32(2) || code == HRESULT::from_win32(3)
    }

    pub fn is_task_disabled(folder_path: &str, task_name: &str) -> Result<bool, String> {
        let (_guard, service) = connect_task_service()?;
        let folder = match unsafe { service.GetFolder(&BSTR::from(folder_path)) } {
            Ok(f) => f,
            Err(e) if is_not_found_hresult(e.code()) => return Ok(false),
            Err(e) => {
                return Err(format!(
                    "ITaskService::GetFolder('{}') failed: {:?}",
                    folder_path, e
                ))
            }
        };
        let task = match unsafe { folder.GetTask(&BSTR::from(task_name)) } {
            Ok(t) => t,
            Err(e) if is_not_found_hresult(e.code()) => return Ok(false),
            Err(e) => {
                return Err(format!(
                    "ITaskFolder::GetTask('{}') failed: {:?}",
                    task_name, e
                ))
            }
        };
        let enabled = unsafe { task.Enabled() }
            .map_err(|e| format!("IRegisteredTask::Enabled('{}') failed: {:?}", task_name, e))?;
        Ok(!enabled.as_bool())
    }

    pub fn disable_tasks(folder_path: &str, task_names: &[&str]) -> Result<String, String> {
        let (_guard, service) = connect_task_service()?;
        let folder = match unsafe { service.GetFolder(&BSTR::from(folder_path)) } {
            Ok(f) => f,
            Err(e) if is_not_found_hresult(e.code()) => {
                return Ok(format!(
                    "Native COM ITaskService: Task folder '{}' not present (treated as already disabled)",
                    folder_path
                ))
            }
            Err(e) => {
                return Err(format!(
                    "ITaskService::GetFolder('{}') failed: {:?}",
                    folder_path, e
                ))
            }
        };

        let mut disabled_count = 0usize;
        for &task_name in task_names {
            let task = match unsafe { folder.GetTask(&BSTR::from(task_name)) } {
                Ok(t) => t,
                Err(e) if is_not_found_hresult(e.code()) => continue,
                Err(e) => {
                    return Err(format!(
                        "ITaskFolder::GetTask('{}') failed: {:?}",
                        task_name, e
                    ))
                }
            };

            unsafe { task.SetEnabled(VARIANT_BOOL::from(false)) }.map_err(|e| {
                format!(
                    "IRegisteredTask::SetEnabled(false) failed for '{}': {:?}",
                    task_name, e
                )
            })?;

            let enabled_after = unsafe { task.Enabled() }.map_err(|e| {
                format!(
                    "Read-back verification failed for task '{}': {:?}",
                    task_name, e
                )
            })?;
            if enabled_after.as_bool() {
                return Err(format!(
                    "Read-back verification failed: task '{}' remained enabled",
                    task_name
                ));
            }
            disabled_count += 1;
        }

        Ok(format!(
            "Native COM ITaskService: Disabled {} scheduled task(s) in '{}' with read-back verification",
            disabled_count, folder_path
        ))
    }
}

#[cfg(windows)]
fn check_ceip_task_disabled_fallback(sys_root: &str) -> bool {
    let task_xml = std::path::Path::new(sys_root)
        .join("System32\\Tasks\\Microsoft\\Windows\\Customer Experience Improvement Program\\Consolidator");
    if let Ok(content) = std::fs::read_to_string(&task_xml) {
        let lower = content.to_ascii_lowercase();
        if lower.contains("<enabled>false</enabled>") {
            return true;
        }
    }
    false
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TaskProgressPayload {
    pub current_step: usize,
    pub total_steps: usize,
    pub message: String,
    pub is_error: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OptimizationItem {
    pub id: String,
    pub category: String,
    pub title: String,
    pub description: String,
    pub risk_level: String,
    pub is_reversible: bool,
    pub powershell_command: String,
    pub undo_command: String,
    pub is_recommended: bool,
}

pub fn get_rule_catalog() -> Vec<OptimizationItem> {
    vec![
        // Category 1: telemetry
        OptimizationItem {
            id: "telemetry_diagtrack".to_string(),
            category: "telemetry".to_string(),
            title: "Disable DiagTrack & Telemetry Services".to_string(),
            description: "Stops and disables Connected User Experiences and Telemetry service (DiagTrack).".to_string(),
            risk_level: "low".to_string(),
            is_reversible: true,
            powershell_command: "Stop-Service -Name DiagTrack; Set-Service -Name DiagTrack -StartupType Disabled".to_string(),
            undo_command: "Set-Service -Name DiagTrack -StartupType Automatic; Start-Service -Name DiagTrack".to_string(),
            is_recommended: true,
        },
        OptimizationItem {
            id: "telemetry_dmwappush".to_string(),
            category: "telemetry".to_string(),
            title: "Disable dmwappushservice".to_string(),
            description: "Disables WAP Push Message Routing Service used for telemetry diagnostics collection.".to_string(),
            risk_level: "low".to_string(),
            is_reversible: true,
            powershell_command: "Stop-Service -Name dmwappushservice; Set-Service -Name dmwappushservice -StartupType Disabled".to_string(),
            undo_command: "Set-Service -Name dmwappushservice -StartupType Demand".to_string(),
            is_recommended: true,
        },
        OptimizationItem {
            id: "telemetry_ceip_tasks".to_string(),
            category: "telemetry".to_string(),
            title: "Disable CEIP Scheduled Telemetry Tasks".to_string(),
            description: "Disables Customer Experience Improvement Program scheduled tasks in Task Scheduler.".to_string(),
            risk_level: "low".to_string(),
            is_reversible: true,
            powershell_command: "Disable-ScheduledTask -TaskPath '\\Microsoft\\Windows\\Customer Experience Improvement Program\\' -TaskName 'Consolidator' -ErrorAction SilentlyContinue; Disable-ScheduledTask -TaskPath '\\Microsoft\\Windows\\Customer Experience Improvement Program\\' -TaskName 'UsbCeip' -ErrorAction SilentlyContinue".to_string(),
            undo_command: "Enable-ScheduledTask -TaskPath '\\Microsoft\\Windows\\Customer Experience Improvement Program\\' -TaskName 'Consolidator' -ErrorAction SilentlyContinue; Enable-ScheduledTask -TaskPath '\\Microsoft\\Windows\\Customer Experience Improvement Program\\' -TaskName 'UsbCeip' -ErrorAction SilentlyContinue".to_string(),
            is_recommended: true,
        },
        // Category 2: bloatware
        OptimizationItem {
            id: "bloatware_cortana".to_string(),
            category: "bloatware".to_string(),
            title: "Disable Cortana App & Background Execution".to_string(),
            description: "Disables Cortana autostart and background task execution via group policy registry key.".to_string(),
            risk_level: "low".to_string(),
            is_reversible: true,
            powershell_command: "Set-ItemProperty -Path 'HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\Windows Search' -Name 'AllowCortana' -Value 0 -Type DWord -Force".to_string(),
            undo_command: "Set-ItemProperty -Path 'HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\Windows Search' -Name 'AllowCortana' -Value 1 -Type DWord -Force".to_string(),
            is_recommended: true,
        },
        OptimizationItem {
            id: "bloatware_onedrive".to_string(),
            category: "bloatware".to_string(),
            title: "Uninstall OneDrive Integration".to_string(),
            description: "Removes standalone OneDrive client and unbinds Explorer cloud integration.".to_string(),
            risk_level: "medium".to_string(),
            is_reversible: false,
            powershell_command: "Stop-Process -Name OneDrive -ErrorAction SilentlyContinue; $setup = Join-Path $env:SystemRoot 'SysWOW64\\OneDriveSetup.exe'; if (-not (Test-Path $setup)) { $setup = Join-Path $env:SystemRoot 'System32\\OneDriveSetup.exe' }; if (Test-Path $setup) { Start-Process $setup -ArgumentList '/uninstall' -Wait }".to_string(),
            undo_command: "# Manual reinstallation required via OneDrive setup binary".to_string(),
            is_recommended: false,
        },
        OptimizationItem {
            id: "bloatware_xbox_apps".to_string(),
            category: "bloatware".to_string(),
            title: "Remove Xbox Companion & Game Overlay Apps".to_string(),
            description: "Uninstalls Xbox Companion and Game Bar AppX packages for non-gaming Windows installations.".to_string(),
            risk_level: "medium".to_string(),
            is_reversible: true,
            powershell_command: "Get-AppxPackage -AllUsers *XboxApp* | Remove-AppxPackage -ErrorAction SilentlyContinue".to_string(),
            undo_command: "Get-AppxPackage -AllUsers *XboxApp* | Foreach {Add-AppxPackage -DisableDevelopmentMode -Register \"$($_.InstallLocation)\\AppXManifest.xml\"}".to_string(),
            is_recommended: false,
        },
        OptimizationItem {
            id: "bloatware_3d_viewer".to_string(),
            category: "bloatware".to_string(),
            title: "Remove 3D Viewer & Mixed Reality Apps".to_string(),
            description: "Removes 3D Viewer and Mixed Reality Portal provisioned packages.".to_string(),
            risk_level: "low".to_string(),
            is_reversible: true,
            powershell_command: "Get-AppxPackage *Microsoft3DViewer* | Remove-AppxPackage -ErrorAction SilentlyContinue".to_string(),
            undo_command: "# Reinstall via Microsoft Store".to_string(),
            is_recommended: true,
        },
        // Category 3: privacy
        OptimizationItem {
            id: "privacy_advertising_id".to_string(),
            category: "privacy".to_string(),
            title: "Disable Advertising ID for Apps".to_string(),
            description: "Prevents apps from using advertising ID for tailored ads across application sessions.".to_string(),
            risk_level: "low".to_string(),
            is_reversible: true,
            powershell_command: "Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\AdvertisingInfo' -Name 'Enabled' -Value 0 -Type DWord -Force".to_string(),
            undo_command: "Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\AdvertisingInfo' -Name 'Enabled' -Value 1 -Type DWord -Force".to_string(),
            is_recommended: true,
        },
        OptimizationItem {
            id: "privacy_location_tracking".to_string(),
            category: "privacy".to_string(),
            title: "Disable System Location Tracking Services".to_string(),
            description: "Turns off global OS location service access and location history logging.".to_string(),
            risk_level: "low".to_string(),
            is_reversible: true,
            powershell_command: "Set-ItemProperty -Path 'HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\location' -Name 'Value' -Value 'Deny' -Type String -Force".to_string(),
            undo_command: "Set-ItemProperty -Path 'HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\location' -Name 'Value' -Value 'Allow' -Type String -Force".to_string(),
            is_recommended: true,
        },
        OptimizationItem {
            id: "privacy_activity_history".to_string(),
            category: "privacy".to_string(),
            title: "Disable Activity History & Cloud Sync".to_string(),
            description: "Stops collecting user activity history and prevents cloud timeline synchronization.".to_string(),
            risk_level: "low".to_string(),
            is_reversible: true,
            powershell_command: "Set-ItemProperty -Path 'HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\System' -Name 'PublishUserActivities' -Value 0 -Type DWord -Force".to_string(),
            undo_command: "Set-ItemProperty -Path 'HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\System' -Name 'PublishUserActivities' -Value 1 -Type DWord -Force".to_string(),
            is_recommended: true,
        },
        OptimizationItem {
            id: "win11_disable_copilot".to_string(),
            category: "privacy".to_string(),
            title: "Disable Windows Copilot & Recall AI".to_string(),
            description: "Disables Windows Copilot policies and hides Copilot button on taskbar in Windows 11.".to_string(),
            risk_level: "low".to_string(),
            is_reversible: true,
            powershell_command: "Set-ItemProperty -Path 'HKCU:\\Software\\Policies\\Microsoft\\Windows\\WindowsCopilot' -Name 'TurnOffWindowsCopilot' -Value 1 -Type DWord -Force; Set-ItemProperty -Path 'HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\WindowsCopilot' -Name 'TurnOffWindowsCopilot' -Value 1 -Type DWord -Force; Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced' -Name 'ShowCopilotButton' -Value 0 -Type DWord -Force".to_string(),
            undo_command: "Set-ItemProperty -Path 'HKCU:\\Software\\Policies\\Microsoft\\Windows\\WindowsCopilot' -Name 'TurnOffWindowsCopilot' -Value 0 -Type DWord -Force; Set-ItemProperty -Path 'HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\WindowsCopilot' -Name 'TurnOffWindowsCopilot' -Value 0 -Type DWord -Force; Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced' -Name 'ShowCopilotButton' -Value 1 -Type DWord -Force".to_string(),
            is_recommended: true,
        },
        OptimizationItem {
            id: "win11_disable_recall_ai".to_string(),
            category: "privacy".to_string(),
            title: "Disable Windows Recall AI Snapshot".to_string(),
            description: "Prevents Windows Recall AI from capturing periodic user activity snapshots and telemetry data analysis.".to_string(),
            risk_level: "low".to_string(),
            is_reversible: true,
            powershell_command: "Set-ItemProperty -Path 'HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\WindowsAI' -Name 'DisableAIDataAnalysis' -Value 1 -Type DWord -Force; Set-ItemProperty -Path 'HKCU:\\Software\\Policies\\Microsoft\\Windows\\Recall' -Name 'AllowSnapshot' -Value 0 -Type DWord -Force; Set-ItemProperty -Path 'HKCU:\\Software\\Policies\\Microsoft\\Windows\\WindowsAI' -Name 'AllowSnapshot' -Value 0 -Type DWord -Force".to_string(),
            undo_command: "Set-ItemProperty -Path 'HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\WindowsAI' -Name 'DisableAIDataAnalysis' -Value 0 -Type DWord -Force; Set-ItemProperty -Path 'HKCU:\\Software\\Policies\\Microsoft\\Windows\\Recall' -Name 'AllowSnapshot' -Value 1 -Type DWord -Force; Set-ItemProperty -Path 'HKCU:\\Software\\Policies\\Microsoft\\Windows\\WindowsAI' -Name 'AllowSnapshot' -Value 1 -Type DWord -Force".to_string(),
            is_recommended: true,
        },
        // Category 4: services
        OptimizationItem {
            id: "services_sysmain".to_string(),
            category: "services".to_string(),
            title: "Disable SysMain (Superfetch) Service".to_string(),
            description: "Stops SysMain service to reduce excessive disk read/write cycles on NVMe/SSD drives.".to_string(),
            risk_level: "medium".to_string(),
            is_reversible: true,
            powershell_command: "Stop-Service -Name SysMain; Set-Service -Name SysMain -StartupType Disabled".to_string(),
            undo_command: "Set-Service -Name SysMain -StartupType Automatic; Start-Service -Name SysMain".to_string(),
            is_recommended: false,
        },
        OptimizationItem {
            id: "services_search_indexing".to_string(),
            category: "services".to_string(),
            title: "Set Windows Search Indexing to Manual".to_string(),
            description: "Configures Windows Search (WSearch) service startup type to Manual to avoid background CPU spikes.".to_string(),
            risk_level: "low".to_string(),
            is_reversible: true,
            powershell_command: "Set-Service -Name WSearch -StartupType Manual".to_string(),
            undo_command: "Set-Service -Name WSearch -StartupType Automatic; Start-Service -Name WSearch".to_string(),
            is_recommended: true,
        },
        OptimizationItem {
            id: "services_fax_spooler".to_string(),
            category: "services".to_string(),
            title: "Disable Fax & Legacy Print Services".to_string(),
            description: "Disables Fax service and disables automatic legacy print spooler background scanning.".to_string(),
            risk_level: "medium".to_string(),
            is_reversible: true,
            powershell_command: "Stop-Service -Name Fax -ErrorAction SilentlyContinue; Set-Service -Name Fax -StartupType Disabled".to_string(),
            undo_command: "Set-Service -Name Fax -StartupType Manual".to_string(),
            is_recommended: false,
        },
        // Category 5: ui_tweaks
        OptimizationItem {
            id: "ui_show_file_extensions".to_string(),
            category: "ui_tweaks".to_string(),
            title: "Show File Extensions in Explorer".to_string(),
            description: "Forces Windows File Explorer to display file extension suffixes for all known file types.".to_string(),
            risk_level: "low".to_string(),
            is_reversible: true,
            powershell_command: "Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced' -Name 'HideFileExt' -Value 0 -Type DWord -Force".to_string(),
            undo_command: "Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced' -Name 'HideFileExt' -Value 1 -Type DWord -Force".to_string(),
            is_recommended: true,
        },
        OptimizationItem {
            id: "ui_show_hidden_files".to_string(),
            category: "ui_tweaks".to_string(),
            title: "Show Hidden Files & Folders".to_string(),
            description: "Configures File Explorer to reveal hidden files, system directories, and hidden items.".to_string(),
            risk_level: "low".to_string(),
            is_reversible: true,
            powershell_command: "Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced' -Name 'Hidden' -Value 1 -Type DWord -Force".to_string(),
            undo_command: "Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced' -Name 'Hidden' -Value 2 -Type DWord -Force".to_string(),
            is_recommended: true,
        },
        OptimizationItem {
            id: "ui_classic_context_menu".to_string(),
            category: "ui_tweaks".to_string(),
            title: "Restore Classic Windows 10 Right-Click Context Menu".to_string(),
            description: "Restores classic context menu in Windows 11 Explorer without requiring Shift+F10.".to_string(),
            risk_level: "low".to_string(),
            is_reversible: true,
            powershell_command: "New-Item -Path 'HKCU:\\Software\\Classes\\CLSID\\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}\\InprocServer32' -Value '' -Force".to_string(),
            undo_command: "Remove-Item -Path 'HKCU:\\Software\\Classes\\CLSID\\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}' -Recurse -Force -ErrorAction SilentlyContinue".to_string(),
            is_recommended: true,
        },
        OptimizationItem {
            id: "win11_disable_start_recommendations".to_string(),
            category: "ui_tweaks".to_string(),
            title: "Disable Start Menu Recommendations & Ads".to_string(),
            description: "Disables recommended section, promotional tips, and Iris advertisements in the Windows 11 Start Menu.".to_string(),
            risk_level: "low".to_string(),
            is_reversible: true,
            powershell_command: "Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced' -Name 'Start_IrisRecommendations' -Value 0 -Type DWord -Force; Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced' -Name 'ShowRecommendations' -Value 0 -Type DWord -Force; Set-ItemProperty -Path 'HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\Explorer' -Name 'HideRecommendedSection' -Value 1 -Type DWord -Force".to_string(),
            undo_command: "Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced' -Name 'Start_IrisRecommendations' -Value 1 -Type DWord -Force; Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced' -Name 'ShowRecommendations' -Value 1 -Type DWord -Force; Set-ItemProperty -Path 'HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\Explorer' -Name 'HideRecommendedSection' -Value 0 -Type DWord -Force".to_string(),
            is_recommended: true,
        },
        // Category 6: disk_cleanup
        OptimizationItem {
            id: "disk_clean_temp".to_string(),
            category: "disk_cleanup".to_string(),
            title: "Purge System & User Temp Directories".to_string(),
            description: "Safely removes temporary files and cache artifacts from Windows Temp and User Temp folders.".to_string(),
            risk_level: "low".to_string(),
            is_reversible: false,
            powershell_command: "Remove-Item -Path \"$env:TEMP\\*\" -Recurse -Force -ErrorAction SilentlyContinue; Remove-Item -Path \"$env:SystemRoot\\Temp\\*\" -Recurse -Force -ErrorAction SilentlyContinue; exit 0".to_string(),
            undo_command: "# Temp file deletion is permanent and cannot be undone".to_string(),
            is_recommended: true,
        },
        OptimizationItem {
            id: "disk_clean_delivery_optimization".to_string(),
            category: "disk_cleanup".to_string(),
            title: "Flush Delivery Optimization Cache".to_string(),
            description: "Clears residual Windows Update Delivery Optimization cache files to free storage space.".to_string(),
            risk_level: "low".to_string(),
            is_reversible: false,
            powershell_command: "Delete-DeliveryOptimizationCache -ErrorAction SilentlyContinue".to_string(),
            undo_command: "# Cache flush cannot be undone".to_string(),
            is_recommended: true,
        },
    ]
}

pub fn get_rules_by_category(category: &str) -> Vec<OptimizationItem> {
    get_rule_catalog()
        .into_iter()
        .filter(|rule| rule.category.eq_ignore_ascii_case(category))
        .collect()
}

pub fn preview(selected_keys: &[String]) -> Result<Vec<OptimizationItem>, AppError> {
    let catalog = get_rule_catalog();
    let filtered = catalog
        .into_iter()
        .filter(|rule| selected_keys.contains(&rule.id))
        .collect();
    Ok(filtered)
}

pub fn check_status(
    runner: &dyn CommandRunner,
) -> Result<std::collections::HashMap<String, bool>, AppError> {
    if runner.is_dry_run() {
        let mut status = std::collections::HashMap::new();
        status.insert("telemetry_diagtrack".to_string(), false);
        status.insert("telemetry_dmwappush".to_string(), false);
        status.insert("telemetry_ceip_tasks".to_string(), false);
        status.insert("bloatware_cortana".to_string(), false);
        status.insert("bloatware_onedrive".to_string(), false);
        status.insert("bloatware_xbox_apps".to_string(), false);
        status.insert("bloatware_3d_viewer".to_string(), false);
        status.insert("privacy_advertising_id".to_string(), false);
        status.insert("privacy_location_tracking".to_string(), false);
        status.insert("privacy_activity_history".to_string(), false);
        status.insert("services_sysmain".to_string(), false);
        status.insert("services_search_indexing".to_string(), false);
        status.insert("services_fax_spooler".to_string(), false);
        status.insert("ui_show_file_extensions".to_string(), false);
        status.insert("ui_show_hidden_files".to_string(), false);
        status.insert("ui_classic_context_menu".to_string(), false);
        status.insert("win11_disable_copilot".to_string(), false);
        status.insert("win11_disable_recall_ai".to_string(), false);
        status.insert("win11_disable_start_recommendations".to_string(), false);
        status.insert("disk_clean_temp".to_string(), false);
        status.insert("disk_clean_delivery_optimization".to_string(), false);
        return Ok(status);
    }

    let mut status = std::collections::HashMap::new();

    // 1. Native Win32 SCM Service Queries (sub-millisecond latency)
    let diagtrack_disabled = crate::winapi::services::is_service_disabled("DiagTrack").unwrap_or(false);
    status.insert("telemetry_diagtrack".to_string(), diagtrack_disabled);

    let dmwappush_disabled = crate::winapi::services::is_service_disabled("dmwappushservice").unwrap_or(false);
    status.insert("telemetry_dmwappush".to_string(), dmwappush_disabled);

    let sysmain_disabled = crate::winapi::services::is_service_disabled("SysMain").unwrap_or(false);
    status.insert("services_sysmain".to_string(), sysmain_disabled);

    let wsearch_start = crate::winapi::services::query_service_start_type("WSearch");
    let wsearch_manual_or_disabled = match wsearch_start {
        Ok(st) => st == 3 || st == 4, // 3 = Manual, 4 = Disabled
        Err(_) => false,
    };
    status.insert("services_search_indexing".to_string(), wsearch_manual_or_disabled);

    let fax_disabled = crate::winapi::services::is_service_disabled("Fax").unwrap_or(false);
    status.insert("services_fax_spooler".to_string(), fax_disabled);

    // 2. Native Win32 Registry Queries (sub-millisecond latency)
    let cortana_disabled = crate::winapi::registry::get_dword(
        "HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\Windows Search",
        "AllowCortana",
    )
    .map(|v| v == 0)
    .unwrap_or(false);
    status.insert("bloatware_cortana".to_string(), cortana_disabled);

    let ad_id_disabled = crate::winapi::registry::get_dword(
        "HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\AdvertisingInfo",
        "Enabled",
    )
    .map(|v| v == 0)
    .unwrap_or(false);
    status.insert("privacy_advertising_id".to_string(), ad_id_disabled);

    let loc_tracking_disabled = crate::winapi::registry::get_string(
        "HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\location",
        "Value",
    )
    .map(|v| v.eq_ignore_ascii_case("Deny"))
    .unwrap_or(false);
    status.insert("privacy_location_tracking".to_string(), loc_tracking_disabled);

    let act_hist_disabled = crate::winapi::registry::get_dword(
        "HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\System",
        "PublishUserActivities",
    )
    .map(|v| v == 0)
    .unwrap_or(false);
    status.insert("privacy_activity_history".to_string(), act_hist_disabled);

    let show_ext = crate::winapi::registry::get_dword(
        "HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced",
        "HideFileExt",
    )
    .map(|v| v == 0)
    .unwrap_or(false);
    status.insert("ui_show_file_extensions".to_string(), show_ext);

    let show_hidden = crate::winapi::registry::get_dword(
        "HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced",
        "Hidden",
    )
    .map(|v| v == 1)
    .unwrap_or(false);
    status.insert("ui_show_hidden_files".to_string(), show_hidden);

    let classic_menu = crate::winapi::registry::key_exists(
        "HKCU:\\Software\\Classes\\CLSID\\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}\\InprocServer32",
    )
    .unwrap_or(false);
    status.insert("ui_classic_context_menu".to_string(), classic_menu);

    let copilot_disabled = crate::winapi::registry::get_dword(
        "HKCU:\\Software\\Policies\\Microsoft\\Windows\\WindowsCopilot",
        "TurnOffWindowsCopilot",
    )
    .map(|v| v == 1)
    .unwrap_or(false);
    status.insert("win11_disable_copilot".to_string(), copilot_disabled);

    let recall_disabled = crate::winapi::registry::get_dword(
        "HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\WindowsAI",
        "DisableAIDataAnalysis",
    )
    .map(|v| v == 1)
    .unwrap_or(false);
    status.insert("win11_disable_recall_ai".to_string(), recall_disabled);

    let start_rec_disabled = crate::winapi::registry::get_dword(
        "HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced",
        "Start_IrisRecommendations",
    )
    .map(|v| v == 0)
    .unwrap_or(false);
    status.insert("win11_disable_start_recommendations".to_string(), start_rec_disabled);

    // 3. Fast File System & Package Checks
    let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());
    let onedrive_setup1 = std::path::Path::new(&sys_root).join("SysWOW64\\OneDriveSetup.exe");
    let onedrive_setup2 = std::path::Path::new(&sys_root).join("System32\\OneDriveSetup.exe");
    let onedrive_absent = !onedrive_setup1.exists() && !onedrive_setup2.exists();
    status.insert("bloatware_onedrive".to_string(), onedrive_absent);

    // CEIP Scheduled tasks check (policy OR native COM ITaskService task state, zero subprocesses)
    let ceip_policy_disabled = crate::winapi::registry::get_dword(
        "HKLM:\\SOFTWARE\\Policies\\Microsoft\\SQMClient\\Windows",
        "CEIPEnable",
    )
    .map(|v| v == 0)
    .unwrap_or(false);
    let ceip_disabled = if ceip_policy_disabled {
        true
    } else {
        #[cfg(windows)]
        {
            task_com::is_task_disabled(
                r"\Microsoft\Windows\Customer Experience Improvement Program",
                "Consolidator",
            )
            .unwrap_or_else(|err| {
                log::warn!(
                    "[OptimizationEngine] COM ITaskService check failed for CEIP task, using XML fallback: {}",
                    err
                );
                check_ceip_task_disabled_fallback(&sys_root)
            })
        }
        #[cfg(not(windows))]
        {
            false
        }
    };
    status.insert("telemetry_ceip_tasks".to_string(), ceip_disabled);

    // Prefix-based AppX registry existence check (Appx subkeys include version_arch__publisher suffix)
    const APPX_SYSTEM_STORE: &str =
        "HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Appx\\AppxAllUserStore\\Applications";
    const APPX_USER_PACKAGES: &str =
        "HKCU:\\Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\CurrentVersion\\AppModel\\Repository\\Packages";

    let xbox_present = crate::winapi::registry::has_subkey_with_prefix(
        APPX_SYSTEM_STORE,
        "Microsoft.XboxApp_",
    )
    .unwrap_or(false)
        || crate::winapi::registry::has_subkey_with_prefix(
            APPX_USER_PACKAGES,
            "Microsoft.XboxApp_",
        )
        .unwrap_or(false);
    status.insert("bloatware_xbox_apps".to_string(), !xbox_present);

    let viewer_present = crate::winapi::registry::has_subkey_with_prefix(
        APPX_SYSTEM_STORE,
        "Microsoft.Microsoft3DViewer_",
    )
    .unwrap_or(false)
        || crate::winapi::registry::has_subkey_with_prefix(
            APPX_USER_PACKAGES,
            "Microsoft.Microsoft3DViewer_",
        )
        .unwrap_or(false);
    status.insert("bloatware_3d_viewer".to_string(), !viewer_present);

    // Action items (always false on initial status)
    status.insert("disk_clean_temp".to_string(), false);
    status.insert("disk_clean_delivery_optimization".to_string(), false);

    Ok(status)
}

pub fn execute_native_rule(rule_id: &str) -> Option<Result<String, String>> {
    match rule_id {
        "telemetry_diagtrack" => {
            let stop_res = crate::winapi::services::stop_service("DiagTrack");
            let cfg_res = crate::winapi::services::configure_service("DiagTrack", 4);
            if let Err(e) = stop_res {
                Some(Err(format!("Failed to stop DiagTrack: {}", e)))
            } else if let Err(e) = cfg_res {
                Some(Err(format!("Failed to configure DiagTrack: {}", e)))
            } else {
                Some(Ok("Native WinAPI: Stopped & disabled DiagTrack service with read-back verification".to_string()))
            }
        }
        "telemetry_dmwappush" => {
            let stop_res = crate::winapi::services::stop_service("dmwappushservice");
            let cfg_res = crate::winapi::services::configure_service("dmwappushservice", 4);
            if let Err(e) = stop_res {
                Some(Err(format!("Failed to stop dmwappushservice: {}", e)))
            } else if let Err(e) = cfg_res {
                Some(Err(format!("Failed to configure dmwappushservice: {}", e)))
            } else {
                Some(Ok("Native WinAPI: Stopped & disabled dmwappushservice with read-back verification".to_string()))
            }
        }
        "telemetry_ceip_tasks" => {
            #[cfg(windows)]
            {
                Some(task_com::disable_tasks(
                    r"\Microsoft\Windows\Customer Experience Improvement Program",
                    &["Consolidator", "UsbCeip"],
                ))
            }
            #[cfg(not(windows))]
            {
                None
            }
        }
        "bloatware_cortana" => {
            match crate::winapi::registry::set_dword(
                "HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\Windows Search",
                "AllowCortana",
                0,
            ) {
                Ok(()) => Some(Ok("Native WinAPI: Disabled Cortana via registry with read-back verification".to_string())),
                Err(e) => Some(Err(e)),
            }
        }
        "privacy_advertising_id" => {
            match crate::winapi::registry::set_dword(
                "HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\AdvertisingInfo",
                "Enabled",
                0,
            ) {
                Ok(()) => Some(Ok("Native WinAPI: Disabled Advertising Info via registry with read-back verification".to_string())),
                Err(e) => Some(Err(e)),
            }
        }
        "privacy_location_tracking" => {
            match crate::winapi::registry::set_string(
                "HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\location",
                "Value",
                "Deny",
            ) {
                Ok(()) => Some(Ok("Native WinAPI: Disabled Location Tracking via registry with read-back verification".to_string())),
                Err(e) => Some(Err(e)),
            }
        }
        "privacy_activity_history" => {
            match crate::winapi::registry::set_dword(
                "HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\System",
                "PublishUserActivities",
                0,
            ) {
                Ok(()) => Some(Ok("Native WinAPI: Disabled Activity History via registry with read-back verification".to_string())),
                Err(e) => Some(Err(e)),
            }
        }
        "services_sysmain" => {
            let stop_res = crate::winapi::services::stop_service("SysMain");
            let cfg_res = crate::winapi::services::configure_service("SysMain", 4);
            if let Err(e) = stop_res {
                Some(Err(format!("Failed to stop SysMain: {}", e)))
            } else if let Err(e) = cfg_res {
                Some(Err(format!("Failed to configure SysMain: {}", e)))
            } else {
                Some(Ok("Native WinAPI: Stopped & disabled SysMain service with read-back verification".to_string()))
            }
        }
        "services_search_indexing" => {
            match crate::winapi::services::configure_service("WSearch", 3) {
                Ok(()) => Some(Ok("Native WinAPI: Set WSearch service to Manual with read-back verification".to_string())),
                Err(e) => Some(Err(e)),
            }
        }
        "services_fax_spooler" => {
            let stop_res = crate::winapi::services::stop_service("Fax");
            let cfg_res = crate::winapi::services::configure_service("Fax", 4);
            if let Err(e) = stop_res {
                Some(Err(format!("Failed to stop Fax: {}", e)))
            } else if let Err(e) = cfg_res {
                Some(Err(format!("Failed to configure Fax: {}", e)))
            } else {
                Some(Ok("Native WinAPI: Stopped & disabled Fax service with read-back verification".to_string()))
            }
        }
        "ui_show_file_extensions" => {
            match crate::winapi::registry::set_dword(
                "HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced",
                "HideFileExt",
                0,
            ) {
                Ok(()) => Some(Ok("Native WinAPI: Set HideFileExt=0 with read-back verification".to_string())),
                Err(e) => Some(Err(e)),
            }
        }
        "ui_show_hidden_files" => {
            match crate::winapi::registry::set_dword(
                "HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced",
                "Hidden",
                1,
            ) {
                Ok(()) => Some(Ok("Native WinAPI: Set Hidden=1 with read-back verification".to_string())),
                Err(e) => Some(Err(e)),
            }
        }
        "ui_classic_context_menu" => {
            match crate::winapi::registry::set_string(
                "HKCU:\\Software\\Classes\\CLSID\\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}\\InprocServer32",
                "",
                "",
            ) {
                Ok(()) => Some(Ok("Native WinAPI: Created classic context menu CLSID key with read-back verification".to_string())),
                Err(e) => Some(Err(e)),
            }
        }
        "win11_disable_copilot" => {
            if let Err(e) = crate::winapi::registry::set_dword(
                "HKCU:\\Software\\Policies\\Microsoft\\Windows\\WindowsCopilot",
                "TurnOffWindowsCopilot",
                1,
            ) {
                return Some(Err(e));
            }
            if let Err(e) = crate::winapi::registry::set_dword(
                "HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\WindowsCopilot",
                "TurnOffWindowsCopilot",
                1,
            ) {
                return Some(Err(e));
            }
            match crate::winapi::registry::set_dword(
                "HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced",
                "ShowCopilotButton",
                0,
            ) {
                Ok(()) => Some(Ok("Native WinAPI: Disabled Windows Copilot via registry policies with read-back verification".to_string())),
                Err(e) => Some(Err(e)),
            }
        }
        "win11_disable_recall_ai" => {
            if let Err(e) = crate::winapi::registry::set_dword(
                "HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\WindowsAI",
                "DisableAIDataAnalysis",
                1,
            ) {
                return Some(Err(e));
            }
            if let Err(e) = crate::winapi::registry::set_dword(
                "HKCU:\\Software\\Policies\\Microsoft\\Windows\\Recall",
                "AllowSnapshot",
                0,
            ) {
                return Some(Err(e));
            }
            match crate::winapi::registry::set_dword(
                "HKCU:\\Software\\Policies\\Microsoft\\Windows\\WindowsAI",
                "AllowSnapshot",
                0,
            ) {
                Ok(()) => Some(Ok("Native WinAPI: Disabled Windows Recall AI data analysis and snapshots with read-back verification".to_string())),
                Err(e) => Some(Err(e)),
            }
        }
        "win11_disable_start_recommendations" => {
            if let Err(e) = crate::winapi::registry::set_dword(
                "HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced",
                "Start_IrisRecommendations",
                0,
            ) {
                return Some(Err(e));
            }
            if let Err(e) = crate::winapi::registry::set_dword(
                "HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced",
                "ShowRecommendations",
                0,
            ) {
                return Some(Err(e));
            }
            match crate::winapi::registry::set_dword(
                "HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\Explorer",
                "HideRecommendedSection",
                1,
            ) {
                Ok(()) => Some(Ok("Native WinAPI: Disabled Start Menu Iris recommendations and ads with read-back verification".to_string())),
                Err(e) => Some(Err(e)),
            }
        }
        _ => None,
    }
}

fn run_ps_rule_with_progress(
    app: Option<&crate::app_bridge::AppHandle>,
    runner: &dyn CommandRunner,
    rule: &OptimizationItem,
    current_step: usize,
    total_steps: usize,
) -> Result<CommandOutput, AppError> {
    use crate::app_bridge::Emitter;
    runner.run_powershell(&rule.powershell_command).map_err(|e| {
        log::error!(
            "[OptimizationEngine] Rule '{}' failed to run: {}",
            rule.id,
            e
        );
        if let Some(app_handle) = app {
            let payload = TaskProgressPayload {
                current_step,
                total_steps,
                message: format!(
                    "Failed step {}/{}: {}: {}",
                    current_step, total_steps, rule.title, e
                ),
                is_error: true,
            };
            let _ = app_handle.emit("task-progress", &payload);
        }
        AppError::Execution(e)
    })
}

fn strip_trailing_exit_zero(cmd: &str) -> &str {
    let trimmed = cmd.trim_end();
    if let Some(prefix) = trimmed.strip_suffix("; exit 0") {
        prefix.trim_end()
    } else if let Some(prefix) = trimmed.strip_suffix(";exit 0") {
        prefix.trim_end()
    } else {
        trimmed
    }
}

fn build_batched_ps_script(pending_ps: &[(usize, OptimizationItem)]) -> String {
    let mut script = String::from("$ErrorActionPreference = 'Continue'\n");
    for (_, rule) in pending_ps {
        let sanitized_cmd = strip_trailing_exit_zero(&rule.powershell_command);
        script.push_str(&format!(
            "$Error.Clear()\n\
             $LASTEXITCODE = 0\n\
             Write-Output \"::WISCRIPTS_RULE_START::{id}\"\n\
             try {{\n\
                 {cmd}\n\
                 if ($null -ne $LASTEXITCODE -and $LASTEXITCODE -ne 0) {{\n\
                     throw \"ExitCode:$LASTEXITCODE\"\n\
                 }}\n\
                 Write-Output \"::WISCRIPTS_RULE_OK::{id}\"\n\
             }} catch {{\n\
                 $errText = ($_.ToString() -replace \"[\\r\\n]+\", \" \").Trim()\n\
                 Write-Output \"::WISCRIPTS_RULE_ERR::{id}::$errText\"\n\
             }}\n",
            id = rule.id,
            cmd = sanitized_cmd
        ));
    }
    script.push_str("exit 0\n");
    script
}

fn parse_batched_ps_output(
    pending_ps: &[(usize, OptimizationItem)],
    batch_output: &CommandOutput,
) -> Vec<(usize, CommandOutput)> {
    use std::collections::HashMap;

    struct RuleAccum {
        stdout: String,
        stderr: String,
        exit_code: Option<i32>,
    }

    let mut per_rule: HashMap<&str, RuleAccum> = pending_ps
        .iter()
        .map(|(_, rule)| {
            (
                rule.id.as_str(),
                RuleAccum {
                    stdout: String::new(),
                    stderr: String::new(),
                    exit_code: None,
                },
            )
        })
        .collect();

    let mut active_id: Option<String> = None;
    for raw_line in batch_output.stdout.lines() {
        let line = raw_line.trim_end_matches('\r');
        if let Some(id) = line.strip_prefix("::WISCRIPTS_RULE_START::") {
            if per_rule.contains_key(id) {
                active_id = Some(id.to_string());
                continue;
            }
        }
        if let Some(id) = line.strip_prefix("::WISCRIPTS_RULE_OK::") {
            if let Some(acc) = per_rule.get_mut(id) {
                acc.exit_code = Some(0);
                active_id = None;
                continue;
            }
        }
        if let Some(rest) = line.strip_prefix("::WISCRIPTS_RULE_ERR::") {
            if let Some((id, err_msg)) = rest.split_once("::") {
                if let Some(acc) = per_rule.get_mut(id) {
                    acc.exit_code = Some(1);
                    acc.stderr = err_msg.to_string();
                    active_id = None;
                    continue;
                }
            }
        }
        if let Some(ref cur_id) = active_id {
            if let Some(acc) = per_rule.get_mut(cur_id.as_str()) {
                if !acc.stdout.is_empty() {
                    acc.stdout.push('\n');
                }
                acc.stdout.push_str(line);
            }
        }
    }

    pending_ps
        .iter()
        .map(|(idx, rule)| {
            let acc = per_rule.remove(rule.id.as_str()).unwrap();
            let output = match acc.exit_code {
                Some(code) => CommandOutput {
                    exit_code: code,
                    stdout: acc.stdout,
                    stderr: acc.stderr,
                },
                None => CommandOutput {
                    exit_code: if batch_output.exit_code != 0 {
                        batch_output.exit_code
                    } else {
                        1
                    },
                    stdout: acc.stdout,
                    stderr: if acc.stderr.is_empty() {
                        batch_output.stderr.clone()
                    } else {
                        acc.stderr
                    },
                },
            };
            (*idx, output)
        })
        .collect()
}

fn emit_step_result(
    app: Option<&crate::app_bridge::AppHandle>,
    rule_id: &str,
    rule_title: &str,
    current_step: usize,
    total_steps: usize,
    output: &CommandOutput,
) -> bool {
    use crate::app_bridge::Emitter;
    let action_success = output.exit_code == 0;
    if action_success {
        log::info!(
            "[OptimizationEngine] Rule '{}' executed successfully (exit_code=0)",
            rule_id
        );
        if let Some(app_handle) = app {
            let payload = TaskProgressPayload {
                current_step,
                total_steps,
                message: format!(
                    "Completed step {}/{}: {}",
                    current_step, total_steps, rule_title
                ),
                is_error: false,
            };
            let _ = app_handle.emit("task-progress", &payload);
        }
    } else {
        log::warn!(
            "[OptimizationEngine] Rule '{}' execution returned non-zero exit code: {}",
            rule_id,
            output.exit_code
        );
        if let Some(app_handle) = app {
            let payload = TaskProgressPayload {
                current_step,
                total_steps,
                message: format!(
                    "Error in step {}/{}: {} (exit code {})",
                    current_step, total_steps, rule_title, output.exit_code
                ),
                is_error: true,
            };
            let _ = app_handle.emit("task-progress", &payload);
        }
    }
    action_success
}

pub fn execute(
    app: Option<&crate::app_bridge::AppHandle>,
    runner: &dyn CommandRunner,
    selected_keys: &[String],
    create_restore_point: bool,
) -> Result<ExecutionSummary, AppError> {
    use crate::app_bridge::Emitter;

    let start_time = std::time::Instant::now();
    log::info!(
        "[OptimizationEngine] Starting batch optimization execution for {} selected keys (is_dry_run={}, create_restore_point={})",
        selected_keys.len(),
        runner.is_dry_run(),
        create_restore_point
    );
    let rules = preview(selected_keys)?;
    let total_steps = rules.len();
    let mut executed_actions = Vec::new();
    let mut overall_success = true;

    if create_restore_point {
        log::info!("[OptimizationEngine] Auto-creating pre-optimization System Restore Point");
        if let Some(app_handle) = app {
            let payload = TaskProgressPayload {
                current_step: 0,
                total_steps,
                message: "Creating System Restore Point...".to_string(),
                is_error: false,
            };
            let _ = app_handle.emit("task-progress", &payload);
        }

        match crate::system_restore::create_restore_point(
            runner,
            "WiScripts Pre-Optimization Restore Point",
        ) {
            Ok(action) => {
                log::info!(
                    "[OptimizationEngine] Pre-optimization restore point created successfully"
                );
                executed_actions.push(action);
            }
            Err(e) => {
                log::warn!(
                    "[OptimizationEngine] Failed to create restore point (non-fatal): {}",
                    e
                );
                if let Some(app_handle) = app {
                    let payload = TaskProgressPayload {
                        current_step: 0,
                        total_steps,
                        message: format!("Warning: Could not create Restore Point ({}) - proceeding with optimizations.", e),
                        is_error: false,
                    };
                    let _ = app_handle.emit("task-progress", &payload);
                }
            }
        }
    }

    if runner.is_dry_run() || !runner.is_native_enabled() {
        for (idx, rule) in rules.into_iter().enumerate() {
            let current_step = idx + 1;
            log::info!(
                "[OptimizationEngine] Executing step {}/{}: rule ID: '{}', Title: '{}'",
                current_step,
                total_steps,
                rule.id,
                rule.title
            );

            if let Some(app_handle) = app {
                let payload = TaskProgressPayload {
                    current_step,
                    total_steps,
                    message: format!(
                        "Executing step {}/{}: {}",
                        current_step, total_steps, rule.title
                    ),
                    is_error: false,
                };
                let _ = app_handle.emit("task-progress", &payload);
            }

            let output = run_ps_rule_with_progress(app, runner, &rule, current_step, total_steps)?;
            if !emit_step_result(
                app,
                &rule.id,
                &rule.title,
                current_step,
                total_steps,
                &output,
            ) {
                overall_success = false;
            }

            executed_actions.push(ExecutedAction {
                id: rule.id,
                name: rule.title,
                command: rule.powershell_command,
                output,
                skipped: false,
            });
        }
    } else {
        let mut actions_by_idx: Vec<Option<ExecutedAction>> = vec![None; total_steps];
        let mut pending_ps: Vec<(usize, OptimizationItem)> = Vec::new();

        for (idx, rule) in rules.into_iter().enumerate() {
            let current_step = idx + 1;
            if let Some(native_res) = execute_native_rule(&rule.id) {
                log::info!(
                    "[OptimizationEngine] Executing native step {}/{}: rule ID: '{}', Title: '{}'",
                    current_step,
                    total_steps,
                    rule.id,
                    rule.title
                );
                if let Some(app_handle) = app {
                    let payload = TaskProgressPayload {
                        current_step,
                        total_steps,
                        message: format!(
                            "Executing step {}/{}: {}",
                            current_step, total_steps, rule.title
                        ),
                        is_error: false,
                    };
                    let _ = app_handle.emit("task-progress", &payload);
                }
                let output = match native_res {
                    Ok(stdout_msg) => CommandOutput {
                        exit_code: 0,
                        stdout: stdout_msg,
                        stderr: String::new(),
                    },
                    Err(err_msg) => CommandOutput {
                        exit_code: 1,
                        stdout: String::new(),
                        stderr: err_msg,
                    },
                };
                if !emit_step_result(
                    app,
                    &rule.id,
                    &rule.title,
                    current_step,
                    total_steps,
                    &output,
                ) {
                    overall_success = false;
                }
                actions_by_idx[idx] = Some(ExecutedAction {
                    id: rule.id,
                    name: rule.title,
                    command: rule.powershell_command,
                    output,
                    skipped: false,
                });
            } else {
                pending_ps.push((idx, rule));
            }
        }

        if pending_ps.len() == 1 {
            let (idx, rule) = pending_ps.remove(0);
            let current_step = idx + 1;
            log::info!(
                "[OptimizationEngine] Executing PowerShell step {}/{}: rule ID: '{}', Title: '{}'",
                current_step,
                total_steps,
                rule.id,
                rule.title
            );
            if let Some(app_handle) = app {
                let payload = TaskProgressPayload {
                    current_step,
                    total_steps,
                    message: format!(
                        "Executing step {}/{}: {}",
                        current_step, total_steps, rule.title
                    ),
                    is_error: false,
                };
                let _ = app_handle.emit("task-progress", &payload);
            }
            let output = run_ps_rule_with_progress(app, runner, &rule, current_step, total_steps)?;
            if !emit_step_result(
                app,
                &rule.id,
                &rule.title,
                current_step,
                total_steps,
                &output,
            ) {
                overall_success = false;
            }
            actions_by_idx[idx] = Some(ExecutedAction {
                id: rule.id,
                name: rule.title,
                command: rule.powershell_command,
                output,
                skipped: false,
            });
        } else if pending_ps.len() > 1 {
            log::info!(
                "[OptimizationEngine] Batching {} non-native PowerShell rules into a single invocation",
                pending_ps.len()
            );
            for &(idx, ref rule) in &pending_ps {
                let current_step = idx + 1;
                if let Some(app_handle) = app {
                    let payload = TaskProgressPayload {
                        current_step,
                        total_steps,
                        message: format!(
                            "Executing step {}/{}: {}",
                            current_step, total_steps, rule.title
                        ),
                        is_error: false,
                    };
                    let _ = app_handle.emit("task-progress", &payload);
                }
            }

            let batched_script = build_batched_ps_script(&pending_ps);
            let batch_output = runner.run_powershell(&batched_script).map_err(|e| {
                log::error!("[OptimizationEngine] Batched PowerShell run failed: {}", e);
                if let Some(app_handle) = app {
                    for &(idx, ref rule) in &pending_ps {
                        let payload = TaskProgressPayload {
                            current_step: idx + 1,
                            total_steps,
                            message: format!(
                                "Failed step {}/{}: {}: {}",
                                idx + 1,
                                total_steps,
                                rule.title,
                                e
                            ),
                            is_error: true,
                        };
                        let _ = app_handle.emit("task-progress", &payload);
                    }
                }
                AppError::Execution(e)
            })?;

            let parsed_outputs = parse_batched_ps_output(&pending_ps, &batch_output);
            let mut rule_map: std::collections::HashMap<usize, OptimizationItem> =
                pending_ps.into_iter().collect();

            for (idx, output) in parsed_outputs {
                let rule = rule_map.remove(&idx).unwrap();
                let current_step = idx + 1;
                if !emit_step_result(
                    app,
                    &rule.id,
                    &rule.title,
                    current_step,
                    total_steps,
                    &output,
                ) {
                    overall_success = false;
                }
                actions_by_idx[idx] = Some(ExecutedAction {
                    id: rule.id,
                    name: rule.title,
                    command: rule.powershell_command,
                    output,
                    skipped: false,
                });
            }
        }

        executed_actions.extend(actions_by_idx.into_iter().flatten());
    }

    let elapsed_ms = start_time.elapsed().as_millis() as u64;
    log::info!(
        "[OptimizationEngine] Optimization batch complete: success={}, executed_actions={}, elapsed={}ms",
        overall_success,
        executed_actions.len(),
        elapsed_ms
    );

    Ok(ExecutionSummary {
        success: overall_success,
        executed_actions,
        total_duration_ms: elapsed_ms,
        is_dry_run: runner.is_dry_run(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::DryRunRunner;

    #[test]
    fn test_task_progress_payload_serialization() {
        let payload = TaskProgressPayload {
            current_step: 1,
            total_steps: 5,
            message: "Executing step 1/5: Disable Telemetry".to_string(),
            is_error: false,
        };
        let json = serde_json::to_string(&payload).unwrap();
        assert!(json.contains("\"currentStep\":1"));
        assert!(json.contains("\"totalSteps\":5"));
        assert!(json.contains("\"message\":\"Executing step 1/5: Disable Telemetry\""));
        assert!(json.contains("\"isError\":false"));
    }

    #[test]
    fn test_rule_catalog_contains_at_least_15_rules() {
        let catalog = get_rule_catalog();
        assert!(
            catalog.len() >= 15,
            "Catalog should contain at least 15 rules, found {}",
            catalog.len()
        );
    }

    #[test]
    fn test_rule_catalog_covers_all_6_categories() {
        let categories = vec![
            "telemetry",
            "bloatware",
            "privacy",
            "services",
            "ui_tweaks",
            "disk_cleanup",
        ];
        for cat in categories {
            let rules = get_rules_by_category(cat);
            assert!(
                !rules.is_empty(),
                "Category '{}' should contain at least one rule",
                cat
            );
        }
    }

    #[test]
    fn test_preview_optimizations() {
        let selected = vec![
            "telemetry_diagtrack".to_string(),
            "ui_classic_context_menu".to_string(),
        ];
        let preview_items = preview(&selected).unwrap();
        assert_eq!(preview_items.len(), 2);
        assert_eq!(preview_items[0].id, "telemetry_diagtrack");
        assert_eq!(preview_items[1].id, "ui_classic_context_menu");
    }

    #[test]
    fn test_execute_optimizations_dry_run_exact_commands() {
        // Arrange
        let runner = DryRunRunner::new();
        let selected = vec![
            "telemetry_diagtrack".to_string(),
            "privacy_advertising_id".to_string(),
            "disk_clean_temp".to_string(),
        ];

        // Act
        let summary = execute(None, &runner, &selected, false).unwrap();

        // Assert: dry run mode verified
        assert!(summary.is_dry_run, "Execution should be flagged as dry-run");
        assert!(summary.success, "Dry run execution should succeed");
        assert_eq!(summary.executed_actions.len(), 3);

        // Verify exact PowerShell strings captured in dry run runner history
        let history = runner.get_history();
        assert_eq!(history.len(), 3);
        assert_eq!(
            history[0].command,
            "Stop-Service -Name DiagTrack; Set-Service -Name DiagTrack -StartupType Disabled"
        );
        assert_eq!(
            history[1].command,
            "Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\AdvertisingInfo' -Name 'Enabled' -Value 0 -Type DWord -Force"
        );
        assert_eq!(
            history[2].command,
            "Remove-Item -Path \"$env:TEMP\\*\" -Recurse -Force -ErrorAction SilentlyContinue; Remove-Item -Path \"$env:SystemRoot\\Temp\\*\" -Recurse -Force -ErrorAction SilentlyContinue; exit 0"
        );
    }

    struct FailingRunner {
        exit_code: i32,
    }

    impl CommandRunner for FailingRunner {
        fn run_powershell(&self, _script: &str) -> Result<crate::runner::CommandOutput, String> {
            Ok(crate::runner::CommandOutput {
                exit_code: self.exit_code,
                stdout: String::new(),
                stderr: format!("Error code {}", self.exit_code),
            })
        }

        fn run_cmd(&self, _command: &str) -> Result<crate::runner::CommandOutput, String> {
            Ok(crate::runner::CommandOutput {
                exit_code: self.exit_code,
                stdout: String::new(),
                stderr: format!("Error code {}", self.exit_code),
            })
        }

        fn is_dry_run(&self) -> bool {
            false
        }
    }

    struct ErrRunner;

    impl CommandRunner for ErrRunner {
        fn run_powershell(&self, _script: &str) -> Result<crate::runner::CommandOutput, String> {
            Err("Spawn process failed".to_string())
        }

        fn run_cmd(&self, _command: &str) -> Result<crate::runner::CommandOutput, String> {
            Err("Spawn process failed".to_string())
        }

        fn is_dry_run(&self) -> bool {
            false
        }
    }

    #[test]
    fn test_execute_optimizations_non_zero_exit_code() {
        let runner = FailingRunner { exit_code: 1 };
        let selected = vec!["telemetry_ceip_tasks".to_string()];
        let summary = execute(None, &runner, &selected, false).unwrap();

        assert!(
            !summary.success,
            "Overall success must be false on non-zero exit code"
        );
        assert_eq!(summary.executed_actions.len(), 1);
        assert_eq!(summary.executed_actions[0].output.exit_code, 1);
        assert!(!summary.is_dry_run);
    }

    #[test]
    fn test_execute_optimizations_runner_error() {
        let runner = ErrRunner;
        let selected = vec!["disk_clean_temp".to_string()];
        let res = execute(None, &runner, &selected, false);

        assert!(
            res.is_err(),
            "Runner error should propagate as AppError::Execution"
        );
        if let Err(AppError::Execution(msg)) = res {
            assert!(msg.contains("Spawn process failed"));
        } else {
            panic!("Expected AppError::Execution");
        }
    }

    #[test]
    fn test_execute_native_rule_mapping() {
        assert!(execute_native_rule("disk_clean_temp").is_none());
        assert!(execute_native_rule("non_existent_rule").is_none());
        assert!(execute_native_rule("ui_show_file_extensions").is_some());
        assert!(execute_native_rule("privacy_advertising_id").is_some());
    }

    #[test]
    fn test_batched_ps_script_builder_and_parser() {
        let rules = preview(&[
            "disk_clean_temp".to_string(),
            "disk_clean_delivery_optimization".to_string(),
        ])
        .unwrap();
        let pending: Vec<(usize, OptimizationItem)> = rules.into_iter().enumerate().collect();
        let script = build_batched_ps_script(&pending);

        assert!(!script.contains("Remove-Item -Path \"$env:TEMP\\*\" -Recurse -Force -ErrorAction SilentlyContinue; Remove-Item -Path \"$env:SystemRoot\\Temp\\*\" -Recurse -Force -ErrorAction SilentlyContinue; exit 0\n"));
        assert!(script.contains("::WISCRIPTS_RULE_START::disk_clean_temp"));
        assert!(script.contains("::WISCRIPTS_RULE_OK::disk_clean_delivery_optimization"));

        let mock_out = CommandOutput {
            exit_code: 0,
            stdout: "::WISCRIPTS_RULE_START::disk_clean_temp\r\ncleaned\r\n::WISCRIPTS_RULE_OK::disk_clean_temp\r\n::WISCRIPTS_RULE_START::disk_clean_delivery_optimization\r\n::WISCRIPTS_RULE_ERR::disk_clean_delivery_optimization::Access denied\r\n".to_string(),
            stderr: String::new(),
        };
        let parsed = parse_batched_ps_output(&pending, &mock_out);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].1.exit_code, 0);
        assert_eq!(parsed[0].1.stdout, "cleaned");
        assert_eq!(parsed[1].1.exit_code, 1);
        assert_eq!(parsed[1].1.stderr, "Access denied");
    }

    struct NativeBatchMockRunner {
        calls: std::sync::Mutex<Vec<String>>,
    }

    impl CommandRunner for NativeBatchMockRunner {
        fn run_powershell(&self, script: &str) -> Result<CommandOutput, String> {
            self.calls.lock().unwrap().push(script.to_string());
            Ok(CommandOutput {
                exit_code: 0,
                stdout: "::WISCRIPTS_RULE_START::disk_clean_temp\n::WISCRIPTS_RULE_OK::disk_clean_temp\n::WISCRIPTS_RULE_START::disk_clean_delivery_optimization\n::WISCRIPTS_RULE_OK::disk_clean_delivery_optimization\n".to_string(),
                stderr: String::new(),
            })
        }

        fn run_cmd(&self, _command: &str) -> Result<CommandOutput, String> {
            unreachable!()
        }

        fn is_dry_run(&self) -> bool {
            false
        }

        fn is_native_enabled(&self) -> bool {
            true
        }
    }

    #[test]
    fn test_execute_batches_non_native_ps_rules_into_single_call() {
        let runner = NativeBatchMockRunner {
            calls: std::sync::Mutex::new(Vec::new()),
        };
        let selected = vec![
            "disk_clean_temp".to_string(),
            "disk_clean_delivery_optimization".to_string(),
        ];
        let summary = execute(None, &runner, &selected, false).unwrap();

        assert!(summary.success);
        assert_eq!(summary.executed_actions.len(), 2);
        assert_eq!(
            runner.calls.lock().unwrap().len(),
            1,
            "Multiple non-native PS rules must batch into a single run_powershell invocation"
        );
    }

    #[test]
    fn test_execute_optimizations_with_create_restore_point() {
        let runner = DryRunRunner::new();
        let selected = vec!["telemetry_diagtrack".to_string()];
        let summary = execute(None, &runner, &selected, true).unwrap();

        assert!(summary.success);
        assert_eq!(summary.executed_actions.len(), 2);
        assert_eq!(summary.executed_actions[0].id, "create_restore_point");
        assert_eq!(summary.executed_actions[1].id, "telemetry_diagtrack");
    }

    #[test]
    fn test_ceip_telemetry_tasks_command_format() {
        // Arrange
        let items = get_rule_catalog();

        // Act
        let ceip_item = items
            .iter()
            .find(|i| i.id == "telemetry_ceip_tasks")
            .expect("CEIP item missing");

        // Assert
        assert!(ceip_item
            .powershell_command
            .contains("-TaskName 'Consolidator'"));
        assert!(ceip_item.powershell_command.contains("-TaskName 'UsbCeip'"));
        assert!(
            ceip_item
                .powershell_command
                .contains("; Disable-ScheduledTask"),
            "Sequential cmdlet invocation required (R3)"
        );
        assert!(
            !ceip_item
                .powershell_command
                .contains("'Consolidator', 'UsbCeip'"),
            "Array syntax for TaskName is prohibited (R3)"
        );
        assert!(ceip_item.undo_command.contains("-TaskName 'Consolidator'"));
        assert!(ceip_item.undo_command.contains("-TaskName 'UsbCeip'"));
        assert!(
            ceip_item.undo_command.contains("; Enable-ScheduledTask"),
            "Sequential cmdlet invocation required (R3)"
        );
    }

    #[test]
    fn test_check_status_dry_run_and_native_catalog_coverage() {
        let runner = DryRunRunner::new();
        let status = check_status(&runner).expect("check_status dry run failed");
        let catalog = get_rule_catalog();

        assert_eq!(status.len(), catalog.len(), "Status map must contain entries for all catalog rules");
        for rule in catalog {
            assert!(
                status.contains_key(&rule.id),
                "Status map missing rule id: {}",
                rule.id
            );
        }

        // Test real runner on Windows (sub-millisecond execution)
        #[cfg(windows)]
        {
            let real_runner = crate::runner::RealRunner::new();
            let real_status = check_status(&real_runner).expect("check_status real runner failed");
            assert_eq!(real_status.len(), get_rule_catalog().len());
        }
    }
}

