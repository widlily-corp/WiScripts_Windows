use crate::error::AppError;
use crate::storage::win_fs::{count_dir_size_and_files_parallel, visit_dir_win32};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ShaderCacheEntry {
    pub id: String,
    pub name: String,
    pub vendor: String,
    pub path: String,
    pub size_bytes: u64,
    pub file_count: u64,
    pub exists: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ShaderScanSummary {
    pub entries: Vec<ShaderCacheEntry>,
    pub total_bytes: u64,
    pub total_files: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ShaderNukeResult {
    pub bytes_freed: u64,
    pub files_removed: u64,
    pub skipped_locked_count: u64,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct ShaderCacheDefinition {
    pub id: &'static str,
    pub name: &'static str,
    pub vendor: &'static str,
    pub path_resolver: fn() -> Option<PathBuf>,
}

fn get_local_appdata() -> Option<PathBuf> {
    dirs::data_local_dir().or_else(|| {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    })
}

fn get_roaming_appdata() -> Option<PathBuf> {
    dirs::config_dir().or_else(|| {
        std::env::var_os("APPDATA").map(PathBuf::from)
    })
}

pub fn get_definitions() -> Vec<ShaderCacheDefinition> {
    vec![
        // 1. DirectX Shader Caches
        ShaderCacheDefinition {
            id: "dx_d3dscache",
            name: "DirectX D3D Shader Cache",
            vendor: "DirectX",
            path_resolver: || get_local_appdata().map(|p| p.join("D3DSCache")),
        },
        ShaderCacheDefinition {
            id: "dx_graphics_cache",
            name: "Microsoft DirectX Graphics Cache",
            vendor: "DirectX",
            path_resolver: || get_local_appdata().map(|p| p.join("Microsoft").join("DirectX Graphics Cache")),
        },
        // 2. NVIDIA Shader Caches
        ShaderCacheDefinition {
            id: "nvidia_dxcache",
            name: "NVIDIA DirectX Shader Cache (DXCache)",
            vendor: "NVIDIA",
            path_resolver: || get_local_appdata().map(|p| p.join("NVIDIA").join("DXCache")),
        },
        ShaderCacheDefinition {
            id: "nvidia_glcache",
            name: "NVIDIA OpenGL/Vulkan Cache (GLCache)",
            vendor: "NVIDIA",
            path_resolver: || get_local_appdata().map(|p| p.join("NVIDIA").join("GLCache")),
        },
        ShaderCacheDefinition {
            id: "nvidia_compute",
            name: "NVIDIA Compute Shader Cache",
            vendor: "NVIDIA",
            path_resolver: || get_roaming_appdata().map(|p| p.join("NVIDIA").join("ComputeCache")),
        },
        // 3. AMD Shader Caches
        ShaderCacheDefinition {
            id: "amd_dxcache",
            name: "AMD Radeon DirectX Shader Cache (DxCache)",
            vendor: "AMD",
            path_resolver: || get_local_appdata().map(|p| p.join("AMD").join("DxCache")),
        },
        ShaderCacheDefinition {
            id: "amd_glcache",
            name: "AMD Radeon OpenGL/Vulkan Cache (GLCache)",
            vendor: "AMD",
            path_resolver: || get_local_appdata().map(|p| p.join("AMD").join("GLCache")),
        },
        // 4. Intel Graphics Cache
        ShaderCacheDefinition {
            id: "intel_shader_cache",
            name: "Intel Arc & Iris Shader Cache",
            vendor: "Intel",
            path_resolver: || get_local_appdata().map(|p| p.join("Intel").join("ShaderCache")),
        },
    ]
}

pub fn scan_directory_safe<P: AsRef<Path>>(path: P) -> (u64, u64) {
    count_dir_size_and_files_parallel(path.as_ref())
}

pub fn scan_shader_caches() -> Result<ShaderScanSummary, AppError> {
    let defs = get_definitions();

    let entries: Vec<ShaderCacheEntry> = defs
        .into_par_iter()
        .filter_map(|def| {
            let path = (def.path_resolver)()?;
            let path_str = path.to_string_lossy().into_owned();
            let exists = path.exists();
            let (size_bytes, file_count) = if exists {
                scan_directory_safe(&path)
            } else {
                (0, 0)
            };

            Some(ShaderCacheEntry {
                id: def.id.to_string(),
                name: def.name.to_string(),
                vendor: def.vendor.to_string(),
                path: path_str,
                size_bytes,
                file_count,
                exists,
            })
        })
        .collect();

    let total_bytes: u64 = entries.iter().map(|e| e.size_bytes).sum();
    let total_files: u64 = entries.iter().map(|e| e.file_count).sum();

    Ok(ShaderScanSummary {
        entries,
        total_bytes,
        total_files,
    })
}

#[derive(Default)]
struct ShaderNukeAcc {
    bytes_freed: u64,
    files_removed: u64,
    skipped_locked_count: u64,
    errors: Vec<String>,
}

impl ShaderNukeAcc {
    fn merge(mut self, mut other: Self) -> Self {
        self.bytes_freed = self.bytes_freed.saturating_add(other.bytes_freed);
        self.files_removed = self.files_removed.saturating_add(other.files_removed);
        self.skipped_locked_count = self
            .skipped_locked_count
            .saturating_add(other.skipped_locked_count);
        self.errors.append(&mut other.errors);
        self
    }
}

fn nuke_shader_dir_parallel(dir: &Path, remove_self: bool) -> ShaderNukeAcc {
    let mut files: Vec<(String, u64)> = Vec::new();
    let mut subdirs: Vec<PathBuf> = Vec::new();

    visit_dir_win32(dir, None, |entry| {
        if entry.is_dir {
            if entry.is_reparse {
                let _ = std::fs::remove_dir(dir.join(&entry.name));
            } else {
                subdirs.push(dir.join(&entry.name));
            }
        } else {
            files.push((entry.name, entry.size_bytes));
        }
    });

    let mut acc = if files.len() < 16 {
        let mut local = ShaderNukeAcc::default();
        for (name, file_size) in files {
            let path = dir.join(name);
            match std::fs::remove_file(&path) {
                Ok(_) => {
                    local.bytes_freed += file_size;
                    local.files_removed += 1;
                }
                Err(err) => {
                    if err.raw_os_error() == Some(32) {
                        local.skipped_locked_count += 1;
                    } else {
                        local.errors.push(format!("{}: {}", path.display(), err));
                    }
                }
            }
        }
        local
    } else {
        files
            .into_par_iter()
            .fold(ShaderNukeAcc::default, |mut local, (name, file_size)| {
                let path = dir.join(name);
                match std::fs::remove_file(&path) {
                    Ok(_) => {
                        local.bytes_freed += file_size;
                        local.files_removed += 1;
                    }
                    Err(err) => {
                        // Raw OS error 32 on Windows is ERROR_SHARING_VIOLATION
                        if err.raw_os_error() == Some(32) {
                            local.skipped_locked_count += 1;
                        } else {
                            local.errors.push(format!("{}: {}", path.display(), err));
                        }
                    }
                }
                local
            })
            .reduce(ShaderNukeAcc::default, ShaderNukeAcc::merge)
    };

    if !subdirs.is_empty() {
        let sub_acc = if subdirs.len() == 1 {
            nuke_shader_dir_parallel(&subdirs[0], true)
        } else {
            subdirs
                .into_par_iter()
                .map(|sub| nuke_shader_dir_parallel(&sub, true))
                .reduce(ShaderNukeAcc::default, ShaderNukeAcc::merge)
        };
        acc = acc.merge(sub_acc);
    }

    if remove_self {
        let _ = std::fs::remove_dir(dir);
    }

    acc
}

pub fn nuke_shader_caches(selected_ids: Option<Vec<String>>) -> Result<ShaderNukeResult, AppError> {
    let defs = get_definitions();

    let target_defs: Vec<ShaderCacheDefinition> = if let Some(ref ids) = selected_ids {
        if ids.is_empty() {
            return Ok(ShaderNukeResult {
                bytes_freed: 0,
                files_removed: 0,
                skipped_locked_count: 0,
                errors: Vec::new(),
            });
        } else {
            defs.into_iter()
                .filter(|d| ids.iter().any(|id| id == d.id))
                .collect()
        }
    } else {
        defs
    };

    let acc = target_defs
        .into_par_iter()
        .filter_map(|def| (def.path_resolver)())
        .filter(|target_dir| target_dir.exists())
        .map(|target_dir| nuke_shader_dir_parallel(&target_dir, false))
        .reduce(ShaderNukeAcc::default, ShaderNukeAcc::merge);

    Ok(ShaderNukeResult {
        bytes_freed: acc.bytes_freed,
        files_removed: acc.files_removed,
        skipped_locked_count: acc.skipped_locked_count,
        errors: acc.errors,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::io::Write;
    use walkdir::WalkDir;

    #[test]
    fn test_shader_definitions_present() {
        let defs = get_definitions();
        assert!(defs.len() >= 6);
        assert!(defs.iter().any(|d| d.vendor == "DirectX"));
        assert!(defs.iter().any(|d| d.vendor == "NVIDIA"));
        assert!(defs.iter().any(|d| d.vendor == "AMD"));
    }

    #[test]
    fn test_scan_and_nuke_mock_directory() {
        let temp_dir = std::env::temp_dir().join("wiscripts_test_shader_nuker");
        let _ = std::fs::remove_dir_all(&temp_dir);
        std::fs::create_dir_all(&temp_dir).unwrap();

        let file1_path = temp_dir.join("test_shader1.bin");
        let file2_path = temp_dir.join("test_shader2.bin");

        {
            let mut f1 = File::create(&file1_path).unwrap();
            f1.write_all(b"shader bytecode content 1234567890").unwrap();
            let mut f2 = File::create(&file2_path).unwrap();
            f2.write_all(b"shader bytecode content ABCDEFGHIJ").unwrap();
        }

        let (size, count) = scan_directory_safe(&temp_dir);
        assert_eq!(count, 2);
        assert!(size > 50);

        // Clean mock dir directly using safe logic
        let mut freed = 0;
        let mut removed = 0;
        for entry in WalkDir::new(&temp_dir).into_iter().filter_map(|e| e.ok()) {
            if entry.file_type().is_file() {
                let sz = entry.metadata().unwrap().len();
                if std::fs::remove_file(entry.path()).is_ok() {
                    freed += sz;
                    removed += 1;
                }
            }
        }

        assert_eq!(removed, 2);
        assert_eq!(freed, size);

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_nuke_shader_caches_empty_selection_deletes_nothing() {
        let res = nuke_shader_caches(Some(Vec::new())).unwrap();
        assert_eq!(res.files_removed, 0);
        assert_eq!(res.bytes_freed, 0);
        assert_eq!(res.skipped_locked_count, 0);
    }
}
