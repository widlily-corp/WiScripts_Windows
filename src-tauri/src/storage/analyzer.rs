use super::guardrails::resolve_and_normalize_path;
use super::ntfs_mft::try_scan_ntfs_mft;
use super::win_fs::visit_dir_win32;
use crate::error::AppError;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering as CmpOrdering;
use std::collections::{BinaryHeap, HashMap};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use crate::app_bridge::Emitter;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FsTreeNode {
    pub id: String,
    pub name: String,
    pub path: String,
    pub size_bytes: u64,
    pub file_count: u64,
    pub dir_count: u64,
    pub is_dir: bool,
    pub modified_timestamp: u64,
    pub children: Option<Vec<FsTreeNode>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RankedFsItem {
    pub rank: usize,
    pub name: String,
    pub path: String,
    pub size_bytes: u64,
    pub is_dir: bool,
    pub extension: Option<String>,
    pub modified_timestamp: u64,
    pub item_count: u64,
    pub percentage_of_total: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DiskScanResult {
    pub scan_id: String,
    pub root_path: String,
    pub total_bytes: u64,
    pub total_files: u64,
    pub total_dirs: u64,
    pub scan_duration_ms: u64,
    pub tree: FsTreeNode,
    pub top_folders: Vec<RankedFsItem>,
    pub top_files: Vec<RankedFsItem>,
    pub is_cancelled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiskScanProgressPayload {
    pub scan_id: String,
    pub current_path: String,
    pub files_scanned: u64,
    pub directories_scanned: u64,
    pub total_bytes_scanned: u64,
    pub elapsed_ms: u64,
}

// ---------------------------------------------------------------------------
// Cancellation Token Registry
// ---------------------------------------------------------------------------

static CANCELLATION_REGISTRY: OnceLock<Mutex<HashMap<String, Arc<AtomicBool>>>> = OnceLock::new();

fn get_cancellation_registry() -> &'static Mutex<HashMap<String, Arc<AtomicBool>>> {
    CANCELLATION_REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn register_cancellation_token(scan_id: &str) -> Arc<AtomicBool> {
    let mut reg = get_cancellation_registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    reg.entry(scan_id.to_string())
        .or_insert_with(|| Arc::new(AtomicBool::new(false)))
        .clone()
}

pub fn unregister_cancellation_token(scan_id: &str) {
    let mut reg = get_cancellation_registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    reg.remove(scan_id);
}

pub fn cancel_scan(scan_id: Option<&str>) -> bool {
    let reg = get_cancellation_registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(id) = scan_id {
        if let Some(token) = reg.get(id) {
            token.store(true, Ordering::SeqCst);
            log::info!("[Storage Analyzer] Cancelled scan with ID '{}'", id);
            return true;
        }
        false
    } else {
        log::info!(
            "[Storage Analyzer] Cancelling all active scans ({})",
            reg.len()
        );
        for token in reg.values() {
            token.store(true, Ordering::SeqCst);
        }
        true
    }
}

struct CancellationGuard {
    scan_id: String,
}

impl Drop for CancellationGuard {
    fn drop(&mut self) {
        unregister_cancellation_token(&self.scan_id);
    }
}

// ---------------------------------------------------------------------------
// Internal Traversal Data Models & Bounded Min-Heap Ranking
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Eq, PartialEq)]
pub(crate) struct TopItemCandidate {
    pub size_bytes: u64,
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub extension: Option<String>,
    pub modified_timestamp: u64,
    pub item_count: u64,
}

// Min-heap ordering: smallest size_bytes at the top of the heap
impl Ord for TopItemCandidate {
    fn cmp(&self, other: &Self) -> CmpOrdering {
        other
            .size_bytes
            .cmp(&self.size_bytes)
            .then_with(|| self.name.cmp(&other.name))
    }
}

impl PartialOrd for TopItemCandidate {
    fn partial_cmp(&self, other: &Self) -> Option<CmpOrdering> {
        Some(self.cmp(other))
    }
}

#[inline]
pub(crate) fn push_bounded_top(
    heap: &mut BinaryHeap<TopItemCandidate>,
    item: TopItemCandidate,
    limit: usize,
) {
    if heap.len() < limit {
        heap.push(item);
    } else if let Some(min_top) = heap.peek() {
        if item.size_bytes > min_top.size_bytes {
            heap.pop();
            heap.push(item);
        }
    }
}

#[inline]
fn qualifies_for_top(heap: &BinaryHeap<TopItemCandidate>, size_bytes: u64, limit: usize) -> bool {
    heap.len() < limit
        || heap
            .peek()
            .map(|min_top| size_bytes > min_top.size_bytes)
            .unwrap_or(true)
}

fn merge_top_heaps(
    dst: &mut BinaryHeap<TopItemCandidate>,
    src: BinaryHeap<TopItemCandidate>,
    limit: usize,
) {
    for item in src {
        push_bounded_top(dst, item, limit);
    }
}

fn convert_heap_to_ranked(
    heap: BinaryHeap<TopItemCandidate>,
    total_scanned_bytes: u64,
) -> Vec<RankedFsItem> {
    let mut items: Vec<TopItemCandidate> = heap.into_vec();
    items.sort_by(|a, b| {
        b.size_bytes
            .cmp(&a.size_bytes)
            .then_with(|| a.name.cmp(&b.name))
    });

    items
        .into_iter()
        .enumerate()
        .map(|(idx, item)| {
            let pct = if total_scanned_bytes > 0 {
                (item.size_bytes as f64 / total_scanned_bytes as f64) * 100.0
            } else {
                0.0
            };
            RankedFsItem {
                rank: idx + 1,
                name: item.name,
                path: item.path,
                size_bytes: item.size_bytes,
                is_dir: item.is_dir,
                extension: item.extension,
                modified_timestamp: item.modified_timestamp,
                item_count: item.item_count,
                percentage_of_total: pct,
            }
        })
        .collect()
}

#[derive(Debug, Clone)]
pub(crate) struct CompactFileEntry {
    pub name: String,
    pub size_bytes: u64,
    pub modified_timestamp: u64,
}

/// Arena-allocated directory node indexed by `usize` (eliminates `HashMap<PathBuf, ...>`).
#[derive(Debug)]
pub(crate) struct ArenaDirNode {
    pub name: String,
    pub modified_timestamp: u64,
    pub direct_files: Vec<CompactFileEntry>,
    pub sub_dirs: Vec<usize>,
    pub direct_size_bytes: u64,
    pub direct_file_count: u64,
}

fn get_modified_timestamp(path: &Path) -> u64 {
    path.metadata()
        .and_then(|m| m.modified())
        .map(|t| t.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs())
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Tree Aggregation & Sizing Engine (Arena Vec<ArenaDirNode> -> FsTreeNode)
// ---------------------------------------------------------------------------

pub const MAX_SERIALIZE_TREE_DEPTH: usize = 6;
pub const MAX_SERIALIZE_CHILD_FILES: usize = 150;

fn aggregate_arena_node(
    node_idx: usize,
    arena: &[ArenaDirNode],
    current_path: &Path,
    is_root: bool,
    top_folders_heap: &mut BinaryHeap<TopItemCandidate>,
    depth: usize,
) -> FsTreeNode {
    let raw_node = &arena[node_idx];

    let mut children_nodes = Vec::new();
    let mut total_size_bytes = raw_node.direct_size_bytes;
    let mut total_file_count = raw_node.direct_file_count;
    let mut total_dir_count = 0u64;

    for &sub_idx in &raw_node.sub_dirs {
        let sub_path = current_path.join(&arena[sub_idx].name);
        let child_tree = aggregate_arena_node(
            sub_idx,
            arena,
            &sub_path,
            false,
            top_folders_heap,
            depth + 1,
        );
        total_size_bytes = total_size_bytes.saturating_add(child_tree.size_bytes);
        total_file_count = total_file_count.saturating_add(child_tree.file_count);
        total_dir_count = total_dir_count
            .saturating_add(1)
            .saturating_add(child_tree.dir_count);
        if depth < MAX_SERIALIZE_TREE_DEPTH {
            children_nodes.push(child_tree);
        }
    }

    if depth < MAX_SERIALIZE_TREE_DEPTH {
        let mut direct_file_nodes = Vec::with_capacity(
            raw_node
                .direct_files
                .len()
                .min(MAX_SERIALIZE_CHILD_FILES),
        );
        // If there are more than MAX_SERIALIZE_CHILD_FILES, pick top largest without allocating PathBufs for discarded ones
        if raw_node.direct_files.len() > MAX_SERIALIZE_CHILD_FILES {
            let mut sorted_refs: Vec<&CompactFileEntry> = raw_node.direct_files.iter().collect();
            sorted_refs.sort_by(|a, b| {
                b.size_bytes
                    .cmp(&a.size_bytes)
                    .then_with(|| a.name.cmp(&b.name))
            });
            for file in sorted_refs.into_iter().take(MAX_SERIALIZE_CHILD_FILES) {
                let file_path_str = current_path.join(&file.name).to_string_lossy().into_owned();
                direct_file_nodes.push(FsTreeNode {
                    id: file_path_str.clone(),
                    name: file.name.clone(),
                    path: file_path_str,
                    size_bytes: file.size_bytes,
                    file_count: 0,
                    dir_count: 0,
                    is_dir: false,
                    modified_timestamp: file.modified_timestamp,
                    children: None,
                });
            }
        } else {
            for file in &raw_node.direct_files {
                let file_path_str = current_path.join(&file.name).to_string_lossy().into_owned();
                direct_file_nodes.push(FsTreeNode {
                    id: file_path_str.clone(),
                    name: file.name.clone(),
                    path: file_path_str,
                    size_bytes: file.size_bytes,
                    file_count: 0,
                    dir_count: 0,
                    is_dir: false,
                    modified_timestamp: file.modified_timestamp,
                    children: None,
                });
            }
        }

        children_nodes.extend(direct_file_nodes);
        children_nodes.sort_by(|a, b| {
            b.size_bytes
                .cmp(&a.size_bytes)
                .then_with(|| a.name.cmp(&b.name))
        });
    }

    let folder_item_count = total_file_count.saturating_add(total_dir_count);
    let cur_path_str = current_path.to_string_lossy().into_owned();

    if !is_root && qualifies_for_top(top_folders_heap, total_size_bytes, 20) {
        push_bounded_top(
            top_folders_heap,
            TopItemCandidate {
                size_bytes: total_size_bytes,
                name: raw_node.name.clone(),
                path: cur_path_str.clone(),
                is_dir: true,
                extension: None,
                modified_timestamp: raw_node.modified_timestamp,
                item_count: folder_item_count,
            },
            20,
        );
    }

    let children_option = if depth < MAX_SERIALIZE_TREE_DEPTH {
        Some(children_nodes)
    } else {
        None
    };

    FsTreeNode {
        id: cur_path_str.clone(),
        name: raw_node.name.clone(),
        path: cur_path_str,
        size_bytes: total_size_bytes,
        file_count: total_file_count,
        dir_count: total_dir_count,
        is_dir: true,
        modified_timestamp: raw_node.modified_timestamp,
        children: children_option,
    }
}

pub(crate) fn finalize_arena_scan(
    app: Option<&crate::app_bridge::AppHandle>,
    scan_id: String,
    root_path: &Path,
    arena: &[ArenaDirNode],
    top_files_heap: BinaryHeap<TopItemCandidate>,
    is_cancelled: bool,
    start_instant: Instant,
) -> DiskScanResult {
    let mut top_folders_heap: BinaryHeap<TopItemCandidate> = BinaryHeap::with_capacity(21);
    let tree = aggregate_arena_node(0, arena, root_path, true, &mut top_folders_heap, 0);

    let total_scanned_bytes = tree.size_bytes;
    let total_files = tree.file_count;
    let total_dirs = tree.dir_count;
    let top_folders = convert_heap_to_ranked(top_folders_heap, total_scanned_bytes);
    let top_files = convert_heap_to_ranked(top_files_heap, total_scanned_bytes);
    let duration_ms = start_instant.elapsed().as_millis() as u64;

    if let Some(handle) = app {
        let final_payload = DiskScanProgressPayload {
            scan_id: scan_id.clone(),
            current_path: root_path.to_string_lossy().into_owned(),
            files_scanned: total_files,
            directories_scanned: total_dirs,
            total_bytes_scanned: total_scanned_bytes,
            elapsed_ms: duration_ms,
        };
        let _ = handle.emit("disk-scan-progress", &final_payload);
    }

    log::info!(
        "[Storage Analyzer] Scan completed in {}ms: {} files, {} dirs, {} bytes",
        duration_ms,
        total_files,
        total_dirs,
        total_scanned_bytes
    );

    DiskScanResult {
        scan_id,
        root_path: root_path.to_string_lossy().into_owned(),
        total_bytes: total_scanned_bytes,
        total_files,
        total_dirs,
        scan_duration_ms: duration_ms,
        tree,
        top_folders,
        top_files,
        is_cancelled,
    }
}

pub(crate) fn build_cancelled_result(
    scan_id: String,
    root_path: &Path,
    start_instant: Instant,
) -> DiskScanResult {
    let root_name = root_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| root_path.to_string_lossy().into_owned());
    let root_str = root_path.to_string_lossy().into_owned();
    let duration_ms = start_instant.elapsed().as_millis() as u64;
    DiskScanResult {
        scan_id,
        root_path: root_str.clone(),
        total_bytes: 0,
        total_files: 0,
        total_dirs: 0,
        scan_duration_ms: duration_ms,
        tree: FsTreeNode {
            id: root_str.clone(),
            name: root_name,
            path: root_str,
            size_bytes: 0,
            file_count: 0,
            dir_count: 0,
            is_dir: true,
            modified_timestamp: 0,
            children: Some(Vec::new()),
        },
        top_folders: Vec::new(),
        top_files: Vec::new(),
        is_cancelled: true,
    }
}

// ---------------------------------------------------------------------------
// Parallel Win32 FindFirstFileExW + Rayon Work-Stealing Traversal
// ---------------------------------------------------------------------------

#[inline]
pub fn is_fast_scan_system_dir(name_lower: &str) -> bool {
    matches!(
        name_lower,
        "windows"
            | "system volume information"
            | "$recycle.bin"
            | "recovery"
            | "$windows.~bt"
            | "$windows.~ws"
            | "config.msi"
            | "deliveryoptimization"
            | "msocache"
    )
}

#[inline]
fn is_fast_scan_system_dir_ci(name: &str) -> bool {
    name.eq_ignore_ascii_case("windows")
        || name.eq_ignore_ascii_case("system volume information")
        || name.eq_ignore_ascii_case("$recycle.bin")
        || name.eq_ignore_ascii_case("recovery")
        || name.eq_ignore_ascii_case("$windows.~bt")
        || name.eq_ignore_ascii_case("$windows.~ws")
        || name.eq_ignore_ascii_case("config.msi")
        || name.eq_ignore_ascii_case("deliveryoptimization")
        || name.eq_ignore_ascii_case("msocache")
}

#[inline]
fn is_fast_scan_depth2_dir_ci(name: &str) -> bool {
    name.eq_ignore_ascii_case("windows defender")
        || name.eq_ignore_ascii_case("package cache")
        || name.eq_ignore_ascii_case("deliveryoptimization")
}

struct ScanProgressTracker<'a> {
    app: Option<&'a crate::app_bridge::AppHandle>,
    scan_id: &'a str,
    start_instant: Instant,
    files_scanned: AtomicU64,
    directories_scanned: AtomicU64,
    total_bytes_scanned: AtomicU64,
    last_emit_ms: AtomicU64,
}

