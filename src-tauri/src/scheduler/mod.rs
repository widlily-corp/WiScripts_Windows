use crate::error::AppError;
use crate::runner::{CommandOutput, CommandRunner, ExecutedAction, ExecutionSummary};
use serde::{Deserialize, Serialize};
use std::time::Instant;

#[cfg(target_os = "windows")]
use windows::core::{BSTR, Interface, VARIANT};
#[cfg(target_os = "windows")]
use windows::Win32::Foundation::{RPC_E_CHANGED_MODE, SYSTEMTIME, S_FALSE, S_OK, VARIANT_BOOL};
#[cfg(target_os = "windows")]
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
#[cfg(target_os = "windows")]
use windows::Win32::System::Variant::VariantTimeToSystemTime;
#[cfg(target_os = "windows")]
use windows::Win32::System::TaskScheduler::{
    IComHandlerAction, IExecAction, IRegisteredTask, ITaskFolder, ITaskService, TaskScheduler,
    TASK_ACTION_COM_HANDLER, TASK_ACTION_EXEC, TASK_ACTION_TYPE, TASK_ENUM_HIDDEN,
    TASK_STATE_DISABLED, TASK_STATE_QUEUED, TASK_STATE_READY, TASK_STATE_RUNNING,
    TASK_STATE_UNKNOWN, TASK_TRIGGER_BOOT, TASK_TRIGGER_CUSTOM_TRIGGER_01, TASK_TRIGGER_DAILY,
    TASK_TRIGGER_EVENT, TASK_TRIGGER_IDLE, TASK_TRIGGER_LOGON, TASK_TRIGGER_MONTHLY,
    TASK_TRIGGER_MONTHLYDOW, TASK_TRIGGER_REGISTRATION, TASK_TRIGGER_SESSION_STATE_CHANGE,
    TASK_TRIGGER_TIME, TASK_TRIGGER_TYPE2, TASK_TRIGGER_WEEKLY,
};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledTaskItem {
    pub task_name: String,
    pub task_path: String,
    pub state: String,
    pub enabled: bool,
    pub trigger_type: String,
    pub author: String,
    pub last_run_time: Option<String>,
    pub next_run_time: Option<String>,
    pub action_summary: String,
}

fn escape_ps_param(s: &str) -> String {
    s.replace('\'', "''")
}

pub fn normalize_task_path(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.is_empty() || trimmed == "\\" {
        return "\\".to_string();
    }
    let with_lead = if trimmed.starts_with('\\') {
        trimmed.to_string()
    } else {
        format!("\\{}", trimmed)
    };
    if with_lead.ends_with('\\') {
        with_lead
    } else {
        format!("{}\\", with_lead)
    }
}

