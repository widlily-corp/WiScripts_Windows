use super::guardrails::{is_system_protected_with_resolved, resolve_and_normalize_path};
use super::win_fs::{count_dir_size_and_files_parallel, visit_dir_win32};
use crate::error::AppError;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DeletionItemReport {
    pub path: String,
    pub success: bool,
    pub bytes_freed: u64,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DeletionResult {
    pub items_deleted: u64,
    pub bytes_freed: u64,
    pub errors: Vec<String>,
    pub item_reports: Vec<DeletionItemReport>,
    pub permanent: bool,
}

/// Computes the disk size in bytes of a file or directory using parallel Win32 enumeration.
pub fn calculate_target_size(path: &Path) -> u64 {
    count_dir_size_and_files_parallel(path).0
}

/// Clears the Windows read-only attribute on a given filesystem item if set.
fn clear_readonly(path: &Path) -> std::io::Result<()> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        let mut permissions = meta.permissions();
        if permissions.readonly() {
            #[allow(clippy::permissions_set_readonly_false)]
            permissions.set_readonly(false);
            fs::set_permissions(path, permissions)?;
        }
    }
    Ok(())
}

#[inline]
fn remove_file_fast(path: &Path, known_readonly: Option<bool>) -> std::io::Result<()> {
    if known_readonly == Some(true) {
        let _ = clear_readonly(path);
        return fs::remove_file(path);
    }
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::PermissionDenied && known_readonly != Some(false) => {
            let _ = clear_readonly(path);
            fs::remove_file(path)
        }
        Err(e) => Err(e),
    }
}

#[inline]
fn remove_dir_fast(path: &Path) -> std::io::Result<()> {
    match fs::remove_dir(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::PermissionDenied => {
            let _ = clear_readonly(path);
            fs::remove_dir(path)
        }
        Err(e) => Err(e),
    }
}

/// Single-pass parallel permanent deletion that simultaneously tallies bytes freed
/// from `WIN32_FIND_DATAW` (zero double-walk, zero extra pre-delete `stat` syscalls).
fn force_remove_permanently_with_size(path: &Path) -> (u64, Result<(), std::io::Error>) {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == ErrorKind::NotFound => return (0, Ok(())),
        Err(e) => return (0, Err(e)),
    };

    if meta.is_file() || meta.file_type().is_symlink() {
        let sz = meta.len();
        let readonly = if meta.file_type().is_symlink() {
            Some(false)
        } else {
            Some(meta.permissions().readonly())
        };
        return match remove_file_fast(path, readonly) {
            Ok(()) => (sz, Ok(())),
            Err(e) => (0, Err(e)),
        };
    }

    fn delete_dir_rec(dir: &Path, bytes_freed: &AtomicU64) {
        let mut files: Vec<(String, bool, u64)> = Vec::new();
        let mut subdirs: Vec<(PathBuf, bool)> = Vec::new();

        visit_dir_win32(dir, None, |entry| {
            if entry.is_dir {
                if entry.is_reparse {
                    // Junction/symlink directory: remove the link itself without descending
                    let p = dir.join(&entry.name);
                    let _ = remove_dir_fast(&p);
                } else {
                    subdirs.push((dir.join(&entry.name), entry.is_readonly));
                }
            } else {
                files.push((entry.name, entry.is_readonly, entry.size_bytes));
            }
        });

        if !files.is_empty() {
            if files.len() < 16 {
                let mut local_freed = 0u64;
                for (name, is_ro, sz) in files {
                    let file_path = dir.join(name);
                    if remove_file_fast(&file_path, Some(is_ro)).is_ok() {
                        local_freed = local_freed.saturating_add(sz);
                    }
                }
                if local_freed > 0 {
                    bytes_freed.fetch_add(local_freed, Ordering::Relaxed);
                }
            } else {
                let local_freed: u64 = files
                    .into_par_iter()
                    .map(|(name, is_ro, sz)| {
                        let file_path = dir.join(name);
                        if remove_file_fast(&file_path, Some(is_ro)).is_ok() {
                            sz
                        } else {
                            0
                        }
                    })
                    .sum();
                if local_freed > 0 {
                    bytes_freed.fetch_add(local_freed, Ordering::Relaxed);
                }
            }
        }

        if !subdirs.is_empty() {
            if subdirs.len() == 1 {
                let (sub, is_ro) = subdirs.into_iter().next().unwrap();
                delete_dir_rec(&sub, bytes_freed);
                if is_ro {
                    let _ = clear_readonly(&sub);
                }
                let _ = remove_dir_fast(&sub);
            } else {
                subdirs.into_par_iter().for_each(|(sub, is_ro)| {
                    delete_dir_rec(&sub, bytes_freed);
                    if is_ro {
                        let _ = clear_readonly(&sub);
                    }
                    let _ = remove_dir_fast(&sub);
                });
            }
        }
    }

    let freed = AtomicU64::new(0);
    delete_dir_rec(path, &freed);
    let root_res = remove_dir_fast(path);
    (freed.load(Ordering::Relaxed), root_res)
}

