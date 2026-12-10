use std::ffi::OsString;
use std::fs::File;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_FILES, FILETIME, HANDLE,
    INVALID_HANDLE_VALUE,
};
use windows::Win32::Storage::FileSystem::{
    FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW, FindNextFileW,
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_FLAG_SEQUENTIAL_SCAN, FIND_FIRST_EX_FLAGS, FIND_FIRST_EX_LARGE_FETCH, WIN32_FIND_DATAW,
};

const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
const IO_REPARSE_TAG_SYMLINK: u32 = 0xA000_000C;

/// Windows FILETIME epoch (1601-01-01) to Unix epoch (1970-01-01) in 100ns ticks.
const WINDOWS_TO_UNIX_EPOCH_TICKS: u64 = 116_444_736_000_000_000;

/// Converts a Win32 `FILETIME` directly to Unix timestamp seconds without any extra syscall.
#[inline]
pub fn filetime_to_unix_secs(ft: FILETIME) -> u64 {
    let ticks = ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64);
    if ticks >= WINDOWS_TO_UNIX_EPOCH_TICKS {
        (ticks - WINDOWS_TO_UNIX_EPOCH_TICKS) / 10_000_000
    } else {
        0
    }
}

/// RAII guard for Win32 `FindFirstFileExW` handle.
struct FindHandle(HANDLE);

impl Drop for FindHandle {
    #[inline]
    fn drop(&mut self) {
        if self.0 != INVALID_HANDLE_VALUE && !self.0.is_invalid() {
            unsafe {
                let _ = FindClose(self.0);
            }
        }
    }
}

/// Metadata extracted directly from `WIN32_FIND_DATAW` during directory enumeration.
#[derive(Debug, Clone)]
pub struct WinDirEntry {
    pub name: String,
    pub is_dir: bool,
    pub is_reparse: bool,
    pub is_readonly: bool,
    pub size_bytes: u64,
    pub modified_timestamp: u64,
}

/// Opens a file with `FILE_FLAG_SEQUENTIAL_SCAN` hint for optimal streaming throughput on Windows.
#[inline]
pub fn open_file_sequential(path: &Path) -> std::io::Result<File> {
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_SEQUENTIAL_SCAN.0)
        .open(path)
}

/// Builds a null-terminated UTF-16 `\\?\...\*` search pattern for `FindFirstFileExW`.
/// Supports paths > 260 characters (`MAX_PATH`) while normalizing forward slashes.
fn build_win32_search_pattern(dir: &Path) -> Vec<u16> {
    let os_units: Vec<u16> = dir.as_os_str().encode_wide().collect();

    // Normalize `/` to `\`
    let mut normalized = Vec::with_capacity(os_units.len() + 8);
    let has_unc_prefix = os_units.starts_with(&[92, 92, 63, 92]); // \\?\
    let is_network_unc = !has_unc_prefix && os_units.starts_with(&[92, 92]); // \\server\share
    let is_drive_abs = os_units.len() >= 2 && os_units[1] == (b':' as u16);

    if has_unc_prefix {
        for &u in &os_units {
            normalized.push(if u == (b'/' as u16) { b'\\' as u16 } else { u });
        }
    } else if is_network_unc {
        // \\server\share -> \\?\UNC\server\share
        for &u in &[92u16, 92, 63, 92, b'U' as u16, b'N' as u16, b'C' as u16, 92] {
            normalized.push(u);
        }
        for &u in &os_units[2..] {
            normalized.push(if u == (b'/' as u16) { b'\\' as u16 } else { u });
        }
    } else if is_drive_abs && os_units.len() >= 3 && (os_units[2] == (b'\\' as u16) || os_units[2] == (b'/' as u16)) {
        for &u in &[92u16, 92, 63, 92] {
            normalized.push(u);
        }
        for &u in &os_units {
            normalized.push(if u == (b'/' as u16) { b'\\' as u16 } else { u });
        }
    } else {
        for &u in &os_units {
            normalized.push(if u == (b'/' as u16) { b'\\' as u16 } else { u });
        }
    }

    if !normalized.ends_with(&[b'\\' as u16]) {
        normalized.push(b'\\' as u16);
    }
    normalized.push(b'*' as u16);
    normalized.push(0);
    normalized
}