pub fn get_scheduled_tasks(runner: &dyn CommandRunner) -> Result<Vec<ScheduledTaskItem>, AppError> {
    if runner.is_dry_run() {
        return Ok(get_mock_scheduled_tasks());
    }

    #[cfg(target_os = "windows")]
    {
        if runner.is_native_enabled() {
            match get_scheduled_tasks_native() {
                Ok(tasks) => return Ok(tasks),
                Err(err) => {
                    log::warn!(
                        "[Scheduler] Native COM ITaskService query failed ({}), falling back to PowerShell",
                        err
                    );
                }
            }
        }

        let script = r#"
$sched = New-Object -ComObject Schedule.Service
$sched.Connect()
$stateNames = @{ 0 = "Unknown"; 1 = "Disabled"; 2 = "Queued"; 3 = "Ready"; 4 = "Running" }
$results = [System.Collections.Generic.List[object]]::new()

function Collect-Tasks($folder) {
    foreach ($t in $folder.GetTasks(1)) {
        $def = $t.Definition
        $execAction = ($def.Actions | ForEach-Object {
            if ($_.Path) {
                if ($_.Arguments) { "$($_.Path) $($_.Arguments)" } else { $_.Path }
            } elseif ($_.ClassId) {
                "COM Handler: $($_.ClassId)"
            }
        }) -join "; "
        if ([string]::IsNullOrWhiteSpace($execAction)) {
            $execAction = "System Task Action"
        }

        $stateStr = if ($stateNames.ContainsKey([int]$t.State)) { $stateNames[[int]$t.State] } else { "Unknown" }
        $trigStr = if ($def.Triggers -and $def.Triggers.Count -gt 0) {
            ($def.Triggers | ForEach-Object { $_.Type.ToString() }) -join ", "
        } else {
            "Manual / Event"
        }

        $taskFolder = $folder.Path
        if (-not $taskFolder.EndsWith("\")) { $taskFolder += "\" }

        $author = if ($def.RegistrationInfo.Author) { $def.RegistrationInfo.Author } else { "Microsoft Corporation" }
        $lastRun = if ($t.LastRunTime -and $t.LastRunTime.Year -gt 2000) { $t.LastRunTime.ToString("yyyy-MM-dd HH:mm:ss") } else { $null }
        $nextRun = if ($t.NextRunTime -and $t.NextRunTime.Year -gt 2000) { $t.NextRunTime.ToString("yyyy-MM-dd HH:mm:ss") } else { $null }

        $results.Add([PSCustomObject]@{
            taskName = $t.Name
            taskPath = $taskFolder
            state = $stateStr
            enabled = ($t.Enabled -and $stateStr -ne "Disabled")
            triggerType = if ($trigStr) { $trigStr } else { "Event" }
            author = $author
            lastRunTime = $lastRun
            nextRunTime = $nextRun
            actionSummary = $execAction
        })
    }
    foreach ($sub in $folder.GetFolders(0)) {
        Collect-Tasks $sub
    }
}

Collect-Tasks $sched.GetFolder("\")
if ($results.Count -eq 0) {
    "[]"
} else {
    $results | ConvertTo-Json -Compress
}
"#;
        let output = runner.run_powershell(script).map_err(AppError::Execution)?;
        if output.exit_code == 0 {
            let stdout = output.stdout.trim();
            if stdout.is_empty() || stdout == "[]" {
                return Ok(Vec::new());
            }
            parse_scheduled_tasks_json(stdout)
        } else {
            Err(AppError::Execution(format!(
                "Failed to get scheduled tasks via PowerShell (exit code {}): {}",
                output.exit_code, output.stderr
            )))
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err(AppError::Execution(
            "Scheduled tasks query is only supported on Windows".to_string(),
        ))
    }
}

pub fn parse_scheduled_tasks_json(json_str: &str) -> Result<Vec<ScheduledTaskItem>, AppError> {
    let trimmed = json_str.trim();
    if trimmed.starts_with('[') {
        serde_json::from_str::<Vec<ScheduledTaskItem>>(trimmed).map_err(|e| {
            AppError::Execution(format!("Failed to parse scheduled tasks array: {}", e))
        })
    } else {
        let single = serde_json::from_str::<ScheduledTaskItem>(trimmed).map_err(|e| {
            AppError::Execution(format!("Failed to parse single scheduled task: {}", e))
        })?;
        Ok(vec![single])
    }
}

pub fn toggle_scheduled_task(
    runner: &dyn CommandRunner,
    task_name: &str,
    task_path: &str,
    enable: bool,
) -> Result<ExecutionSummary, AppError> {
    let start_time = Instant::now();
    let action_id = format!("toggle_task_{}_{}", task_name, enable);
    let action_name = format!("Toggle scheduled task '{}' (enable={})", task_name, enable);
    let norm_path = normalize_task_path(task_path);

    if runner.is_dry_run() {
        return Ok(ExecutionSummary {
            success: true,
            executed_actions: vec![ExecutedAction {
                id: action_id,
                name: action_name,
                command: format!(
                    "toggle_scheduled_task --name '{}' --path '{}' --enable {}",
                    task_name, norm_path, enable
                ),
                output: CommandOutput {
                    exit_code: 0,
                    stdout: format!(
                        "[DRY-RUN] Toggled scheduled task '{}' at '{}' to enabled={}",
                        task_name, norm_path, enable
                    ),
                    stderr: String::new(),
                },
                skipped: false,
            }],
            total_duration_ms: start_time.elapsed().as_millis() as u64,
            is_dry_run: true,
        });
    }

    #[cfg(target_os = "windows")]
    {
        if runner.is_native_enabled() {
            match toggle_scheduled_task_native(task_name, &norm_path, enable) {
                Ok(cmd_desc) => {
                    return Ok(ExecutionSummary {
                        success: true,
                        executed_actions: vec![ExecutedAction {
                            id: action_id,
                            name: action_name,
                            command: cmd_desc,
                            output: CommandOutput {
                                exit_code: 0,
                                stdout: format!("SUCCESS: Toggled {} enabled={}", task_name, enable),
                                stderr: String::new(),
                            },
                            skipped: false,
                        }],
                        total_duration_ms: start_time.elapsed().as_millis() as u64,
                        is_dry_run: false,
                    });
                }
                Err(NativeTaskError::ComInitOrConnect(err)) => {
                    log::warn!(
                        "[Scheduler] COM connect failed for toggle ({}), falling back to PowerShell",
                        err
                    );
                }
                Err(NativeTaskError::AccessDenied) => {
                    return Err(AppError::Execution(format!(
                        "Failed to toggle scheduled task '{}': Access is denied. Administrator elevation is required.",
                        task_name
                    )));
                }
                Err(NativeTaskError::Operation(err)) => {
                    return Err(AppError::Execution(format!(
                        "Failed to toggle scheduled task '{}': {}",
                        task_name, err
                    )));
                }
            }
        }

        let safe_name = escape_ps_param(task_name);
        let safe_path = escape_ps_param(&norm_path);
        let verb = if enable {
            "Enable-ScheduledTask"
        } else {
            "Disable-ScheduledTask"
        };
        let script = format!(
            r#"
$ErrorActionPreference = 'Stop'
$name = '{safe_name}'
$path = '{safe_path}'
{verb} -TaskName $name -TaskPath $path
Write-Output "SUCCESS: Toggled $name enabled={enable}"
"#,
            safe_name = safe_name,
            safe_path = safe_path,
            verb = verb,
            enable = enable
        );
        let output = runner
            .run_powershell(&script)
            .map_err(AppError::Execution)?;
        let combined_output = format!("{}\n{}", output.stdout, output.stderr);
        let is_permission_denied = combined_output.contains("Access is denied")
            || combined_output.contains("PermissionDenied")
            || combined_output.contains("0x80070005")
            || combined_output.contains("UnauthorizedAccessException");

        if output.exit_code != 0 || is_permission_denied {
            let err_msg = if is_permission_denied {
                format!(
                    "Failed to toggle scheduled task '{}': Access is denied. Administrator elevation is required.",
                    task_name
                )
            } else {
                let err_detail = if !output.stderr.trim().is_empty() {
                    output.stderr.trim()
                } else {
                    output.stdout.trim()
                };
                format!(
                    "Failed to toggle scheduled task '{}': {}",
                    task_name, err_detail
                )
            };
            return Err(AppError::Execution(err_msg));
        }

        Ok(ExecutionSummary {
            success: true,
            executed_actions: vec![ExecutedAction {
                id: action_id,
                name: action_name,
                command: script,
                output,
                skipped: false,
            }],
            total_duration_ms: start_time.elapsed().as_millis() as u64,
            is_dry_run: false,
        })
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err(AppError::Execution(
            "Toggling scheduled tasks is only supported on Windows".to_string(),
        ))
    }
}

pub fn run_scheduled_task(
    runner: &dyn CommandRunner,
    task_name: &str,
    task_path: &str,
) -> Result<ExecutionSummary, AppError> {
    let start_time = Instant::now();
    let action_id = format!("run_task_{}", task_name);
    let action_name = format!("Run scheduled task '{}'", task_name);
    let norm_path = normalize_task_path(task_path);

    if runner.is_dry_run() {
        return Ok(ExecutionSummary {
            success: true,
            executed_actions: vec![ExecutedAction {
                id: action_id,
                name: action_name,
                command: format!(
                    "run_scheduled_task --name '{}' --path '{}'",
                    task_name, norm_path
                ),
                output: CommandOutput {
                    exit_code: 0,
                    stdout: format!(
                        "[DRY-RUN] Triggered task '{}' at '{}'",
                        task_name, norm_path
                    ),
                    stderr: String::new(),
                },
                skipped: false,
            }],
            total_duration_ms: start_time.elapsed().as_millis() as u64,
            is_dry_run: true,
        });
    }

    #[cfg(target_os = "windows")]
    {
        if runner.is_native_enabled() {
            match run_scheduled_task_native(task_name, &norm_path) {
                Ok(cmd_desc) => {
                    return Ok(ExecutionSummary {
                        success: true,
                        executed_actions: vec![ExecutedAction {
                            id: action_id,
                            name: action_name,
                            command: cmd_desc,
                            output: CommandOutput {
                                exit_code: 0,
                                stdout: format!("SUCCESS: Started task {}", task_name),
                                stderr: String::new(),
                            },
                            skipped: false,
                        }],
                        total_duration_ms: start_time.elapsed().as_millis() as u64,
                        is_dry_run: false,
                    });
                }
                Err(NativeTaskError::ComInitOrConnect(err)) => {
                    log::warn!(
                        "[Scheduler] COM connect failed for run ({}), falling back to PowerShell",
                        err
                    );
                }
                Err(NativeTaskError::AccessDenied) => {
                    return Err(AppError::Execution(format!(
                        "Failed to run scheduled task '{}': Access is denied. Administrator elevation is required.",
                        task_name
                    )));
                }
                Err(NativeTaskError::Operation(err)) => {
                    return Err(AppError::Execution(format!(
                        "Failed to run scheduled task '{}': {}",
                        task_name, err
                    )));
                }
            }
        }

        let safe_name = escape_ps_param(task_name);
        let safe_path = escape_ps_param(&norm_path);
        let script = format!(
            r#"
$ErrorActionPreference = 'Stop'
$name = '{safe_name}'
$path = '{safe_path}'
Start-ScheduledTask -TaskName $name -TaskPath $path
Write-Output "SUCCESS: Started task $name"
"#,
            safe_name = safe_name,
            safe_path = safe_path
        );
        let output = runner
            .run_powershell(&script)
            .map_err(AppError::Execution)?;
        let combined_output = format!("{}\n{}", output.stdout, output.stderr);
        let is_permission_denied = combined_output.contains("Access is denied")
            || combined_output.contains("PermissionDenied")
            || combined_output.contains("0x80070005")
            || combined_output.contains("UnauthorizedAccessException");

        if output.exit_code != 0 || is_permission_denied {
            let err_msg = if is_permission_denied {
                format!(
                    "Failed to run scheduled task '{}': Access is denied. Administrator elevation is required.",
                    task_name
                )
            } else {
                let err_detail = if !output.stderr.trim().is_empty() {
                    output.stderr.trim()
                } else {
                    output.stdout.trim()
                };
                format!(
                    "Failed to run scheduled task '{}': {}",
                    task_name, err_detail
                )
            };
            return Err(AppError::Execution(err_msg));
        }

        Ok(ExecutionSummary {
            success: true,
            executed_actions: vec![ExecutedAction {
                id: action_id,
                name: action_name,
                command: script,
                output,
                skipped: false,
            }],
            total_duration_ms: start_time.elapsed().as_millis() as u64,
            is_dry_run: false,
        })
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err(AppError::Execution(
            "Running scheduled tasks is only supported on Windows".to_string(),
        ))
    }
}

#[cfg(target_os = "windows")]
struct ComGuard {
    should_uninit: bool,
}

#[cfg(target_os = "windows")]
impl ComGuard {
    fn new() -> Result<Self, String> {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr == S_OK || hr == S_FALSE {
            Ok(Self { should_uninit: true })
        } else if hr == RPC_E_CHANGED_MODE {
            Ok(Self {
                should_uninit: false,
            })
        } else {
            Err(format!("CoInitializeEx failed: {:?}", hr))
        }
    }
}

#[cfg(target_os = "windows")]
impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe { CoUninitialize() };
        }
    }
}

#[cfg(target_os = "windows")]
enum NativeTaskError {
    ComInitOrConnect(String),
    AccessDenied,
    Operation(String),
}

#[cfg(target_os = "windows")]
fn is_access_denied_win_err(err: &windows::core::Error) -> bool {
    const E_ACCESSDENIED_CODE: i32 = 0x80070005u32 as i32;
    err.code().0 == E_ACCESSDENIED_CODE
}

#[cfg(target_os = "windows")]
fn connect_task_service() -> Result<(ComGuard, ITaskService), String> {
    let com = ComGuard::new()?;
    let service: ITaskService = unsafe {
        CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| format!("CoCreateInstance(TaskScheduler) failed: {:?}", e))?
    };
    let empty = VARIANT::default();
    unsafe {
        service
            .Connect(&empty, &empty, &empty, &empty)
            .map_err(|e| format!("ITaskService::Connect failed: {:?}", e))?;
    }
    Ok((com, service))
}