impl<'a> ScanProgressTracker<'a> {
    #[inline]
    fn record_batch(&self, files: u64, dirs: u64, bytes: u64, sample_path: &Path) {
        let prev_files = self.files_scanned.fetch_add(files, Ordering::Relaxed);
        let new_files = prev_files + files;
        let total_dirs = self
            .directories_scanned
            .fetch_add(dirs, Ordering::Relaxed)
            + dirs;
        let total_bytes = self
            .total_bytes_scanned
            .fetch_add(bytes, Ordering::Relaxed)
            + bytes;

        // Throttle QPC `.elapsed()` calls to 1024-file boundaries (or big dir batches)
        if ((prev_files >> 10) != (new_files >> 10)) || dirs >= 64 {
            let now_ms = self.start_instant.elapsed().as_millis() as u64;
            let last_ms = self.last_emit_ms.load(Ordering::Relaxed);
            if now_ms.saturating_sub(last_ms) >= 200
                && self
                    .last_emit_ms
                    .compare_exchange(last_ms, now_ms, Ordering::Relaxed, Ordering::Relaxed)
                    .is_ok()
            {
                if let Some(handle) = self.app {
                    let payload = DiskScanProgressPayload {
                        scan_id: self.scan_id.to_string(),
                        current_path: sample_path.to_string_lossy().into_owned(),
                        files_scanned: new_files,
                        directories_scanned: total_dirs,
                        total_bytes_scanned: total_bytes,
                        elapsed_ms: now_ms,
                    };
                    let _ = handle.emit("disk-scan-progress", &payload);
                }
            }
        }
    }
}

