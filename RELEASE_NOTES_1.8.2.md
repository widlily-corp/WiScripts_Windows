# Release Notes — WiScripts Windows v1.8.2

**WiScripts Windows v1.8.2** delivers a major 10x–100x performance overhaul across the Rust/Win32 backend, Disk Space Analyzer, native COM/Win32 subsystems, and React/Tauri frontend. ⚡🚀

---

## ⚡ Disk Space, Filesystem & Cleaner Acceleration

- **Win32 Parallel Traversal & Elevated NTFS `$MFT` Fast-Path:**
  - Replaced single-threaded `WalkDir` in `DiskSpaceAnalyzer` with parallel Win32 `FindFirstFileExW` (`FindExInfoBasic` + `FIND_FIRST_EX_LARGE_FETCH`) + `rayon` work-stealing, reading sizes and `ftLastWriteTime` directly without extra `stat` syscalls.
  - Added an elevated NTFS `$MFT` / `FSCTL_ENUM_USN_DATA` fast-path (`ntfs_mft`) with automatic fallback to `FindFirstFileExW`.
  - Switched tree aggregation to bounded arena nodes, deferred string allocations until heap qualification, and throttled progress elapsed checks.
- **Duplicate Finder, Large Files & Deletion:**
  - Upgraded partial duplicate hashing to a domain-separated head + middle + tail (4KB + 4KB + 4KB) pre-filter powered by `blake3`, raw `[u8; 32]` hash keys, and `FILE_FLAG_SEQUENTIAL_SCAN`.
  - Batched Recycle Bin deletions via `trash::delete_all`, unified permanent directory sizing/deletion into a single parallel pass, and cached system guardrail paths in `OnceLock`.
- **System Cleaner, Shader Nuker & Script Library Sync:**
  - Parallelized category/cache scanning and deletion with `rayon`, removed redundant `symlink_metadata` pre-checks, cached parsed `manifest.json` in memory, and verified LF/CRLF/BOM SHA-256 hashes in a single streaming pass.
- **Release Optimization Profile:** Added `[profile.release]` (`lto = "thin"`, `codegen-units = 1`, `panic = "abort"`, `strip = "symbols"`) in `Cargo.toml`.

---

## ⚙️ Native Win32 / COM Subsystems (Eliminating Subprocess Cold Starts)

- **Metrics & Sensors (`metrics`):**
  - Replaced `System::new_all()`/`refresh_all()` and unused `Disks` refreshes at startup and 1Hz ticks with targeted `RefreshKind` / `ProcessRefreshKind`, reused persistent `sysinfo::Components`, and added 60s negative caching for LHM/OHM WMI probes.
  - Replaced `powershell.exe Get-CimInstance` polling in `metrics::acpi` with a persistent MTA COM WMI (`IWbemLocator`/`IWbemServices`) worker.
- **Autoruns, Startup, Scheduler, Packages & Network Shield:**
  - Replaced `powershell.exe` / `schtasks.exe` / `netsh` spawns with native `winreg`, `EnumServicesStatusExW`, COM `ITaskService`, `INetFwPolicy2`, `CreateToolhelp32Snapshot`, AppX registry + `rayon` manifest parsing, and parallel `rayon` + `WinVerifyTrust` Authenticode caching.
- **Hardware Health, Optimization, Script Runner & Daemons:**
  - Prioritized native NVMe `DeviceIoControl` before non-elevated PowerShell fallback, replaced `powercfg` with `PowrProf.dll`, batched non-native PowerShell optimization rules into a single session, replaced outer elevated UAC `powershell.exe` launch with native `ShellExecuteExW`, switched process waits to `WaitForSingleObject`, and parked idle `gaming::daemon` / `memory` threads on `Condvar`.

---

## 🎨 Frontend & IPC Responsiveness

- **Visibility-Aware Polling:** Added `useVisibilityPolling` (recursive `setTimeout` + `visibilitychange` pause + in-flight mutex) across 6 views and added `silent` polling for `AudioView` to eliminate 3-second log spam.
- **Reduced Render Churn & Streaming Batching:** Lazy-gated `CommandPalette`, `SafetyConfirmationModal`, and `ReleaseNotesModal`; coalesced metric/sensor store updates into single `set()` calls; memoized `SparklineAreaGraph` and `TemperatureSensorWidget`; and batched `ScriptRunner` stdout payloads via `requestAnimationFrame`.
- **DiskSpaceAnalyzer UI:** Fixed `DiskTreeNodeRow` height (`44px`) + `React.memo`, throttled scroll/progress with `rAF`, debounced search (`150ms`), virtualized `DiskRankedLargestView` via `VirtualList`, and removed full-tree cloning on single-item deletion.

---

## 🧪 Verification

- **Frontend Build & Typecheck:** `npm run build` (`tsc && vite build`) passed (0 errors).
- **Rust Test Suites:** `cargo test --lib` (312/312) and all 18 integration test suites (141/141) passed.
- **E2E, Version & Static AST Suites:** `tests/e2e/runner.js` (142/142) and `test_challenger1_m3_version_verification.cjs` (8/8) passed.

---

## 📦 Release Artifacts

- **Installer:** `WiScripts_1.8.2_x64-setup.exe` (NSIS Installer with OTA Auto-Updater support)
- **Manifest:** `latest.json` (Cryptographically signed with Minisign)