#[cfg(target_os = "windows")]
fn com_folder_path(norm_path: &str) -> &str {
    if norm_path == "\\" {
        "\\"
    } else {
        norm_path.trim_end_matches('\\')
    }
}

#[cfg(target_os = "windows")]
fn ole_date_to_string(ole_date: f64) -> Option<String> {
    if ole_date <= 0.0 || !ole_date.is_finite() {
        return None;
    }
    let mut st = SYSTEMTIME::default();
    let ok = unsafe { VariantTimeToSystemTime(ole_date, &mut st) };
    if ok != 0 && st.wYear > 2000 {
        Some(format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
        ))
    } else {
        None
    }
}

#[cfg(target_os = "windows")]
fn trigger_type_name(ttype: TASK_TRIGGER_TYPE2) -> &'static str {
    match ttype {
        TASK_TRIGGER_EVENT => "Event",
        TASK_TRIGGER_TIME => "Time",
        TASK_TRIGGER_DAILY => "Daily",
        TASK_TRIGGER_WEEKLY => "Weekly",
        TASK_TRIGGER_MONTHLY => "Monthly",
        TASK_TRIGGER_MONTHLYDOW => "MonthlyDOW",
        TASK_TRIGGER_IDLE => "Idle",
        TASK_TRIGGER_REGISTRATION => "Registration",
        TASK_TRIGGER_BOOT => "Boot",
        TASK_TRIGGER_LOGON => "Logon",
        TASK_TRIGGER_SESSION_STATE_CHANGE => "SessionStateChange",
        TASK_TRIGGER_CUSTOM_TRIGGER_01 => "Custom",
        _ => "Event",
    }
}