struct DeepSummary {
    size_bytes: u64,
    file_count: u64,
    dir_count: u64,
    top_files: BinaryHeap<TopItemCandidate>,
    top_folders: BinaryHeap<TopItemCandidate>,
}

/// Fast-path traversal for `depth >= MAX_SERIALIZE_TREE_DEPTH`:
/// skips `CompactFileEntry` / `ArenaDirNode` storage entirely while computing exact sizes, counts, and top-20 heaps.
fn scan_deep_subtree(
    dir_path: &Path,
    dir_name: &str,
    dir_mtime: u64,
    cancel_token: &AtomicBool,
    tracker: &ScanProgressTracker<'_>,
) -> DeepSummary {
    if cancel_token.load(Ordering::Relaxed) {
        return DeepSummary {
            size_bytes: 0,
            file_count: 0,
            dir_count: 0,
            top_files: BinaryHeap::new(),
            top_folders: BinaryHeap::new(),
        };
    }

    let mut direct_size = 0u64;
    let mut direct_files = 0u64;
    let mut subdirs: Vec<(String, u64)> = Vec::new();
    let mut top_files: BinaryHeap<TopItemCandidate> = BinaryHeap::with_capacity(21);

    visit_dir_win32(dir_path, Some(cancel_token), |entry| {
        if entry.is_dir {
            if !entry.is_reparse {
                subdirs.push((entry.name, entry.modified_timestamp));
            }
        } else if !entry.is_reparse {
            direct_files = direct_files.saturating_add(1);
            direct_size = direct_size.saturating_add(entry.size_bytes);

            if qualifies_for_top(&top_files, entry.size_bytes, 20) {
                let full_path = dir_path.join(&entry.name);
                let ext = Path::new(&entry.name)
                    .extension()
                    .map(|e| e.to_string_lossy().into_owned());
                push_bounded_top(
                    &mut top_files,
                    TopItemCandidate {
                        size_bytes: entry.size_bytes,
                        name: entry.name,
                        path: full_path.to_string_lossy().into_owned(),
                        is_dir: false,
                        extension: ext,
                        modified_timestamp: entry.modified_timestamp,
                        item_count: 1,
                    },
                    20,
                );
            }
        }
    });

    tracker.record_batch(direct_files, subdirs.len() as u64, direct_size, dir_path);

    let mut total_size = direct_size;
    let mut total_files = direct_files;
    let mut total_dirs = subdirs.len() as u64;
    let mut top_folders: BinaryHeap<TopItemCandidate> = BinaryHeap::with_capacity(21);

    if !subdirs.is_empty() && !cancel_token.load(Ordering::Relaxed) {
        if subdirs.len() == 1 {
            let (sub_name, sub_mtime) = subdirs.into_iter().next().unwrap();
            let sub_path = dir_path.join(&sub_name);
            let sub_res = scan_deep_subtree(&sub_path, &sub_name, sub_mtime, cancel_token, tracker);
            total_size = total_size.saturating_add(sub_res.size_bytes);
            total_files = total_files.saturating_add(sub_res.file_count);
            total_dirs = total_dirs.saturating_add(sub_res.dir_count);
            merge_top_heaps(&mut top_files, sub_res.top_files, 20);
            merge_top_heaps(&mut top_folders, sub_res.top_folders, 20);
        } else {
            let sub_results: Vec<DeepSummary> = subdirs
                .into_par_iter()
                .map(|(sub_name, sub_mtime)| {
                    let sub_path = dir_path.join(&sub_name);
                    scan_deep_subtree(&sub_path, &sub_name, sub_mtime, cancel_token, tracker)
                })
                .collect();

            for sub_res in sub_results {
                total_size = total_size.saturating_add(sub_res.size_bytes);
                total_files = total_files.saturating_add(sub_res.file_count);
                total_dirs = total_dirs.saturating_add(sub_res.dir_count);
                merge_top_heaps(&mut top_files, sub_res.top_files, 20);
                merge_top_heaps(&mut top_folders, sub_res.top_folders, 20);
            }
        }
    }

    if qualifies_for_top(&top_folders, total_size, 20) {
        push_bounded_top(
            &mut top_folders,
            TopItemCandidate {
                size_bytes: total_size,
                name: dir_name.to_string(),
                path: dir_path.to_string_lossy().into_owned(),
                is_dir: true,
                extension: None,
                modified_timestamp: dir_mtime,
                item_count: total_files.saturating_add(total_dirs),
            },
            20,
        );
    }

    DeepSummary {
        size_bytes: total_size,
        file_count: total_files,
        dir_count: total_dirs,
        top_files,
        top_folders,
    }
}