/// Converts null-terminated `cFileName` UTF-16 buffer to `String` and detects `.` / `..`.
#[inline]
fn decode_find_name(raw: &[u16]) -> Option<String> {
    let len = raw.iter().position(|&c| c == 0).unwrap_or(raw.len());
    let slice = &raw[..len];
    if slice.is_empty()
        || (slice.len() == 1 && slice[0] == b'.' as u16)
        || (slice.len() == 2 && slice[0] == b'.' as u16 && slice[1] == b'.' as u16)
    {
        return None;
    }
    Some(String::from_utf16(slice).unwrap_or_else(|_| {
        OsString::from_wide(slice).to_string_lossy().into_owned()
    }))
}

/// Enumerates all immediate children of `dir` using Win32 `FindFirstFileExW`
/// with `FindExInfoBasic` (skips 8.3 short-name generation) and `FIND_FIRST_EX_LARGE_FETCH`.
/// Passes each child directly to `visitor` without intermediate `Vec` or `PathBuf` allocations.
pub fn visit_dir_win32<F>(dir: &Path, cancel: Option<&AtomicBool>, mut visitor: F)
where
    F: FnMut(WinDirEntry),
{
    if let Some(c) = cancel {
        if c.load(Ordering::Relaxed) {
            return;
        }
    }

    let pattern = build_win32_search_pattern(dir);
    let mut find_data = WIN32_FIND_DATAW::default();

    let handle_res = unsafe {
        FindFirstFileExW(
            PCWSTR(pattern.as_ptr()),
            FindExInfoBasic,
            &mut find_data as *mut WIN32_FIND_DATAW as *mut std::ffi::c_void,
            FindExSearchNameMatch,
            None,
            FIND_FIRST_EX_LARGE_FETCH,
        )
    };

    let handle = match handle_res {
        Ok(h) if h != INVALID_HANDLE_VALUE && !h.is_invalid() => FindHandle(h),
        Ok(_) => return,
        Err(err) => {
            let code = err.code().0 as u32 & 0xFFFF;
            if code != ERROR_ACCESS_DENIED.0 && code != ERROR_FILE_NOT_FOUND.0 {
                // Fallback without FIND_FIRST_EX_LARGE_FETCH for exotic virtual/network filesystems
                let fallback = unsafe {
                    FindFirstFileExW(
                        PCWSTR(pattern.as_ptr()),
                        FindExInfoBasic,
                        &mut find_data as *mut WIN32_FIND_DATAW as *mut std::ffi::c_void,
                        FindExSearchNameMatch,
                        None,
                        FIND_FIRST_EX_FLAGS(0),
                    )
                };
                match fallback {
                    Ok(h) if h != INVALID_HANDLE_VALUE && !h.is_invalid() => FindHandle(h),
                    _ => return,
                }
            } else {
                return;
            }
        }
    };

    loop {
        if let Some(c) = cancel {
            if c.load(Ordering::Relaxed) {
                break;
            }
        }

        if let Some(name) = decode_find_name(&find_data.cFileName) {
            let attrs = find_data.dwFileAttributes;
            let is_reparse = (attrs & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0
                && (find_data.dwReserved0 == IO_REPARSE_TAG_SYMLINK
                    || find_data.dwReserved0 == IO_REPARSE_TAG_MOUNT_POINT);
            let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY.0) != 0;
            let is_readonly = (attrs & FILE_ATTRIBUTE_READONLY.0) != 0;
            let size_bytes = if is_dir {
                0
            } else {
                ((find_data.nFileSizeHigh as u64) << 32) | (find_data.nFileSizeLow as u64)
            };
            let modified_timestamp = filetime_to_unix_secs(find_data.ftLastWriteTime);

            visitor(WinDirEntry {
                name,
                is_dir,
                is_reparse,
                is_readonly,
                size_bytes,
                modified_timestamp,
            });
        }

        let next_res = unsafe { FindNextFileW(handle.0, &mut find_data) };
        if let Err(err) = next_res {
            let code = err.code().0 as u32 & 0xFFFF;
            if code != ERROR_NO_MORE_FILES.0 {
                log::debug!("[WinFS] FindNextFileW stopped on {:?}: {}", dir, err);
            }
            break;
        }
    }
}