#[cfg(target_os = "windows")]
fn extract_task_metadata(task: &IRegisteredTask) -> (String, String, String) {
    let mut action_parts: Vec<String> = Vec::new();
    let mut trigger_parts: Vec<String> = Vec::new();
    let mut author = "Microsoft Corporation".to_string();

    if let Ok(def) = unsafe { task.Definition() } {
        if let Ok(actions) = unsafe { def.Actions() } {
            let mut count = 0i32;
            if unsafe { actions.Count(&mut count) }.is_ok() {
                for idx in 1..=count {
                    if let Ok(action) = unsafe { actions.get_Item(idx) } {
                        let mut atype = TASK_ACTION_TYPE::default();
                        if unsafe { action.Type(&mut atype) }.is_ok() {
                            if atype == TASK_ACTION_EXEC {
                                if let Ok(exec) = action.cast::<IExecAction>() {
                                    let mut path_bstr = BSTR::default();
                                    let mut args_bstr = BSTR::default();
                                    let _ = unsafe { exec.Path(&mut path_bstr) };
                                    let _ = unsafe { exec.Arguments(&mut args_bstr) };
                                    let path_str = path_bstr.to_string();
                                    let args_str = args_bstr.to_string();
                                    if !path_str.is_empty() {
                                        if args_str.is_empty() {
                                            action_parts.push(path_str);
                                        } else {
                                            action_parts.push(format!("{} {}", path_str, args_str));
                                        }
                                    }
                                }
                            } else if atype == TASK_ACTION_COM_HANDLER {
                                if let Ok(com_handler) = action.cast::<IComHandlerAction>() {
                                    let mut clsid_bstr = BSTR::default();
                                    let _ = unsafe { com_handler.ClassId(&mut clsid_bstr) };
                                    let clsid = clsid_bstr.to_string();
                                    if !clsid.is_empty() {
                                        action_parts.push(format!("COM Handler: {}", clsid));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        if let Ok(triggers) = unsafe { def.Triggers() } {
            let mut count = 0i32;
            if unsafe { triggers.Count(&mut count) }.is_ok() {
                for idx in 1..=count {
                    if let Ok(trigger) = unsafe { triggers.get_Item(idx) } {
                        let mut ttype = TASK_TRIGGER_TYPE2::default();
                        if unsafe { trigger.Type(&mut ttype) }.is_ok() {
                            trigger_parts.push(trigger_type_name(ttype).to_string());
                        }
                    }
                }
            }
        }

        if let Ok(reg_info) = unsafe { def.RegistrationInfo() } {
            let mut author_bstr = BSTR::default();
            if unsafe { reg_info.Author(&mut author_bstr) }.is_ok() {
                let s = author_bstr.to_string();
                if !s.trim().is_empty() {
                    author = s;
                }
            }
        }
    }

    let action_summary = {
        let joined = action_parts.join("; ");
        if joined.trim().is_empty() {
            "System Task Action".to_string()
        } else {
            joined
        }
    };
    let trigger_type = if trigger_parts.is_empty() {
        "Manual / Event".to_string()
    } else {
        trigger_parts.join(", ")
    };

    (action_summary, trigger_type, author)
}

#[cfg(target_os = "windows")]
fn collect_tasks_recursive(
    folder: &ITaskFolder,
    results: &mut Vec<ScheduledTaskItem>,
) -> Result<(), String> {
    let folder_path_raw = unsafe {
        folder
            .Path()
            .map_err(|e| format!("ITaskFolder::Path failed: {:?}", e))?
            .to_string()
    };
    let task_path = normalize_task_path(&folder_path_raw);

    if let Ok(tasks) = unsafe { folder.GetTasks(TASK_ENUM_HIDDEN.0 as i32) } {
        let count = unsafe { tasks.Count() }.unwrap_or(0);
        for i in 1..=count {
            let idx = VARIANT::from(i);
            if let Ok(task) = unsafe { tasks.get_Item(&idx) } {
                let task_name = unsafe { task.Name() }
                    .map(|b| b.to_string())
                    .unwrap_or_default();
                if task_name.is_empty() {
                    continue;
                }

                let state = match unsafe { task.State() }.unwrap_or(TASK_STATE_UNKNOWN) {
                    TASK_STATE_DISABLED => "Disabled",
                    TASK_STATE_QUEUED => "Queued",
                    TASK_STATE_READY => "Ready",
                    TASK_STATE_RUNNING => "Running",
                    _ => "Unknown",
                }
                .to_string();

                let enabled_bool = unsafe { task.Enabled() }
                    .map(|b| b.as_bool())
                    .unwrap_or(false);
                let enabled = enabled_bool && state != "Disabled";

                let (action_summary, trigger_type, author) = extract_task_metadata(&task);
                let last_run_time = unsafe { task.LastRunTime() }
                    .ok()
                    .and_then(ole_date_to_string);
                let next_run_time = unsafe { task.NextRunTime() }
                    .ok()
                    .and_then(ole_date_to_string);

                results.push(ScheduledTaskItem {
                    task_name,
                    task_path: task_path.clone(),
                    state,
                    enabled,
                    trigger_type,
                    author,
                    last_run_time,
                    next_run_time,
                    action_summary,
                });
            }
        }
    }

    if let Ok(subfolders) = unsafe { folder.GetFolders(0) } {
        let count = unsafe { subfolders.Count() }.unwrap_or(0);
        for i in 1..=count {
            let idx = VARIANT::from(i);
            if let Ok(sub) = unsafe { subfolders.get_Item(&idx) } {
                let _ = collect_tasks_recursive(&sub, results);
            }
        }
    }

    Ok(())
}

#[cfg(target_os = "windows")]
fn get_scheduled_tasks_native() -> Result<Vec<ScheduledTaskItem>, String> {
    let (_com, service) = connect_task_service()?;
    let root = unsafe {
        service
            .GetFolder(&BSTR::from("\\"))
            .map_err(|e| format!("ITaskService::GetFolder('\\') failed: {:?}", e))?
    };
    let mut results = Vec::new();
    collect_tasks_recursive(&root, &mut results)?;
    Ok(results)
}

#[cfg(target_os = "windows")]
fn toggle_scheduled_task_native(
    task_name: &str,
    norm_path: &str,
    enable: bool,
) -> Result<String, NativeTaskError> {
    let (_com, service) = connect_task_service().map_err(NativeTaskError::ComInitOrConnect)?;
    let folder_str = com_folder_path(norm_path);
    let folder = unsafe {
        service
            .GetFolder(&BSTR::from(folder_str))
            .map_err(|e| {
                if is_access_denied_win_err(&e) {
                    NativeTaskError::AccessDenied
                } else {
                    NativeTaskError::Operation(format!("GetFolder('{}') failed: {:?}", folder_str, e))
                }
            })?
    };
    let task = unsafe {
        folder.GetTask(&BSTR::from(task_name)).map_err(|e| {
            if is_access_denied_win_err(&e) {
                NativeTaskError::AccessDenied
            } else {
                NativeTaskError::Operation(format!("GetTask('{}') failed: {:?}", task_name, e))
            }
        })?
    };
    unsafe {
        task.SetEnabled(VARIANT_BOOL::from(enable)).map_err(|e| {
            if is_access_denied_win_err(&e) {
                NativeTaskError::AccessDenied
            } else {
                NativeTaskError::Operation(format!("SetEnabled({}) failed: {:?}", enable, e))
            }
        })?;
    }
    Ok(format!(
        "COM IRegisteredTask::SetEnabled({}, '{}{}')",
        enable, norm_path, task_name
    ))
}

#[cfg(target_os = "windows")]
fn run_scheduled_task_native(task_name: &str, norm_path: &str) -> Result<String, NativeTaskError> {
    let (_com, service) = connect_task_service().map_err(NativeTaskError::ComInitOrConnect)?;
    let folder_str = com_folder_path(norm_path);
    let folder = unsafe {
        service
            .GetFolder(&BSTR::from(folder_str))
            .map_err(|e| {
                if is_access_denied_win_err(&e) {
                    NativeTaskError::AccessDenied
                } else {
                    NativeTaskError::Operation(format!("GetFolder('{}') failed: {:?}", folder_str, e))
                }
            })?
    };
    let task = unsafe {
        folder.GetTask(&BSTR::from(task_name)).map_err(|e| {
            if is_access_denied_win_err(&e) {
                NativeTaskError::AccessDenied
            } else {
                NativeTaskError::Operation(format!("GetTask('{}') failed: {:?}", task_name, e))
            }
        })?
    };
    unsafe {
        task.Run(&VARIANT::default()).map_err(|e| {
            if is_access_denied_win_err(&e) {
                NativeTaskError::AccessDenied
            } else {
                NativeTaskError::Operation(format!("Run() failed: {:?}", e))
            }
        })?;
    }
    Ok(format!(
        "COM IRegisteredTask::Run('{}{}')",
        norm_path, task_name
    ))
}

fn get_mock_scheduled_tasks() -> Vec<ScheduledTaskItem> {
    vec![
        ScheduledTaskItem {
            task_name: "Consolidator".to_string(),
            task_path: r"\Microsoft\Windows\Customer Experience Improvement Program\".to_string(),
            state: "Ready".to_string(),
            enabled: true,
            trigger_type: "Daily at 03:00".to_string(),
            author: "Microsoft Corporation".to_string(),
            last_run_time: Some("2026-07-27 03:00:00".to_string()),
            next_run_time: Some("2026-07-28 03:00:00".to_string()),
            action_summary: r"%SystemRoot%\System32\wsqmcons.exe".to_string(),
        },
        ScheduledTaskItem {
            task_name: "ProgramDataUpdater".to_string(),
            task_path: r"\Microsoft\Windows\Application Experience\".to_string(),
            state: "Disabled".to_string(),
            enabled: false,
            trigger_type: "Logon / Daily".to_string(),
            author: "Microsoft Corporation".to_string(),
            last_run_time: Some("2026-07-25 12:00:00".to_string()),
            next_run_time: None,
            action_summary: r"%SystemRoot%\System32\compattelrunner.exe".to_string(),
        },
        ScheduledTaskItem {
            task_name: "GoogleUpdateTaskMachineCore".to_string(),
            task_path: r"\".to_string(),
            state: "Ready".to_string(),
            enabled: true,
            trigger_type: "At system startup".to_string(),
            author: "Google LLC".to_string(),
            last_run_time: Some("2026-07-27 08:15:00".to_string()),
            next_run_time: Some("2026-07-27 09:15:00".to_string()),
            action_summary: r"C:\Program Files (x86)\Google\Update\GoogleUpdate.exe /c".to_string(),
        },
        ScheduledTaskItem {
            task_name: "Adobe Acrobat Update Task".to_string(),
            task_path: r"\".to_string(),
            state: "Ready".to_string(),
            enabled: true,
            trigger_type: "Daily at 10:00".to_string(),
            author: "Adobe Inc.".to_string(),
            last_run_time: Some("2026-07-27 10:00:00".to_string()),
            next_run_time: Some("2026-07-28 10:00:00".to_string()),
            action_summary: r"C:\Program Files (x86)\Common Files\Adobe\ARM\1.0\AdobeARM.exe"
                .to_string(),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::DryRunRunner;

    #[test]
    fn test_normalize_task_path_variations() {
        assert_eq!(normalize_task_path(""), "\\");
        assert_eq!(normalize_task_path("\\"), "\\");
        assert_eq!(
            normalize_task_path("Microsoft\\Windows"),
            "\\Microsoft\\Windows\\"
        );
        assert_eq!(
            normalize_task_path("\\Microsoft\\Windows\\"),
            "\\Microsoft\\Windows\\"
        );
        assert_eq!(normalize_task_path("  \\Test\\  "), "\\Test\\");
    }

    #[test]
    fn test_get_scheduled_tasks_dry_run() {
        let runner = DryRunRunner::new();
        let tasks = get_scheduled_tasks(&runner).expect("Dry run should return mock tasks");
        assert_eq!(tasks.len(), 4);
        assert_eq!(tasks[0].task_name, "Consolidator");
        assert!(!tasks[1].enabled);
    }

    #[test]
    fn test_toggle_scheduled_task_dry_run() {
        let runner = DryRunRunner::new();
        let summary = toggle_scheduled_task(&runner, "Consolidator", r"\Microsoft\", false)
            .expect("Toggle dry run should succeed");
        assert!(summary.success);
        assert!(summary.is_dry_run);
        assert_eq!(summary.executed_actions.len(), 1);
        assert!(summary.executed_actions[0]
            .output
            .stdout
            .contains("[DRY-RUN]"));
    }

    #[test]
    fn test_run_scheduled_task_dry_run() {
        let runner = DryRunRunner::new();
        let summary = run_scheduled_task(&runner, "Consolidator", r"\Microsoft\")
            .expect("Run dry run should succeed");
        assert!(summary.success);
        assert!(summary.is_dry_run);
        assert_eq!(summary.executed_actions.len(), 1);
        assert!(summary.executed_actions[0]
            .output
            .stdout
            .contains("[DRY-RUN]"));
    }

    #[test]
    fn test_parse_scheduled_tasks_json() {
        let json_str = r#"[
            {
                "taskName": "TestTask",
                "taskPath": "\\Test\\",
                "state": "Ready",
                "enabled": true,
                "triggerType": "Daily",
                "author": "Test Author",
                "lastRunTime": "2026-07-27 12:00:00",
                "nextRunTime": null,
                "actionSummary": "C:\\test.exe"
            }
        ]"#;
        let tasks = parse_scheduled_tasks_json(json_str).expect("Parsing should succeed");
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].task_name, "TestTask");
    }

    #[test]
    fn test_parse_scheduled_tasks_json_null_dates() {
        let json_str = r#"[
            {
                "taskName": "TestNullDates",
                "taskPath": "\\Microsoft\\Windows\\",
                "state": "Ready",
                "enabled": true,
                "triggerType": "Event",
                "author": "Microsoft Corporation",
                "lastRunTime": null,
                "nextRunTime": null,
                "actionSummary": "System Task Action"
            }
        ]"#;
        let tasks =
            parse_scheduled_tasks_json(json_str).expect("Parsing null dates should succeed");
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].task_name, "TestNullDates");
        assert_eq!(tasks[0].last_run_time, None);
        assert_eq!(tasks[0].next_run_time, None);
    }

    #[test]
    fn test_parse_scheduled_tasks_json_empty_and_single() {
        let single_json = r#"{
            "taskName": "SingleTask",
            "taskPath": "\\",
            "state": "Disabled",
            "enabled": false,
            "triggerType": "Manual",
            "author": "User",
            "lastRunTime": "2026-07-27 10:00:00",
            "nextRunTime": null,
            "actionSummary": "C:\\cmd.exe"
        }"#;
        let tasks = parse_scheduled_tasks_json(single_json)
            .expect("Single object JSON parse should succeed");
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].task_name, "SingleTask");
        assert!(!tasks[0].enabled);

        let empty_json = "[]";
        let empty_tasks =
            parse_scheduled_tasks_json(empty_json).expect("Empty array parse should succeed");
        assert_eq!(empty_tasks.len(), 0);
    }

    #[test]
    fn test_parse_scheduled_tasks_json_with_leading_whitespace() {
        let json_str = "\r\n  [\r\n    {\r\n      \"taskName\": \"Test\",\r\n      \"taskPath\": \"\\\\\",\r\n      \"state\": \"Ready\",\r\n      \"enabled\": true,\r\n      \"triggerType\": \"Daily\",\r\n      \"author\": \"Test\",\r\n      \"lastRunTime\": null,\r\n      \"nextRunTime\": null,\r\n      \"actionSummary\": \"test.exe\"\r\n    }\r\n  ]\r\n";
        let tasks = parse_scheduled_tasks_json(json_str)
            .expect("Parsing with leading whitespace should succeed");
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].task_name, "Test");
    }

    #[test]
    fn test_toggle_scheduled_task_path_normalization() {
        let runner = DryRunRunner::new();
        let summary = toggle_scheduled_task(&runner, "Consolidator", "Microsoft\\Windows", false)
            .expect("Toggle dry run with unnormalized path should succeed");
        assert!(summary.success);
        assert_eq!(
            summary.executed_actions[0].command,
            "toggle_scheduled_task --name 'Consolidator' --path '\\Microsoft\\Windows\\' --enable false"
        );
        assert!(summary.executed_actions[0]
            .output
            .stdout
            .contains(r"'\Microsoft\Windows\'"));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn test_get_scheduled_tasks_native_com_real_runner() {
        let runner = crate::runner::RealRunner::new();
        let tasks = get_scheduled_tasks(&runner).expect("Native COM scheduled tasks query should succeed");
        assert!(!tasks.is_empty(), "Expected Windows scheduled tasks via COM ITaskService");
        for t in &tasks {
            assert!(!t.task_name.is_empty());
            assert!(t.task_path.starts_with('\\') && t.task_path.ends_with('\\'));
            assert!(!t.action_summary.is_empty());
        }
    }
}