/// Recursive parallel arena builder for `depth < MAX_SERIALIZE_TREE_DEPTH`.
fn scan_shallow_subtree(
    dir_path: &Path,
    dir_name: String,
    dir_mtime: u64,
    depth: usize,
    is_root: bool,
    fast_drilldown: bool,
    cancel_token: &AtomicBool,
    tracker: &ScanProgressTracker<'_>,
) -> (FsTreeNode, BinaryHeap<TopItemCandidate>, BinaryHeap<TopItemCandidate>) {
    let mut top_files: BinaryHeap<TopItemCandidate> = BinaryHeap::with_capacity(21);
    let mut top_folders: BinaryHeap<TopItemCandidate> = BinaryHeap::with_capacity(21);

    if cancel_token.load(Ordering::Relaxed) {
        let p_str = dir_path.to_string_lossy().into_owned();
        return (
            FsTreeNode {
                id: p_str.clone(),
                name: dir_name,
                path: p_str,
                size_bytes: 0,
                file_count: 0,
                dir_count: 0,
                is_dir: true,
                modified_timestamp: dir_mtime,
                children: Some(Vec::new()),
            },
            top_files,
            top_folders,
        );
    }

    let mut direct_size = 0u64;
    let mut direct_file_count = 0u64;
    let mut direct_files: Vec<CompactFileEntry> = Vec::new();
    let mut subdirs: Vec<(String, u64)> = Vec::new();

    visit_dir_win32(dir_path, Some(cancel_token), |entry| {
        if entry.is_dir {
            if !entry.is_reparse {
                subdirs.push((entry.name, entry.modified_timestamp));
            }
        } else if !entry.is_reparse {
            direct_file_count = direct_file_count.saturating_add(1);
            direct_size = direct_size.saturating_add(entry.size_bytes);

            if qualifies_for_top(&top_files, entry.size_bytes, 20) {
                let full_path = dir_path.join(&entry.name);
                let ext = Path::new(&entry.name)
                    .extension()
                    .map(|e| e.to_string_lossy().into_owned());
                push_bounded_top(
                    &mut top_files,
                    TopItemCandidate {
                        size_bytes: entry.size_bytes,
                        name: entry.name.clone(),
                        path: full_path.to_string_lossy().into_owned(),
                        is_dir: false,
                        extension: ext,
                        modified_timestamp: entry.modified_timestamp,
                        item_count: 1,
                    },
                    20,
                );
            }

            direct_files.push(CompactFileEntry {
                name: entry.name,
                size_bytes: entry.size_bytes,
                modified_timestamp: entry.modified_timestamp,
            });
        }
    });

    tracker.record_batch(direct_file_count, subdirs.len() as u64, direct_size, dir_path);

    let next_depth = depth + 1;
    let mut children_nodes: Vec<FsTreeNode> = Vec::with_capacity(subdirs.len() + direct_files.len().min(MAX_SERIALIZE_CHILD_FILES));
    let mut recurse_targets: Vec<(String, u64)> = Vec::new();

    for (sub_name, sub_mtime) in subdirs {
        let should_prune = if fast_drilldown {
            if next_depth == 1 {
                is_fast_scan_system_dir_ci(&sub_name)
            } else if next_depth == 2 {
                is_fast_scan_depth2_dir_ci(&sub_name)
            } else {
                false
            }
        } else {
            false
        };

        if should_prune {
            let sub_path_str = dir_path.join(&sub_name).to_string_lossy().into_owned();
            if qualifies_for_top(&top_folders, 0, 20) {
                push_bounded_top(
                    &mut top_folders,
                    TopItemCandidate {
                        size_bytes: 0,
                        name: sub_name.clone(),
                        path: sub_path_str.clone(),
                        is_dir: true,
                        extension: None,
                        modified_timestamp: sub_mtime,
                        item_count: 0,
                    },
                    20,
                );
            }
            children_nodes.push(FsTreeNode {
                id: sub_path_str.clone(),
                name: sub_name,
                path: sub_path_str,
                size_bytes: 0,
                file_count: 0,
                dir_count: 0,
                is_dir: true,
                modified_timestamp: sub_mtime,
                children: Some(Vec::new()),
            });
        } else {
            recurse_targets.push((sub_name, sub_mtime));
        }
    }

    let mut total_size = direct_size;
    let mut total_file_count = direct_file_count;
    let mut total_dir_count = children_nodes.len() as u64;

    if !recurse_targets.is_empty() && !cancel_token.load(Ordering::Relaxed) {
        if next_depth >= MAX_SERIALIZE_TREE_DEPTH {
            // Transition into zero-allocation deep summary subtree
            let deep_results: Vec<(String, u64, DeepSummary)> = if recurse_targets.len() == 1 {
                let (sub_name, sub_mtime) = recurse_targets.into_iter().next().unwrap();
                let sub_path = dir_path.join(&sub_name);
                let res = scan_deep_subtree(&sub_path, &sub_name, sub_mtime, cancel_token, tracker);
                vec![(sub_name, sub_mtime, res)]
            } else {
                recurse_targets
                    .into_par_iter()
                    .map(|(sub_name, sub_mtime)| {
                        let sub_path = dir_path.join(&sub_name);
                        let res = scan_deep_subtree(&sub_path, &sub_name, sub_mtime, cancel_token, tracker);
                        (sub_name, sub_mtime, res)
                    })
                    .collect()
            };

            for (sub_name, sub_mtime, sub_res) in deep_results {
                total_size = total_size.saturating_add(sub_res.size_bytes);
                total_file_count = total_file_count.saturating_add(sub_res.file_count);
                total_dir_count = total_dir_count.saturating_add(1).saturating_add(sub_res.dir_count);
                merge_top_heaps(&mut top_files, sub_res.top_files, 20);
                merge_top_heaps(&mut top_folders, sub_res.top_folders, 20);

                let sub_path_str = dir_path.join(&sub_name).to_string_lossy().into_owned();
                children_nodes.push(FsTreeNode {
                    id: sub_path_str.clone(),
                    name: sub_name,
                    path: sub_path_str,
                    size_bytes: sub_res.size_bytes,
                    file_count: sub_res.file_count,
                    dir_count: sub_res.dir_count,
                    is_dir: true,
                    modified_timestamp: sub_mtime,
                    children: None,
                });
            }
        } else {
            let child_results: Vec<(FsTreeNode, BinaryHeap<TopItemCandidate>, BinaryHeap<TopItemCandidate>)> =
                if recurse_targets.len() == 1 {
                    let (sub_name, sub_mtime) = recurse_targets.into_iter().next().unwrap();
                    let sub_path = dir_path.join(&sub_name);
                    vec![scan_shallow_subtree(
                        &sub_path,
                        sub_name,
                        sub_mtime,
                        next_depth,
                        false,
                        fast_drilldown,
                        cancel_token,
                        tracker,
                    )]
                } else {
                    recurse_targets
                        .into_par_iter()
                        .map(|(sub_name, sub_mtime)| {
                            let sub_path = dir_path.join(&sub_name);
                            scan_shallow_subtree(
                                &sub_path,
                                sub_name,
                                sub_mtime,
                                next_depth,
                                false,
                                fast_drilldown,
                                cancel_token,
                                tracker,
                            )
                        })
                        .collect()
                };

            for (child_tree, child_files, child_folders) in child_results {
                total_size = total_size.saturating_add(child_tree.size_bytes);
                total_file_count = total_file_count.saturating_add(child_tree.file_count);
                total_dir_count = total_dir_count.saturating_add(1).saturating_add(child_tree.dir_count);
                merge_top_heaps(&mut top_files, child_files, 20);
                merge_top_heaps(&mut top_folders, child_folders, 20);
                children_nodes.push(child_tree);
            }
        }
    }

    // Truncate and materialize direct files for serialization
    if direct_files.len() > MAX_SERIALIZE_CHILD_FILES {
        direct_files.sort_by(|a, b| {
            b.size_bytes
                .cmp(&a.size_bytes)
                .then_with(|| a.name.cmp(&b.name))
        });
        direct_files.truncate(MAX_SERIALIZE_CHILD_FILES);
    }
    for file in direct_files {
        let file_path_str = dir_path.join(&file.name).to_string_lossy().into_owned();
        children_nodes.push(FsTreeNode {
            id: file_path_str.clone(),
            name: file.name,
            path: file_path_str,
            size_bytes: file.size_bytes,
            file_count: 0,
            dir_count: 0,
            is_dir: false,
            modified_timestamp: file.modified_timestamp,
            children: None,
        });
    }

    children_nodes.sort_by(|a, b| {
        b.size_bytes
            .cmp(&a.size_bytes)
            .then_with(|| a.name.cmp(&b.name))
    });

    let cur_path_str = dir_path.to_string_lossy().into_owned();
    if !is_root && qualifies_for_top(&top_folders, total_size, 20) {
        push_bounded_top(
            &mut top_folders,
            TopItemCandidate {
                size_bytes: total_size,
                name: dir_name.clone(),
                path: cur_path_str.clone(),
                is_dir: true,
                extension: None,
                modified_timestamp: dir_mtime,
                item_count: total_file_count.saturating_add(total_dir_count),
            },
            20,
        );
    }

    (
        FsTreeNode {
            id: cur_path_str.clone(),
            name: dir_name,
            path: cur_path_str,
            size_bytes: total_size,
            file_count: total_file_count,
            dir_count: total_dir_count,
            is_dir: true,
            modified_timestamp: dir_mtime,
            children: Some(children_nodes),
        },
        top_files,
        top_folders,
    )
}

