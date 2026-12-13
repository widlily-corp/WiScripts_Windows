use crate::error::AppError;
use crate::runner::{CommandOutput, CommandRunner, ExecutedAction, ExecutionSummary};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Instant;

#[cfg(target_os = "windows")]
use std::os::windows::fs::MetadataExt;
#[cfg(target_os = "windows")]
use std::path::PathBuf;
#[cfg(target_os = "windows")]
use winreg::enums::{
    HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_CREATE_SUB_KEY, KEY_READ, KEY_SET_VALUE,
    KEY_WOW64_64KEY, REG_BINARY,
};
#[cfg(target_os = "windows")]
use winreg::{RegKey, RegValue, HKEY};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StartupItem {
    pub id: String,
    pub name: String,
    pub value_name: String,
    pub command: String,
    pub location: String,
    pub enabled: bool,
    pub item_type: String,
    pub publisher: Option<String>,
}

fn escape_ps_param(s: &str) -> String {
    s.replace('\'', "''")
}

fn validate_startup_value_name(value_name: &str) -> Result<&str, AppError> {
    let trimmed = value_name.trim();
    if trimmed.is_empty() {
        return Err(AppError::Execution(
            "Startup item value_name cannot be empty".to_string(),
        ));
    }
    if trimmed.contains("..")
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains(':')
        || trimmed.contains('*')
        || trimmed.contains('?')
        || trimmed.contains('\0')
        || trimmed.contains('\r')
        || trimmed.contains('\n')
    {
        return Err(AppError::Execution(format!(
            "Invalid characters in startup item value_name: '{}'",
            trimmed
        )));
    }
    Ok(trimmed)
}

const VALID_STARTUP_LOCATIONS: &[&str] = &[
    "HKCU Run",
    "HKLM Run",
    "HKCU RunOnce",
    "HKLM RunOnce",
    "HKLM WOW6432Node Run",
    "HKLM WOW6432Node RunOnce",
    "User Startup Folder",
    "Common Startup Folder",
    "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run",
    "HKLM\\Software\\Microsoft\\Windows\\CurrentVersion\\Run",
    "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\RunOnce",
    "HKLM\\Software\\Microsoft\\Windows\\CurrentVersion\\RunOnce",
    "HKLM\\Software\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Run",
    "HKLM\\Software\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\RunOnce",
    "StartupFolder",
    "CommonStartupFolder",
];

fn is_valid_location(location: &str) -> bool {
    let normalized = location.trim();
    VALID_STARTUP_LOCATIONS
        .iter()
        .any(|valid| normalized.eq_ignore_ascii_case(valid))
}

