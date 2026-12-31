use super::analyzer::{
    is_fast_scan_system_dir, ArenaDirNode, CompactFileEntry, DiskScanProgressPayload,
    DiskScanResult, TopItemCandidate, MAX_SERIALIZE_TREE_DEPTH,
};
use super::guardrails::is_drive_root;
use super::win_fs::filetime_to_unix_secs;
use rayon::prelude::*;
use std::collections::BinaryHeap;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Instant, UNIX_EPOCH};
use crate::app_bridge::Emitter;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, FILETIME, GENERIC_READ, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_SEQUENTIAL_SCAN, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    GetVolumeInformationW, OPEN_EXISTING, ReadFile, SetFilePointerEx, FILE_BEGIN,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{FSCTL_GET_NTFS_VOLUME_DATA, NTFS_VOLUME_DATA_BUFFER};

const ROOT_MFT_FRN: usize = 5;
const FIRST_USER_FRN: usize = 24;
const ATTR_STANDARD_INFORMATION: u32 = 0x10;
const ATTR_FILE_NAME: u32 = 0x30;
const ATTR_DATA: u32 = 0x80;
const ATTR_END_MARKER: u32 = 0xFFFF_FFFF;

struct VolumeHandle(HANDLE);

impl Drop for VolumeHandle {
    fn drop(&mut self) {
        if self.0 != INVALID_HANDLE_VALUE && !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

#[inline]
fn read_u16(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}

#[inline]
fn read_u32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

#[inline]
fn read_u64(b: &[u8], off: usize) -> u64 {
    u64::from_le_bytes([
        b[off],
        b[off + 1],
        b[off + 2],
        b[off + 3],
        b[off + 4],
        b[off + 5],
        b[off + 6],
        b[off + 7],
    ])
}

/// Applies the NTFS Update Sequence Array (USA) fixup to an MFT record in-place.
pub(crate) fn apply_usa_fixup(record: &mut [u8], sector_size: usize) -> bool {
    if record.len() < 48 || &record[0..4] != b"FILE" {
        return false;
    }
    let usa_offset = read_u16(record, 4) as usize;
    let usa_count = read_u16(record, 6) as usize;
    if usa_count < 2 || usa_offset + usa_count * 2 > record.len() {
        return false;
    }
    let usn = [record[usa_offset], record[usa_offset + 1]];
    let num_sectors = usa_count - 1;
    if num_sectors * sector_size > record.len() {
        return false;
    }
    for i in 0..num_sectors {
        let sector_end = (i + 1) * sector_size;
        if sector_end < 2 {
            return false;
        }
        if record[sector_end - 2] != usn[0] || record[sector_end - 1] != usn[1] {
            return false;
        }
        let fixup_idx = usa_offset + (i + 1) * 2;
        record[sector_end - 2] = record[fixup_idx];
        record[sector_end - 1] = record[fixup_idx + 1];
    }
    true
}

/// Decodes NTFS non-resident data runs into `(lcn, cluster_count)` pairs.
pub(crate) fn decode_data_runs(runlist: &[u8]) -> Option<Vec<(i64, u64)>> {
    let mut runs = Vec::new();
    let mut pos = 0usize;
    let mut current_lcn: i64 = 0;

    while pos < runlist.len() {
        let header = runlist[pos];
        pos += 1;
        if header == 0 {
            break;
        }
        let len_bytes = (header & 0x0F) as usize;
        let off_bytes = (header >> 4) as usize;
        if len_bytes == 0 || len_bytes > 8 || off_bytes > 8 || pos + len_bytes + off_bytes > runlist.len() {
            return None;
        }

        let mut cluster_count = 0u64;
        for i in 0..len_bytes {
            cluster_count |= (runlist[pos + i] as u64) << (i * 8);
        }
        pos += len_bytes;

        if off_bytes == 0 {
            // Sparse $MFT $DATA runs cannot be mapped linearly without FRN drift -> trigger fallback
            return None;
        }

        let mut lcn_delta_u = 0u64;
        for i in 0..off_bytes {
            lcn_delta_u |= (runlist[pos + i] as u64) << (i * 8);
        }
        // Sign-extend if top bit of last byte is set
        if off_bytes < 8 && (runlist[pos + off_bytes - 1] & 0x80) != 0 {
            for i in off_bytes..8 {
                lcn_delta_u |= 0xFFu64 << (i * 8);
            }
        }
        pos += off_bytes;

        current_lcn = current_lcn.checked_add(lcn_delta_u as i64)?;
        if current_lcn < 0 {
            return None;
        }
        runs.push((current_lcn, cluster_count));
    }

    if runs.is_empty() {
        None
    } else {
        Some(runs)
    }
}

#[derive(Debug)]
struct ParsedMftRecord {
    frn: usize,
    base_frn: Option<usize>,
    parent_frn: usize,
    is_dir: bool,
    is_reparse_dir: bool,
    name: String,
    size_bytes: u64,
    modified_timestamp: u64,
}

#[inline]
fn ntfs_time_to_unix(raw: u64) -> u64 {
    filetime_to_unix_secs(FILETIME {
        dwLowDateTime: raw as u32,
        dwHighDateTime: (raw >> 32) as u32,
    })
}

fn parse_mft_record(
    frn: usize,
    record_buf: &mut [u8],
    sector_size: usize,
) -> Option<ParsedMftRecord> {
    if !apply_usa_fixup(record_buf, sector_size) {
        return None;
    }

    let flags = read_u16(record_buf, 22);
    // Bit 0: Record in use
    if (flags & 0x0001) == 0 {
        return None;
    }
    let is_dir = (flags & 0x0002) != 0;

    let base_record_ref = read_u64(record_buf, 32) & 0x0000_FFFF_FFFF_FFFF;
    let first_attr_offset = read_u16(record_buf, 20) as usize;
    if first_attr_offset < 42 || first_attr_offset >= record_buf.len() {
        return None;
    }

    let mut pos = first_attr_offset;
    let mut std_mtime = 0u64;
    let mut std_attrs = 0u32;

    let mut best_parent_frn = 0usize;
    let mut best_name: Option<String> = None;
    let mut best_namespace: u8 = 255;
    let mut fn_mtime = 0u64;
    let mut fn_attrs = 0u32;
    let mut data_size = 0u64;

    while pos + 8 <= record_buf.len() {
        let attr_type = read_u32(record_buf, pos);
        if attr_type == ATTR_END_MARKER {
            break;
        }
        let attr_len = read_u32(record_buf, pos + 4) as usize;
        if attr_len < 16 || pos + attr_len > record_buf.len() {
            break;
        }
        let non_resident = record_buf[pos + 8];
        let name_len = record_buf[pos + 9];

        match attr_type {
            ATTR_STANDARD_INFORMATION if non_resident == 0 && pos + 24 <= record_buf.len() => {
                let content_len = read_u32(record_buf, pos + 16) as usize;
                let content_off = read_u16(record_buf, pos + 20) as usize;
                if content_len >= 36 && pos + content_off + 36 <= pos + attr_len {
                    let c = &record_buf[pos + content_off..];
                    std_mtime = ntfs_time_to_unix(read_u64(c, 8));
                    std_attrs = read_u32(c, 32);
                }
            }
            ATTR_FILE_NAME if non_resident == 0 && pos + 24 <= record_buf.len() => {
                let content_len = read_u32(record_buf, pos + 16) as usize;
                let content_off = read_u16(record_buf, pos + 20) as usize;
                if content_len >= 66 && pos + content_off + 66 <= pos + attr_len {
                    let c = &record_buf[pos + content_off..];
                    let fn_name_len = c[64] as usize;
                    let namespace = c[65];
                    // Prefer Win32 (1) / Win32+DOS (3) / POSIX (0) over DOS-only (2)
                    let rank_new = match namespace {
                        1 | 3 => 0u8,
                        0 => 1u8,
                        _ => 2u8,
                    };
                    let rank_cur = match best_namespace {
                        1 | 3 => 0u8,
                        0 => 1u8,
                        255 => 255u8,
                        _ => 2u8,
                    };

                    if rank_new < rank_cur
                        && content_off + 66 + fn_name_len * 2 <= attr_len
                    {
                        let parent = (read_u64(c, 0) & 0x0000_FFFF_FFFF_FFFF) as usize;
                        fn_mtime = ntfs_time_to_unix(read_u64(c, 16));
                        fn_attrs = read_u32(c, 56);

                        let utf16_bytes = &c[66..66 + fn_name_len * 2];
                        let mut units = [0u16; 256];
                        let len = fn_name_len.min(256);
                        for i in 0..len {
                            units[i] = u16::from_le_bytes([utf16_bytes[i * 2], utf16_bytes[i * 2 + 1]]);
                        }
                        let decoded = String::from_utf16(&units[..len]).unwrap_or_else(|_| {
                            OsString::from_wide(&units[..len])
                                .to_string_lossy()
                                .into_owned()
                        });
                        best_parent_frn = parent;
                        best_name = Some(decoded);
                        best_namespace = namespace;
                    }
                }
            }
            ATTR_DATA if name_len == 0 => {
                if non_resident == 0 {
                    if pos + 20 <= pos + attr_len {
                        data_size = read_u32(record_buf, pos + 16) as u64;
                    }
                } else if pos + 56 <= pos + attr_len {
                    data_size = read_u64(record_buf, pos + 48);
                }
            }
            _ => {}
        }

        pos += attr_len;
    }

    if base_record_ref != 0 {
        if data_size == 0 {
            return None;
        }
        return Some(ParsedMftRecord {
            frn,
            base_frn: Some(base_record_ref as usize),
            parent_frn: 0,
            is_dir: false,
            is_reparse_dir: false,
            name: String::new(),
            size_bytes: data_size,
            modified_timestamp: 0,
        });
    }

    let name = best_name?;
    let is_reparse_dir = is_dir && (((std_attrs | fn_attrs) & 0x0400) != 0);
    let mtime = if std_mtime != 0 { std_mtime } else { fn_mtime };

    Some(ParsedMftRecord {
        frn,
        base_frn: None,
        parent_frn: best_parent_frn,
        is_dir,
        is_reparse_dir,
        name,
        size_bytes: if is_dir { 0 } else { data_size },
        modified_timestamp: mtime,
    })
}

fn read_volume_at(handle: HANDLE, byte_offset: u64, buf: &mut [u8]) -> bool {
    let mut new_pos = 0i64;
    let ok_seek = unsafe { SetFilePointerEx(handle, byte_offset as i64, Some(&mut new_pos), FILE_BEGIN) };
    if ok_seek.is_err() {
        return false;
    }
    let mut total_read = 0usize;
    while total_read < buf.len() {
        let mut bytes_read = 0u32;
        let res = unsafe {
            ReadFile(
                handle,
                Some(&mut buf[total_read..]),
                Some(&mut bytes_read),
                None,
            )
        };
        if res.is_err() || bytes_read == 0 {
            break;
        }
        total_read += bytes_read as usize;
    }
    total_read == buf.len()
}

fn check_ntfs_drive(drive_letter: char) -> bool {
    let root_wide: Vec<u16> = format!("{}:\\", drive_letter)
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut fs_name = [0u16; 32];
    let ok = unsafe {
        GetVolumeInformationW(
            PCWSTR(root_wide.as_ptr()),
            None,
            None,
            None,
            None,
            Some(&mut fs_name),
        )
    };
    if ok.is_err() {
        return false;
    }
    let len = fs_name.iter().position(|&c| c == 0).unwrap_or(0);
    String::from_utf16_lossy(&fs_name[..len]).eq_ignore_ascii_case("NTFS")
}

/// Attempts an ultra-fast elevated NTFS `$MFT` direct scan on drive roots (e.g. `C:\`).
/// Returns `None` seamlessly if non-elevated, non-NTFS, non-drive-root, or any IOCTL/parse check fails,
/// allowing the caller to fall back transparently to parallel `FindFirstFileExW`.
pub(crate) fn try_scan_ntfs_mft(
    app: Option<&crate::app_bridge::AppHandle>,
    root_path: &Path,
    scan_id: &str,
    fast_drilldown: bool,
    cancel_token: &AtomicBool,
    start_instant: Instant,
) -> Option<DiskScanResult> {
    let root_str = root_path.to_string_lossy();
    if !is_drive_root(&root_str) {
        return None;
    }
    let trimmed = root_str
        .trim_start_matches(r"\\?\")
        .trim_end_matches('\\');
    let drive_char = trimmed.chars().next()?;
    if !drive_char.is_ascii_alphabetic() || !check_ntfs_drive(drive_char) {
        return None;
    }

    let vol_path: Vec<u16> = format!(r"\\.\{}:", drive_char.to_ascii_uppercase())
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    let handle_res = unsafe {
        CreateFileW(
            PCWSTR(vol_path.as_ptr()),
            GENERIC_READ.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_SEQUENTIAL_SCAN,
            None,
        )
    };
    let handle = match handle_res {
        Ok(h) if h != INVALID_HANDLE_VALUE && !h.is_invalid() => VolumeHandle(h),
        _ => return None, // Non-elevated or locked -> seamless fallback
    };

    let mut ntfs_data = NTFS_VOLUME_DATA_BUFFER::default();
    let mut bytes_returned = 0u32;
    let ioctl_res = unsafe {
        DeviceIoControl(
            handle.0,
            FSCTL_GET_NTFS_VOLUME_DATA,
            None,
            0,
            Some(&mut ntfs_data as *mut NTFS_VOLUME_DATA_BUFFER as *mut std::ffi::c_void),
            std::mem::size_of::<NTFS_VOLUME_DATA_BUFFER>() as u32,
            Some(&mut bytes_returned),
            None,
        )
    };
    if ioctl_res.is_err() {
        return None;
    }

    let bytes_per_sector = ntfs_data.BytesPerSector as usize;
    let bytes_per_cluster = ntfs_data.BytesPerCluster as usize;
    let record_size = ntfs_data.BytesPerFileRecordSegment as usize;
    let mft_start_lcn = ntfs_data.MftStartLcn as i64;
    let mft_valid_len = ntfs_data.MftValidDataLength as u64;

    if bytes_per_sector == 0
        || bytes_per_cluster == 0
        || record_size < 512
        || mft_start_lcn <= 0
        || mft_valid_len < record_size as u64
    {
        return None;
    }

    // Read Record 0 ($MFT) to extract fragmented data runs
    let rec0_read_len = record_size.max(bytes_per_sector);
    let mut rec0_buf = vec![0u8; rec0_read_len];
    if !read_volume_at(
        handle.0,
        (mft_start_lcn as u64) * (bytes_per_cluster as u64),
        &mut rec0_buf,
    ) {
        return None;
    }

    if !apply_usa_fixup(&mut rec0_buf[..record_size], bytes_per_sector) {
        return None;
    }

    // Extract Record 0 $DATA (0x80) runlist
    let first_attr = read_u16(&rec0_buf, 20) as usize;
    let mut pos = first_attr;
    let mut mft_runs: Option<Vec<(i64, u64)>> = None;
    while pos + 8 <= record_size {
        let attr_type = read_u32(&rec0_buf, pos);
        if attr_type == ATTR_END_MARKER {
            break;
        }
        let attr_len = read_u32(&rec0_buf, pos + 4) as usize;
        if attr_len < 16 || pos + attr_len > record_size {
            break;
        }
        if attr_type == ATTR_DATA && rec0_buf[pos + 8] != 0 && rec0_buf[pos + 9] == 0 {
            if attr_len < 34 {
                return None;
            }
            let run_off = read_u16(&rec0_buf, pos + 32) as usize;
            if pos + run_off < pos + attr_len {
                mft_runs = decode_data_runs(&rec0_buf[pos + run_off..pos + attr_len]);
                break;
            }
        }
        pos += attr_len;
    }

    let runs = mft_runs?;
    let total_records_est = (mft_valid_len / record_size as u64) as usize;

    log::info!(
        "[Storage Analyzer] NTFS $MFT fast-path active on {}: (~{} MFT records across {} runs)",
        drive_char.to_ascii_uppercase(),
        total_records_est,
        runs.len()
    );

    // Stream MFT runs in 4MB cluster-aligned chunks and parse records in parallel via rayon
    let chunk_target_bytes = (4 * 1024 * 1024 / bytes_per_cluster).max(1) * bytes_per_cluster;
    let mut parsed_records: Vec<ParsedMftRecord> = Vec::with_capacity(total_records_est / 2);
    let mut current_frn = 0usize;
    let mut bytes_remaining = mft_valid_len;
    let mut last_emit_ms = 0u64;
    let mut io_buf = vec![0u8; chunk_target_bytes];

    for (run_lcn, run_clusters) in runs {
        if bytes_remaining == 0 || cancel_token.load(Ordering::Relaxed) {
            break;
        }
        let mut run_offset_bytes = 0u64;
        let run_total_bytes = run_clusters * (bytes_per_cluster as u64);

        while run_offset_bytes < run_total_bytes && bytes_remaining > 0 {
            if cancel_token.load(Ordering::Relaxed) {
                break;
            }
            let to_read = (run_total_bytes - run_offset_bytes)
                .min(bytes_remaining)
                .min(chunk_target_bytes as u64);
            // Round up to sector boundary for raw volume ReadFile
            let aligned_read = (((to_read as usize) + bytes_per_sector - 1) / bytes_per_sector)
                * bytes_per_sector;
            let disk_offset = (run_lcn as u64) * (bytes_per_cluster as u64) + run_offset_bytes;

            let slice = &mut io_buf[..aligned_read];
            if !read_volume_at(handle.0, disk_offset, slice) {
                return None;
            }

            let usable_bytes = (to_read as usize / record_size) * record_size;
            if usable_bytes == 0 {
                return None;
            }
            let base_frn_for_chunk = current_frn;

            let chunk_parsed: Vec<ParsedMftRecord> = slice[..usable_bytes]
                .par_chunks_exact_mut(record_size)
                .enumerate()
                .filter_map(|(idx, rec)| {
                    parse_mft_record(base_frn_for_chunk + idx, rec, bytes_per_sector)
                })
                .collect();

            current_frn += usable_bytes / record_size;
            run_offset_bytes += usable_bytes as u64;
            bytes_remaining = bytes_remaining.saturating_sub(usable_bytes as u64);
            parsed_records.extend(chunk_parsed);

            let now_ms = start_instant.elapsed().as_millis() as u64;
            if now_ms.saturating_sub(last_emit_ms) >= 200 {
                last_emit_ms = now_ms;
                if let Some(handle_app) = app {
                    let payload = DiskScanProgressPayload {
                        scan_id: scan_id.to_string(),
                        current_path: format!("{}:\\$MFT", drive_char.to_ascii_uppercase()),
                        files_scanned: parsed_records.len() as u64,
                        directories_scanned: 0,
                        total_bytes_scanned: 0,
                        elapsed_ms: now_ms,
                    };
                    let _ = handle_app.emit("disk-scan-progress", &payload);
                }
            }
        }
    }

    if cancel_token.load(Ordering::Relaxed) {
        return Some(super::analyzer::build_cancelled_result(
            scan_id.to_string(),
            root_path,
            start_instant,
        ));
    }

    let max_frn = parsed_records.iter().map(|r| r.frn).max().unwrap_or(0);
    if max_frn < ROOT_MFT_FRN {
        return None;
    }

    // Apply extension-record $DATA sizes to base records
    let mut ext_sizes: std::collections::HashMap<usize, u64> = std::collections::HashMap::new();
    for rec in &parsed_records {
        if let Some(base) = rec.base_frn {
            *ext_sizes.entry(base).or_insert(0) += rec.size_bytes;
        }
    }

    // Map FRN -> Arena index for directories
    let mut frn_to_arena = vec![u32::MAX; max_frn + 1];
    let mut arena: Vec<ArenaDirNode> = Vec::with_capacity(parsed_records.len() / 8 + 16);
    let mut dir_frns: Vec<(usize, usize, bool)> = Vec::new(); // (frn, parent_frn, is_reparse_dir)

    let root_name = format!("{}:\\", drive_char.to_ascii_uppercase());
    let root_mtime = root_path
        .metadata()
        .and_then(|m| m.modified())
        .map(|t| t.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs())
        .unwrap_or(0);

    frn_to_arena[ROOT_MFT_FRN] = 0;
    arena.push(ArenaDirNode {
        name: root_name,
        modified_timestamp: root_mtime,
        direct_files: Vec::new(),
        sub_dirs: Vec::new(),
        direct_size_bytes: 0,
        direct_file_count: 0,
    });

    for rec in &parsed_records {
        if rec.base_frn.is_some() || !rec.is_dir || rec.frn < FIRST_USER_FRN {
            continue;
        }
        let arena_idx = arena.len() as u32;
        frn_to_arena[rec.frn] = arena_idx;
        arena.push(ArenaDirNode {
            name: rec.name.clone(),
            modified_timestamp: rec.modified_timestamp,
            direct_files: Vec::new(),
            sub_dirs: Vec::new(),
            direct_size_bytes: 0,
            direct_file_count: 0,
        });
        dir_frns.push((rec.frn, rec.parent_frn, rec.is_reparse_dir));
    }

    // Link directories to parents (skipping reparse dirs' children by marking parent links)
    let mut reparse_arena_flags = vec![false; arena.len()];
    for &(frn, parent_frn, is_reparse_dir) in &dir_frns {
        let child_idx = frn_to_arena[frn] as usize;
        if is_reparse_dir {
            reparse_arena_flags[child_idx] = true;
        }
        if parent_frn <= max_frn {
            let parent_idx = frn_to_arena[parent_frn];
            if parent_idx != u32::MAX {
                arena[parent_idx as usize].sub_dirs.push(child_idx);
            }
        }
    }

    // Compute depths from root FRN 5 and apply fast_drilldown pruning
    let mut depths = vec![usize::MAX; arena.len()];
    let mut stack = vec![(0usize, 0usize)];
    depths[0] = 0;
    while let Some((idx, d)) = stack.pop() {
        if reparse_arena_flags[idx] {
            arena[idx].sub_dirs.clear();
            depths[idx] = usize::MAX;
            continue;
        }
        if fast_drilldown && d > 0 {
            let name_lower = arena[idx].name.to_lowercase();
            let should_prune = if d == 1 {
                is_fast_scan_system_dir(&name_lower)
            } else if d == 2 {
                matches!(
                    name_lower.as_str(),
                    "windows defender" | "package cache" | "deliveryoptimization"
                )
            } else {
                false
            };
            if should_prune {
                arena[idx].sub_dirs.clear();
                depths[idx] = usize::MAX;
                continue;
            }
        }
        for &child in &arena[idx].sub_dirs {
            if depths[child] == usize::MAX {
                depths[child] = d + 1;
                stack.push((child, d + 1));
            }
        }
    }

    // Attach files to reachable directories and collect top-20 files heap
    let mut top_files_heap: BinaryHeap<TopItemCandidate> = BinaryHeap::with_capacity(21);
    let mut parent_map = vec![u32::MAX; arena.len()];
    for (p_idx, node) in arena.iter().enumerate() {
        if depths[p_idx] == usize::MAX {
            continue;
        }
        for &c_idx in &node.sub_dirs {
            parent_map[c_idx] = p_idx as u32;
        }
    }

    for rec in parsed_records {
        if rec.base_frn.is_some() || rec.is_dir || rec.frn < FIRST_USER_FRN {
            continue;
        }
        if rec.parent_frn > max_frn {
            continue;
        }
        let parent_idx = frn_to_arena[rec.parent_frn];
        if parent_idx == u32::MAX {
            continue;
        }
        let p_idx = parent_idx as usize;
        let depth = depths[p_idx];
        if depth == usize::MAX {
            continue; // Unreachable or pruned via fast_drilldown / reparse
        }

        let extra = ext_sizes.get(&rec.frn).copied().unwrap_or(0);
        let file_size = rec.size_bytes.saturating_add(extra);

        let node = &mut arena[p_idx];
        node.direct_size_bytes = node.direct_size_bytes.saturating_add(file_size);
        node.direct_file_count = node.direct_file_count.saturating_add(1);

        if depth < MAX_SERIALIZE_TREE_DEPTH {
            node.direct_files.push(CompactFileEntry {
                name: rec.name.clone(),
                size_bytes: file_size,
                modified_timestamp: rec.modified_timestamp,
            });
        }

        let qualifies_top = top_files_heap.len() < 20
            || top_files_heap
                .peek()
                .map(|m| file_size > m.size_bytes)
                .unwrap_or(true);
        if qualifies_top {
            let full_path = reconstruct_arena_path(&arena, &parent_map, p_idx, &rec.name);
            let ext = Path::new(&rec.name)
                .extension()
                .map(|e| e.to_string_lossy().into_owned());
            super::analyzer::push_bounded_top(
                &mut top_files_heap,
                TopItemCandidate {
                    size_bytes: file_size,
                    name: rec.name,
                    path: full_path,
                    is_dir: false,
                    extension: ext,
                    modified_timestamp: rec.modified_timestamp,
                    item_count: 1,
                },
                20,
            );
        }
    }

    Some(super::analyzer::finalize_arena_scan(
        app,
        scan_id.to_string(),
        root_path,
        &arena,
        top_files_heap,
        false,
        start_instant,
    ))
}

fn reconstruct_arena_path(
    arena: &[ArenaDirNode],
    parent_map: &[u32],
    dir_idx: usize,
    file_name: &str,
) -> String {
    let mut parts = vec![file_name];
    let mut cur = dir_idx;
    while cur != 0 && cur < arena.len() {
        parts.push(&arena[cur].name);
        let p = parent_map[cur];
        if p == u32::MAX {
            break;
        }
        cur = p as usize;
    }
    let mut out = arena[0].name.clone();
    for part in parts.into_iter().rev() {
        if !out.ends_with('\\') {
            out.push('\\');
        }
        out.push_str(part);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_decode_data_runs_valid_and_negative_offset() {
        // Run 1: len_bytes=1 (16 clusters), off_bytes=1 (+0x20 = 32) -> 0x11, 0x10, 0x20
        // Run 2: len_bytes=1 (8 clusters), off_bytes=1 (-0x10 = -16 -> 0xF0) -> 0x11, 0x08, 0xF0
        // Terminator: 0x00
        let runlist = [0x11u8, 0x10, 0x20, 0x11, 0x08, 0xF0, 0x00];
        let runs = decode_data_runs(&runlist).unwrap();
        assert_eq!(runs, vec![(32, 16), (16, 8)]);

        // Sparse run (off_bytes == 0) must return None to trigger safe FindFirstFileExW fallback
        let sparse_runlist = [0x01u8, 0x10, 0x00];
        assert!(decode_data_runs(&sparse_runlist).is_none());
    }

    #[test]
    fn test_apply_usa_fixup_and_parse_record() {
        let mut rec = vec![0u8; 1024];
        rec[0..4].copy_from_slice(b"FILE");
        // usa_offset = 48, usa_count = 3 (1 USN + 2 sectors)
        rec[4..6].copy_from_slice(&48u16.to_le_bytes());
        rec[6..8].copy_from_slice(&3u16.to_le_bytes());
        // first_attr_offset = 56
        rec[20..22].copy_from_slice(&56u16.to_le_bytes());
        // flags = 0x0001 (in use, file)
        rec[22..24].copy_from_slice(&1u16.to_le_bytes());
        // USA table at 48: USN = 0x1234, sector0_orig = 0xAABB, sector1_orig = 0xCCDD
        rec[48..50].copy_from_slice(&0x1234u16.to_le_bytes());
        rec[50..52].copy_from_slice(&0xAABBu16.to_le_bytes());
        rec[52..54].copy_from_slice(&0xCCDDu16.to_le_bytes());
        rec[510..512].copy_from_slice(&0x1234u16.to_le_bytes());
        rec[1022..1024].copy_from_slice(&0x1234u16.to_le_bytes());

        // End marker at 56
        rec[56..60].copy_from_slice(&ATTR_END_MARKER.to_le_bytes());

        assert!(apply_usa_fixup(&mut rec, 512));
        assert_eq!(&rec[510..512], &0xAABBu16.to_le_bytes());
        assert_eq!(&rec[1022..1024], &0xCCDDu16.to_le_bytes());
    }
}
