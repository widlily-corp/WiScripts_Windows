use crate::error::AppError;
use crate::odt::escape_powershell_literal;
use crate::optimization::TaskProgressPayload;
use crate::runner::{decode_bytes, CommandOutput, CommandRunner, ExecutedAction, ExecutionSummary};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tauri::Emitter;

/// Validates a winget search query against control characters and shell metacharacters.
pub fn validate_winget_query(query: &str) -> Result<&str, AppError> {
    let clean = query.trim();
    if clean.len() > 200 {
        return Err(AppError::InvalidConfig(
            "Search query exceeds maximum length of 200 characters".to_string(),
        ));
    }
    if clean.chars().any(|c| {
        c.is_control()
            || matches!(
                c,
                '"' | '\'' | '`' | '$' | ';' | '|' | '&' | '<' | '>' | '(' | ')' | '{' | '}'
            )
    }) {
        return Err(AppError::InvalidConfig(
            "Search query contains forbidden control or shell characters".to_string(),
        ));
    }
    Ok(clean)
}

/// Validates a winget package ID (e.g. `Publisher.Package-Name`).
pub fn validate_winget_package_id(package_id: &str) -> Result<&str, AppError> {
    let clean = package_id.trim();
    if clean.is_empty() {
        return Err(AppError::InvalidConfig(
            "Package ID cannot be empty".to_string(),
        ));
    }
    if clean.len() > 256 {
        return Err(AppError::InvalidConfig(
            "Package ID exceeds maximum length".to_string(),
        ));
    }
    if !clean
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
    {
        return Err(AppError::InvalidConfig(format!(
            "Package ID '{}' contains invalid characters",
            clean
        )));
    }
    Ok(clean)
}

/// Validates a UWP PackageFullName (e.g. `Microsoft.YourPhone_1.23082.128.0_x64__8wekyb3d8bbwe`).
pub fn validate_uwp_package_full_name(package_full_name: &str) -> Result<&str, AppError> {
    let clean = package_full_name.trim();
    if clean.is_empty() {
        return Err(AppError::InvalidConfig(
            "Package full name cannot be empty".to_string(),
        ));
    }
    if clean.len() > 256 {
        return Err(AppError::InvalidConfig(
            "Package full name exceeds maximum length".to_string(),
        ));
    }
    if !clean
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '~'))
    {
        return Err(AppError::InvalidConfig(format!(
            "UWP package full name '{}' contains invalid characters",
            clean
        )));
    }
    Ok(clean)
}