/// Parallel recursive file traversal using Win32 `FindFirstFileExW` + `rayon` work-stealing.
/// Does not follow directory symlinks/junctions (`is_reparse == true`).
/// Calls `on_dir` once per visited directory with `(dir_path, immediate_files)` and folds
/// thread-local state via `init` + `reduce`.
pub fn walk_files_parallel<S, Init, OnDir, Reduce>(
    root: &Path,
    cancel: Option<&AtomicBool>,
    init: &Init,
    on_dir: &OnDir,
    reduce: &Reduce,
) -> S
where
    S: Send,
    Init: Fn() -> S + Sync,
    OnDir: Fn(&mut S, &Path, &[WinDirEntry]) + Sync,
    Reduce: Fn(S, S) -> S + Sync,
{
    fn recurse<S, Init, OnDir, Reduce>(
        dir: &Path,
        cancel: Option<&AtomicBool>,
        init: &Init,
        on_dir: &OnDir,
        reduce: &Reduce,
    ) -> S
    where
        S: Send,
        Init: Fn() -> S + Sync,
        OnDir: Fn(&mut S, &Path, &[WinDirEntry]) + Sync,
        Reduce: Fn(S, S) -> S + Sync,
    {
        if let Some(c) = cancel {
            if c.load(Ordering::Relaxed) {
                return init();
            }
        }

        let mut files = Vec::new();
        let mut subdirs: Vec<PathBuf> = Vec::new();

        visit_dir_win32(dir, cancel, |entry| {
            if entry.is_dir {
                // Do not traverse junctions/symlinks (matches WalkDir::follow_links(false))
                if !entry.is_reparse {
                    subdirs.push(dir.join(&entry.name));
                }
            } else if !entry.is_reparse {
                files.push(entry);
            }
        });

        let mut acc = init();
        if !files.is_empty() {
            on_dir(&mut acc, dir, &files);
        }

        if subdirs.is_empty() {
            return acc;
        }

        if subdirs.len() == 1 {
            let sub_acc = recurse(&subdirs[0], cancel, init, on_dir, reduce);
            return reduce(acc, sub_acc);
        }

        use rayon::prelude::*;
        let sub_acc = subdirs
            .into_par_iter()
            .map(|sub| recurse(&sub, cancel, init, on_dir, reduce))
            .reduce(init, reduce);

        reduce(acc, sub_acc)
    }

    recurse(root, cancel, init, on_dir, reduce)
}

/// Fast directory byte/file counter using parallel Win32 `FindFirstFileExW` + `rayon`.
pub fn count_dir_size_and_files_parallel(path: &Path) -> (u64, u64) {
    if !path.exists() {
        return (0, 0);
    }
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if meta.is_file() || meta.file_type().is_symlink() {
            return (meta.len(), 1);
        }
    }

    walk_files_parallel(
        path,
        None,
        &|| (0u64, 0u64),
        &|acc, _dir, files| {
            for f in files {
                acc.0 = acc.0.saturating_add(f.size_bytes);
                acc.1 = acc.1.saturating_add(1);
            }
        },
        &|a, b| (a.0.saturating_add(b.0), a.1.saturating_add(b.1)),
    )
}
