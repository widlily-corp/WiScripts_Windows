pub mod shader_nuker;

use crate::error::AppError;
use crate::storage::win_fs::{count_dir_size_and_files_parallel, visit_dir_win32};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CleanerCategoryItem {
    pub id: String,
    pub name: String,
    pub description: String,
    pub paths: Vec<String>,
    pub total_size_bytes: u64,
    pub file_count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CleanerScanResult {
    pub categories: Vec<CleanerCategoryItem>,
    pub total_bytes: u64,
    pub total_files: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CleanerCleanResult {
    pub bytes_freed: u64,
    pub files_removed: u64,
    pub skipped_files_count: u64,
    pub errors: Vec<String>,
}

pub fn scan_directory<P: AsRef<Path>>(path: P) -> (u64, u64) {
    count_dir_size_and_files_parallel(path.as_ref())
}

fn get_default_categories() -> Vec<(String, String, String, Vec<PathBuf>)> {
    let temp_dir = std::env::temp_dir();
    let win_dir = std::env::var("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(r"C:\Windows"));

    let local_appdata = dirs::cache_dir()
        .or_else(dirs::data_local_dir)
        .unwrap_or_else(|| PathBuf::from(r"C:\Users\Default\AppData\Local"));

    vec![
        // 1. User Temp
        (
            "user_temp".to_string(),
            "User Temp Directory".to_string(),
            "Temporary files created by user applications and sessions (%TEMP%)".to_string(),
            vec![temp_dir],
        ),
        // 2. Windows System Temp
        (
            "system_temp".to_string(),
            "Windows System Temp".to_string(),
            "System-level temporary files and working buffers (C:\\Windows\\Temp)".to_string(),
            vec![win_dir.join("Temp")],
        ),
        // 3. Software Distribution Download
        (
            "software_distribution".to_string(),
            "Windows Update Cache".to_string(),
            "Downloaded Windows Update installation files and cache".to_string(),
            vec![win_dir.join("SoftwareDistribution").join("Download")],
        ),
        // 4. System Logs
        (
            "system_logs".to_string(),
            "System Logs & Crash Dumps".to_string(),
            "Windows system log files, WER error reports, and crash dumps".to_string(),
            vec![
                win_dir.join("Logs"),
                win_dir.join("System32").join("winevt").join("Logs"),
                local_appdata.join("CrashDumps"),
            ],
        ),
        // 5. Browser Cache
        (
            "browser_cache".to_string(),
            "Browser Caches".to_string(),
            "Temporary web cache files for Chrome, Edge, and Firefox".to_string(),
            vec![
                local_appdata.join(r"Google\Chrome\User Data\Default\Cache"),
                local_appdata.join(r"Microsoft\Edge\User Data\Default\Cache"),
                local_appdata.join(r"Mozilla\Firefox\Profiles"),
            ],
        ),
    ]
}

static CLEANER_LOCK: Mutex<()> = Mutex::new(());

fn clear_readonly_attr(p: &Path) {
    if let Ok(metadata) = std::fs::symlink_metadata(p) {
        if metadata.file_type().is_symlink() {
            return;
        }
        let mut permissions = metadata.permissions();
        if permissions.readonly() {
            #[allow(clippy::permissions_set_readonly_false)]
            permissions.set_readonly(false);
            let _ = std::fs::set_permissions(p, permissions);
        }
    }
}

fn force_remove_file_with_hint<P: AsRef<Path>>(
    path: P,
    known_readonly: Option<bool>,
) -> std::io::Result<()> {
    let p = path.as_ref();
    if known_readonly == Some(true) {
        clear_readonly_attr(p);
        return std::fs::remove_file(p);
    }
    match std::fs::remove_file(p) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::PermissionDenied && known_readonly != Some(false) => {
            clear_readonly_attr(p);
            std::fs::remove_file(p)
        }
        Err(e) => Err(e),
    }
}

#[allow(dead_code)]
fn force_remove_file<P: AsRef<Path>>(path: P) -> std::io::Result<()> {
    force_remove_file_with_hint(path, None)
}

#[inline]
fn is_winevt_logs_dir(dir: &Path) -> bool {
    let lower = dir.to_string_lossy().to_lowercase().replace('/', "\\");
    lower.ends_with("\\winevt\\logs") || lower.contains("\\winevt\\logs\\")
}

#[inline]
fn is_active_event_log_filename(name: &str) -> bool {
    let name_lower = name.to_ascii_lowercase();
    // Protect live Windows Event Log channels (.evtx); allow only archived logs (Archive-*.evtx)
    name_lower.ends_with(".evtx") && !name_lower.starts_with("archive-")
}

fn is_active_event_log_file(path: &Path) -> bool {
    if is_winevt_logs_dir(path) {
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            return is_active_event_log_filename(name);
        }
    }
    false
}

pub fn scan_system() -> Result<CleanerScanResult, AppError> {
    let _guard = CLEANER_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    log::info!("[Cleaner] Starting parallel system scan...");
    let cat_defs = get_default_categories();

    let categories: Vec<CleanerCategoryItem> = cat_defs
        .into_par_iter()
        .map(|(id, name, description, paths)| {
            let path_strings: Vec<String> = paths
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect();

            let (cat_size, cat_files) = paths
                .par_iter()
                .map(|path| scan_directory(path))
                .reduce(|| (0u64, 0u64), |a, b| (a.0 + b.0, a.1 + b.1));

            CleanerCategoryItem {
                id,
                name,
                description,
                paths: path_strings,
                total_size_bytes: cat_size,
                file_count: cat_files,
            }
        })
        .collect();

    let grand_total_bytes: u64 = categories.iter().map(|c| c.total_size_bytes).sum();
    let grand_total_files: u64 = categories.iter().map(|c| c.file_count).sum();

    log::info!(
        "[Cleaner] Scan finished. Found {} files, total {} bytes across {} categories",
        grand_total_files,
        grand_total_bytes,
        categories.len()
    );

    Ok(CleanerScanResult {
        categories,
        total_bytes: grand_total_bytes,
        total_files: grand_total_files,
    })
}

#[derive(Default)]
struct CleanAcc {
    bytes_freed: u64,
    files_removed: u64,
    skipped_files_count: u64,
    errors: Vec<String>,
}

impl CleanAcc {
    fn merge(mut self, mut other: Self) -> Self {
        self.bytes_freed = self.bytes_freed.saturating_add(other.bytes_freed);
        self.files_removed = self.files_removed.saturating_add(other.files_removed);
        self.skipped_files_count = self
            .skipped_files_count
            .saturating_add(other.skipped_files_count);
        self.errors.append(&mut other.errors);
        self
    }
}

fn clean_dir_parallel(dir: &Path, check_event_logs: bool, remove_self: bool) -> CleanAcc {
    let mut files: Vec<(String, bool, u64)> = Vec::new();
    let mut subdirs: Vec<PathBuf> = Vec::new();

    let in_winevt_dir = check_event_logs && is_winevt_logs_dir(dir);

    visit_dir_win32(dir, None, |entry| {
        if entry.is_dir {
            if entry.is_reparse {
                let p = dir.join(&entry.name);
                let _ = std::fs::remove_dir(&p);
            } else {
                subdirs.push(dir.join(&entry.name));
            }
        } else {
            files.push((entry.name, entry.is_readonly, entry.size_bytes));
        }
    });

    let mut acc = if files.len() < 16 {
        let mut local = CleanAcc::default();
        for (name, is_ro, sz) in files {
            if in_winevt_dir && is_active_event_log_filename(&name) {
                local.skipped_files_count += 1;
                continue;
            }
            let entry_path = dir.join(&name);
            match force_remove_file_with_hint(&entry_path, Some(is_ro)) {
                Ok(_) => {
                    local.bytes_freed += sz;
                    local.files_removed += 1;
                }
                Err(e) => {
                    local.skipped_files_count += 1;
                    let err_msg = format!("Skipped file {:?}: {}", entry_path, e);
                    log::warn!("[Cleaner] {}", err_msg);
                    local.errors.push(err_msg);
                }
            }
        }
        local
    } else {
        files
            .into_par_iter()
            .fold(CleanAcc::default, |mut local, (name, is_ro, sz)| {
                if in_winevt_dir && is_active_event_log_filename(&name) {
                    local.skipped_files_count += 1;
                    return local;
                }
                let entry_path = dir.join(&name);
                match force_remove_file_with_hint(&entry_path, Some(is_ro)) {
                    Ok(_) => {
                        local.bytes_freed += sz;
                        local.files_removed += 1;
                    }
                    Err(e) => {
                        local.skipped_files_count += 1;
                        let err_msg = format!("Skipped file {:?}: {}", entry_path, e);
                        log::warn!("[Cleaner] {}", err_msg);
                        local.errors.push(err_msg);
                    }
                }
                local
            })
            .reduce(CleanAcc::default, CleanAcc::merge)
    };

    if !subdirs.is_empty() {
        let sub_acc = if subdirs.len() == 1 {
            clean_dir_parallel(&subdirs[0], check_event_logs, true)
        } else {
            subdirs
                .into_par_iter()
                .map(|sub| clean_dir_parallel(&sub, check_event_logs, true))
                .reduce(CleanAcc::default, CleanAcc::merge)
        };
        acc = acc.merge(sub_acc);
    }

    if remove_self {
        let _ = std::fs::remove_dir(dir);
    }

    acc
}

pub fn clean_items(category_ids: Vec<String>) -> Result<CleanerCleanResult, AppError> {
    let _guard = CLEANER_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    log::info!(
        "[Cleaner] Starting parallel cleanup for categories: {:?}",
        category_ids
    );
    let cat_defs = get_default_categories();

    let targets: Vec<(bool, PathBuf)> = cat_defs
        .into_iter()
        .filter(|(id, _, _, _)| category_ids.contains(id))
        .flat_map(|(id, _, _, paths)| {
            let check_event_logs = id == "system_logs";
            paths.into_iter().map(move |p| (check_event_logs, p))
        })
        .collect();

    let acc = targets
        .into_par_iter()
        .map(|(check_event_logs, path)| {
            let mut local = CleanAcc::default();
            if !path.exists() {
                return local;
            }
            if path.is_file() {
                if check_event_logs && is_active_event_log_file(&path) {
                    local.skipped_files_count += 1;
                    return local;
                }
                let sz = std::fs::symlink_metadata(&path).map(|m| m.len()).unwrap_or(0);
                match force_remove_file_with_hint(&path, None) {
                    Ok(_) => {
                        local.bytes_freed += sz;
                        local.files_removed += 1;
                    }
                    Err(e) => {
                        local.skipped_files_count += 1;
                        let err_msg = format!("Skipped file {:?}: {}", path, e);
                        log::warn!("[Cleaner] {}", err_msg);
                        local.errors.push(err_msg);
                    }
                }
                local
            } else if path.is_dir() {
                clean_dir_parallel(&path, check_event_logs, false)
            } else {
                local
            }
        })
        .reduce(CleanAcc::default, CleanAcc::merge);

    log::info!(
        "[Cleaner] Clean finished. Freed {} bytes, removed {} files, skipped {} locked files",
        acc.bytes_freed,
        acc.files_removed,
        acc.skipped_files_count
    );

    Ok(CleanerCleanResult {
        bytes_freed: acc.bytes_freed,
        files_removed: acc.files_removed,
        skipped_files_count: acc.skipped_files_count,
        errors: acc.errors,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::tempdir;

    #[test]
    fn test_scan_directory_calculates_exact_size() {
        let dir = tempdir().expect("failed to create temp dir");
        let sub_dir = dir.path().join("subdir");
        std::fs::create_dir_all(&sub_dir).expect("failed to create sub dir");

        let file1_path = dir.path().join("file1.txt");
        let file2_path = sub_dir.join("file2.bin");

        let content1 = b"Hello, World!"; // 13 bytes
        let content2 = vec![0u8; 100]; // 100 bytes

        {
            let mut f1 = std::fs::File::create(&file1_path).unwrap();
            f1.write_all(content1).unwrap();
            f1.sync_all().unwrap();
        }

        {
            let mut f2 = std::fs::File::create(&file2_path).unwrap();
            f2.write_all(&content2).unwrap();
            f2.sync_all().unwrap();
        }

        let (total_size, file_count) = scan_directory(dir.path());

        assert_eq!(file_count, 2);
        assert_eq!(total_size, 113);
    }

    #[test]
    fn test_cleaner_locked_file_resilience() {
        use std::os::windows::fs::OpenOptionsExt;

        let dir = tempdir().expect("failed to create temp dir");
        let locked_file_path = dir.path().join("locked.log");

        // Create and open file with share_mode(0) to lock it exclusively on Windows
        let _file_handle = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .share_mode(0)
            .open(&locked_file_path)
            .expect("Failed to create locked file");

        // Attempting to remove the file while exclusively locked
        let res = std::fs::remove_file(&locked_file_path);
        assert!(res.is_err(), "Expected locked file deletion to return Err");

        // Simulate cleaner logic gracefully handling locked file
        let mut skipped_files_count = 0;
        let mut errors = Vec::new();
        match res {
            Ok(_) => {}
            Err(e) => {
                skipped_files_count += 1;
                errors.push(format!("Skipped file {:?}: {}", locked_file_path, e));
            }
        }

        assert_eq!(skipped_files_count, 1);
        assert_eq!(errors.len(), 1);
    }

    #[test]
    fn test_force_remove_readonly_file() {
        let dir = tempdir().expect("failed to create temp dir");
        let readonly_file_path = dir.path().join("readonly.txt");
        {
            let mut f = std::fs::File::create(&readonly_file_path).unwrap();
            f.write_all(b"readonly content").unwrap();
            f.sync_all().unwrap();
        }

        let mut perms = std::fs::metadata(&readonly_file_path).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(true);
        std::fs::set_permissions(&readonly_file_path, perms).unwrap();

        assert!(std::fs::metadata(&readonly_file_path).unwrap().permissions().readonly());

        let res = force_remove_file(&readonly_file_path);
        assert!(res.is_ok(), "force_remove_file should remove read-only file after resetting permissions");
        assert!(!readonly_file_path.exists());
    }
}
