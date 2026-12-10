pub mod analyzer;
pub mod deletion;
pub mod drives;
pub mod guardrails;
pub mod ntfs_mft;
pub mod win_fs;

pub use analyzer::{
    cancel_scan, is_fast_scan_system_dir, register_cancellation_token, scan_directory_tree,
    scan_directory_tree_with_options, DiskScanProgressPayload, DiskScanResult, FsTreeNode,
    RankedFsItem,
};
pub use deletion::{
    calculate_target_size, delete_filesystem_items, DeletionItemReport, DeletionResult,
};
pub use drives::{get_all_disk_drives, DiskDriveInfo};
pub use guardrails::{
    check_path_protection_status, is_drive_root, is_system_protected_path,
    is_system_protected_with_resolved, normalize_path, resolve_and_normalize_path,
    strip_unc_prefix, validate_path_deletion_guardrail, PathProtectionStatus,
};

use crate::error::AppError;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use win_fs::{open_file_sequential, walk_files_parallel};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateFileItem {
    pub path: String,
    pub size_bytes: u64,
    pub modified_timestamp: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateGroup {
    pub hash: String,
    pub size_bytes: u64,
    pub files: Vec<DuplicateFileItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LargeFileItem {
    pub path: String,
    pub name: String,
    pub size_bytes: u64,
    pub extension: String,
    pub modified_timestamp: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DeleteResult {
    pub files_deleted: u64,
    pub bytes_freed: u64,
    pub errors: Vec<String>,
}

pub fn get_user_profile_dir() -> Result<PathBuf, AppError> {
    dirs::home_dir()
        .or_else(|| std::env::var("USERPROFILE").ok().map(PathBuf::from))
        .ok_or_else(|| {
            AppError::InvalidConfig("Could not resolve USERPROFILE directory".to_string())
        })
}

pub fn validate_path_in_user_profile<P: AsRef<Path>>(path: P) -> Result<PathBuf, AppError> {
    let target = path.as_ref();
    let user_profile = get_user_profile_dir()?;
    let user_profile_canon = user_profile
        .canonicalize()
        .map(strip_unc_prefix)
        .map_err(|e| {
            AppError::InvalidConfig(format!(
                "Security Violation: Failed to canonicalize USERPROFILE '{}': {}",
                user_profile.display(),
                e
            ))
        })?;

    let absolute_target = if target.is_absolute() {
        target.to_path_buf()
    } else {
        user_profile.join(target)
    };

    let target_canon = absolute_target
        .canonicalize()
        .map(strip_unc_prefix)
        .map_err(|e| {
            AppError::InvalidConfig(format!(
                "Security Violation: Failed to canonicalize target path '{}': {}",
                absolute_target.display(),
                e
            ))
        })?;

    let target_str = target_canon.to_string_lossy().to_lowercase();
    let profile_str = user_profile_canon.to_string_lossy().to_lowercase();

    if target_str == profile_str {
        return Err(AppError::InvalidConfig(format!(
            "Security Violation: Deleting or targeting USERPROFILE root ('{}') directly is forbidden",
            user_profile_canon.display()
        )));
    }

    if target_str.starts_with(&format!("{}\\", profile_str))
        || target_str.starts_with(&format!("{}/", profile_str))
    {
        Ok(target_canon)
    } else {
        Err(AppError::InvalidConfig(format!(
            "Security Violation: Target path '{:?}' is outside USERPROFILE ('{:?}')",
            target, user_profile
        )))
    }
}

fn compute_file_hash_bytes<P: AsRef<Path>>(path: P) -> Result<[u8; 32], std::io::Error> {
    let mut file = open_file_sequential(path.as_ref())?;
    let mut hasher = blake3::Hasher::new();
    let mut buffer = vec![0u8; 262_144];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    Ok(*hasher.finalize().as_bytes())
}

pub fn compute_file_hash<P: AsRef<Path>>(path: P) -> Result<String, std::io::Error> {
    let bytes = compute_file_hash_bytes(path)?;
    Ok(blake3::Hash::from(bytes).to_hex().to_string())
}

fn read_exact_or_eof<R: Read>(reader: &mut R, buf: &mut [u8]) -> Result<usize, std::io::Error> {
    let mut total = 0;
    while total < buf.len() {
        let n = reader.read(&mut buf[total..])?;
        if n == 0 {
            break;
        }
        total += n;
    }
    Ok(total)
}

fn compute_partial_file_hash_bytes<P: AsRef<Path>>(
    path: P,
    known_size: Option<u64>,
) -> Result<[u8; 32], std::io::Error> {
    let mut file = open_file_sequential(path.as_ref())?;
    let file_len = match known_size {
        Some(sz) => sz,
        None => file.metadata()?.len(),
    };

    let mut hasher = blake3::Hasher::new();
    let mut buffer = [0u8; 4096];

    if file_len <= 4096 {
        let count = read_exact_or_eof(&mut file, &mut buffer)?;
        hasher.update(&buffer[..count]);
        return Ok(*hasher.finalize().as_bytes());
    }

    // Domain tag guarantees partial hash never aliases full-file hash for files > 4096 bytes,
    // while sampling head (4KB) + middle (4KB) + tail (4KB) eliminates header-only false positives.
    hasher.update(b"PARTIAL_V2:");
    hasher.update(&file_len.to_le_bytes());

    let head_count = read_exact_or_eof(&mut file, &mut buffer)?;
    hasher.update(&buffer[..head_count]);

    if file_len > 12288 {
        let mid_offset = (file_len / 2).saturating_sub(2048);
        file.seek(SeekFrom::Start(mid_offset))?;
        let mid_count = read_exact_or_eof(&mut file, &mut buffer)?;
        hasher.update(&buffer[..mid_count]);
    }

    let tail_offset = file_len.saturating_sub(4096);
    file.seek(SeekFrom::Start(tail_offset))?;
    let tail_count = read_exact_or_eof(&mut file, &mut buffer)?;
    hasher.update(&buffer[..tail_count]);

    Ok(*hasher.finalize().as_bytes())
}

pub fn compute_partial_file_hash<P: AsRef<Path>>(path: P) -> Result<String, std::io::Error> {
    let bytes = compute_partial_file_hash_bytes(path, None)?;
    Ok(blake3::Hash::from(bytes).to_hex().to_string())
}

#[derive(Eq, PartialEq)]
struct BoundedLargeCandidate {
    size_bytes: u64,
    modified_timestamp: u64,
    path: PathBuf,
}

impl Ord for BoundedLargeCandidate {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.size_bytes
            .cmp(&other.size_bytes)
            .then_with(|| self.path.cmp(&other.path))
    }
}

impl PartialOrd for BoundedLargeCandidate {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

pub fn scan_duplicate_files(target_dir: Option<String>) -> Result<Vec<DuplicateGroup>, AppError> {
    let base_dir = match target_dir {
        Some(dir_str) => validate_path_in_user_profile(Path::new(&dir_str))?,
        None => get_user_profile_dir()?,
    };

    let cancel_token = register_cancellation_token("duplicate_files");
    log::info!("[Storage] Scanning for duplicate files in {:?}", base_dir);

    // Phase 1: Parallel Win32 FindFirstFileExW + rayon collection grouped by file size
    let size_map: HashMap<u64, Vec<(PathBuf, u64)>> = walk_files_parallel(
        &base_dir,
        Some(&cancel_token),
        &HashMap::new,
        &|map: &mut HashMap<u64, Vec<(PathBuf, u64)>>, dir, files| {
            for f in files {
                if f.size_bytes > 0 {
                    map.entry(f.size_bytes)
                        .or_default()
                        .push((dir.join(&f.name), f.modified_timestamp));
                }
            }
        },
        &|mut a, mut b| {
            if a.len() < b.len() {
                std::mem::swap(&mut a, &mut b);
            }
            for (sz, mut paths) in b {
                a.entry(sz).or_default().append(&mut paths);
            }
            a
        },
    );

    // Filter candidate files that have size collisions
    let size_candidates: Vec<(u64, PathBuf, u64)> = size_map
        .into_iter()
        .filter(|(_, files)| files.len() > 1)
        .flat_map(|(sz, files)| files.into_iter().map(move |(p, ts)| (sz, p, ts)))
        .collect();

    log::info!(
        "[Storage] Phase 1 completed. Found {} size collision candidate files",
        size_candidates.len()
    );

    // Phase 1b: Compute head+mid+tail 4KB partial BLAKE3 hash in parallel with raw [u8; 32] keys
    let partial_hashed: Vec<(u64, [u8; 32], PathBuf, u64)> = size_candidates
        .into_par_iter()
        .filter_map(|(sz, path, ts)| {
            match compute_partial_file_hash_bytes(&path, Some(sz)) {
                Ok(hash) => Some((sz, hash, path, ts)),
                Err(_) => None,
            }
        })
        .collect();

    let mut partial_map: HashMap<(u64, [u8; 32]), Vec<(PathBuf, u64)>> =
        HashMap::with_capacity(partial_hashed.len() / 2);
    for (sz, partial_hash, path, ts) in partial_hashed {
        partial_map
            .entry((sz, partial_hash))
            .or_default()
            .push((path, ts));
    }

    // Filter candidate files that match in both size AND partial hash
    let full_hash_candidates: Vec<(u64, [u8; 32], PathBuf, u64)> = partial_map
        .into_iter()
        .filter(|(_, files)| files.len() > 1)
        .flat_map(|((sz, partial_hash), files)| {
            files
                .into_iter()
                .map(move |(p, ts)| (sz, partial_hash, p, ts))
        })
        .collect();

    log::info!(
        "[Storage] Phase 1b completed. Found {} partial hash collision candidate files",
        full_hash_candidates.len()
    );

    // Phase 2: Compute full BLAKE3 hash in parallel with FILE_FLAG_SEQUENTIAL_SCAN
    let hashed_files: Vec<(u64, [u8; 32], PathBuf, u64)> = full_hash_candidates
        .into_par_iter()
        .filter_map(|(sz, partial_hash, path, ts)| {
            if sz <= 4096 {
                Some((sz, partial_hash, path, ts))
            } else {
                match compute_file_hash_bytes(&path) {
                    Ok(hash) => Some((sz, hash, path, ts)),
                    Err(_) => None,
                }
            }
        })
        .collect();

    // Group by ([u8; 32], size_bytes) — zero String allocations in HashMap keys
    let mut hash_map: HashMap<([u8; 32], u64), Vec<(PathBuf, u64)>> =
        HashMap::with_capacity(hashed_files.len() / 2);
    for (sz, hash, path, ts) in hashed_files {
        hash_map.entry((hash, sz)).or_default().push((path, ts));
    }

    let mut duplicate_groups = Vec::new();

    for ((hash_bytes, size_bytes), files) in hash_map {
        if files.len() > 1 {
            let items: Vec<DuplicateFileItem> = files
                .into_iter()
                .map(|(p, ts)| DuplicateFileItem {
                    path: p.to_string_lossy().into_owned(),
                    size_bytes,
                    modified_timestamp: ts,
                })
                .collect();

            duplicate_groups.push(DuplicateGroup {
                hash: blake3::Hash::from(hash_bytes).to_hex().to_string(),
                size_bytes,
                files: items,
            });
        }
    }

    // Sort duplicate groups by potential savings (size * (count - 1)) descending
    duplicate_groups.sort_by(|a, b| {
        let savings_a = a.size_bytes * (a.files.len() as u64 - 1);
        let savings_b = b.size_bytes * (b.files.len() as u64 - 1);
        savings_b.cmp(&savings_a)
    });

    log::info!(
        "[Storage] Duplicate scan finished. Found {} duplicate groups",
        duplicate_groups.len()
    );

    Ok(duplicate_groups)
}

pub fn scan_large_files(
    target_dir: Option<String>,
    limit: Option<usize>,
) -> Result<Vec<LargeFileItem>, AppError> {
    let base_dir = match target_dir {
        Some(dir_str) => validate_path_in_user_profile(Path::new(&dir_str))?,
        None => get_user_profile_dir()?,
    };

    let max_items = limit.unwrap_or(50);
    if max_items == 0 {
        return Ok(Vec::new());
    }

    let cancel_token = register_cancellation_token("large_files");
    log::info!(
        "[Storage] Scanning for top {} large files in {:?}",
        max_items,
        base_dir
    );

    let min_heap: BinaryHeap<Reverse<BoundedLargeCandidate>> = walk_files_parallel(
        &base_dir,
        Some(&cancel_token),
        &|| BinaryHeap::with_capacity(max_items.saturating_add(1)),
        &|heap: &mut BinaryHeap<Reverse<BoundedLargeCandidate>>, dir, files| {
            for f in files {
                let sz = f.size_bytes;
                if sz == 0 {
                    continue;
                }
                let qualifies = heap.len() < max_items
                    || heap
                        .peek()
                        .map(|smallest| sz > smallest.0.size_bytes)
                        .unwrap_or(true);
                if qualifies {
                    let candidate = BoundedLargeCandidate {
                        size_bytes: sz,
                        modified_timestamp: f.modified_timestamp,
                        path: dir.join(&f.name),
                    };
                    if heap.len() < max_items {
                        heap.push(Reverse(candidate));
                    } else if let Some(smallest) = heap.peek() {
                        if candidate > smallest.0 {
                            heap.pop();
                            heap.push(Reverse(candidate));
                        }
                    }
                }
            }
        },
        &|mut a, b| {
            for Reverse(cand) in b {
                if a.len() < max_items {
                    a.push(Reverse(cand));
                } else if let Some(smallest) = a.peek() {
                    if cand > smallest.0 {
                        a.pop();
                        a.push(Reverse(cand));
                    }
                }
            }
            a
        },
    );

    let mut large_files: Vec<LargeFileItem> = min_heap
        .into_iter()
        .map(|Reverse(c)| {
            let name = c
                .path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Unknown".to_string());
            let extension = c
                .path
                .extension()
                .map(|e| e.to_string_lossy().into_owned())
                .unwrap_or_default();
            LargeFileItem {
                path: c.path.to_string_lossy().into_owned(),
                name,
                size_bytes: c.size_bytes,
                extension,
                modified_timestamp: c.modified_timestamp,
            }
        })
        .collect();

    large_files.sort_by_key(|b| std::cmp::Reverse(b.size_bytes));

    log::info!(
        "[Storage] Large files scan finished. Returning top {} files",
        large_files.len()
    );

    Ok(large_files)
}

pub fn delete_target_files(paths: Vec<String>) -> Result<DeleteResult, AppError> {
    log::info!("[Storage] Delete requested for {} files", paths.len());

    let user_profile = get_user_profile_dir()?;
    let user_profile_canon = user_profile
        .canonicalize()
        .map(strip_unc_prefix)
        .map_err(|e| {
            AppError::InvalidConfig(format!(
                "Security Violation: Failed to canonicalize USERPROFILE '{}': {}",
                user_profile.display(),
                e
            ))
        })?;
    let profile_str = user_profile_canon.to_string_lossy().to_lowercase();
    let profile_prefix_bs = format!("{}\\", profile_str);
    let profile_prefix_fs = format!("{}/", profile_str);

    let mut valid_targets: Vec<(PathBuf, u64)> = Vec::with_capacity(paths.len());
    let mut errors: Vec<String> = Vec::new();

    for path_str in paths {
        let raw_path = Path::new(&path_str);

        let absolute_target = if raw_path.is_absolute() {
            raw_path.to_path_buf()
        } else {
            user_profile.join(raw_path)
        };

        let target_canon = match absolute_target.canonicalize().map(strip_unc_prefix) {
            Ok(p) => p,
            Err(e) => {
                // Check guardrail before failing on nonexistent path
                let (prot, reason_opt) = is_system_protected_path(raw_path);
                if prot {
                    return Err(AppError::InvalidConfig(format!(
                        "Security Violation: Path '{}' is protected ({})",
                        path_str,
                        reason_opt.unwrap_or("Protected OS path")
                    )));
                }
                let err = AppError::InvalidConfig(format!(
                    "Security Violation: Failed to canonicalize target path '{}': {}",
                    absolute_target.display(),
                    e
                ));
                log::error!("[Storage] Path validation failed for {:?}: {:?}", raw_path, err);
                return Err(err);
            }
        };

        let (prot, reason_opt) = is_system_protected_with_resolved(raw_path, &target_canon);
        if prot {
            return Err(AppError::InvalidConfig(format!(
                "Security Violation: Path '{}' is protected ({})",
                path_str,
                reason_opt.unwrap_or("Protected OS path")
            )));
        }

        let target_str = target_canon.to_string_lossy().to_lowercase();
        if target_str == profile_str {
            return Err(AppError::InvalidConfig(format!(
                "Security Violation: Deleting or targeting USERPROFILE root ('{}') directly is forbidden",
                user_profile_canon.display()
            )));
        }
        if !target_str.starts_with(&profile_prefix_bs) && !target_str.starts_with(&profile_prefix_fs)
        {
            return Err(AppError::InvalidConfig(format!(
                "Security Violation: Target path '{:?}' is outside USERPROFILE ('{:?}')",
                raw_path, user_profile
            )));
        }

        match target_canon.symlink_metadata() {
            Ok(meta) => valid_targets.push((target_canon, meta.len())),
            Err(_) => errors.push(format!("File does not exist: {}", target_canon.display())),
        }
    }

    let mut files_deleted: u64 = 0;
    let mut bytes_freed: u64 = 0;

    if !valid_targets.is_empty() {
        let batch_paths: Vec<&PathBuf> = valid_targets.iter().map(|(p, _)| p).collect();
        // Move to Recycle Bin strictly in a single batched IFileOperation call
        match trash::delete_all(&batch_paths) {
            Ok(()) => {
                files_deleted = valid_targets.len() as u64;
                bytes_freed = valid_targets.iter().map(|(_, sz)| *sz).sum();
            }
            Err(_) => {
                // Per-item fallback only if batch fails so partial successes still report accurately
                for (target_canon, sz) in valid_targets {
                    match trash::delete(&target_canon) {
                        Ok(_) => {
                            files_deleted += 1;
                            bytes_freed += sz;
                        }
                        Err(e) => {
                            let err_msg = format!(
                                "Failed to move '{}' to Recycle Bin: {}",
                                target_canon.display(),
                                e
                            );
                            log::warn!("[Storage] {}", err_msg);
                            errors.push(err_msg);
                        }
                    }
                }
            }
        }
    }

    log::info!(
        "[Storage] Delete completed. Deleted {} files, freed {} bytes, {} errors",
        files_deleted,
        bytes_freed,
        errors.len()
    );

    Ok(DeleteResult {
        files_deleted,
        bytes_freed,
        errors,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::io::Write;
    use tempfile::tempdir;
    use walkdir::WalkDir;

    #[test]
    fn test_duplicate_finder_grouping_and_hashing() {
        let dir = tempdir().expect("failed to create temp dir");
        let file1_path = dir.path().join("dup1.txt");
        let file2_path = dir.path().join("dup2.txt");
        let file3_path = dir.path().join("unique.txt");

        let dup_content = b"Exact Duplicate Content 1234567890";
        let unique_content = b"Unique Content XYZ";

        {
            let mut f1 = File::create(&file1_path).unwrap();
            f1.write_all(dup_content).unwrap();
            f1.sync_all().unwrap();
        }

        {
            let mut f2 = File::create(&file2_path).unwrap();
            f2.write_all(dup_content).unwrap();
            f2.sync_all().unwrap();
        }

        {
            let mut f3 = File::create(&file3_path).unwrap();
            f3.write_all(unique_content).unwrap();
            f3.sync_all().unwrap();
        }

        let mut size_map: HashMap<u64, Vec<PathBuf>> = HashMap::new();
        for entry in WalkDir::new(dir.path()).into_iter().filter_map(|e| e.ok()) {
            if entry.file_type().is_file() {
                let meta = entry.metadata().unwrap();
                size_map
                    .entry(meta.len())
                    .or_default()
                    .push(entry.path().to_path_buf());
            }
        }

        let candidates: Vec<(u64, PathBuf)> = size_map
            .into_iter()
            .filter(|(_, files)| files.len() > 1)
            .flat_map(|(sz, files)| files.into_iter().map(move |p| (sz, p)))
            .collect();

        assert_eq!(candidates.len(), 2);

        let hashed_files: Vec<(u64, String, PathBuf)> = candidates
            .into_iter()
            .map(|(sz, path)| {
                let hash = compute_file_hash(&path).unwrap();
                (sz, hash, path)
            })
            .collect();

        let mut hash_map: HashMap<(String, u64), Vec<PathBuf>> = HashMap::new();
        for (sz, hash, path) in hashed_files {
            hash_map.entry((hash, sz)).or_default().push(path);
        }

        assert_eq!(hash_map.len(), 1);
        let ((_hash, sz), files) = hash_map.into_iter().next().unwrap();
        assert_eq!(sz, dup_content.len() as u64);
        assert_eq!(files.len(), 2);
    }

    #[test]
    fn test_duplicate_finder_size_collision_different_content() {
        let dir = tempdir().expect("failed to create temp dir");
        let file1_path = dir.path().join("col1.txt");
        let file2_path = dir.path().join("col2.txt");

        let content1 = b"AAAA BBBB CCCC 1";
        let content2 = b"AAAA BBBB CCCC 2";
        assert_eq!(content1.len(), content2.len());

        {
            let mut f1 = File::create(&file1_path).unwrap();
            f1.write_all(content1).unwrap();
            f1.sync_all().unwrap();
        }
        {
            let mut f2 = File::create(&file2_path).unwrap();
            f2.write_all(content2).unwrap();
            f2.sync_all().unwrap();
        }

        let hash1 = compute_file_hash(&file1_path).unwrap();
        let hash2 = compute_file_hash(&file2_path).unwrap();
        assert_ne!(
            hash1, hash2,
            "Hashes must differ for different content of identical size"
        );
    }

    #[test]
    fn test_security_out_of_bounds_rejection() {
        let root_dir = Path::new(r"C:\");
        let win_dir = Path::new(r"C:\Windows\System32");
        let prog_files = Path::new(r"C:\Program Files");
        let rel_escape = Path::new(r"..\..\..\Windows");

        assert!(validate_path_in_user_profile(root_dir).is_err());
        assert!(validate_path_in_user_profile(win_dir).is_err());
        assert!(validate_path_in_user_profile(prog_files).is_err());
        assert!(validate_path_in_user_profile(rel_escape).is_err());

        if let Ok(user_profile) = get_user_profile_dir() {
            // USERPROFILE root itself must be rejected
            assert!(
                validate_path_in_user_profile(&user_profile).is_err(),
                "USERPROFILE root must be rejected"
            );
            assert!(
                delete_target_files(vec![user_profile.to_string_lossy().to_string()]).is_err(),
                "delete_target_files must reject USERPROFILE root"
            );

            // Nonexistent path must fail closed on canonicalize()
            let missing = user_profile.join("nonexistent_guard_test_dir_998877");
            assert!(validate_path_in_user_profile(&missing).is_err());

            let valid_sub = user_profile.join("Downloads");
            if valid_sub.exists() {
                assert!(validate_path_in_user_profile(&valid_sub).is_ok());
            }

            let temp_sub = tempdir().unwrap();
            assert!(validate_path_in_user_profile(temp_sub.path()).is_ok());

            let traversal_outside = user_profile.join("..").join("Windows");
            assert!(validate_path_in_user_profile(&traversal_outside).is_err());
        }
    }

    #[test]
    fn test_compute_partial_file_hash() {
        let temp = tempfile::NamedTempFile::new().unwrap();
        let content = vec![0xABu8; 8192];
        std::fs::write(temp.path(), &content).unwrap();

        let partial_hash = compute_partial_file_hash(temp.path()).unwrap();
        let full_hash = compute_file_hash(temp.path()).unwrap();

        assert_ne!(partial_hash, full_hash);

        let temp_small = tempfile::NamedTempFile::new().unwrap();
        let content_small = vec![0xCDu8; 1024];
        std::fs::write(temp_small.path(), &content_small).unwrap();

        let partial_small = compute_partial_file_hash(temp_small.path()).unwrap();
        let full_small = compute_file_hash(temp_small.path()).unwrap();

        assert_eq!(partial_small, full_small);
    }

    #[test]
    fn test_partial_hash_head_mid_tail_distinguishes_header_collisions() {
        let dir = tempdir().unwrap();
        let f_a = dir.path().join("same_head_a.bin");
        let f_b = dir.path().join("same_head_b.bin");

        // 32KB files with identical first 8KB, differing at tail and middle
        let mut buf_a = vec![0xAAu8; 32768];
        let mut buf_b = vec![0xAAu8; 32768];
        buf_b[16384] = 0xBB; // middle differs
        buf_b[32767] = 0xCC; // tail differs

        std::fs::write(&f_a, &buf_a).unwrap();
        std::fs::write(&f_b, &buf_b).unwrap();

        let h_a = compute_partial_file_hash(&f_a).unwrap();
        let h_b = compute_partial_file_hash(&f_b).unwrap();
        assert_ne!(h_a, h_b, "Head+mid+tail partial hash must distinguish identical headers");

        // Make buf_a match buf_b at tail too -> middle still differs
        buf_a[32767] = 0xCC;
        std::fs::write(&f_a, &buf_a).unwrap();
        let h_a2 = compute_partial_file_hash(&f_a).unwrap();
        assert_ne!(h_a2, h_b, "Middle 4KB sample must distinguish identical head and tail");
    }
}