/// Executes safe filesystem deletion across a list of target paths.
/// Supports batched Recycle Bin deletion (`permanent == false` via `trash::delete_all`)
/// or single-pass parallel permanent deletion (`permanent == true`).
pub fn delete_filesystem_items(
    paths: Vec<String>,
    permanent: bool,
) -> Result<DeletionResult, AppError> {
    log::info!(
        "[Storage Deletion] Deletion requested for {} paths (permanent: {})",
        paths.len(),
        permanent
    );

    enum ValidatedItem {
        ImmediateError(DeletionItemReport, String),
        Ready {
            orig_path: String,
            resolved: PathBuf,
        },
    }

    let validated: Vec<ValidatedItem> = paths
        .into_iter()
        .map(|path_str| {
            let target_path = Path::new(&path_str);
            let resolved = resolve_and_normalize_path(target_path);
            let (is_protected, reason_opt) =
                is_system_protected_with_resolved(target_path, &resolved);

            if is_protected {
                let reason = reason_opt.unwrap_or("Protected system path");
                let err_msg = format!(
                    "Security Violation: Protected system path '{}' cannot be deleted ({})",
                    resolved.display(),
                    reason
                );
                log::warn!("[Storage Deletion] {}", err_msg);
                return ValidatedItem::ImmediateError(
                    DeletionItemReport {
                        path: path_str,
                        success: false,
                        bytes_freed: 0,
                        error: Some(err_msg.clone()),
                    },
                    err_msg,
                );
            }

            if !resolved.exists() {
                let err_msg = format!("Item not found on disk: {}", resolved.display());
                log::warn!("[Storage Deletion] {}", err_msg);
                return ValidatedItem::ImmediateError(
                    DeletionItemReport {
                        path: path_str,
                        success: false,
                        bytes_freed: 0,
                        error: Some(err_msg.clone()),
                    },
                    err_msg,
                );
            }

            ValidatedItem::Ready {
                orig_path: path_str,
                resolved,
            }
        })
        .collect();

    let mut ready_indices: Vec<usize> = Vec::new();
    let mut ready_items: Vec<(String, PathBuf)> = Vec::new();
    let mut reports_opt: Vec<Option<DeletionItemReport>> = Vec::with_capacity(validated.len());
    let mut errors = Vec::new();

    for (idx, v) in validated.into_iter().enumerate() {
        match v {
            ValidatedItem::ImmediateError(rep, err_msg) => {
                errors.push(err_msg);
                reports_opt.push(Some(rep));
            }
            ValidatedItem::Ready {
                orig_path,
                resolved,
            } => {
                ready_indices.push(idx);
                ready_items.push((orig_path, resolved));
                reports_opt.push(None);
            }
        }
    }

    let mut items_deleted = 0u64;
    let mut bytes_freed = 0u64;

    if !ready_items.is_empty() {
        if permanent {
            // Single-pass parallel permanent deletion
            let results: Vec<(String, PathBuf, u64, Result<(), String>)> = ready_items
                .into_par_iter()
                .map(|(orig_path, resolved)| {
                    let (sz, res) = force_remove_permanently_with_size(&resolved);
                    (orig_path, resolved, sz, res.map_err(|e| e.to_string()))
                })
                .collect();

            for (pos, (orig_path, resolved, item_size, res)) in results.into_iter().enumerate() {
                let idx = ready_indices[pos];
                match res {
                    Ok(()) => {
                        log::info!(
                            "[Storage Deletion] Successfully deleted {:?} (freed {} bytes)",
                            resolved,
                            item_size
                        );
                        items_deleted += 1;
                        bytes_freed += item_size;
                        reports_opt[idx] = Some(DeletionItemReport {
                            path: orig_path,
                            success: true,
                            bytes_freed: item_size,
                            error: None,
                        });
                    }
                    Err(e) => {
                        log::error!(
                            "[Storage Deletion] Failed to delete {:?}: {}",
                            resolved,
                            e
                        );
                        let err_msg = format!("Deletion failed for '{}': {}", resolved.display(), e);
                        errors.push(err_msg.clone());
                        reports_opt[idx] = Some(DeletionItemReport {
                            path: orig_path,
                            success: false,
                            bytes_freed: 0,
                            error: Some(err_msg),
                        });
                    }
                }
            }
        } else {
            // Compute target sizes in parallel, then batch Recycle Bin move via `trash::delete_all`
            let sized_items: Vec<(String, PathBuf, u64)> = ready_items
                .into_par_iter()
                .map(|(orig_path, resolved)| {
                    let sz = calculate_target_size(&resolved);
                    (orig_path, resolved, sz)
                })
                .collect();

            let batch_paths: Vec<&PathBuf> = sized_items.iter().map(|(_, p, _)| p).collect();
            match trash::delete_all(&batch_paths) {
                Ok(()) => {
                    for (pos, (orig_path, resolved, item_size)) in
                        sized_items.into_iter().enumerate()
                    {
                        let idx = ready_indices[pos];
                        log::info!(
                            "[Storage Deletion] Successfully deleted {:?} (freed {} bytes)",
                            resolved,
                            item_size
                        );
                        items_deleted += 1;
                        bytes_freed += item_size;
                        reports_opt[idx] = Some(DeletionItemReport {
                            path: orig_path,
                            success: true,
                            bytes_freed: item_size,
                            error: None,
                        });
                    }
                }
                Err(_) => {
                    // Fallback per-item only on batch failure so partial successes report accurately
                    for (pos, (orig_path, resolved, item_size)) in
                        sized_items.into_iter().enumerate()
                    {
                        let idx = ready_indices[pos];
                        match trash::delete(&resolved) {
                            Ok(()) => {
                                items_deleted += 1;
                                bytes_freed += item_size;
                                reports_opt[idx] = Some(DeletionItemReport {
                                    path: orig_path,
                                    success: true,
                                    bytes_freed: item_size,
                                    error: None,
                                });
                            }
                            Err(e) => {
                                let err_msg = format!(
                                    "Deletion failed for '{}': Failed to move to Recycle Bin: {}",
                                    resolved.display(),
                                    e
                                );
                                log::warn!("[Storage Deletion] {}", err_msg);
                                errors.push(err_msg.clone());
                                reports_opt[idx] = Some(DeletionItemReport {
                                    path: orig_path,
                                    success: false,
                                    bytes_freed: 0,
                                    error: Some(err_msg),
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    let item_reports = reports_opt.into_iter().flatten().collect();

    Ok(DeletionResult {
        items_deleted,
        bytes_freed,
        errors,
        item_reports,
        permanent,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn test_deletion_blocked_by_guardrails() {
        let protected = vec![
            r"C:\Windows\System32".to_string(),
            r"C:\".to_string(),
            r"C:\System Volume Information".to_string(),
        ];
        let res = delete_filesystem_items(protected, true).unwrap();
        assert_eq!(res.items_deleted, 0);
        assert_eq!(res.errors.len(), 3);
        for report in res.item_reports {
            assert!(!report.success);
            assert!(report.error.unwrap().contains("Security Violation"));
        }
    }

    #[test]
    fn test_permanent_deletion_single_file_and_readonly() {
        let dir = tempdir().unwrap();
        let file_path = dir.path().join("readonly_test.txt");
        fs::write(&file_path, b"Test Readonly Content 12345").unwrap();

        let mut perms = fs::metadata(&file_path).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&file_path, perms).unwrap();

        assert!(fs::metadata(&file_path).unwrap().permissions().readonly());

        let res =
            delete_filesystem_items(vec![file_path.to_string_lossy().to_string()], true).unwrap();
        assert_eq!(res.items_deleted, 1);
        assert_eq!(res.bytes_freed, 27);
        assert_eq!(res.errors.len(), 0);
        assert!(!file_path.exists());
    }

    #[test]
    fn test_permanent_deletion_recursive_folder() {
        let dir = tempdir().unwrap();
        let sub_folder = dir.path().join("nested_folder");
        let deep_folder = sub_folder.join("deep");
        fs::create_dir_all(&deep_folder).unwrap();

        let file1 = sub_folder.join("f1.bin");
        let file2 = deep_folder.join("f2.bin");
        fs::write(&file1, vec![0x11u8; 100]).unwrap();
        fs::write(&file2, vec![0x22u8; 200]).unwrap();

        let res =
            delete_filesystem_items(vec![sub_folder.to_string_lossy().to_string()], true).unwrap();
        assert_eq!(res.items_deleted, 1);
        assert_eq!(res.bytes_freed, 300);
        assert_eq!(res.errors.len(), 0);
        assert!(!sub_folder.exists());
    }
}
