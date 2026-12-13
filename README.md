# ⚡ WiScripts Windows

[![Release](https://img.shields.io/badge/release-v1.8.2-2563eb.svg)](https://github.com/widlily-corp/WiScripts_Windows/releases/latest)
[![Platform](https://img.shields.io/badge/platform-Windows%2010%20%2F%2011-0078d4.svg)](https://github.com/widlily-corp/WiScripts_Windows/releases)
[![Tauri](https://img.shields.io/badge/Tauri-v2-f59e0b.svg)](https://tauri.app/)
[![Rust](https://img.shields.io/badge/Rust-2021-dea584.svg)](https://www.rust-lang.org/)
[![React](https://img.shields.io/badge/React-18-61dafb.svg)](https://react.dev/)
[![License: MIT](https://img.shields.io/badge/License-MIT-eab308.svg)](LICENSE)

**A native-speed Windows 10/11 system workstation built with Rust, Win32/COM, Tauri v2, and React 18.**
Built to replace slow PowerShell/WMI wrappers with direct kernel, registry, IOCTL, and NTFS `$MFT` execution — wrapped in a bilingual (`EN` / `RU`) UI with transactional rollbacks and OTA updates.

[Download Latest (`v1.8.2`)](https://github.com/widlily-corp/WiScripts_Windows/releases/latest) · [Release Notes](RELEASE_NOTES_1.8.2.md) · [Architecture](ARCHITECTURE.md)

---

## 🔥 Why It's Fast (`v1.8.2`)

| Subsystem | Native Engine | What It Replaces |
| :--- | :--- | :--- |
| **Disk Space Analyzer** | Elevated NTFS `$MFT` (`FSCTL_ENUM_USN_DATA`) + parallel Win32 `FindFirstFileExW` (`rayon`) + arena tree | Single-threaded folder crawls & extra `stat` syscalls |
| **Duplicate & Large Files** | `blake3` + 12 KB (`head/mid/tail`) pre-filter + `FILE_FLAG_SEQUENTIAL_SCAN` + `trash::delete_all` | Full-file SHA-256 on header collisions & per-file shell dialogs |
| **Hardware & Thermals** | Persistent COM WMI (`IWbemServices`), NVMe `DeviceIoControl` IOCTLs, `PowrProf.dll`, `nvml`/`adl` | Repeated `powershell.exe` / `powercfg` cold starts every 3s |
| **AutoRuns, Startup & Tasks** | Direct `winreg`, `EnumServicesStatusExW`, COM `ITaskService`, parallel `WinVerifyTrust` cache | Serial `Get-AuthenticodeSignature` & `schtasks.exe` spawns |
| **Network, UWP & Runner** | COM `INetFwPolicy2`, `CreateToolhelp32Snapshot`, AppX Registry + `rayon`, `ShellExecuteExW` UAC | `netsh`, `Get-AppxPackage`, outer UAC PowerShell wrappers |
| **Frontend & IPC** | `useVisibilityPolling` pause/in-flight guard, `rAF`-batched logs, virtualized trees, lazy modals | Background `setInterval` storms & full-tree React clones |

---

## 🛠️ Core Toolkit (25+ System Tools)

- **💽 Storage & S.M.A.R.T. Health** — Direct NVMe Health/Identify IOCTLs inspired by [CrystalDiskInfo](https://github.com/hiyohiyo/CrystalDiskInfo) (Noriyuki Miyazaki / *hiyohiyo*), non-elevated PowerShell fallback (zero mock telemetry), Disk Space Analyzer, Duplicate Finder, System Cleaner & GPU Shader Cache Nuker.
- **🎮 Gaming, ProFlow & RAM** — Smart Game Daemon, timer/DPC latency monitor, P/E-Core CPU affinity & priority governor, and standby/working-set memory trimmer.
- **🛡️ Security, Snapshots & Recovery** — AutoRuns Authenticode inspector with quarantine, Network Shield firewall blocker & DNS switcher, **StateEngine** pre-flight Registry/Service snapshots, and VSS Restore Points.
- **📦 Apps, Tweaks & Scripts** — `winget` GUI + UWP debloater, batched system optimizations, synced `scripts_lib` PowerShell runner (`Dry-Run` + parameter forms), WASAPI per-app audio router, Driver Backup, Diagnostics (`sfc`/`DISM`), ODT & MAS helpers.

---

## 🚀 Install & Use

1. Grab `WiScripts_1.8.2_x64-setup.exe` from [Releases](https://github.com/widlily-corp/WiScripts_Windows/releases/latest) (supports signed OTA auto-updates).
2. Run as **Administrator** for full S.M.A.R.T. IOCTL, `$MFT` scanning, SCM service, and system tweak access.
3. If SmartScreen appears on self-signed builds, choose **More info → Run anyway**.

---

## 👨‍💻 Build & Test

**Prerequisites:** [Node.js 18+](https://nodejs.org/), [Rust & Cargo](https://rustup.rs/), and Visual Studio C++ Build Tools (Windows 10/11 SDK).

```powershell
git clone https://github.com/widlily-corp/WiScripts_Windows.git
cd WiScripts_Windows
npm install

npm run tauri dev      # Dev mode (Vite + Tauri)
npm run build          # Frontend typecheck & production bundle
npm run tauri build    # Production NSIS installer
```

### Verification Suites

```powershell
npm test                                                # 142 E2E, Static AST & Disk Analyzer tests
cargo test --lib --manifest-path src-tauri/Cargo.toml   # 312 Rust unit tests across 29 modules
```

All 18 Rust integration suites (`src-tauri/tests/*.rs`, 141 tests) and SemVer verification (`tests/test_challenger1_m3_version_verification.cjs`, 8 checks) also track every release.

---

## 📄 License

Licensed under the [MIT License](LICENSE). See [AGENTS.md](AGENTS.md) for engineering invariants and [ARCHITECTURE.md](ARCHITECTURE.md) for subsystem design.