pub fn scan_directory_tree(
    app: Option<&crate::app_bridge::AppHandle>,
    target_path: String,
    scan_id_opt: Option<String>,
) -> Result<DiskScanResult, AppError> {
    scan_directory_tree_with_options(app, target_path, scan_id_opt, false)
}

static SCAN_ID_COUNTER: AtomicU64 = AtomicU64::new(1);

fn generate_unique_scan_id() -> String {
    let ts_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let seq = SCAN_ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("scan-{}-{}", ts_ms, seq)
}

pub fn scan_directory_tree_with_options(
    app: Option<&crate::app_bridge::AppHandle>,
    target_path: String,
    scan_id_opt: Option<String>,
    fast_drilldown: bool,
) -> Result<DiskScanResult, AppError> {
    let scan_id = scan_id_opt.unwrap_or_else(generate_unique_scan_id);
    let cancel_token = register_cancellation_token(&scan_id);
    let _guard = CancellationGuard {
        scan_id: scan_id.clone(),
    };

    let start_instant = Instant::now();
    let root_path_buf = resolve_and_normalize_path(Path::new(&target_path));

    if !root_path_buf.exists() {
        return Err(AppError::InvalidConfig(format!(
            "Target scan path does not exist: {}",
            root_path_buf.display()
        )));
    }

    log::info!(
        "[Storage Analyzer] Starting scan on '{:?}' (scan_id: {})",
        root_path_buf,
        scan_id
    );

    if cancel_token.load(Ordering::Relaxed) {
        return Ok(build_cancelled_result(scan_id, &root_path_buf, start_instant));
    }

    // Fast-path: elevated NTFS $MFT direct volume scan for drive roots (falls back seamlessly)
    if let Some(mft_result) = try_scan_ntfs_mft(
        app,
        &root_path_buf,
        &scan_id,
        fast_drilldown,
        &cancel_token,
        start_instant,
    ) {
        return Ok(mft_result);
    }

    let root_name = match root_path_buf.file_name() {
        Some(name) => name.to_string_lossy().into_owned(),
        None => root_path_buf.to_string_lossy().into_owned(),
    };
    let root_mtime = get_modified_timestamp(&root_path_buf);

    let tracker = ScanProgressTracker {
        app,
        scan_id: &scan_id,
        start_instant,
        files_scanned: AtomicU64::new(0),
        directories_scanned: AtomicU64::new(0),
        total_bytes_scanned: AtomicU64::new(0),
        last_emit_ms: AtomicU64::new(0),
    };

    let (tree, top_files_heap, top_folders_heap) = scan_shallow_subtree(
        &root_path_buf,
        root_name,
        root_mtime,
        0,
        true,
        fast_drilldown,
        &cancel_token,
        &tracker,
    );

    let is_cancelled = cancel_token.load(Ordering::Relaxed);
    let total_scanned_bytes = tree.size_bytes;
    let total_files = tree.file_count;
    let total_dirs = tree.dir_count;

    let top_folders = convert_heap_to_ranked(top_folders_heap, total_scanned_bytes);
    let top_files = convert_heap_to_ranked(top_files_heap, total_scanned_bytes);
    let duration_ms = start_instant.elapsed().as_millis() as u64;

    if let Some(handle) = app {
        let final_payload = DiskScanProgressPayload {
            scan_id: scan_id.clone(),
            current_path: root_path_buf.to_string_lossy().into_owned(),
            files_scanned: total_files,
            directories_scanned: total_dirs,
            total_bytes_scanned: total_scanned_bytes,
            elapsed_ms: duration_ms,
        };
        let _ = handle.emit("disk-scan-progress", &final_payload);
    }

    log::info!(
        "[Storage Analyzer] Scan completed in {}ms: {} files, {} dirs, {} bytes",
        duration_ms,
        total_files,
        total_dirs,
        total_scanned_bytes
    );

    Ok(DiskScanResult {
        scan_id,
        root_path: root_path_buf.to_string_lossy().into_owned(),
        total_bytes: total_scanned_bytes,
        total_files,
        total_dirs,
        scan_duration_ms: duration_ms,
        tree,
        top_folders,
        top_files,
        is_cancelled,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn test_scan_directory_tree_hierarchy_and_sizes() {
        let dir = tempdir().unwrap();
        let root = dir.path();

        let folder_a = root.join("folder_a");
        let sub_a = folder_a.join("sub_a");
        let folder_b = root.join("folder_b");

        fs::create_dir_all(&sub_a).unwrap();
        fs::create_dir_all(&folder_b).unwrap();

        fs::write(folder_a.join("file_a1.txt"), vec![0x1; 500]).unwrap();
        fs::write(folder_a.join("file_a2.txt"), vec![0x2; 300]).unwrap();
        fs::write(sub_a.join("file_sub.bin"), vec![0x3; 1200]).unwrap();
        fs::write(folder_b.join("file_b1.log"), vec![0x4; 200]).unwrap();
        fs::write(root.join("root_file.dat"), vec![0x5; 100]).unwrap();

        let result = scan_directory_tree(None, root.to_string_lossy().to_string(), None).unwrap();

        assert_eq!(result.total_bytes, 2300);
        assert_eq!(result.total_files, 5);
        assert_eq!(result.total_dirs, 3);
        assert!(!result.is_cancelled);

        assert_eq!(result.tree.size_bytes, 2300);
        assert_eq!(result.tree.file_count, 5);
        assert_eq!(result.tree.dir_count, 3);
        assert!(result.tree.children.is_some());

        let children = result.tree.children.as_ref().unwrap();
        assert_eq!(children[0].name, "folder_a");
        assert_eq!(children[0].size_bytes, 2000);
        assert_eq!(children[0].file_count, 3);
        assert_eq!(children[0].dir_count, 1);

        assert_eq!(children[1].name, "folder_b");
        assert_eq!(children[1].size_bytes, 200);

        assert_eq!(children[2].name, "root_file.dat");
        assert_eq!(children[2].size_bytes, 100);

        assert_eq!(result.top_folders.len(), 3);
        assert_eq!(result.top_folders[0].name, "folder_a");
        assert_eq!(result.top_folders[0].size_bytes, 2000);
        assert_eq!(result.top_folders[0].rank, 1);

        assert_eq!(result.top_folders[1].name, "sub_a");
        assert_eq!(result.top_folders[1].size_bytes, 1200);
        assert_eq!(result.top_folders[1].rank, 2);

        assert_eq!(result.top_folders[2].name, "folder_b");
        assert_eq!(result.top_folders[2].size_bytes, 200);
        assert_eq!(result.top_folders[2].rank, 3);

        assert_eq!(result.top_files.len(), 5);
        assert_eq!(result.top_files[0].name, "file_sub.bin");
        assert_eq!(result.top_files[0].size_bytes, 1200);
        assert_eq!(result.top_files[0].rank, 1);

        assert_eq!(result.top_files[1].name, "file_a1.txt");
        assert_eq!(result.top_files[1].size_bytes, 500);

        assert_eq!(result.top_files[2].name, "file_a2.txt");
        assert_eq!(result.top_files[2].size_bytes, 300);
    }

    #[test]
    fn test_scan_directory_cancellation() {
        let dir = tempdir().unwrap();
        let scan_id = "test-cancel-id".to_string();

        let token = register_cancellation_token(&scan_id);
        token.store(true, Ordering::SeqCst);

        let result = scan_directory_tree(
            None,
            dir.path().to_string_lossy().to_string(),
            Some(scan_id.clone()),
        )
        .unwrap();
        assert!(result.is_cancelled);

        let token2 = register_cancellation_token("test-cancel-2");
        assert!(!token2.load(Ordering::Relaxed));
        assert!(cancel_scan(Some("test-cancel-2")));
        assert!(token2.load(Ordering::Relaxed));
    }

    #[test]
    fn test_scan_directory_bounded_heaps_large_item_count() {
        let dir = tempdir().unwrap();
        let root = dir.path();

        for i in 1..=25 {
            let folder = root.join(format!("dir_{:02}", i));
            fs::create_dir_all(&folder).unwrap();
            let size1 = i * 100;
            let size2 = i * 100 + 50;
            fs::write(
                folder.join(format!("file_{}_1.dat", i)),
                vec![0xAA; size1 as usize],
            )
            .unwrap();
            fs::write(
                folder.join(format!("file_{}_2.dat", i)),
                vec![0xBB; size2 as usize],
            )
            .unwrap();
        }

        let result = scan_directory_tree(None, root.to_string_lossy().to_string(), None).unwrap();

        assert_eq!(result.total_files, 50);
        assert_eq!(result.total_dirs, 25);
        assert_eq!(result.top_folders.len(), 20);
        assert_eq!(result.top_files.len(), 20);

        for i in 0..19 {
            assert!(result.top_folders[i].size_bytes >= result.top_folders[i + 1].size_bytes);
            assert_eq!(result.top_folders[i].rank, i + 1);
            assert!(result.top_files[i].size_bytes >= result.top_files[i + 1].size_bytes);
            assert_eq!(result.top_files[i].rank, i + 1);
        }
        assert_eq!(result.top_folders[19].rank, 20);
        assert_eq!(result.top_files[19].rank, 20);
    }

    #[test]
    fn test_scan_directory_fast_drilldown_system_dir_pruning() {
        let dir = tempdir().unwrap();
        let root = dir.path();

        let users = root.join("Users");
        fs::create_dir_all(&users).unwrap();
        fs::write(users.join("data.bin"), vec![0x1; 1000]).unwrap();

        let win = root.join("Windows");
        let winsxs = win.join("WinSxS");
        fs::create_dir_all(&winsxs).unwrap();
        fs::write(winsxs.join("huge_system_file.dll"), vec![0x2; 50000]).unwrap();

        let full_res = scan_directory_tree_with_options(
            None,
            root.to_string_lossy().to_string(),
            None,
            false,
        )
        .unwrap();
        assert_eq!(full_res.total_files, 2);
        assert_eq!(full_res.total_bytes, 51000);

        let fast_res = scan_directory_tree_with_options(
            None,
            root.to_string_lossy().to_string(),
            None,
            true,
        )
        .unwrap();
        assert_eq!(fast_res.total_files, 1);
        assert_eq!(fast_res.total_bytes, 1000);
        let root_children = fast_res.tree.children.as_ref().unwrap();
        let win_entry = root_children.iter().find(|c| c.name == "Windows");
        assert!(
            win_entry.is_some(),
            "Windows folder node must be retained in root tree"
        );
    }

    #[test]
    fn test_scan_directory_serialization_depth_bounding() {
        let dir = tempdir().unwrap();
        let root = dir.path();

        let mut curr = root.to_path_buf();
        for i in 1..=7 {
            curr = curr.join(format!("d{}", i));
        }
        fs::create_dir_all(&curr).unwrap();
        fs::write(curr.join("deep_file.dat"), vec![0x99; 4096]).unwrap();

        let result = scan_directory_tree(None, root.to_string_lossy().to_string(), None).unwrap();

        assert_eq!(result.total_bytes, 4096);
        assert_eq!(result.total_files, 1);
        assert_eq!(result.total_dirs, 7);
        assert_eq!(result.tree.size_bytes, 4096);
        assert_eq!(result.tree.file_count, 1);
        assert_eq!(result.tree.dir_count, 7);

        let mut node = &result.tree;
        for _ in 0..MAX_SERIALIZE_TREE_DEPTH {
            assert!(node.children.is_some());
            let ch = node.children.as_ref().unwrap();
            assert_eq!(ch.len(), 1);
            node = &ch[0];
        }
        assert!(node.children.is_none());
        assert_eq!(node.size_bytes, 4096);
        assert_eq!(node.file_count, 1);
    }
}