/// Spawns `winget.exe` directly without an intermediate PowerShell shell.
fn run_winget_direct(args: &[&str], timeout_secs: u64) -> Result<CommandOutput, String> {
    let mut cmd = Command::new("winget.exe");
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to spawn winget.exe: {}", e))?;

    let mut stdout_pipe = child
        .stdout
        .take()
        .ok_or_else(|| "Failed to capture winget stdout".to_string())?;
    let mut stderr_pipe = child
        .stderr
        .take()
        .ok_or_else(|| "Failed to capture winget stderr".to_string())?;

    let stdout_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = std::io::copy(&mut stdout_pipe, &mut buf);
        buf
    });
    let stderr_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = std::io::copy(&mut stderr_pipe, &mut buf);
        buf
    });

    let start = Instant::now();
    let timeout = Duration::from_secs(timeout_secs);

    loop {
        let child_pid = child.id();
        match child.try_wait() {
            Ok(Some(status)) => {
                let exit_code = status.code().unwrap_or(-1);
                let stdout = decode_bytes(&stdout_handle.join().unwrap_or_default());
                let stderr = decode_bytes(&stderr_handle.join().unwrap_or_default());
                return Ok(CommandOutput {
                    exit_code,
                    stdout,
                    stderr,
                });
            }
            Ok(None) => {
                if start.elapsed() >= timeout {
                    crate::script_runner::kill_process_tree(child_pid);
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = stdout_handle.join();
                    let _ = stderr_handle.join();
                    return Err(format!(
                        "winget.exe execution timed out after {} seconds",
                        timeout_secs
                    ));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => {
                crate::script_runner::kill_process_tree(child_pid);
                let _ = child.kill();
                let _ = child.wait();
                let _ = stdout_handle.join();
                let _ = stderr_handle.join();
                return Err(format!("Error waiting for winget.exe: {}", e));
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WingetPackage {
    pub id: String,
    pub name: String,
    pub version: String,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UwpAppInfo {
    pub name: String,
    pub package_full_name: String,
    pub publisher_id: String,
    pub is_framework: bool,
}

/// Searches for packages using Windows Package Manager (winget).
pub fn winget_search(
    runner: &dyn CommandRunner,
    query: &str,
) -> Result<Vec<WingetPackage>, AppError> {
    let clean_query = validate_winget_query(query)?;
    if clean_query.is_empty() {
        return Ok(Vec::new());
    }

    log::info!(
        "[PackagesEngine] Searching winget packages for query: '{}'",
        clean_query
    );

    let output = if runner.is_native_enabled() {
        run_winget_direct(
            &["search", "--query", clean_query, "--accept-source-agreements"],
            60,
        )
        .map_err(AppError::Execution)?
    } else {
        let script = format!(
            "winget search --query \"{}\" --accept-source-agreements",
            clean_query
        );
        runner
            .run_powershell(&script)
            .map_err(AppError::Execution)?
    };

    if runner.is_dry_run() || output.stdout.contains("[DRY-RUN]") {
        log::info!("[PackagesEngine] [DRY-RUN] Returning simulated Winget package search results");
        return Ok(vec![
            WingetPackage {
                id: format!("{}.Package", clean_query),
                name: format!("{} Application", clean_query),
                version: "1.0.0".to_string(),
                source: "winget".to_string(),
            },
            WingetPackage {
                id: "7zip.7zip".to_string(),
                name: "7-Zip".to_string(),
                version: "23.01".to_string(),
                source: "winget".to_string(),
            },
            WingetPackage {
                id: "Git.Git".to_string(),
                name: "Git".to_string(),
                version: "2.43.0".to_string(),
                source: "winget".to_string(),
            },
        ]);
    }

    let mut packages = Vec::new();
    let stdout = output.stdout;
    let lines: Vec<&str> = stdout.lines().collect();

    let mut past_header = false;
    for line in lines {
        let trimmed = line.trim();
        if trimmed.starts_with("---") {
            past_header = true;
            continue;
        }

        if !past_header {
            continue;
        }

        if trimmed.is_empty() {
            continue;
        }

        // Winget table columns are spaced out by whitespace.
        // We split by multiple spaces to get components.
        let parts: Vec<&str> = line.split("  ").filter(|p| !p.trim().is_empty()).collect();
        if parts.len() >= 2 {
            let name = parts[0].trim().to_string();
            let id = parts[1].trim().to_string();
            let version = if parts.len() >= 3 {
                parts[2].trim().to_string()
            } else {
                "Unknown".to_string()
            };
            let source = if parts.len() >= 4 {
                parts[3].trim().to_string()
            } else {
                "winget".to_string()
            };

            packages.push(WingetPackage {
                id,
                name,
                version,
                source,
            });
        }
    }

    log::info!(
        "[PackagesEngine] Found {} packages for query '{}'",
        packages.len(),
        clean_query
    );
    Ok(packages)
}

/// Installs a specified winget package by package ID.
pub fn winget_install(
    app: Option<&tauri::AppHandle>,
    runner: &dyn CommandRunner,
    package_id: &str,
    dry_run: bool,
) -> Result<ExecutionSummary, AppError> {
    let start_time = std::time::Instant::now();
    let clean_id = validate_winget_package_id(package_id)?;

    log::info!(
        "[PackagesEngine] Installing package: '{}' (dry_run={})",
        clean_id,
        dry_run || runner.is_dry_run()
    );

    if let Some(app_handle) = app {
        let payload = TaskProgressPayload {
            current_step: 1,
            total_steps: 1,
            message: format!("Installing package: {}", clean_id),
            is_error: false,
        };
        let _ = app_handle.emit("task-progress", &payload);
    }

    let command = format!(
        "winget install --id \"{}\" --exact --silent --accept-source-agreements --accept-package-agreements",
        clean_id
    );

    let output = if runner.is_native_enabled() && !dry_run {
        run_winget_direct(
            &[
                "install",
                "--id",
                clean_id,
                "--exact",
                "--silent",
                "--accept-source-agreements",
                "--accept-package-agreements",
            ],
            600,
        )
        .map_err(AppError::Execution)?
    } else {
        runner
            .run_powershell(&command)
            .map_err(AppError::Execution)?
    };
    let is_success = output.exit_code == 0;

    if is_success {
        if let Some(app_handle) = app {
            let payload = TaskProgressPayload {
                current_step: 1,
                total_steps: 1,
                message: format!("Successfully installed package: {}", clean_id),
                is_error: false,
            };
            let _ = app_handle.emit("task-progress", &payload);
        }
    } else {
        if let Some(app_handle) = app {
            let payload = TaskProgressPayload {
                current_step: 1,
                total_steps: 1,
                message: format!(
                    "Failed to install package: {} (exit code {})",
                    clean_id, output.exit_code
                ),
                is_error: true,
            };
            let _ = app_handle.emit("task-progress", &payload);
        }
    }

    let action = ExecutedAction {
        id: format!("winget_install_{}", clean_id),
        name: format!("Winget Install Package: {}", clean_id),
        command,
        output,
        skipped: false,
    };

    Ok(ExecutionSummary {
        success: is_success,
        executed_actions: vec![action],
        total_duration_ms: start_time.elapsed().as_millis() as u64,
        is_dry_run: runner.is_dry_run() || dry_run,
    })
}

/// Updates/Upgrades a specified winget package by package ID.
pub fn winget_update(
    app: Option<&tauri::AppHandle>,
    runner: &dyn CommandRunner,
    package_id: &str,
    dry_run: bool,
) -> Result<ExecutionSummary, AppError> {
    let start_time = std::time::Instant::now();
    let clean_id = validate_winget_package_id(package_id)?;

    log::info!(
        "[PackagesEngine] Updating package: '{}' (dry_run={})",
        clean_id,
        dry_run || runner.is_dry_run()
    );

    if let Some(app_handle) = app {
        let payload = TaskProgressPayload {
            current_step: 1,
            total_steps: 1,
            message: format!("Updating package: {}", clean_id),
            is_error: false,
        };
        let _ = app_handle.emit("task-progress", &payload);
    }

    let command = format!(
        "winget upgrade --id \"{}\" --exact --silent --accept-source-agreements --accept-package-agreements",
        clean_id
    );

    let output = if runner.is_native_enabled() && !dry_run {
        run_winget_direct(
            &[
                "upgrade",
                "--id",
                clean_id,
                "--exact",
                "--silent",
                "--accept-source-agreements",
                "--accept-package-agreements",
            ],
            600,
        )
        .map_err(AppError::Execution)?
    } else {
        runner
            .run_powershell(&command)
            .map_err(AppError::Execution)?
    };
    let is_success = output.exit_code == 0;

    if is_success {
        if let Some(app_handle) = app {
            let payload = TaskProgressPayload {
                current_step: 1,
                total_steps: 1,
                message: format!("Successfully updated package: {}", clean_id),
                is_error: false,
            };
            let _ = app_handle.emit("task-progress", &payload);
        }
    } else {
        if let Some(app_handle) = app {
            let payload = TaskProgressPayload {
                current_step: 1,
                total_steps: 1,
                message: format!(
                    "Failed to update package: {} (exit code {})",
                    clean_id, output.exit_code
                ),
                is_error: true,
            };
            let _ = app_handle.emit("task-progress", &payload);
        }
    }

    let action = ExecutedAction {
        id: format!("winget_update_{}", clean_id),
        name: format!("Winget Update Package: {}", clean_id),
        command,
        output,
        skipped: false,
    };

    Ok(ExecutionSummary {
        success: is_success,
        executed_actions: vec![action],
        total_duration_ms: start_time.elapsed().as_millis() as u64,
        is_dry_run: runner.is_dry_run() || dry_run,
    })
}

/// Parses `(Name, PublisherId)` from a standard AppX `PackageFullName`
/// (`<Name>_<Version>_<Architecture>_<ResourceId>_<PublisherId>`).
pub fn parse_uwp_identity_from_full_name(package_full_name: &str) -> Option<(String, String)> {
    let trimmed = package_full_name.trim();
    let first_sep = trimmed.find('_')?;
    let last_sep = trimmed.rfind('_')?;
    if first_sep == 0 || last_sep <= first_sep || last_sep + 1 >= trimmed.len() {
        return None;
    }
    let name = trimmed[..first_sep].to_string();
    let publisher_id = trimmed[last_sep + 1..].to_string();
    Some((name, publisher_id))
}

/// Extracts `(Option<IdentityName>, is_framework)` from the header of an `AppxManifest.xml` file.
pub fn parse_appx_manifest_metadata(xml: &str) -> (Option<String>, bool) {
    let mut identity_name = None;
    if let Some(id_pos) = xml.find("<Identity") {
        let after_id = &xml[id_pos..];
        let tag_end = after_id.find('>').unwrap_or(after_id.len());
        let identity_tag = &after_id[..tag_end];
        for attr_prefix in ["Name=\"", "Name='"] {
            if let Some(attr_pos) = identity_tag.find(attr_prefix) {
                let quote = attr_prefix.chars().last().unwrap_or('"');
                let val_start = attr_pos + attr_prefix.len();
                if let Some(val_end) = identity_tag[val_start..].find(quote) {
                    let val = identity_tag[val_start..val_start + val_end].trim();
                    if !val.is_empty() {
                        identity_name = Some(val.to_string());
                    }
                    break;
                }
            }
        }
    }

    let is_framework = xml
        .split_once("<Framework>")
        .and_then(|(_, rest)| rest.split_once("</Framework>"))
        .map(|(inner, _)| inner.trim().eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    (identity_name, is_framework)
}

fn read_manifest_head(path: &Path) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut buf = vec![0u8; 16 * 1024];
    let n = file.read(&mut buf).ok()?;
    buf.truncate(n);
    Some(String::from_utf8_lossy(&buf).into_owned())
}

#[cfg(target_os = "windows")]
fn enumerate_uwp_apps_from_registry() -> Vec<UwpAppInfo> {
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ};
    use winreg::RegKey;

    #[derive(Default)]
    struct RegEntryMeta {
        manifest_path: Option<PathBuf>,
        is_framework_hint: Option<bool>,
    }

    let mut entries: HashMap<String, RegEntryMeta> = HashMap::with_capacity(256);

    // 1. Current user AppModel Repository
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok(repo_key) = hkcu.open_subkey_with_flags(
        "Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\CurrentVersion\\AppModel\\Repository\\Packages",
        KEY_READ,
    ) {
        for sub_name in repo_key.enum_keys().flatten() {
            if parse_uwp_identity_from_full_name(&sub_name).is_none() {
                continue;
            }
            let manifest_path = repo_key
                .open_subkey_with_flags(&sub_name, KEY_READ)
                .ok()
                .and_then(|sub| sub.get_value::<String, _>("PackageRootFolder").ok())
                .filter(|s| !s.is_empty())
                .map(|root| PathBuf::from(root).join("AppxManifest.xml"));

            let meta = entries.entry(sub_name).or_default();
            if meta.manifest_path.is_none() {
                meta.manifest_path = manifest_path;
            }
        }
    }

    // 2. Machine-wide AppxAllUserStore Applications
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    if let Ok(all_user_key) = hklm.open_subkey_with_flags(
        "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Appx\\AppxAllUserStore\\Applications",
        KEY_READ,
    ) {
        for sub_name in all_user_key.enum_keys().flatten() {
            if parse_uwp_identity_from_full_name(&sub_name).is_none() {
                continue;
            }
            let manifest_path = all_user_key
                .open_subkey_with_flags(&sub_name, KEY_READ)
                .ok()
                .and_then(|sub| sub.get_value::<String, _>("Path").ok())
                .filter(|s| !s.is_empty())
                .map(PathBuf::from);

            let meta = entries.entry(sub_name).or_default();
            if meta.manifest_path.is_none() {
                meta.manifest_path = manifest_path;
            }
        }
    }

    // 3. Machine-wide StateRepository Package Cache (provides PackageType & InstalledLocation)
    if let Ok(state_repo_key) = hklm.open_subkey_with_flags(
        "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\AppModel\\StateRepository\\Cache\\Package\\Data",
        KEY_READ,
    ) {
        for sub_name in state_repo_key.enum_keys().flatten() {
            let Ok(sub) = state_repo_key.open_subkey_with_flags(&sub_name, KEY_READ) else {
                continue;
            };
            let Ok(full_name) = sub.get_value::<String, _>("PackageFullName") else {
                continue;
            };
            if parse_uwp_identity_from_full_name(&full_name).is_none() {
                continue;
            }
            let pkg_type = sub.get_value::<u32, _>("PackageType").ok();
            let manifest_path = sub
                .get_value::<String, _>("InstalledLocation")
                .ok()
                .filter(|s| !s.is_empty())
                .map(|loc| PathBuf::from(loc).join("AppxManifest.xml"));

            let meta = entries.entry(full_name).or_default();
            if meta.manifest_path.is_none() {
                meta.manifest_path = manifest_path;
            }
            if pkg_type == Some(2) {
                meta.is_framework_hint = Some(true);
            } else if meta.is_framework_hint.is_none() && pkg_type.is_some() {
                meta.is_framework_hint = Some(false);
            }
        }
    }

    if entries.is_empty() {
        return Vec::new();
    }

    let items: Vec<(String, RegEntryMeta)> = entries.into_iter().collect();
    let mut apps: Vec<UwpAppInfo> = items
        .into_par_iter()
        .filter_map(|(package_full_name, meta)| {
            let (parsed_name, publisher_id) =
                parse_uwp_identity_from_full_name(&package_full_name)?;

            let (manifest_name, manifest_fw) = meta
                .manifest_path
                .as_deref()
                .and_then(read_manifest_head)
                .map(|xml| parse_appx_manifest_metadata(&xml))
                .unwrap_or((None, false));

            Some(UwpAppInfo {
                name: manifest_name.unwrap_or(parsed_name),
                package_full_name,
                publisher_id,
                is_framework: meta.is_framework_hint.unwrap_or(false) || manifest_fw,
            })
        })
        .collect();

    apps.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.package_full_name.cmp(&b.package_full_name))
    });

    apps
}

fn simulated_dry_run_uwp_apps() -> Vec<UwpAppInfo> {
    vec![
        UwpAppInfo {
            name: "Microsoft.54482D60F4E4D".to_string(),
            package_full_name: "Microsoft.54482D60F4E4D_11.2307.4.0_x64__8wekyb3d8bbwe"
                .to_string(),
            publisher_id: "8wekyb3d8bbwe".to_string(),
            is_framework: false,
        },
        UwpAppInfo {
            name: "Microsoft.YourPhone".to_string(),
            package_full_name: "Microsoft.YourPhone_1.23082.128.0_x64__8wekyb3d8bbwe".to_string(),
            publisher_id: "8wekyb3d8bbwe".to_string(),
            is_framework: false,
        },
        UwpAppInfo {
            name: "Microsoft.BingNews".to_string(),
            package_full_name: "Microsoft.BingNews_4.55.31201.0_x64__8wekyb3d8bbwe".to_string(),
            publisher_id: "8wekyb3d8bbwe".to_string(),
            is_framework: false,
        },
        UwpAppInfo {
            name: "Microsoft.XboxApp".to_string(),
            package_full_name: "Microsoft.XboxApp_48.89.25001.0_x64__8wekyb3d8bbwe".to_string(),
            publisher_id: "8wekyb3d8bbwe".to_string(),
            is_framework: false,
        },
    ]
}

/// Retrieves list of installed UWP/AppX packages for debloat management.
/// Uses fast native Windows Registry enumeration + parallel `rayon` `AppxManifest.xml` parsing,
/// falling back to PowerShell `Get-AppxPackage` only if registry enumeration returns empty.
pub fn get_uwp_apps(runner: &dyn CommandRunner) -> Result<Vec<UwpAppInfo>, AppError> {
    log::info!("[PackagesEngine] Querying installed UWP AppX packages");

    if runner.is_dry_run() {
        log::info!("[PackagesEngine] [DRY-RUN] Returning simulated UWP app listing");
        return Ok(simulated_dry_run_uwp_apps());
    }

    #[cfg(target_os = "windows")]
    {
        let native_apps = enumerate_uwp_apps_from_registry();
        if !native_apps.is_empty() {
            log::info!(
                "[PackagesEngine] Enumerated {} UWP AppX packages via native Registry + rayon",
                native_apps.len()
            );
            return Ok(native_apps);
        }
        log::warn!("[PackagesEngine] Registry AppX enumeration returned empty, falling back to PowerShell");
    }

    let script = "Get-AppxPackage -AllUsers | Select-Object Name, PackageFullName, PublisherId, IsFramework | ConvertTo-Json -Compress";

    let output = runner.run_powershell(script).map_err(AppError::Execution)?;

    if output.stdout.contains("[DRY-RUN]") {
        log::info!("[PackagesEngine] [DRY-RUN] Returning simulated UWP app listing");
        return Ok(simulated_dry_run_uwp_apps());
    }

    let stdout = output.stdout.trim();
    if stdout.is_empty() {
        return Ok(Vec::new());
    }

    #[derive(Deserialize)]
    struct RawUwpApp {
        #[serde(rename = "Name")]
        name: Option<String>,
        #[serde(rename = "PackageFullName")]
        package_full_name: Option<String>,
        #[serde(rename = "PublisherId")]
        publisher_id: Option<String>,
        #[serde(rename = "IsFramework")]
        is_framework: Option<bool>,
    }

    let raw_apps: Vec<RawUwpApp> = if stdout.starts_with('[') {
        serde_json::from_str(stdout).map_err(|e| {
            AppError::Execution(format!("Failed to parse UWP apps JSON array: {}", e))
        })?
    } else if stdout.starts_with('{') {
        let single: RawUwpApp = serde_json::from_str(stdout).map_err(|e| {
            AppError::Execution(format!("Failed to parse UWP app JSON object: {}", e))
        })?;
        vec![single]
    } else {
        Vec::new()
    };

    let apps = raw_apps
        .into_iter()
        .filter_map(|raw| {
            let name = raw.name?;
            let package_full_name = raw.package_full_name?;
            Some(UwpAppInfo {
                name,
                package_full_name,
                publisher_id: raw.publisher_id.unwrap_or_default(),
                is_framework: raw.is_framework.unwrap_or(false),
            })
        })
        .collect();

    Ok(apps)
}

/// Removes a UWP app package by full package name.
pub fn remove_uwp_app(
    app: Option<&tauri::AppHandle>,
    runner: &dyn CommandRunner,
    package_full_name: &str,
    dry_run: bool,
) -> Result<ExecutionSummary, AppError> {
    let start_time = std::time::Instant::now();
    let clean_full_name = validate_uwp_package_full_name(package_full_name)?;

    log::info!(
        "[PackagesEngine] Removing UWP app: '{}' (dry_run={})",
        clean_full_name,
        dry_run || runner.is_dry_run()
    );

    if let Some(app_handle) = app {
        let payload = TaskProgressPayload {
            current_step: 1,
            total_steps: 1,
            message: format!("Removing UWP Package: {}", clean_full_name),
            is_error: false,
        };
        let _ = app_handle.emit("task-progress", &payload);
    }

    let escaped_name = escape_powershell_literal(clean_full_name);
    let command = format!(
        "Get-AppxPackage -AllUsers | Where-Object {{ $_.PackageFullName -eq {} }} | Remove-AppxPackage -AllUsers -ErrorAction Stop",
        escaped_name
    );

    let output = runner
        .run_powershell(&command)
        .map_err(AppError::Execution)?;
    let is_success = output.exit_code == 0;

    if is_success {
        if let Some(app_handle) = app {
            let payload = TaskProgressPayload {
                current_step: 1,
                total_steps: 1,
                message: format!("Successfully removed UWP Package: {}", clean_full_name),
                is_error: false,
            };
            let _ = app_handle.emit("task-progress", &payload);
        }
    } else {
        if let Some(app_handle) = app {
            let payload = TaskProgressPayload {
                current_step: 1,
                total_steps: 1,
                message: format!(
                    "Failed to remove UWP Package: {} (exit code {})",
                    clean_full_name, output.exit_code
                ),
                is_error: true,
            };
            let _ = app_handle.emit("task-progress", &payload);
        }
    }

    let action = ExecutedAction {
        id: format!("remove_uwp_{}", clean_full_name),
        name: format!("Remove UWP Package: {}", clean_full_name),
        command,
        output,
        skipped: false,
    };

    Ok(ExecutionSummary {
        success: is_success,
        executed_actions: vec![action],
        total_duration_ms: start_time.elapsed().as_millis() as u64,
        is_dry_run: runner.is_dry_run() || dry_run,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::DryRunRunner;

    #[test]
    fn test_winget_search_dry_run() {
        let runner = DryRunRunner::new();
        let packages = winget_search(&runner, "git").unwrap();

        assert!(!packages.is_empty());
        assert!(packages
            .iter()
            .any(|p| p.id == "Git.Git" || p.id.contains("git")));
    }

    #[test]
    fn test_winget_search_empty_query() {
        let runner = DryRunRunner::new();
        let packages = winget_search(&runner, "   ").unwrap();
        assert!(packages.is_empty());
    }

    #[test]
    fn test_winget_install_dry_run() {
        let runner = DryRunRunner::new();
        let summary = winget_install(None, &runner, "Git.Git", true).unwrap();

        assert!(summary.is_dry_run);
        assert!(summary.success);
        assert_eq!(summary.executed_actions.len(), 1);
        assert!(summary.executed_actions[0]
            .command
            .contains("winget install --id \"Git.Git\""));
    }

    #[test]
    fn test_winget_install_empty_id() {
        let runner = DryRunRunner::new();
        let res = winget_install(None, &runner, "", true);
        assert!(res.is_err());
    }

    #[test]
    fn test_winget_update_dry_run() {
        let runner = DryRunRunner::new();
        let summary = winget_update(None, &runner, "7zip.7zip", true).unwrap();

        assert!(summary.is_dry_run);
        assert!(summary.success);
        assert_eq!(summary.executed_actions.len(), 1);
        assert!(summary.executed_actions[0]
            .command
            .contains("winget upgrade --id \"7zip.7zip\""));
    }

    #[test]
    fn test_get_uwp_apps_dry_run() {
        let runner = DryRunRunner::new();
        let apps = get_uwp_apps(&runner).unwrap();

        assert!(!apps.is_empty());
        assert!(apps.iter().any(|a| a.name.contains("YourPhone")
            || a.name.contains("XboxApp")
            || a.name.contains("Microsoft")));
    }

    #[test]
    fn test_remove_uwp_app_dry_run() {
        let runner = DryRunRunner::new();
        let summary = remove_uwp_app(
            None,
            &runner,
            "Microsoft.YourPhone_1.23082.128.0_x64__8wekyb3d8bbwe",
            true,
        )
        .unwrap();

        assert!(summary.is_dry_run);
        assert!(summary.success);
        assert_eq!(summary.executed_actions.len(), 1);
        assert!(summary.executed_actions[0]
            .command
            .contains("Remove-AppxPackage"));
    }

    #[test]
    fn test_remove_uwp_app_empty_name() {
        let runner = DryRunRunner::new();
        let res = remove_uwp_app(None, &runner, "", true);
        assert!(res.is_err());
    }

    #[test]
    fn test_winget_and_uwp_injection_validation() {
        let runner = DryRunRunner::new();
        assert!(winget_search(&runner, "git\"; calc.exe").is_err());
        assert!(winget_search(&runner, "$(whoami)").is_err());
        assert!(winget_install(None, &runner, "Git.Git; calc.exe", true).is_err());
        assert!(winget_install(None, &runner, "Git.Git\" --force", true).is_err());
        assert!(winget_update(None, &runner, "7zip.7zip | whoami", true).is_err());
        assert!(remove_uwp_app(None, &runner, "App'; calc.exe #", true).is_err());
        assert!(validate_winget_package_id("Microsoft.VisualStudioCode").is_ok());
        assert!(validate_uwp_package_full_name("Microsoft.YourPhone_1.23_x64__8wekyb3d8bbwe").is_ok());
    }

    #[test]
    fn test_parse_uwp_identity_from_full_name() {
        let (name, pub_id) = parse_uwp_identity_from_full_name(
            "Microsoft.YourPhone_1.23082.128.0_x64__8wekyb3d8bbwe",
        )
        .unwrap();
        assert_eq!(name, "Microsoft.YourPhone");
        assert_eq!(pub_id, "8wekyb3d8bbwe");

        let (name2, pub_id2) = parse_uwp_identity_from_full_name(
            "1527c705-839a-4832-9118-54d4Bd6a0c89_10.0.19640.1000_neutral_split.scale-100_cw5n1h2txyewy",
        )
        .unwrap();
        assert_eq!(name2, "1527c705-839a-4832-9118-54d4Bd6a0c89");
        assert_eq!(pub_id2, "cw5n1h2txyewy");

        assert!(parse_uwp_identity_from_full_name("InvalidNoUnderscore").is_none());
    }

    #[test]
    fn test_parse_appx_manifest_metadata() {
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<Package>
  <Identity Name="Microsoft.VCLibs.140.00" ProcessorArchitecture="x86" Version="14.0.33519.0" />
  <Properties>
    <Framework>true</Framework>
    <DisplayName>VC++ Runtime</DisplayName>
  </Properties>
</Package>"#;
        let (name, is_fw) = parse_appx_manifest_metadata(xml);
        assert_eq!(name.as_deref(), Some("Microsoft.VCLibs.140.00"));
        assert!(is_fw);

        let xml_app = r#"<Package><Identity Name="WhatsAppDesktop" Version="1.0" /><Properties><DisplayName>WhatsApp</DisplayName></Properties></Package>"#;
        let (name_app, is_fw_app) = parse_appx_manifest_metadata(xml_app);
        assert_eq!(name_app.as_deref(), Some("WhatsAppDesktop"));
        assert!(!is_fw_app);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn test_native_uwp_registry_enumeration() {
        let apps = enumerate_uwp_apps_from_registry();
        assert!(!apps.is_empty(), "Expected at least one UWP package in Windows Registry");
    }
}