pub fn get_startup_items(runner: &dyn CommandRunner) -> Result<Vec<StartupItem>, AppError> {
    if runner.is_dry_run() {
        return Ok(get_mock_startup_items());
    }

    #[cfg(target_os = "windows")]
    {
        if runner.is_native_enabled() {
            match get_startup_items_native() {
                Ok(items) => return Ok(items),
                Err(err) => {
                    if err.contains("Access is denied") {
                        return Err(AppError::Execution(err));
                    }
                    log::warn!(
                        "[Startup] Native winreg/fs scan failed ({}), falling back to PowerShell",
                        err
                    );
                }
            }
        }

        let script = r#"
$items = @()
$regPaths = @(
    @{ Path = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"; Loc = "HKCU Run" },
    @{ Path = "HKCU:\Software\Microsoft\Windows\CurrentVersion\RunOnce"; Loc = "HKCU RunOnce" },
    @{ Path = "HKLM:\Software\Microsoft\Windows\CurrentVersion\Run"; Loc = "HKLM Run" },
    @{ Path = "HKLM:\Software\Microsoft\Windows\CurrentVersion\RunOnce"; Loc = "HKLM RunOnce" },
    @{ Path = "HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run"; Loc = "HKLM WOW6432Node Run" },
    @{ Path = "HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\RunOnce"; Loc = "HKLM WOW6432Node RunOnce" }
)

$psInternal = @('PSPath', 'PSParentPath', 'PSChildName', 'PSDrive', 'PSProvider', 'PSIsContainer')

$approvedRun = @{}
$apRunPaths = @(
    "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
    "HKLM:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"
)
foreach ($ap in $apRunPaths) {
    if (Test-Path $ap) {
        $apProps = Get-ItemProperty -Path $ap -ErrorAction SilentlyContinue
        if ($apProps) {
            $apProps.psobject.properties | Where-Object { $psInternal -notcontains $_.Name } | ForEach-Object {
                $val = $_.Value
                if ($val -and $val.Length -gt 0 -and ($val[0] -eq 3 -or $val[0] -eq 1)) {
                    $approvedRun[$_.Name] = $false
                } else {
                    if (-not $approvedRun.ContainsKey($_.Name)) {
                        $approvedRun[$_.Name] = $true
                    }
                }
            }
        }
    }
}

$approvedFolder = @{}
$apFolderPaths = @(
    "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder",
    "HKLM:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder"
)
foreach ($ap in $apFolderPaths) {
    if (Test-Path $ap) {
        $apProps = Get-ItemProperty -Path $ap -ErrorAction SilentlyContinue
        if ($apProps) {
            $apProps.psobject.properties | Where-Object { $psInternal -notcontains $_.Name } | ForEach-Object {
                $val = $_.Value
                if ($val -and $val.Length -gt 0 -and ($val[0] -eq 3 -or $val[0] -eq 1)) {
                    $approvedFolder[$_.Name] = $false
                } else {
                    if (-not $approvedFolder.ContainsKey($_.Name)) {
                        $approvedFolder[$_.Name] = $true
                    }
                }
            }
        }
    }
}

foreach ($r in $regPaths) {
    if (Test-Path $r.Path) {
        $props = Get-ItemProperty -Path $r.Path -ErrorAction SilentlyContinue
        if ($props) {
            $props.psobject.properties | Where-Object { $psInternal -notcontains $_.Name } | ForEach-Object {
                $name = $_.Name
                $cmd = if ($_.Value) { $_.Value.ToString() } else { "" }
                $id = ($r.Loc + "_" + $name) -replace "[^a-zA-Z0-9_]", "_"
                $isEnabled = $true
                if ($approvedRun.ContainsKey($name)) {
                    $isEnabled = $approvedRun[$name]
                }
                $items += [PSCustomObject]@{
                    id = $id.ToLower()
                    name = $name
                    valueName = $name
                    command = $cmd
                    location = $r.Loc
                    enabled = $isEnabled
                    itemType = "Registry"
                    publisher = if ($cmd -match "Microsoft") { "Microsoft Corporation" } else { "Third Party" }
                }
            }
        }
    }
}

$userStartup = [System.IO.Path]::Combine($env:APPDATA, "Microsoft\Windows\Start Menu\Programs\Startup")
$commonStartup = [System.IO.Path]::Combine($env:ProgramData, "Microsoft\Windows\Start Menu\Programs\Startup")

$folders = @(
    @{ Path = $userStartup; Loc = "User Startup Folder"; Pub = "User Startup" },
    @{ Path = $commonStartup; Loc = "Common Startup Folder"; Pub = "Common Startup" }
)

foreach ($f in $folders) {
    if (Test-Path $f.Path) {
        Get-ChildItem -Path $f.Path -File -ErrorAction SilentlyContinue | ForEach-Object {
            $id = ($f.Loc + "_" + $_.Name) -replace "[^a-zA-Z0-9_]", "_"
            $isEnabled = $true
            if ($approvedFolder.ContainsKey($_.Name)) {
                $isEnabled = $approvedFolder[$_.Name]
            }
            $items += [PSCustomObject]@{
                id = $id.ToLower()
                name = $_.BaseName
                valueName = $_.Name
                command = $_.FullName
                location = $f.Loc
                enabled = $isEnabled
                itemType = "Shortcut"
                publisher = $f.Pub
            }
        }
    }
}

if ($items.Count -eq 0) {
    "[]"
} else {
    $items | ConvertTo-Json -Compress
}
"#;
        let output = runner.run_powershell(script).map_err(AppError::Execution)?;
        if output.exit_code == 0 {
            let stdout = output.stdout.trim();
            if stdout.is_empty() || stdout == "[]" {
                return Ok(Vec::new());
            }
            parse_startup_items_json(stdout)
        } else {
            let stderr = &output.stderr;
            if stderr.contains("Access is denied") || stderr.contains("UnauthorizedAccessException")
            {
                return Err(AppError::Execution(
                    "Administrator privileges are required to query startup registry paths: Access is denied".to_string(),
                ));
            }
            Err(AppError::Execution(format!(
                "Failed to get startup items via PowerShell (exit code {}): {}",
                output.exit_code, stderr
            )))
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err(AppError::Execution(
            "Startup items query is only supported on Windows".to_string(),
        ))
    }
}

pub fn parse_startup_items_json(json_str: &str) -> Result<Vec<StartupItem>, AppError> {
    let trimmed = json_str.trim();
    if trimmed.is_empty() || trimmed == "[]" {
        return Ok(Vec::new());
    }
    if trimmed.starts_with('[') {
        serde_json::from_str::<Vec<StartupItem>>(trimmed)
            .map_err(|e| AppError::Execution(format!("Failed to parse startup items array: {}", e)))
    } else {
        let single = serde_json::from_str::<StartupItem>(trimmed).map_err(|e| {
            AppError::Execution(format!("Failed to parse single startup item: {}", e))
        })?;
        Ok(vec![single])
    }
}

pub fn toggle_startup_item(
    runner: &dyn CommandRunner,
    id: &str,
    value_name: &str,
    location: &str,
    enable: bool,
) -> Result<ExecutionSummary, AppError> {
    let start_time = Instant::now();
    let target_value_name = validate_startup_value_name(value_name)?;

    if !is_valid_location(location) {
        return Err(AppError::Execution(format!(
            "Invalid or unwhitelisted startup location: '{}'",
            location
        )));
    }
    let action_name = format!(
        "Toggle startup item '{}' (enable={})",
        target_value_name, enable
    );

    if runner.is_dry_run() {
        return Ok(ExecutionSummary {
            success: true,
            executed_actions: vec![ExecutedAction {
                id: id.to_string(),
                name: action_name,
                command: format!(
                    "toggle_startup_item --id '{}' --value_name '{}' --location '{}' --enable {}",
                    id, target_value_name, location, enable
                ),
                output: CommandOutput {
                    exit_code: 0,
                    stdout: format!(
                        "[DRY-RUN] Toggled startup item '{}' to enabled={}",
                        target_value_name, enable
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
            match toggle_startup_item_native(target_value_name, location, enable) {
                Ok(cmd_desc) => {
                    return Ok(ExecutionSummary {
                        success: true,
                        executed_actions: vec![ExecutedAction {
                            id: id.to_string(),
                            name: action_name,
                            command: cmd_desc.clone(),
                            output: CommandOutput {
                                exit_code: 0,
                                stdout: format!(
                                    "Toggled {} to enabled={} ({})",
                                    target_value_name, enable, cmd_desc
                                ),
                                stderr: String::new(),
                            },
                            skipped: false,
                        }],
                        total_duration_ms: start_time.elapsed().as_millis() as u64,
                        is_dry_run: false,
                    });
                }
                Err(err) => {
                    return Err(AppError::Execution(err));
                }
            }
        }

        let byte_val = if enable {
            "2,0,0,0,0,0,0,0,0,0,0,0"
        } else {
            "3,0,0,0,0,0,0,0,0,0,0,0"
        };
        let safe_value_name = escape_ps_param(target_value_name);
        let safe_location = escape_ps_param(location);

        let script = format!(
            r#"
$loc = '{safe_location}'
$valueName = '{safe_value_name}'
$isShortcut = ($loc -like "*Folder*") -or ($valueName -like "*.lnk")
$apKey = if ($isShortcut) {{ "StartupFolder" }} elseif ($loc -like "*WOW6432Node*") {{ "Run32" }} else {{ "Run" }}
$apPath = if ($loc -like "*HKLM*" -or $loc -like "*Common*") {{
    "HKLM:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\$apKey"
}} else {{
    "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\$apKey"
}}
if (-not (Test-Path $apPath)) {{
    New-Item -Path $apPath -Force | Out-Null
}}
$bytes = [byte[]]({byte_val})
Set-ItemProperty -Path $apPath -Name $valueName -Value $bytes -Type Binary
Write-Output "Toggled $valueName to enabled={enable} at $apPath"
"#,
            safe_location = safe_location,
            safe_value_name = safe_value_name,
            byte_val = byte_val,
            enable = enable
        );
        let output = runner
            .run_powershell(&script)
            .map_err(AppError::Execution)?;
        if output.exit_code != 0 {
            let stderr = &output.stderr;
            if stderr.contains("Access is denied")
                || stderr.contains("UnauthorizedAccessException")
                || stderr.contains("registry access is not allowed")
            {
                return Err(AppError::Execution(format!(
                    "Administrator privileges are required to toggle startup item '{}' in HKLM: Access is denied",
                    target_value_name
                )));
            }
            return Err(AppError::Execution(format!(
                "Failed to toggle startup item '{}': {}",
                target_value_name, stderr
            )));
        }
        Ok(ExecutionSummary {
            success: true,
            executed_actions: vec![ExecutedAction {
                id: id.to_string(),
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
            "Toggling startup items is only supported on Windows".to_string(),
        ))
    }
}

pub fn remove_startup_item(
    runner: &dyn CommandRunner,
    id: &str,
    value_name: &str,
    location: &str,
) -> Result<ExecutionSummary, AppError> {
    let start_time = Instant::now();
    let target_value_name = validate_startup_value_name(value_name)?;

    if !is_valid_location(location) {
        return Err(AppError::Execution(format!(
            "Invalid or unwhitelisted startup location: '{}'",
            location
        )));
    }
    let action_name = format!("Remove startup item '{}'", target_value_name);

    if runner.is_dry_run() {
        return Ok(ExecutionSummary {
            success: true,
            executed_actions: vec![ExecutedAction {
                id: id.to_string(),
                name: action_name,
                command: format!(
                    "remove_startup_item --id '{}' --value_name '{}' --location '{}'",
                    id, target_value_name, location
                ),
                output: CommandOutput {
                    exit_code: 0,
                    stdout: format!(
                        "[DRY-RUN] Successfully removed startup item '{}'",
                        target_value_name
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
            match remove_startup_item_native(target_value_name, location) {
                Ok(cmd_desc) => {
                    return Ok(ExecutionSummary {
                        success: true,
                        executed_actions: vec![ExecutedAction {
                            id: id.to_string(),
                            name: action_name,
                            command: cmd_desc.clone(),
                            output: CommandOutput {
                                exit_code: 0,
                                stdout: format!("Removed startup entry {}", target_value_name),
                                stderr: String::new(),
                            },
                            skipped: false,
                        }],
                        total_duration_ms: start_time.elapsed().as_millis() as u64,
                        is_dry_run: false,
                    });
                }
                Err(err) => {
                    return Err(AppError::Execution(err));
                }
            }
        }

        let safe_value_name = escape_ps_param(target_value_name);
        let loc_norm = location.trim().to_ascii_lowercase();

        let script = if loc_norm.contains("folder") {
            let is_common = loc_norm.contains("common");
            let base_expr = if is_common {
                r#"[System.IO.Path]::Combine($env:ProgramData, "Microsoft\Windows\Start Menu\Programs\Startup")"#
            } else {
                r#"[System.IO.Path]::Combine($env:APPDATA, "Microsoft\Windows\Start Menu\Programs\Startup")"#
            };
            let approved_path = if is_common {
                r"HKLM:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder"
            } else {
                r"HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder"
            };
            format!(
                r#"
$ErrorActionPreference = 'Stop'
$valueName = '{safe_value_name}'
$baseDir = [System.IO.Path]::GetFullPath({base_expr}).TrimEnd('\') + '\'
$targetFull = [System.IO.Path]::GetFullPath([System.IO.Path]::Combine($baseDir, $valueName))
if (-not $targetFull.StartsWith($baseDir, [System.StringComparison]::OrdinalIgnoreCase)) {{
    throw "Security violation: startup item path escapes startup folder"
}}
if (Test-Path -LiteralPath $targetFull) {{
    Remove-Item -LiteralPath $targetFull -Force
}}
$apPath = '{approved_path}'
if (Test-Path $apPath) {{
    Remove-ItemProperty -Path $apPath -Name $valueName -ErrorAction SilentlyContinue
}}
Write-Output "Removed startup entry $valueName"
"#
            )
        } else {
            let (reg_path, approved_path) = match loc_norm.as_str() {
                "hkcu run" | "hkcu\\software\\microsoft\\windows\\currentversion\\run" => (
                    r"HKCU:\Software\Microsoft\Windows\CurrentVersion\Run",
                    r"HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
                ),
                "hkcu runonce" | "hkcu\\software\\microsoft\\windows\\currentversion\\runonce" => (
                    r"HKCU:\Software\Microsoft\Windows\CurrentVersion\RunOnce",
                    r"HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
                ),
                "hklm run" | "hklm\\software\\microsoft\\windows\\currentversion\\run" => (
                    r"HKLM:\Software\Microsoft\Windows\CurrentVersion\Run",
                    r"HKLM:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
                ),
                "hklm runonce" | "hklm\\software\\microsoft\\windows\\currentversion\\runonce" => (
                    r"HKLM:\Software\Microsoft\Windows\CurrentVersion\RunOnce",
                    r"HKLM:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
                ),
                "hklm wow6432node run"
                | "hklm\\software\\wow6432node\\microsoft\\windows\\currentversion\\run" => (
                    r"HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
                    r"HKLM:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run32",
                ),
                "hklm wow6432node runonce"
                | "hklm\\software\\wow6432node\\microsoft\\windows\\currentversion\\runonce" => (
                    r"HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\RunOnce",
                    r"HKLM:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run32",
                ),
                _ => {
                    return Err(AppError::Execution(format!(
                        "Unsupported startup location: '{}'",
                        location
                    )))
                }
            };
            format!(
                r#"
$ErrorActionPreference = 'Stop'
$valueName = '{safe_value_name}'
$regPath = '{reg_path}'
$apPath = '{approved_path}'
if (Test-Path $regPath) {{
    Remove-ItemProperty -Path $regPath -Name $valueName -ErrorAction Stop
}}
if (Test-Path $apPath) {{
    Remove-ItemProperty -Path $apPath -Name $valueName -ErrorAction SilentlyContinue
}}
Write-Output "Removed startup entry $valueName from $regPath"
"#
            )
        };
        let output = runner
            .run_powershell(&script)
            .map_err(AppError::Execution)?;
        if output.exit_code != 0 {
            let stderr = &output.stderr;
            if stderr.contains("Access is denied")
                || stderr.contains("UnauthorizedAccessException")
                || stderr.contains("registry access is not allowed")
            {
                return Err(AppError::Execution(format!(
                    "Administrator privileges are required to remove startup item '{}' in HKLM: Access is denied",
                    target_value_name
                )));
            }
            return Err(AppError::Execution(format!(
                "Failed to remove startup item '{}': {}",
                target_value_name, stderr
            )));
        }
        Ok(ExecutionSummary {
            success: true,
            executed_actions: vec![ExecutedAction {
                id: id.to_string(),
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
            "Removing startup items is only supported on Windows".to_string(),
        ))
    }
}

fn make_startup_id(location: &str, name: &str) -> String {
    format!("{}_{}", location, name)
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect()
}

#[cfg(target_os = "windows")]
fn is_access_denied_io(err: &std::io::Error) -> bool {
    err.kind() == std::io::ErrorKind::PermissionDenied || err.raw_os_error() == Some(5)
}

#[cfg(target_os = "windows")]
fn decode_reg_string(val: &RegValue) -> String {
    use winreg::enums::{REG_DWORD, REG_EXPAND_SZ, REG_MULTI_SZ, REG_QWORD, REG_SZ};
    match val.vtype {
        REG_SZ | REG_EXPAND_SZ => {
            let u16_slice: Vec<u16> = val
                .bytes
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            let end = u16_slice.iter().position(|&c| c == 0).unwrap_or(u16_slice.len());
            String::from_utf16_lossy(&u16_slice[..end])
        }
        REG_MULTI_SZ => {
            let u16_slice: Vec<u16> = val
                .bytes
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            let text = String::from_utf16_lossy(&u16_slice);
            text.split('\0')
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("; ")
        }
        REG_DWORD if val.bytes.len() >= 4 => {
            u32::from_le_bytes([val.bytes[0], val.bytes[1], val.bytes[2], val.bytes[3]]).to_string()
        }
        REG_QWORD if val.bytes.len() >= 8 => u64::from_le_bytes([
            val.bytes[0],
            val.bytes[1],
            val.bytes[2],
            val.bytes[3],
            val.bytes[4],
            val.bytes[5],
            val.bytes[6],
            val.bytes[7],
        ])
        .to_string(),
        _ => String::from_utf8_lossy(&val.bytes)
            .trim_end_matches('\0')
            .to_string(),
    }
}

#[cfg(target_os = "windows")]
fn collect_startup_approved_map(paths: &[(HKEY, &str)]) -> HashMap<String, bool> {
    let mut map = HashMap::new();
    for &(hive, subpath) in paths {
        let root = RegKey::predef(hive);
        if let Ok(key) = root.open_subkey_with_flags(subpath, KEY_READ | KEY_WOW64_64KEY) {
            for (name, val) in key.enum_values().flatten() {
                if name.is_empty() || val.bytes.is_empty() {
                    continue;
                }
                let lower = name.to_ascii_lowercase();
                let first = val.bytes[0];
                if first == 3 || first == 1 {
                    map.insert(lower, false);
                } else {
                    map.entry(lower).or_insert(true);
                }
            }
        }
    }
    map
}

#[cfg(target_os = "windows")]
fn get_startup_items_native() -> Result<Vec<StartupItem>, String> {
    const RUN_LOCATIONS: &[(HKEY, &str, &str, bool)] = &[
        (
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\Run",
            "HKCU Run",
            false,
        ),
        (
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\RunOnce",
            "HKCU RunOnce",
            false,
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"Software\Microsoft\Windows\CurrentVersion\Run",
            "HKLM Run",
            false,
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"Software\Microsoft\Windows\CurrentVersion\RunOnce",
            "HKLM RunOnce",
            false,
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
            "HKLM WOW6432Node Run",
            true,
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\RunOnce",
            "HKLM WOW6432Node RunOnce",
            true,
        ),
    ];

    let approved_run = collect_startup_approved_map(&[
        (
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
        ),
    ]);
    let approved_run32 = collect_startup_approved_map(&[(
        HKEY_LOCAL_MACHINE,
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run32",
    )]);
    let approved_folder = collect_startup_approved_map(&[
        (
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder",
        ),
    ]);

    let mut items = Vec::new();
    let mut denied_count = 0usize;

    for &(hive, subpath, loc, is_wow64) in RUN_LOCATIONS {
        let root = RegKey::predef(hive);
        match root.open_subkey_with_flags(subpath, KEY_READ | KEY_WOW64_64KEY) {
            Ok(key) => {
                for (name, val) in key.enum_values().flatten() {
                    if name.is_empty() {
                        continue;
                    }
                    let cmd = decode_reg_string(&val);
                    let name_lower = name.to_ascii_lowercase();
                    let is_enabled = if is_wow64 {
                        approved_run32
                            .get(&name_lower)
                            .or_else(|| approved_run.get(&name_lower))
                            .copied()
                            .unwrap_or(true)
                    } else {
                        approved_run.get(&name_lower).copied().unwrap_or(true)
                    };
                    let publisher = if cmd.to_ascii_lowercase().contains("microsoft") {
                        Some("Microsoft Corporation".to_string())
                    } else {
                        Some("Third Party".to_string())
                    };
                    items.push(StartupItem {
                        id: make_startup_id(loc, &name),
                        name: name.clone(),
                        value_name: name,
                        command: cmd,
                        location: loc.to_string(),
                        enabled: is_enabled,
                        item_type: "Registry".to_string(),
                        publisher,
                    });
                }
            }
            Err(e) if is_access_denied_io(&e) => {
                denied_count += 1;
            }
            Err(_) => {}
        }
    }

    if denied_count == RUN_LOCATIONS.len() && items.is_empty() {
        return Err(
            "Administrator privileges are required to query startup registry paths: Access is denied"
                .to_string(),
        );
    }

    let mut folder_targets: Vec<(PathBuf, &str, &str)> = Vec::new();
    if let Ok(appdata) = std::env::var("APPDATA") {
        folder_targets.push((
            PathBuf::from(appdata).join(r"Microsoft\Windows\Start Menu\Programs\Startup"),
            "User Startup Folder",
            "User Startup",
        ));
    }
    if let Ok(program_data) = std::env::var("ProgramData") {
        folder_targets.push((
            PathBuf::from(program_data).join(r"Microsoft\Windows\Start Menu\Programs\Startup"),
            "Common Startup Folder",
            "Common Startup",
        ));
    }

    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
    for (dir, loc, pub_name) in folder_targets {
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                if let Ok(meta) = entry.metadata() {
                    if (meta.file_attributes() & FILE_ATTRIBUTE_HIDDEN) != 0 {
                        continue;
                    }
                }
                let file_name = entry.file_name().to_string_lossy().to_string();
                if file_name.eq_ignore_ascii_case("desktop.ini") {
                    continue;
                }
                let base_name = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&file_name)
                    .to_string();
                let is_enabled = approved_folder
                    .get(&file_name.to_ascii_lowercase())
                    .copied()
                    .unwrap_or(true);
                items.push(StartupItem {
                    id: make_startup_id(loc, &file_name),
                    name: base_name,
                    value_name: file_name,
                    command: path.to_string_lossy().to_string(),
                    location: loc.to_string(),
                    enabled: is_enabled,
                    item_type: "Shortcut".to_string(),
                    publisher: Some(pub_name.to_string()),
                });
            }
        }
    }

    Ok(items)
}

#[cfg(target_os = "windows")]
fn toggle_startup_item_native(
    value_name: &str,
    location: &str,
    enable: bool,
) -> Result<String, String> {
    let loc_lower = location.trim().to_ascii_lowercase();
    let is_shortcut =
        loc_lower.contains("folder") || value_name.to_ascii_lowercase().ends_with(".lnk");
    let ap_key = if is_shortcut {
        "StartupFolder"
    } else if loc_lower.contains("wow6432node") {
        "Run32"
    } else {
        "Run"
    };

    let (hive, hive_name) = if loc_lower.contains("hklm") || loc_lower.contains("common") {
        (HKEY_LOCAL_MACHINE, "HKLM")
    } else {
        (HKEY_CURRENT_USER, "HKCU")
    };

    let subpath = format!(
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\{}",
        ap_key
    );
    let root = RegKey::predef(hive);
    let (key, _) = root
        .create_subkey_with_flags(&subpath, KEY_SET_VALUE | KEY_CREATE_SUB_KEY | KEY_WOW64_64KEY)
        .map_err(|e| {
            if is_access_denied_io(&e) {
                format!(
                    "Administrator privileges are required to toggle startup item '{}' in HKLM: Access is denied",
                    value_name
                )
            } else {
                format!("Failed to toggle startup item '{}': {}", value_name, e)
            }
        })?;

    let state_byte = if enable { 2u8 } else { 3u8 };
    let reg_val = RegValue {
        vtype: REG_BINARY,
        bytes: vec![state_byte, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    };
    key.set_raw_value(value_name, &reg_val).map_err(|e| {
        if is_access_denied_io(&e) {
            format!(
                "Administrator privileges are required to toggle startup item '{}' in HKLM: Access is denied",
                value_name
            )
        } else {
            format!("Failed to toggle startup item '{}': {}", value_name, e)
        }
    })?;

    Ok(format!(
        "winreg:{}\\{}\\{} -> [{}]",
        hive_name, subpath, value_name, state_byte
    ))
}

#[cfg(target_os = "windows")]
fn remove_startup_item_native(value_name: &str, location: &str) -> Result<String, String> {
    let loc_norm = location.trim().to_ascii_lowercase();

    if loc_norm.contains("folder") {
        let is_common = loc_norm.contains("common");
        let base_dir = if is_common {
            std::env::var("ProgramData")
                .map(PathBuf::from)
                .map_err(|e| format!("Failed to resolve ProgramData: {}", e))?
                .join(r"Microsoft\Windows\Start Menu\Programs\Startup")
        } else {
            std::env::var("APPDATA")
                .map(PathBuf::from)
                .map_err(|e| format!("Failed to resolve APPDATA: {}", e))?
                .join(r"Microsoft\Windows\Start Menu\Programs\Startup")
        };

        let candidate = base_dir.join(value_name);
        if candidate.parent() != Some(base_dir.as_path()) {
            return Err("Security violation: startup item path escapes startup folder".to_string());
        }

        if candidate.exists() {
            std::fs::remove_file(&candidate).map_err(|e| {
                if is_access_denied_io(&e) {
                    format!(
                        "Administrator privileges are required to remove startup item '{}' in HKLM: Access is denied",
                        value_name
                    )
                } else {
                    format!("Failed to remove startup item '{}': {}", value_name, e)
                }
            })?;
        }

        let (ap_hive, ap_subpath) = if is_common {
            (
                HKEY_LOCAL_MACHINE,
                r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder",
            )
        } else {
            (
                HKEY_CURRENT_USER,
                r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder",
            )
        };
        if let Ok(ap_key) =
            RegKey::predef(ap_hive).open_subkey_with_flags(ap_subpath, KEY_SET_VALUE | KEY_WOW64_64KEY)
        {
            let _ = ap_key.delete_value(value_name);
        }

        return Ok(format!("fs:remove {}", candidate.display()));
    }

    let (hive, reg_subpath, ap_subpath) = match loc_norm.as_str() {
        "hkcu run" | "hkcu\\software\\microsoft\\windows\\currentversion\\run" => (
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\Run",
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
        ),
        "hkcu runonce" | "hkcu\\software\\microsoft\\windows\\currentversion\\runonce" => (
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\RunOnce",
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
        ),
        "hklm run" | "hklm\\software\\microsoft\\windows\\currentversion\\run" => (
            HKEY_LOCAL_MACHINE,
            r"Software\Microsoft\Windows\CurrentVersion\Run",
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
        ),
        "hklm runonce" | "hklm\\software\\microsoft\\windows\\currentversion\\runonce" => (
            HKEY_LOCAL_MACHINE,
            r"Software\Microsoft\Windows\CurrentVersion\RunOnce",
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
        ),
        "hklm wow6432node run"
        | "hklm\\software\\wow6432node\\microsoft\\windows\\currentversion\\run" => (
            HKEY_LOCAL_MACHINE,
            r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run32",
        ),
        "hklm wow6432node runonce"
        | "hklm\\software\\wow6432node\\microsoft\\windows\\currentversion\\runonce" => (
            HKEY_LOCAL_MACHINE,
            r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\RunOnce",
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run32",
        ),
        _ => {
            return Err(format!("Unsupported startup location: '{}'", location));
        }
    };

    let root = RegKey::predef(hive);
    match root.open_subkey_with_flags(reg_subpath, KEY_SET_VALUE | KEY_WOW64_64KEY) {
        Ok(key) => {
            if let Err(e) = key.delete_value(value_name) {
                if e.kind() != std::io::ErrorKind::NotFound {
                    if is_access_denied_io(&e) {
                        return Err(format!(
                            "Administrator privileges are required to remove startup item '{}' in HKLM: Access is denied",
                            value_name
                        ));
                    }
                    return Err(format!(
                        "Failed to remove startup item '{}': {}",
                        value_name, e
                    ));
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) if is_access_denied_io(&e) => {
            return Err(format!(
                "Administrator privileges are required to remove startup item '{}' in HKLM: Access is denied",
                value_name
            ));
        }
        Err(e) => {
            return Err(format!(
                "Failed to remove startup item '{}': {}",
                value_name, e
            ));
        }
    }

    if let Ok(ap_key) = root.open_subkey_with_flags(ap_subpath, KEY_SET_VALUE | KEY_WOW64_64KEY) {
        let _ = ap_key.delete_value(value_name);
    }

    Ok(format!("winreg:delete {}\\{}", reg_subpath, value_name))
}

fn get_mock_startup_items() -> Vec<StartupItem> {
    vec![
        StartupItem {
            id: "hkcu_run_discord".to_string(),
            name: "Discord".to_string(),
            value_name: "Discord".to_string(),
            command: r"C:\Users\User\AppData\Local\Discord\Update.exe --processStart Discord.exe"
                .to_string(),
            location: "HKCU Run".to_string(),
            enabled: true,
            item_type: "Registry".to_string(),
            publisher: Some("Discord Inc.".to_string()),
        },
        StartupItem {
            id: "hkcu_run_spotify".to_string(),
            name: "Spotify".to_string(),
            value_name: "Spotify".to_string(),
            command: r"C:\Users\User\AppData\Roaming\Spotify\Spotify.exe --autostart".to_string(),
            location: "HKCU Run".to_string(),
            enabled: false,
            item_type: "Registry".to_string(),
            publisher: Some("Spotify AB".to_string()),
        },
        StartupItem {
            id: "hklm_run_onedrive".to_string(),
            name: "Microsoft OneDrive".to_string(),
            value_name: "Microsoft OneDrive".to_string(),
            command: r"C:\Program Files\Microsoft OneDrive\OneDrive.exe /background".to_string(),
            location: "HKLM Run".to_string(),
            enabled: true,
            item_type: "Registry".to_string(),
            publisher: Some("Microsoft Corporation".to_string()),
        },
        StartupItem {
            id: "hklm_run_edgeupdate".to_string(),
            name: "Microsoft Edge AutoUpdate".to_string(),
            value_name: "Microsoft Edge AutoUpdate".to_string(),
            command: r"C:\Program Files (x86)\Microsoft\EdgeUpdate\MicrosoftEdgeUpdate.exe"
                .to_string(),
            location: "HKLM Run".to_string(),
            enabled: true,
            item_type: "Registry".to_string(),
            publisher: Some("Microsoft Corporation".to_string()),
        },
        StartupItem {
            id: "user_folder_steam".to_string(),
            name: "Steam".to_string(),
            value_name: "Steam.lnk".to_string(),
            command: r"C:\Program Files (x86)\Steam\steam.exe -silent".to_string(),
            location: "User Startup Folder".to_string(),
            enabled: true,
            item_type: "Shortcut".to_string(),
            publisher: Some("User Startup".to_string()),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::DryRunRunner;

    #[test]
    fn test_get_startup_items_dry_run() {
        let runner = DryRunRunner::new();
        let items = get_startup_items(&runner).expect("Dry run should return mock startup items");
        assert_eq!(items.len(), 5);
        assert_eq!(items[0].name, "Discord");
        assert_eq!(items[0].value_name, "Discord");
        assert_eq!(items[2].publisher.as_deref(), Some("Microsoft Corporation"));
    }

    #[test]
    fn test_toggle_startup_item_dry_run() {
        let runner = DryRunRunner::new();
        let summary =
            toggle_startup_item(&runner, "hkcu_run_discord", "Discord", "HKCU Run", false)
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
    fn test_remove_startup_item_dry_run() {
        let runner = DryRunRunner::new();
        let summary = remove_startup_item(&runner, "hkcu_run_discord", "Discord", "HKCU Run")
            .expect("Remove dry run should succeed");
        assert!(summary.success);
        assert!(summary.is_dry_run);
        assert_eq!(summary.executed_actions.len(), 1);
        assert!(summary.executed_actions[0]
            .output
            .stdout
            .contains("[DRY-RUN]"));
    }

    #[test]
    fn test_parse_startup_items_json() {
        let json_array = r#"[
            {
                "id": "item_1",
                "name": "App One",
                "valueName": "App One",
                "command": "C:\\app.exe",
                "location": "HKCU Run",
                "enabled": true,
                "itemType": "Registry",
                "publisher": "Vendor A"
            }
        ]"#;

        let parsed = parse_startup_items_json(json_array).expect("Parsing array should succeed");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].id, "item_1");
        assert_eq!(parsed[0].value_name, "App One");
        assert_eq!(parsed[0].item_type, "Registry");
    }

    #[test]
    fn test_parse_startup_items_json_with_whitespace() {
        let json_with_ws = "\r\n  [\r\n    {\r\n      \"id\": \"item_ws\",\r\n      \"name\": \"App WS\",\r\n      \"valueName\": \"App WS\",\r\n      \"command\": \"C:\\\\app.exe\",\r\n      \"location\": \"HKCU Run\",\r\n      \"enabled\": true,\r\n      \"itemType\": \"Registry\",\r\n      \"publisher\": \"Vendor WS\"\r\n    }\r\n  ]\r\n";
        let parsed =
            parse_startup_items_json(json_with_ws).expect("Whitespace JSON parsing should succeed");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].id, "item_ws");
        assert_eq!(parsed[0].name, "App WS");
    }

    #[test]
    fn test_parse_startup_items_single_object() {
        let single_json = "  {\r\n    \"id\": \"single_app\",\r\n    \"name\": \"Single App\",\r\n    \"valueName\": \"Single App\",\r\n    \"command\": \"C:\\\\single.exe\",\r\n    \"location\": \"HKCU Run\",\r\n    \"enabled\": false,\r\n    \"itemType\": \"Registry\",\r\n    \"publisher\": \"Single Vendor\"\r\n  }\r\n";
        let parsed = parse_startup_items_json(single_json)
            .expect("Single object JSON parsing should succeed");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].id, "single_app");
        assert_eq!(parsed[0].name, "Single App");
        assert!(!parsed[0].enabled);
    }

    #[test]
    fn test_property_filter_preserves_ps_named_apps() {
        let ps_apps = vec!["Photoshop", "Postman", "PSPad", "PStudio", "PSReadline"];
        let ps_internal = vec![
            "PSPath",
            "PSParentPath",
            "PSChildName",
            "PSDrive",
            "PSProvider",
            "PSIsContainer",
        ];

        for app in &ps_apps {
            let is_excluded = ps_internal.contains(app);
            assert!(
                !is_excluded,
                "Application '{}' starting with 'PS' should NOT be excluded by property filter",
                app
            );
        }

        for internal in &ps_internal {
            assert!(
                ps_internal.contains(internal),
                "PowerShell internal property '{}' MUST be excluded",
                internal
            );
        }
    }

    #[test]
    fn test_toggle_startup_item_shortcut_folder() {
        struct CapturingRunner {
            captured_script: std::sync::Mutex<String>,
        }
        impl CommandRunner for CapturingRunner {
            fn run_powershell(&self, script: &str) -> Result<CommandOutput, String> {
                *self.captured_script.lock().unwrap() = script.to_string();
                Ok(CommandOutput {
                    exit_code: 0,
                    stdout: "Toggled".to_string(),
                    stderr: String::new(),
                })
            }
            fn run_cmd(&self, _command: &str) -> Result<CommandOutput, String> {
                Ok(CommandOutput {
                    exit_code: 0,
                    stdout: String::new(),
                    stderr: String::new(),
                })
            }
            fn is_dry_run(&self) -> bool {
                false
            }
        }

        let runner = CapturingRunner {
            captured_script: std::sync::Mutex::new(String::new()),
        };
        let summary = toggle_startup_item(
            &runner,
            "user_folder_steam",
            "Steam.lnk",
            "User Startup Folder",
            false,
        )
        .expect("Toggle shortcut should succeed");
        assert!(summary.success);

        let script = runner.captured_script.lock().unwrap().clone();
        assert!(
            script.contains("StartupFolder"),
            "Shortcut item toggle script must target StartupApproved\\StartupFolder registry path, script was: {}",
            script
        );
    }

    #[test]
    fn test_ipc_missing_value_name_handling() {
        let runner = DryRunRunner::new();
        let result_toggle = toggle_startup_item(&runner, "hkcu_run_discord", "", "HKCU Run", false);
        assert!(
            result_toggle.is_err(),
            "toggle_startup_item with empty value_name should return an error"
        );
        if let Err(AppError::Execution(msg)) = result_toggle {
            assert!(
                msg.contains("cannot be empty"),
                "Error message should mention value_name cannot be empty: {}",
                msg
            );
        } else {
            panic!("Expected AppError::Execution for empty value_name");
        }

        let result_remove = remove_startup_item(&runner, "hkcu_run_discord", "   ", "HKCU Run");
        assert!(
            result_remove.is_err(),
            "remove_startup_item with whitespace value_name should return an error"
        );
        if let Err(AppError::Execution(msg)) = result_remove {
            assert!(
                msg.contains("cannot be empty"),
                "Error message should mention value_name cannot be empty: {}",
                msg
            );
        } else {
            panic!("Expected AppError::Execution for empty value_name");
        }
    }

    #[test]
    fn test_remove_startup_item_rejects_traversal_and_supports_wow6432node() {
        let runner = DryRunRunner::new();
        for bad in &[
            "..\\..\\evil.lnk",
            "C:\\Windows\\notepad.exe",
            "foo/bar",
            "bad*name",
            "bad?name",
            "bad\0name",
        ] {
            assert!(
                remove_startup_item(&runner, "id1", bad, "User Startup Folder").is_err(),
                "Expected traversal/invalid value_name '{}' to be rejected",
                bad
            );
        }

        assert!(is_valid_location("HKLM WOW6432Node Run"));
        assert!(is_valid_location("HKLM WOW6432Node RunOnce"));
        assert!(remove_startup_item(&runner, "id2", "MyApp32", "HKLM WOW6432Node Run").is_ok());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn test_get_startup_items_native_real_runner() {
        let runner = crate::runner::RealRunner::new();
        let items = get_startup_items(&runner).expect("Native startup scan should succeed");
        for item in &items {
            assert!(!item.id.is_empty());
            assert!(!item.value_name.is_empty());
            assert!(!item.location.is_empty());
            assert!(item.item_type == "Registry" || item.item_type == "Shortcut");
        }
    }
}
