use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::time::UNIX_EPOCH;

#[cfg(target_os = "windows")]
use std::ffi::OsStr;
#[cfg(target_os = "windows")]
use std::os::windows::ffi::OsStrExt;
#[cfg(target_os = "windows")]
use std::os::windows::fs::MetadataExt;
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
use windows::core::{BSTR, Interface, PCWSTR, VARIANT};
#[cfg(target_os = "windows")]
use windows::Win32::Foundation::{HANDLE, HWND, RPC_E_CHANGED_MODE, S_FALSE, S_OK, VARIANT_BOOL};
#[cfg(target_os = "windows")]
use windows::Win32::Security::Cryptography::{
    CertCloseStore, CertFindCertificateInStore, CertFreeCertificateContext, CertGetNameStringW,
    CryptMsgClose, CryptMsgGetParam, CryptQueryObject, CERT_CONTEXT, CERT_FIND_ANY,
    CERT_FIND_SUBJECT_CERT, CERT_INFO, CERT_NAME_SIMPLE_DISPLAY_TYPE, CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED_EMBED,
    CERT_QUERY_FORMAT_FLAG_BINARY, CERT_QUERY_OBJECT_FILE, CMSG_SIGNER_INFO, CMSG_SIGNER_INFO_PARAM,
    HCERTSTORE, PKCS_7_ASN_ENCODING, X509_ASN_ENCODING,
};
#[cfg(target_os = "windows")]
use windows::Win32::Security::WinTrust::{
    WinVerifyTrust, WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0,
    WINTRUST_DATA_UICONTEXT, WINTRUST_FILE_INFO, WTD_CACHE_ONLY_URL_RETRIEVAL, WTD_CHOICE_FILE,
    WTD_REVOCATION_CHECK_NONE, WTD_REVOKE_NONE, WTD_STATEACTION_IGNORE, WTD_UI_NONE,
};
#[cfg(target_os = "windows")]
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_MULTITHREADED, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
};
#[cfg(target_os = "windows")]
use windows::Win32::System::Services::{
    CloseServiceHandle, EnumServicesStatusExW, OpenSCManagerW, OpenServiceW, QueryServiceConfigW,
    ENUM_SERVICE_STATUS_PROCESSW, QUERY_SERVICE_CONFIGW, SC_ENUM_PROCESS_INFO,
    SC_MANAGER_ENUMERATE_SERVICE, SERVICE_AUTO_START, SERVICE_QUERY_CONFIG, SERVICE_RUNNING,
    SERVICE_START_PENDING, SERVICE_STATE_ALL, SERVICE_WIN32,
};
#[cfg(target_os = "windows")]
use windows::Win32::System::TaskScheduler::{
    IComHandlerAction, IExecAction, ITaskFolder, ITaskService, TaskScheduler,
    TASK_ACTION_COM_HANDLER, TASK_ACTION_EXEC, TASK_ACTION_TYPE, TASK_ENUM_HIDDEN,
    TASK_STATE_DISABLED,
};
#[cfg(target_os = "windows")]
use windows::Win32::System::Wmi::{
    IWbemLocator, WbemLocator, WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY,
};
#[cfg(target_os = "windows")]
use winreg::enums::{
    HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_CREATE_SUB_KEY, KEY_READ, KEY_SET_VALUE,
    KEY_WOW64_64KEY, REG_BINARY, REG_EXPAND_SZ, REG_MULTI_SZ, REG_SZ,
};
#[cfg(target_os = "windows")]
use winreg::{RegKey, RegValue, HKEY};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AutorunEntry {
    pub id: String,
    pub location: String,
    pub name: String,
    pub image_path: String,
    pub publisher: String,
    pub signature_status: String, // "Valid" | "Unsigned" | "InvalidCertificate" | "Unknown"
    pub enabled: bool,
    pub risk_score: u8,           // 0..100
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct QuarantineResult {
    pub entry_id: String,
    pub quarantined_path: String,
    pub backup_registry_key: String,
    pub success: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Hash, PartialEq, Eq)]
struct AuthCacheKey {
    normalized_path: String,
    mtime_nanos: u128,
    size: u64,
}

#[derive(Debug, Clone)]
struct AuthVerifyResult {
    status: String,
    publisher: String,
}

static AUTHENTICODE_CACHE: OnceLock<Mutex<HashMap<AuthCacheKey, AuthVerifyResult>>> =
    OnceLock::new();

fn authenticode_cache() -> &'static Mutex<HashMap<AuthCacheKey, AuthVerifyResult>> {
    AUTHENTICODE_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

#[cfg(target_os = "windows")]
fn expand_env_and_system_root(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    if s.is_empty() {
        return s;
    }

    // Handle kernel/service paths like \SystemRoot\System32\... or System32\...
    let lower = s.to_ascii_lowercase();
    if lower.starts_with("\\systemroot\\") {
        let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
        s = format!("{}\\{}", sys_root.trim_end_matches('\\'), &s[12..]);
    } else if lower.starts_with("system32\\") {
        let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
        s = format!("{}\\{}", sys_root.trim_end_matches('\\'), s);
    }

    // Expand %VAR% placeholders
    let mut result = String::with_capacity(s.len());
    let mut rest = s.as_str();
    while let Some(start) = rest.find('%') {
        result.push_str(&rest[..start]);
        let after_start = &rest[start + 1..];
        if let Some(end) = after_start.find('%') {
            let var_name = &after_start[..end];
            if !var_name.is_empty() {
                if let Ok(val) = std::env::var(var_name) {
                    result.push_str(&val);
                } else {
                    result.push('%');
                    result.push_str(var_name);
                    result.push('%');
                }
            }
            rest = &after_start[end + 1..];
        } else {
            result.push('%');
            result.push_str(after_start);
            rest = "";
            break;
        }
    }
    result.push_str(rest);
    result
}

#[cfg(target_os = "windows")]
fn resolve_existing_file_for_sig(raw_input: &str) -> Option<(PathBuf, u128, u64)> {
    let expanded = expand_env_and_system_root(raw_input);
    let candidate = if Path::new(&expanded).is_file() {
        expanded
    } else if let Some(extracted) = extract_executable_path(&expanded) {
        let exp2 = expand_env_and_system_root(&extracted);
        if Path::new(&exp2).is_file() {
            exp2
        } else {
            extracted
        }
    } else {
        expanded
    };

    let p = PathBuf::from(candidate.trim().trim_matches('"'));
    let meta = fs::metadata(&p).ok()?;
    if !meta.is_file() {
        return None;
    }
    let mtime_nanos = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    Some((p, mtime_nanos, meta.len()))
}

#[cfg(target_os = "windows")]
fn extract_signer_publisher_native(wide_path: &[u16]) -> Option<String> {
    unsafe {
        let mut encoding = Default::default();
        let mut content_type = Default::default();
        let mut format_type = Default::default();
        let mut h_store = HCERTSTORE::default();
        let mut h_msg: *mut core::ffi::c_void = std::ptr::null_mut();

        let query_ok = CryptQueryObject(
            CERT_QUERY_OBJECT_FILE,
            wide_path.as_ptr() as *const core::ffi::c_void,
            CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED_EMBED,
            CERT_QUERY_FORMAT_FLAG_BINARY,
            0,
            Some(&mut encoding),
            Some(&mut content_type),
            Some(&mut format_type),
            Some(&mut h_store),
            Some(&mut h_msg),
            None,
        );

        if query_ok.is_err() {
            return None;
        }

        let mut publisher: Option<String> = None;
        let mut cert_ctx: *const CERT_CONTEXT = std::ptr::null();

        if !h_msg.is_null() && !h_store.is_invalid() {
            let mut signer_info_size = 0u32;
            if CryptMsgGetParam(
                h_msg,
                CMSG_SIGNER_INFO_PARAM,
                0,
                None,
                &mut signer_info_size,
            )
            .is_ok()
                && signer_info_size > 0
            {
                let mut buf = vec![0u8; signer_info_size as usize];
                if CryptMsgGetParam(
                    h_msg,
                    CMSG_SIGNER_INFO_PARAM,
                    0,
                    Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
                    &mut signer_info_size,
                )
                .is_ok()
                {
                    let signer_info = &*(buf.as_ptr() as *const CMSG_SIGNER_INFO);
                    let mut cert_info = CERT_INFO::default();
                    cert_info.Issuer = signer_info.Issuer;
                    cert_info.SerialNumber = signer_info.SerialNumber;

                    let found = CertFindCertificateInStore(
                        h_store,
                        PKCS_7_ASN_ENCODING | X509_ASN_ENCODING,
                        0,
                        CERT_FIND_SUBJECT_CERT,
                        Some((&cert_info as *const CERT_INFO) as *const core::ffi::c_void),
                        None,
                    );
                    if !found.is_null() {
                        cert_ctx = found;
                    }
                }
            }
        }

        if cert_ctx.is_null() && !h_store.is_invalid() {
            let any_ctx = CertFindCertificateInStore(
                h_store,
                PKCS_7_ASN_ENCODING | X509_ASN_ENCODING,
                0,
                CERT_FIND_ANY,
                None,
                None,
            );
            if !any_ctx.is_null() {
                cert_ctx = any_ctx;
            }
        }

        if !cert_ctx.is_null() {
            let mut name_buf = [0u16; 256];
            let len = CertGetNameStringW(
                cert_ctx,
                CERT_NAME_SIMPLE_DISPLAY_TYPE,
                0,
                None,
                Some(&mut name_buf),
            );
            if len > 1 {
                let name = String::from_utf16_lossy(&name_buf[..(len as usize - 1)])
                    .trim()
                    .to_string();
                if !name.is_empty() {
                    publisher = Some(name);
                }
            }
            let _ = CertFreeCertificateContext(Some(cert_ctx));
        }

        if !h_store.is_invalid() {
            let _ = CertCloseStore(h_store, 0);
        }
        if !h_msg.is_null() {
            let _ = CryptMsgClose(Some(h_msg));
        }

        publisher
    }
}

#[cfg(target_os = "windows")]
fn verify_authenticode_uncached(path: &Path) -> AuthVerifyResult {
    let wide_path: Vec<u16> = OsStr::new(path)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let mut file_info = WINTRUST_FILE_INFO {
        cbStruct: std::mem::size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(wide_path.as_ptr()),
        hFile: HANDLE::default(),
        pgKnownSubject: std::ptr::null_mut(),
    };

    let mut trust_data = WINTRUST_DATA {
        cbStruct: std::mem::size_of::<WINTRUST_DATA>() as u32,
        pPolicyCallbackData: std::ptr::null_mut(),
        pSIPClientData: std::ptr::null_mut(),
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 {
            pFile: &mut file_info,
        },
        dwStateAction: WTD_STATEACTION_IGNORE,
        hWVTStateData: HANDLE::default(),
        pwszURLReference: windows::core::PWSTR::null(),
        dwProvFlags: WTD_REVOCATION_CHECK_NONE | WTD_CACHE_ONLY_URL_RETRIEVAL,
        dwUIContext: WINTRUST_DATA_UICONTEXT(0),
        pSignatureSettings: std::ptr::null_mut(),
    };

    let mut action_id = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let status = unsafe {
        WinVerifyTrust(
            HWND::default(),
            &mut action_id,
            (&mut trust_data as *mut WINTRUST_DATA) as *mut core::ffi::c_void,
        )
    };

    let status_code = status as u32;
    let sig_status = if status == 0 {
        "Valid"
    } else if status_code == 0x800B0100 || status == -2146762496 {
        "Unsigned"
    } else if status_code == 0x800B0003 {
        // TRUST_E_SUBJECT_FORM_UNKNOWN: file type has no Authenticode SIP / malformed PE
        "Unknown"
    } else if (0x800B0000..=0x800B01FF).contains(&status_code) || status < 0 {
        "InvalidCertificate"
    } else {
        "Unknown"
    };

    let publisher = extract_signer_publisher_native(&wide_path).unwrap_or_else(|| {
        if sig_status == "Unsigned" {
            "Unsigned".to_string()
        } else {
            "Unknown".to_string()
        }
    });

    AuthVerifyResult {
        status: sig_status.to_string(),
        publisher,
    }
}

#[cfg(target_os = "windows")]
fn verify_authenticode_cached(raw_path: &str) -> AuthVerifyResult {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() || trimmed.trim_matches('"').is_empty() {
        return AuthVerifyResult {
            status: "Unknown".to_string(),
            publisher: "Unknown".to_string(),
        };
    }

    let Some((resolved_path, mtime_nanos, size)) = resolve_existing_file_for_sig(trimmed) else {
        return AuthVerifyResult {
            status: "Unknown".to_string(),
            publisher: "Unknown".to_string(),
        };
    };

    let normalized_path = resolved_path.to_string_lossy().to_ascii_lowercase();
    let cache_key = AuthCacheKey {
        normalized_path,
        mtime_nanos,
        size,
    };

    if let Ok(guard) = authenticode_cache().lock() {
        if let Some(cached) = guard.get(&cache_key) {
            return cached.clone();
        }
    }

    let result = verify_authenticode_uncached(&resolved_path);

    if let Ok(mut guard) = authenticode_cache().lock() {
        guard.insert(cache_key, result.clone());
    }

    result
}

/// Verifies Authenticode digital signature using WinVerifyTrust + CryptQueryObject APIs on Windows (with in-process cache).
pub fn verify_file_authenticode(file_path: String) -> Result<String, String> {
    let clean_path = file_path.trim().trim_matches('"');
    if clean_path.is_empty() {
        return Ok("Unknown".to_string());
    }

    #[cfg(target_os = "windows")]
    {
        Ok(verify_authenticode_cached(clean_path).status)
    }

    #[cfg(not(target_os = "windows"))]
    {
        if clean_path.contains("unsigned") || clean_path.contains("temp") {
            Ok("Unsigned".to_string())
        } else if clean_path.contains("invalid") {
            Ok("InvalidCertificate".to_string())
        } else {
            Ok("Valid".to_string())
        }
    }
}

/// Dynamically calculates a risk score (0..100) based on signature status,
/// location, file paths, script extensions, and publisher.
pub fn calculate_risk_score(
    location: &str,
    image_path: &str,
    signature_status: &str,
    publisher: &str,
) -> u8 {
    let mut score: u32 = 0;
    let path_lower = image_path.to_lowercase();
    let loc_lower = location.to_lowercase();
    let pub_lower = publisher.to_lowercase();

    // 1. Signature status scoring
    match signature_status {
        "Unsigned" => score += 40,
        "InvalidCertificate" => score += 70,
        "Unknown" => score += 20,
        _ => {}
    }

    // 2. Suspicious path heuristics
    if path_lower.contains("\\temp\\")
        || path_lower.contains("/temp/")
        || path_lower.contains("\\appdata\\local\\temp")
    {
        score += 30;
    }

    if (path_lower.contains("\\appdata\\") || path_lower.contains("/appdata/"))
        && signature_status != "Valid"
    {
        score += 20;
    }

    if (path_lower.contains("c:\\users\\") || path_lower.contains("c:/users/"))
        && !path_lower.contains("program files")
        && signature_status != "Valid"
    {
        score += 15;
    }

    // 3. High-risk persistence mechanisms
    if loc_lower.contains("wmi") {
        score += 25;
    }
    if loc_lower.contains("ifeo") || loc_lower.contains("image file execution options") {
        score += 30;
    }
    if loc_lower.contains("appinit") {
        score += 35;
    }
    if loc_lower.contains("winlogon")
        && !path_lower.contains("explorer.exe")
        && !path_lower.contains("userinit.exe")
    {
        score += 40;
    }
    if loc_lower.contains("shellexecutehooks") {
        score += 25;
    }

    // 4. Script & Command heuristics
    if path_lower.ends_with(".bat")
        || path_lower.ends_with(".vbs")
        || path_lower.ends_with(".ps1")
        || path_lower.ends_with(".cmd")
        || path_lower.ends_with(".js")
        || path_lower.ends_with(".hta")
    {
        score += 20;
    }

    if path_lower.contains("-encodedcommand")
        || path_lower.contains("-enc ")
        || path_lower.contains("powershell -e")
        || path_lower.contains("cmd.exe /c")
    {
        score += 35;
    }

    // 5. Unknown or missing publisher
    if (pub_lower.is_empty()
        || pub_lower == "unsigned"
        || pub_lower == "unknown vendor"
        || pub_lower == "third party")
        && signature_status != "Valid"
    {
        score += 10;
    }

    score.min(100) as u8
}

#[derive(Debug, Clone)]
struct AutorunEntryMeta {
    id: String,
    location: String,
    name: String,
    image_path: String,
    source_path: String,
    source_name: String,
    startup_approved_path: Option<String>,
    raw_value: String,
}

static AUTORUN_META_CACHE: OnceLock<Mutex<HashMap<String, AutorunEntryMeta>>> = OnceLock::new();

fn meta_cache() -> &'static Mutex<HashMap<String, AutorunEntryMeta>> {
    AUTORUN_META_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn escape_ps_single_quoted(input: &str) -> Result<String, String> {
    if input.contains('\0') || input.contains('\r') || input.contains('\n') {
        return Err("Parameter contains invalid control characters".to_string());
    }
    Ok(input.replace('\'', "''"))
}

/// Extracts the target executable or script path from a command-line string.
pub fn extract_executable_path(command_line: &str) -> Option<String> {
    let trimmed = command_line.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Some(rest) = trimmed.strip_prefix('"') {
        if let Some(end_quote) = rest.find('"') {
            let candidate = rest[..end_quote].trim();
            if !candidate.is_empty() {
                return Some(candidate.to_string());
            }
        }
    }

    // Try progressive prefix matching for unquoted paths containing spaces
    let parts: Vec<&str> = trimmed.split_whitespace().collect();
    for len in (1..=parts.len()).rev() {
        let candidate = parts[..len].join(" ");
        let p = Path::new(&candidate);
        if p.is_absolute() && p.exists() {
            return Some(candidate);
        }
    }

    // Fallback to first whitespace-delimited token if it looks like a file path
    parts
        .first()
        .map(|s| s.trim_matches('"').to_string())
        .filter(|s| s.contains('\\') || s.contains('/'))
}

/// Returns true if the target path points to a critical Windows OS binary that must never be moved.
pub fn is_protected_system_binary(path: &Path) -> bool {
    let lower = path.to_string_lossy().to_lowercase().replace('/', "\\");
    let system_dirs = [
        "c:\\windows\\system32\\",
        "c:\\windows\\syswow64\\",
        "c:\\windows\\winsxs\\",
        "c:\\windows\\servicing\\",
    ];
    if system_dirs.iter().any(|dir| lower.starts_with(dir)) {
        return true;
    }

    if let Some(file_name) = path.file_name().and_then(|n| n.to_str()) {
        let fname = file_name.to_lowercase();
        const PROTECTED_NAMES: &[&str] = &[
            "explorer.exe",
            "svchost.exe",
            "cmd.exe",
            "powershell.exe",
            "pwsh.exe",
            "conhost.exe",
            "csrss.exe",
            "winlogon.exe",
            "lsass.exe",
            "services.exe",
            "regedit.exe",
            "rundll32.exe",
            "regsvr32.exe",
            "taskmgr.exe",
            "msiexec.exe",
            "userinit.exe",
        ];
        if PROTECTED_NAMES.contains(&fname.as_str()) {
            return true;
        }
    }

    false
}

/// Scans 25+ autostart locations across Windows Registry, Tasks, Services, WMI, IFEO, Winlogon, etc.
pub fn scan_autorun_entries() -> Result<Vec<AutorunEntry>, String> {
    #[cfg(target_os = "windows")]
    {
        scan_windows_autorun_entries()
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("Autorun scanning is only supported on Windows".to_string())
    }
}

#[cfg(target_os = "windows")]
struct ComGuard {
    should_uninit: bool,
}

#[cfg(target_os = "windows")]
impl ComGuard {
    fn new() -> Result<Self, String> {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr == S_OK || hr == S_FALSE {
            Ok(Self { should_uninit: true })
        } else if hr == RPC_E_CHANGED_MODE {
            Ok(Self {
                should_uninit: false,
            })
        } else {
            Err(format!("CoInitializeEx failed: {:?}", hr))
        }
    }
}

#[cfg(target_os = "windows")]
impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe { CoUninitialize() };
        }
    }
}

#[cfg(target_os = "windows")]
struct PendingAutorunItem {
    id: String,
    location: String,
    name: String,
    image_path: String,
    sig_target: Option<String>,
    fixed_sig: Option<(&'static str, &'static str)>,
    enabled: bool,
    meta: Option<AutorunEntryMeta>,
}

#[cfg(target_os = "windows")]
fn make_autorun_id(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

#[cfg(target_os = "windows")]
fn decode_reg_string(val: &RegValue) -> String {
    use winreg::enums::{REG_DWORD, REG_QWORD};
    match val.vtype {
        REG_SZ | REG_EXPAND_SZ => {
            let u16_slice: Vec<u16> = val
                .bytes
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            let end = u16_slice.iter().position(|&c| c == 0).unwrap_or(u16_slice.len());
            String::from_utf16_lossy(&u16_slice[..end])
        }
        REG_MULTI_SZ => {
            let u16_slice: Vec<u16> = val
                .bytes
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16_lossy(&u16_slice)
                .split('\0')
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("; ")
        }
        REG_DWORD if val.bytes.len() >= 4 => {
            u32::from_le_bytes([val.bytes[0], val.bytes[1], val.bytes[2], val.bytes[3]]).to_string()
        }
        REG_QWORD if val.bytes.len() >= 8 => u64::from_le_bytes([
            val.bytes[0],
            val.bytes[1],
            val.bytes[2],
            val.bytes[3],
            val.bytes[4],
            val.bytes[5],
            val.bytes[6],
            val.bytes[7],
        ])
        .to_string(),
        _ => String::from_utf8_lossy(&val.bytes)
            .trim_end_matches('\0')
            .to_string(),
    }
}

#[cfg(target_os = "windows")]
fn parse_reg_hive_subpath(ps_path: &str) -> Option<(HKEY, &str)> {
    if let Some(rest) = ps_path.strip_prefix("HKCU:\\") {
        Some((HKEY_CURRENT_USER, rest))
    } else if let Some(rest) = ps_path.strip_prefix("HKLM:\\") {
        Some((HKEY_LOCAL_MACHINE, rest))
    } else {
        None
    }
}

#[cfg(target_os = "windows")]
fn get_startup_approved_state(approved_ps_path: &str, item_name: &str) -> bool {
    if approved_ps_path.is_empty() {
        return true;
    }
    let Some((hive, subpath)) = parse_reg_hive_subpath(approved_ps_path) else {
        return true;
    };
    let Ok(key) = RegKey::predef(hive).open_subkey_with_flags(subpath, KEY_READ | KEY_WOW64_64KEY)
    else {
        return true;
    };
    let Ok(val) = key.get_raw_value(item_name) else {
        return true;
    };
    val.bytes.first().map(|&b| b % 2 == 0).unwrap_or(true)
}

#[cfg(target_os = "windows")]
fn collect_registry_run_entries(pending: &mut Vec<PendingAutorunItem>) {
    const REG_LOCATIONS: &[(HKEY, &str, &str, &str, &str)] = &[
        (
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\Run",
            r"HKCU:\Software\Microsoft\Windows\CurrentVersion\Run",
            "HKCU Run",
            r"HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
        ),
        (
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\RunOnce",
            r"HKCU:\Software\Microsoft\Windows\CurrentVersion\RunOnce",
            "HKCU RunOnce",
            "",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"Software\Microsoft\Windows\CurrentVersion\Run",
            r"HKLM:\Software\Microsoft\Windows\CurrentVersion\Run",
            "HKLM Run",
            r"HKLM:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"Software\Microsoft\Windows\CurrentVersion\RunOnce",
            r"HKLM:\Software\Microsoft\Windows\CurrentVersion\RunOnce",
            "HKLM RunOnce",
            "",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
            r"HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
            "HKLM WOW6432Node Run",
            r"HKLM:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run32",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\RunOnce",
            r"HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\RunOnce",
            "HKLM WOW6432Node RunOnce",
            "",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"Software\Microsoft\Windows\CurrentVersion\RunServices",
            r"HKLM:\Software\Microsoft\Windows\CurrentVersion\RunServices",
            "HKLM RunServices",
            "",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"Software\Microsoft\Windows\CurrentVersion\RunServicesOnce",
            r"HKLM:\Software\Microsoft\Windows\CurrentVersion\RunServicesOnce",
            "HKLM RunServicesOnce",
            "",
        ),
        (
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\RunServices",
            r"HKCU:\Software\Microsoft\Windows\CurrentVersion\RunServices",
            "HKCU RunServices",
            "",
        ),
        (
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\RunServicesOnce",
            r"HKCU:\Software\Microsoft\Windows\CurrentVersion\RunServicesOnce",
            "HKCU RunServicesOnce",
            "",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer\Run",
            r"HKLM:\Software\Microsoft\Windows\CurrentVersion\Policies\Explorer\Run",
            "HKLM Policies Explorer Run",
            "",
        ),
        (
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer\Run",
            r"HKCU:\Software\Microsoft\Windows\CurrentVersion\Policies\Explorer\Run",
            "HKCU Policies Explorer Run",
            "",
        ),
    ];

    for &(hive, subpath, ps_path, loc, approved_path) in REG_LOCATIONS {
        if let Ok(key) =
            RegKey::predef(hive).open_subkey_with_flags(subpath, KEY_READ | KEY_WOW64_64KEY)
        {
            for (name, val) in key.enum_values().flatten() {
                if name.is_empty() {
                    continue;
                }
                let cmd = decode_reg_string(&val);
                let id = make_autorun_id(&format!("reg_{}_{}", loc, name));
                let enabled = get_startup_approved_state(approved_path, &name);
                pending.push(PendingAutorunItem {
                    id: id.clone(),
                    location: loc.to_string(),
                    name: name.clone(),
                    image_path: cmd.clone(),
                    sig_target: Some(cmd.clone()),
                    fixed_sig: None,
                    enabled,
                    meta: Some(AutorunEntryMeta {
                        id,
                        location: loc.to_string(),
                        name: name.clone(),
                        image_path: cmd.clone(),
                        source_path: ps_path.to_string(),
                        source_name: name,
                        startup_approved_path: if approved_path.is_empty() {
                            None
                        } else {
                            Some(approved_path.to_string())
                        },
                        raw_value: cmd,
                    }),
                });
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn collect_winlogon_entries(pending: &mut Vec<PendingAutorunItem>) {
    if let Ok(key) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(
        r"Software\Microsoft\Windows NT\CurrentVersion\Winlogon",
        KEY_READ | KEY_WOW64_64KEY,
    ) {
        for (val_name, id, label) in [
            ("Shell", "winlogon_shell", "Winlogon Shell"),
            ("Userinit", "winlogon_userinit", "Winlogon Userinit"),
            ("Taskman", "winlogon_taskman", "Winlogon Taskman"),
        ] {
            if let Ok(raw_val) = key.get_raw_value(val_name) {
                let s = decode_reg_string(&raw_val);
                if !s.trim().is_empty() {
                    pending.push(PendingAutorunItem {
                        id: id.to_string(),
                        location: label.to_string(),
                        name: label.to_string(),
                        image_path: s.clone(),
                        sig_target: Some(s),
                        fixed_sig: None,
                        enabled: true,
                        meta: None,
                    });
                }
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn collect_scheduled_task_entries(pending: &mut Vec<PendingAutorunItem>) {
    let Ok(_com) = ComGuard::new() else {
        return;
    };
    let Ok(service): Result<ITaskService, _> =
        (unsafe { CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER) })
    else {
        return;
    };
    let empty = VARIANT::default();
    if unsafe { service.Connect(&empty, &empty, &empty, &empty) }.is_err() {
        return;
    }
    let Ok(root) = (unsafe { service.GetFolder(&BSTR::from("\\")) }) else {
        return;
    };

    fn walk_folder(folder: &ITaskFolder, pending: &mut Vec<PendingAutorunItem>, limit: usize) {
        if pending.len() >= limit {
            return;
        }
        let raw_folder = unsafe { folder.Path() }
            .map(|b| b.to_string())
            .unwrap_or_else(|_| "\\".to_string());
        let task_path = if raw_folder == "\\" || raw_folder.is_empty() {
            "\\".to_string()
        } else if raw_folder.ends_with('\\') {
            raw_folder
        } else {
            format!("{}\\", raw_folder)
        };

        if let Ok(tasks) = unsafe { folder.GetTasks(TASK_ENUM_HIDDEN.0 as i32) } {
            let count = unsafe { tasks.Count() }.unwrap_or(0);
            for i in 1..=count {
                if pending.len() >= limit {
                    return;
                }
                let idx = VARIANT::from(i);
                let Ok(task) = (unsafe { tasks.get_Item(&idx) }) else {
                    continue;
                };
                let task_name = unsafe { task.Name() }
                    .map(|b| b.to_string())
                    .unwrap_or_default();
                if task_name.is_empty() {
                    continue;
                }
                let state = unsafe { task.State() }.unwrap_or(TASK_STATE_DISABLED);
                let enabled = state != TASK_STATE_DISABLED;

                let mut exec_target: Option<String> = None;
                let mut cmd_display = String::new();
                if let Ok(def) = unsafe { task.Definition() } {
                    if let Ok(actions) = unsafe { def.Actions() } {
                        let mut acount = 0i32;
                        if unsafe { actions.Count(&mut acount) }.is_ok() && acount >= 1 {
                            if let Ok(action) = unsafe { actions.get_Item(1) } {
                                let mut atype = TASK_ACTION_TYPE::default();
                                if unsafe { action.Type(&mut atype) }.is_ok() {
                                    if atype == TASK_ACTION_EXEC {
                                        if let Ok(exec) = action.cast::<IExecAction>() {
                                            let mut p = BSTR::default();
                                            let mut a = BSTR::default();
                                            let _ = unsafe { exec.Path(&mut p) };
                                            let _ = unsafe { exec.Arguments(&mut a) };
                                            let ps = p.to_string();
                                            let args = a.to_string();
                                            if !ps.trim().is_empty() {
                                                exec_target = Some(ps.clone());
                                                cmd_display = if args.trim().is_empty() {
                                                    ps
                                                } else {
                                                    format!("{} {}", ps, args)
                                                };
                                            }
                                        }
                                    } else if atype == TASK_ACTION_COM_HANDLER {
                                        if let Ok(com_h) = action.cast::<IComHandlerAction>() {
                                            let mut clsid = BSTR::default();
                                            let _ = unsafe { com_h.ClassId(&mut clsid) };
                                            let cs = clsid.to_string();
                                            if !cs.is_empty() {
                                                cmd_display = format!("COM Handler: {}", cs);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if cmd_display.trim().is_empty() {
                    cmd_display = "Scheduled Task Action".to_string();
                }

                let id = make_autorun_id(&format!("task_{}_{}", task_path, task_name));
                pending.push(PendingAutorunItem {
                    id: id.clone(),
                    location: "ScheduledTasks".to_string(),
                    name: task_name.clone(),
                    image_path: cmd_display.clone(),
                    sig_target: exec_target,
                    fixed_sig: None,
                    enabled,
                    meta: Some(AutorunEntryMeta {
                        id,
                        location: "ScheduledTasks".to_string(),
                        name: task_name.clone(),
                        image_path: cmd_display.clone(),
                        source_path: task_path.clone(),
                        source_name: task_name,
                        startup_approved_path: None,
                        raw_value: cmd_display,
                    }),
                });
            }
        }

        if let Ok(subfolders) = unsafe { folder.GetFolders(0) } {
            let count = unsafe { subfolders.Count() }.unwrap_or(0);
            for i in 1..=count {
                if pending.len() >= limit {
                    return;
                }
                let idx = VARIANT::from(i);
                if let Ok(sub) = unsafe { subfolders.get_Item(&idx) } {
                    walk_folder(&sub, pending, limit);
                }
            }
        }
    }

    let base_len = pending.len();
    walk_folder(&root, pending, base_len + 60);
}

#[cfg(target_os = "windows")]
fn collect_autostart_service_entries(pending: &mut Vec<PendingAutorunItem>) {
    unsafe {
        let Ok(scm) = OpenSCManagerW(
            PCWSTR::null(),
            PCWSTR::null(),
            SC_MANAGER_ENUMERATE_SERVICE | 0x0001, // SC_MANAGER_CONNECT
        ) else {
            return;
        };

        let mut bytes_needed = 0u32;
        let mut services_returned = 0u32;
        let mut resume_handle = 0u32;

        let _ = EnumServicesStatusExW(
            scm,
            SC_ENUM_PROCESS_INFO,
            SERVICE_WIN32,
            SERVICE_STATE_ALL,
            None,
            &mut bytes_needed,
            &mut services_returned,
            Some(&mut resume_handle),
            PCWSTR::null(),
        );

        if bytes_needed == 0 {
            let _ = CloseServiceHandle(scm);
            return;
        }

        let mut buffer = vec![0u8; bytes_needed as usize];
        resume_handle = 0;
        if EnumServicesStatusExW(
            scm,
            SC_ENUM_PROCESS_INFO,
            SERVICE_WIN32,
            SERVICE_STATE_ALL,
            Some(&mut buffer),
            &mut bytes_needed,
            &mut services_returned,
            Some(&mut resume_handle),
            PCWSTR::null(),
        )
        .is_err()
        {
            let _ = CloseServiceHandle(scm);
            return;
        }

        let entries = std::slice::from_raw_parts(
            buffer.as_ptr() as *const ENUM_SERVICE_STATUS_PROCESSW,
            services_returned as usize,
        );

        let mut added = 0usize;
        let mut config_buf = vec![0u64; 1024];

        for svc in entries {
            if added >= 60 {
                break;
            }
            if svc.lpServiceName.is_null() {
                continue;
            }
            let svc_name = svc.lpServiceName.to_string().unwrap_or_default();
            if svc_name.is_empty() {
                continue;
            }
            let display_name = if !svc.lpDisplayName.is_null() {
                svc.lpDisplayName.to_string().unwrap_or_else(|_| svc_name.clone())
            } else {
                svc_name.clone()
            };

            let name_u16: Vec<u16> = OsStr::new(&svc_name)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let Ok(svc_handle) = OpenServiceW(scm, PCWSTR(name_u16.as_ptr()), SERVICE_QUERY_CONFIG)
            else {
                continue;
            };

            let mut needed = 0u32;
            let buf_bytes = (config_buf.len() * 8) as u32;
            let cfg_ptr = config_buf.as_mut_ptr() as *mut QUERY_SERVICE_CONFIGW;
            let ok = QueryServiceConfigW(svc_handle, Some(cfg_ptr), buf_bytes, &mut needed);
            if ok.is_err() && needed > buf_bytes {
                config_buf.resize((needed as usize).div_ceil(8), 0);
                let cfg_ptr2 = config_buf.as_mut_ptr() as *mut QUERY_SERVICE_CONFIGW;
                let ok2 = QueryServiceConfigW(
                    svc_handle,
                    Some(cfg_ptr2),
                    (config_buf.len() * 8) as u32,
                    &mut needed,
                );
                let _ = CloseServiceHandle(svc_handle);
                if ok2.is_err() {
                    continue;
                }
            } else {
                let _ = CloseServiceHandle(svc_handle);
                if ok.is_err() {
                    continue;
                }
            }

            let cfg = &*(config_buf.as_ptr() as *const QUERY_SERVICE_CONFIGW);
            if cfg.dwStartType != SERVICE_AUTO_START {
                continue;
            }

            let bin_path = if !cfg.lpBinaryPathName.is_null() {
                cfg.lpBinaryPathName.to_string().unwrap_or_default()
            } else {
                String::new()
            };
            let image_path = if bin_path.trim().is_empty() {
                svc_name.clone()
            } else {
                bin_path
            };

            let state = svc.ServiceStatusProcess.dwCurrentState;
            let enabled = state == SERVICE_RUNNING || state == SERVICE_START_PENDING;
            let id = make_autorun_id(&format!("service_{}", svc_name));

            pending.push(PendingAutorunItem {
                id: id.clone(),
                location: "Services".to_string(),
                name: display_name,
                image_path: image_path.clone(),
                sig_target: Some(image_path.clone()),
                fixed_sig: None,
                enabled,
                meta: Some(AutorunEntryMeta {
                    id,
                    location: "Services".to_string(),
                    name: svc_name.clone(),
                    image_path: image_path.clone(),
                    source_path: svc_name.clone(),
                    source_name: svc_name,
                    startup_approved_path: None,
                    raw_value: image_path,
                }),
            });
            added += 1;
        }

        let _ = CloseServiceHandle(scm);
    }
}

#[cfg(target_os = "windows")]
fn collect_startup_folder_entries(pending: &mut Vec<PendingAutorunItem>) {
    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
    let mut folders: Vec<(PathBuf, &str, &str)> = Vec::new();
    if let Ok(appdata) = std::env::var("APPDATA") {
        folders.push((
            PathBuf::from(appdata).join(r"Microsoft\Windows\Start Menu\Programs\Startup"),
            "User Startup Folder",
            r"HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder",
        ));
    }
    if let Ok(prog_data) = std::env::var("ProgramData") {
        folders.push((
            PathBuf::from(prog_data).join(r"Microsoft\Windows\Start Menu\Programs\Startup"),
            "Common Startup Folder",
            r"HKLM:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder",
        ));
    }

    for (dir, loc, approved_path) in folders {
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                if let Ok(meta) = entry.metadata() {
                    if (meta.file_attributes() & FILE_ATTRIBUTE_HIDDEN) != 0 {
                        continue;
                    }
                }
                let file_name = entry.file_name().to_string_lossy().to_string();
                if file_name.eq_ignore_ascii_case("desktop.ini") {
                    continue;
                }
                let full_path = path.to_string_lossy().to_string();
                let base_name = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&file_name)
                    .to_string();
                let enabled = get_startup_approved_state(approved_path, &file_name);
                let id = make_autorun_id(&format!("folder_{}_{}", loc, file_name));

                pending.push(PendingAutorunItem {
                    id: id.clone(),
                    location: loc.to_string(),
                    name: base_name.clone(),
                    image_path: full_path.clone(),
                    sig_target: Some(full_path.clone()),
                    fixed_sig: None,
                    enabled,
                    meta: Some(AutorunEntryMeta {
                        id,
                        location: loc.to_string(),
                        name: base_name,
                        image_path: full_path.clone(),
                        source_path: full_path.clone(),
                        source_name: file_name,
                        startup_approved_path: Some(approved_path.to_string()),
                        raw_value: full_path,
                    }),
                });
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn collect_wmi_event_consumers(pending: &mut Vec<PendingAutorunItem>) {
    let Ok(_com) = ComGuard::new() else {
        return;
    };
    let Ok(locator): Result<IWbemLocator, _> =
        (unsafe { CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER) })
    else {
        return;
    };
    let Ok(services) = (unsafe {
        locator.ConnectServer(
            &BSTR::from(r"root\subscription"),
            &BSTR::new(),
            &BSTR::new(),
            &BSTR::new(),
            0,
            &BSTR::new(),
            None,
        )
    }) else {
        return;
    };
    unsafe {
        const RPC_C_AUTHN_WINNT: u32 = 10;
        const RPC_C_AUTHZ_NONE: u32 = 0;
        let _ = CoSetProxyBlanket(
            &services,
            RPC_C_AUTHN_WINNT,
            RPC_C_AUTHZ_NONE,
            None,
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        );
    }
    let Ok(enumerator) = (unsafe {
        services.ExecQuery(
            &BSTR::from("WQL"),
            &BSTR::from("SELECT * FROM __EventConsumer"),
            WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
            None,
        )
    }) else {
        return;
    };

    let name_w: Vec<u16> = OsStr::new("Name").encode_wide().chain(std::iter::once(0)).collect();
    let cmd_w: Vec<u16> = OsStr::new("CommandLineTemplate")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let path_w: Vec<u16> = OsStr::new("__PATH").encode_wide().chain(std::iter::once(0)).collect();

    loop {
        let mut objs = [None];
        let mut returned = 0u32;
        let hr = unsafe { enumerator.Next(5000, &mut objs, &mut returned) };
        if hr.is_err() || returned == 0 {
            break;
        }
        let Some(obj) = objs[0].take() else {
            break;
        };

        let mut v_name = VARIANT::default();
        let mut v_cmd = VARIANT::default();
        let mut v_path = VARIANT::default();
        unsafe {
            let _ = obj.Get(PCWSTR(name_w.as_ptr()), 0, &mut v_name, None, None);
            let _ = obj.Get(PCWSTR(cmd_w.as_ptr()), 0, &mut v_cmd, None, None);
            let _ = obj.Get(PCWSTR(path_w.as_ptr()), 0, &mut v_path, None, None);
        }

        let name = if unsafe { v_name.as_raw().Anonymous.Anonymous.vt } <= 1 {
            String::new()
        } else {
            v_name.to_string()
        };
        if name.trim().is_empty() {
            continue;
        }
        let cmd = if unsafe { v_cmd.as_raw().Anonymous.Anonymous.vt } <= 1 {
            name.clone()
        } else {
            let s = v_cmd.to_string();
            if s.trim().is_empty() { name.clone() } else { s }
        };
        let ps_path = if unsafe { v_path.as_raw().Anonymous.Anonymous.vt } <= 1 {
            name.clone()
        } else {
            v_path.to_string()
        };

        let id = make_autorun_id(&format!("wmi_{}", name));
        pending.push(PendingAutorunItem {
            id: id.clone(),
            location: "WMI".to_string(),
            name: name.clone(),
            image_path: cmd.clone(),
            sig_target: Some(cmd.clone()),
            fixed_sig: None,
            enabled: true,
            meta: Some(AutorunEntryMeta {
                id,
                location: "WMI".to_string(),
                name: name.clone(),
                image_path: cmd.clone(),
                source_path: ps_path,
                source_name: name,
                startup_approved_path: None,
                raw_value: cmd,
            }),
        });
    }
}

#[cfg(target_os = "windows")]
fn collect_advanced_registry_entries(pending: &mut Vec<PendingAutorunItem>) {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);

    // 21. IFEO (Image File Execution Options)
    let ifeo_sub = r"Software\Microsoft\Windows NT\CurrentVersion\Image File Execution Options";
    if let Ok(ifeo_key) = hklm.open_subkey_with_flags(ifeo_sub, KEY_READ | KEY_WOW64_64KEY) {
        for sub_name in ifeo_key.enum_keys().flatten() {
            if let Ok(sub_key) =
                ifeo_key.open_subkey_with_flags(&sub_name, KEY_READ | KEY_WOW64_64KEY)
            {
                if let Ok(raw_dbg) = sub_key.get_raw_value("Debugger") {
                    let dbg = decode_reg_string(&raw_dbg);
                    if !dbg.trim().is_empty() {
                        let id = make_autorun_id(&format!("ifeo_{}", sub_name));
                        let name = format!("{} Debugger", sub_name);
                        let source_path = format!("HKLM:\\{}\\{}", ifeo_sub, sub_name);
                        pending.push(PendingAutorunItem {
                            id: id.clone(),
                            location: "IFEO".to_string(),
                            name: name.clone(),
                            image_path: dbg.clone(),
                            sig_target: Some(dbg.clone()),
                            fixed_sig: None,
                            enabled: true,
                            meta: Some(AutorunEntryMeta {
                                id,
                                location: "IFEO".to_string(),
                                name,
                                image_path: dbg.clone(),
                                source_path,
                                source_name: "Debugger".to_string(),
                                startup_approved_path: None,
                                raw_value: dbg,
                            }),
                        });
                    }
                }
            }
        }
    }

    // 22-23. AppInit_DLLs
    for (subpath, ps_path, loc) in [
        (
            r"Software\Microsoft\Windows NT\CurrentVersion\Windows",
            r"HKLM:\Software\Microsoft\Windows NT\CurrentVersion\Windows",
            "AppInit_DLLs",
        ),
        (
            r"Software\WOW6432Node\Microsoft\Windows NT\CurrentVersion\Windows",
            r"HKLM:\Software\WOW6432Node\Microsoft\Windows NT\CurrentVersion\Windows",
            "AppInit_DLLs (WOW6432Node)",
        ),
    ] {
        if let Ok(key) = hklm.open_subkey_with_flags(subpath, KEY_READ | KEY_WOW64_64KEY) {
            if let Ok(raw_dlls) = key.get_raw_value("AppInit_DLLs") {
                let dlls = decode_reg_string(&raw_dlls);
                if !dlls.trim().is_empty() {
                    let id = make_autorun_id(&format!("appinit_{}", loc));
                    pending.push(PendingAutorunItem {
                        id: id.clone(),
                        location: loc.to_string(),
                        name: "AppInit DLLs".to_string(),
                        image_path: dlls.clone(),
                        sig_target: Some(dlls.clone()),
                        fixed_sig: None,
                        enabled: true,
                        meta: Some(AutorunEntryMeta {
                            id,
                            location: loc.to_string(),
                            name: "AppInit DLLs".to_string(),
                            image_path: dlls.clone(),
                            source_path: ps_path.to_string(),
                            source_name: "AppInit_DLLs".to_string(),
                            startup_approved_path: None,
                            raw_value: dlls,
                        }),
                    });
                }
            }
        }
    }

    // 24. Explorer ShellExecuteHooks
    let seh_sub = r"Software\Microsoft\Windows\CurrentVersion\Explorer\ShellExecuteHooks";
    let seh_ps = r"HKLM:\Software\Microsoft\Windows\CurrentVersion\Explorer\ShellExecuteHooks";
    if let Ok(key) = hklm.open_subkey_with_flags(seh_sub, KEY_READ | KEY_WOW64_64KEY) {
        for (name, val) in key.enum_values().flatten() {
            if name.is_empty() {
                continue;
            }
            let val_str = decode_reg_string(&val);
            let id = make_autorun_id(&format!("seh_{}", name));
            pending.push(PendingAutorunItem {
                id: id.clone(),
                location: "Explorer ShellExecuteHooks".to_string(),
                name: name.clone(),
                image_path: val_str.clone(),
                sig_target: None,
                fixed_sig: Some(("Unknown", "Unknown")),
                enabled: true,
                meta: Some(AutorunEntryMeta {
                    id,
                    location: "Explorer ShellExecuteHooks".to_string(),
                    name: name.clone(),
                    image_path: val_str.clone(),
                    source_path: seh_ps.to_string(),
                    source_name: name,
                    startup_approved_path: None,
                    raw_value: val_str,
                }),
            });
        }
    }

    // 25. Session Manager BootExecute
    let sm_sub = r"SYSTEM\CurrentControlSet\Control\Session Manager";
    let sm_ps = r"HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager";
    if let Ok(key) = hklm.open_subkey_with_flags(sm_sub, KEY_READ | KEY_WOW64_64KEY) {
        if let Ok(raw_be) = key.get_raw_value("BootExecute") {
            let be_str = decode_reg_string(&raw_be);
            if !be_str.trim().is_empty() {
                pending.push(PendingAutorunItem {
                    id: "boot_execute".to_string(),
                    location: "Session Manager BootExecute".to_string(),
                    name: "BootExecute".to_string(),
                    image_path: be_str.clone(),
                    sig_target: None,
                    fixed_sig: Some(("Valid", "Microsoft Corporation")),
                    enabled: true,
                    meta: Some(AutorunEntryMeta {
                        id: "boot_execute".to_string(),
                        location: "Session Manager BootExecute".to_string(),
                        name: "BootExecute".to_string(),
                        image_path: be_str.clone(),
                        source_path: sm_ps.to_string(),
                        source_name: "BootExecute".to_string(),
                        startup_approved_path: None,
                        raw_value: be_str,
                    }),
                });
            }
        }
    }

    // 26. Active Setup
    let as_sub = r"Software\Microsoft\Active Setup\Installed Components";
    if let Ok(as_key) = hklm.open_subkey_with_flags(as_sub, KEY_READ | KEY_WOW64_64KEY) {
        for sub_name in as_key.enum_keys().flatten() {
            if let Ok(sub_key) =
                as_key.open_subkey_with_flags(&sub_name, KEY_READ | KEY_WOW64_64KEY)
            {
                if let Ok(raw_stub) = sub_key.get_raw_value("StubPath") {
                    let stub = decode_reg_string(&raw_stub);
                    if !stub.trim().is_empty() {
                        let display_name = sub_key
                            .get_raw_value("")
                            .ok()
                            .map(|v| decode_reg_string(&v))
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| sub_name.clone());
                        let id = make_autorun_id(&format!("activesetup_{}", sub_name));
                        let source_path = format!("HKLM:\\{}\\{}", as_sub, sub_name);
                        pending.push(PendingAutorunItem {
                            id: id.clone(),
                            location: "Active Setup".to_string(),
                            name: display_name.clone(),
                            image_path: stub.clone(),
                            sig_target: Some(stub.clone()),
                            fixed_sig: None,
                            enabled: true,
                            meta: Some(AutorunEntryMeta {
                                id,
                                location: "Active Setup".to_string(),
                                name: display_name,
                                image_path: stub.clone(),
                                source_path,
                                source_name: "StubPath".to_string(),
                                startup_approved_path: None,
                                raw_value: stub,
                            }),
                        });
                    }
                }
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn scan_windows_autorun_entries() -> Result<Vec<AutorunEntry>, String> {
    let mut pending: Vec<PendingAutorunItem> = Vec::with_capacity(128);

    collect_registry_run_entries(&mut pending);
    collect_winlogon_entries(&mut pending);
    collect_scheduled_task_entries(&mut pending);
    collect_autostart_service_entries(&mut pending);
    collect_startup_folder_entries(&mut pending);
    collect_wmi_event_consumers(&mut pending);
    collect_advanced_registry_entries(&mut pending);

    // Deduplicate target executable paths and verify Authenticode in parallel via rayon
    let unique_targets: Vec<String> = pending
        .iter()
        .filter_map(|item| item.sig_target.as_ref())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect::<HashSet<String>>()
        .into_iter()
        .collect();

    let sig_map: HashMap<String, AuthVerifyResult> = unique_targets
        .par_iter()
        .map(|target| (target.clone(), verify_authenticode_cached(target)))
        .collect();

    if let Ok(mut cache) = meta_cache().lock() {
        cache.clear();
        for item in &pending {
            if let Some(meta) = &item.meta {
                cache.insert(item.id.clone(), meta.clone());
            }
        }
    }

    let mut processed: Vec<AutorunEntry> = pending
        .into_iter()
        .map(|item| {
            let (signature_status, publisher) = if let Some((fixed_status, fixed_pub)) = item.fixed_sig
            {
                (fixed_status.to_string(), fixed_pub.to_string())
            } else if let Some(target) = item.sig_target.as_ref().map(|s| s.trim()).filter(|s| !s.is_empty()) {
                if let Some(res) = sig_map.get(target) {
                    (res.status.clone(), res.publisher.clone())
                } else {
                    ("Unknown".to_string(), "Unknown".to_string())
                }
            } else {
                ("Unknown".to_string(), "Unknown".to_string())
            };

            let risk_score = calculate_risk_score(
                &item.location,
                &item.image_path,
                &signature_status,
                &publisher,
            );
            AutorunEntry {
                id: item.id,
                location: item.location,
                name: item.name,
                image_path: item.image_path,
                publisher,
                signature_status,
                enabled: item.enabled,
                risk_score,
            }
        })
        .collect();

    processed.sort_by_key(|b| std::cmp::Reverse(b.risk_score));
    Ok(processed)
}

/// Sanitizes an entry ID allowing only alphanumeric, underscore, and hyphen characters.
pub fn sanitize_entry_id(id: &str) -> String {
    let clean: String = id
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    let trimmed = clean.trim_matches('_');
    if trimmed.is_empty() {
        "invalid_id".to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(target_os = "windows")]
fn run_ps_script_checked(script: &str) -> Result<String, String> {
    let mut cmd = Command::new("powershell");
    cmd.creation_flags(0x08000000);
    cmd.arg("-NoProfile")
        .arg("-NonInteractive")
        .arg("-Command")
        .arg(script);

    let output = cmd.output().map_err(|e| format!("PowerShell execution error: {}", e))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(if stderr.is_empty() {
            format!("PowerShell exited with status {:?}", output.status.code())
        } else {
            stderr
        })
    }
}

/// Toggles autorun entry state (enable / disable) via real StartupApproved, ScheduledTask, Service, or Registry backup.
pub fn toggle_autorun_entry(entry_id: String, enable: bool) -> Result<bool, String> {
    if entry_id.trim().is_empty() {
        return Err("Entry ID cannot be empty".to_string());
    }

    let sanitized_id = sanitize_entry_id(&entry_id);
    if sanitized_id == "invalid_id" {
        return Err("Entry ID contains invalid characters".to_string());
    }

    let meta = {
        let guard = meta_cache()
            .lock()
            .map_err(|e| format!("Autorun cache lock error: {}", e))?;
        guard
            .get(&entry_id)
            .or_else(|| guard.get(&sanitized_id))
            .cloned()
            .ok_or_else(|| {
                format!(
                    "Autorun entry '{}' not found in scan cache; rescan autoruns first",
                    sanitized_id
                )
            })?
    };

    #[cfg(target_os = "windows")]
    {
        if let Some(approved_path) = &meta.startup_approved_path {
            let (hive, subpath) = parse_reg_hive_subpath(approved_path)
                .ok_or_else(|| format!("Unsupported StartupApproved path: {}", approved_path))?;
            let (key, _) = RegKey::predef(hive)
                .create_subkey_with_flags(
                    subpath,
                    KEY_SET_VALUE | KEY_CREATE_SUB_KEY | KEY_WOW64_64KEY,
                )
                .map_err(|e| format!("Failed to open StartupApproved key '{}': {}", approved_path, e))?;
            let state_byte = if enable { 2u8 } else { 3u8 };
            let reg_val = RegValue {
                vtype: REG_BINARY,
                bytes: vec![state_byte, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            };
            key.set_raw_value(&meta.source_name, &reg_val)
                .map_err(|e| format!("Failed to update StartupApproved '{}': {}", meta.source_name, e))?;
            return Ok(enable);
        } else if meta.location == "ScheduledTasks" {
            let _com = ComGuard::new()?;
            let service: ITaskService = unsafe {
                CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| format!("CoCreateInstance(TaskScheduler) failed: {:?}", e))?
            };
            let empty = VARIANT::default();
            unsafe {
                service
                    .Connect(&empty, &empty, &empty, &empty)
                    .map_err(|e| format!("ITaskService::Connect failed: {:?}", e))?;
            }
            let folder_str = if meta.source_path == "\\" || meta.source_path.is_empty() {
                "\\"
            } else {
                meta.source_path.trim_end_matches('\\')
            };
            let folder = unsafe {
                service
                    .GetFolder(&BSTR::from(folder_str))
                    .map_err(|e| format!("GetFolder('{}') failed: {:?}", folder_str, e))?
            };
            let task = unsafe {
                folder
                    .GetTask(&BSTR::from(&meta.source_name))
                    .map_err(|e| format!("GetTask('{}') failed: {:?}", meta.source_name, e))?
            };
            unsafe {
                task.SetEnabled(VARIANT_BOOL::from(enable))
                    .map_err(|e| format!("SetEnabled({}) failed: {:?}", enable, e))?;
            }
            return Ok(enable);
        } else if meta.location == "Services" {
            let start_type = if enable { 2u32 } else { 4u32 }; // SERVICE_AUTO_START : SERVICE_DISABLED
            crate::winapi::services::configure_service(&meta.source_name, start_type)?;
            return Ok(enable);
        } else if meta.location.contains("Run")
            || meta.location == "Explorer ShellExecuteHooks"
            || meta.location == "Active Setup"
        {
            let (hive, subpath) = parse_reg_hive_subpath(&meta.source_path)
                .ok_or_else(|| format!("Unsupported registry path: {}", meta.source_path))?;
            let root = RegKey::predef(hive);
            let disabled_subpath = format!(r"Software\WiScripts\DisabledAutoruns\{}", meta.id);
            if enable {
                let disabled_key = root
                    .open_subkey_with_flags(&disabled_subpath, KEY_READ | KEY_WOW64_64KEY)
                    .map_err(|_| format!("No disabled backup found for entry '{}'", meta.source_name))?;
                let orig_val = disabled_key
                    .get_raw_value("OriginalValue")
                    .map_err(|e| format!("Failed to read disabled backup '{}': {}", meta.source_name, e))?;
                let (target_key, _) = root
                    .create_subkey_with_flags(
                        subpath,
                        KEY_SET_VALUE | KEY_CREATE_SUB_KEY | KEY_WOW64_64KEY,
                    )
                    .map_err(|e| format!("Failed to open target key '{}': {}", meta.source_path, e))?;
                target_key
                    .set_raw_value(&meta.source_name, &orig_val)
                    .map_err(|e| format!("Failed to restore autorun value '{}': {}", meta.source_name, e))?;
                let _ = root.delete_subkey_all(&disabled_subpath);
            } else {
                let target_key = root
                    .open_subkey_with_flags(
                        subpath,
                        KEY_READ | KEY_SET_VALUE | KEY_WOW64_64KEY,
                    )
                    .map_err(|e| format!("Failed to open target key '{}': {}", meta.source_path, e))?;
                let orig_val = target_key
                    .get_raw_value(&meta.source_name)
                    .map_err(|e| format!("Failed to read autorun value '{}': {}", meta.source_name, e))?;
                let (disabled_key, _) = root
                    .create_subkey_with_flags(
                        &disabled_subpath,
                        KEY_SET_VALUE | KEY_CREATE_SUB_KEY | KEY_WOW64_64KEY,
                    )
                    .map_err(|e| format!("Failed to create disabled backup key: {}", e))?;
                disabled_key
                    .set_raw_value("OriginalValue", &orig_val)
                    .map_err(|e| format!("Failed to save disabled backup: {}", e))?;
                target_key
                    .delete_value(&meta.source_name)
                    .map_err(|e| format!("Failed to remove active autorun value '{}': {}", meta.source_name, e))?;
            }
            return Ok(enable);
        } else {
            return Err(format!(
                "Toggling '{}' entries is not supported; use quarantine for removal",
                meta.location
            ));
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = meta;
        Err("Autorun toggling is only supported on Windows".to_string())
    }
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let data = fs::read(path).map_err(|e| format!("Failed to read '{}': {}", path.display(), e))?;
    let mut hasher = Sha256::new();
    hasher.update(&data);
    Ok(format!("{:x}", hasher.finalize()))
}

fn move_file_to_quarantine(src: &Path, dst: &Path) -> Result<(), String> {
    if fs::rename(src, dst).is_ok() {
        return Ok(());
    }
    fs::copy(src, dst).map_err(|e| format!("Failed to copy binary to quarantine: {}", e))?;
    fs::remove_file(src).map_err(|e| {
        let _ = fs::remove_file(dst);
        format!("Failed to remove original binary after quarantine copy: {}", e)
    })?;
    Ok(())
}

/// Quarantines an autorun entry by backing up its metadata/registry key, disabling/removing the persistence
/// trigger, and isolating the target binary (unless it is a protected Windows OS binary).
pub fn quarantine_autorun_entry(entry_id: String) -> Result<QuarantineResult, String> {
    if entry_id.contains("..") || entry_id.contains('/') || entry_id.contains('\\') {
        return Err("Entry ID contains path traversal sequence".to_string());
    }

    let clean_id = sanitize_entry_id(&entry_id);
    if clean_id.is_empty() || clean_id == "invalid_id" {
        return Err("Entry ID cannot be empty for quarantine operation".to_string());
    }

    let meta = {
        let guard = meta_cache()
            .lock()
            .map_err(|e| format!("Autorun cache lock error: {}", e))?;
        guard
            .get(&entry_id)
            .or_else(|| guard.get(&clean_id))
            .cloned()
            .ok_or_else(|| {
                format!(
                    "Autorun entry '{}' not found in scan cache; rescan autoruns first",
                    clean_id
                )
            })?
    };

    let appdata = dirs::data_dir()
        .ok_or_else(|| "Unable to resolve AppData directory for quarantine".to_string())?;
    let quarantine_dir = appdata.join("WiScripts").join("Quarantine");
    let registry_backup_dir = quarantine_dir.join("registry_backups");
    let file_quarantine_dir = quarantine_dir.join("files");

    fs::create_dir_all(&registry_backup_dir)
        .map_err(|e| format!("Failed to create quarantine backup dir: {}", e))?;
    fs::create_dir_all(&file_quarantine_dir)
        .map_err(|e| format!("Failed to create quarantine files dir: {}", e))?;

    let backup_key_file = registry_backup_dir.join(format!("{}.json", clean_id));
    if !backup_key_file.starts_with(&registry_backup_dir) {
        return Err("Quarantine backup path resolves outside designated directory".to_string());
    }

    let mut quarantined_binary_path = String::new();
    let mut binary_sha256: Option<String> = None;
    let mut binary_action = "none";

    if let Some(exe_str) = extract_executable_path(&meta.image_path) {
        let exe_path = PathBuf::from(&exe_str);
        if exe_path.exists() && exe_path.is_file() {
            if is_protected_system_binary(&exe_path) {
                binary_action = "skipped_protected_os_binary";
            } else {
                let file_name = exe_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("payload.bin");
                let safe_file_name = sanitize_entry_id(file_name);
                let isolated_file =
                    file_quarantine_dir.join(format!("{}_{}.quarantine", clean_id, safe_file_name));
                if !isolated_file.starts_with(&file_quarantine_dir) {
                    return Err("Quarantine file path resolves outside designated directory".to_string());
                }
                binary_sha256 = Some(sha256_file(&exe_path)?);
                move_file_to_quarantine(&exe_path, &isolated_file)?;
                quarantined_binary_path = isolated_file.to_string_lossy().to_string();
                binary_action = "moved_to_quarantine";
            }
        }
    }

    let backup_payload = serde_json::json!({
        "entryId": clean_id,
        "timestamp": chrono_timestamp(),
        "location": meta.location,
        "name": meta.name,
        "sourcePath": meta.source_path,
        "sourceName": meta.source_name,
        "imagePath": meta.image_path,
        "rawValue": meta.raw_value,
        "binaryAction": binary_action,
        "binarySha256": binary_sha256,
        "quarantinedBinaryPath": quarantined_binary_path,
        "status": "Quarantined"
    });
    let backup_content = serde_json::to_string_pretty(&backup_payload)
        .map_err(|e| format!("Failed to serialize quarantine backup: {}", e))?;

    fs::write(&backup_key_file, backup_content)
        .map_err(|e| format!("Failed to write quarantine backup: {}", e))?;

    #[cfg(target_os = "windows")]
    {
        let removal_res: Result<(), String> = match meta.location.as_str() {
            "ScheduledTasks" => (|| {
                let _com = ComGuard::new()?;
                let service: ITaskService = unsafe {
                    CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)
                        .map_err(|e| format!("CoCreateInstance(TaskScheduler) failed: {:?}", e))?
                };
                let empty = VARIANT::default();
                unsafe {
                    service
                        .Connect(&empty, &empty, &empty, &empty)
                        .map_err(|e| format!("ITaskService::Connect failed: {:?}", e))?;
                }
                let folder_str = if meta.source_path == "\\" || meta.source_path.is_empty() {
                    "\\"
                } else {
                    meta.source_path.trim_end_matches('\\')
                };
                let folder = unsafe {
                    service
                        .GetFolder(&BSTR::from(folder_str))
                        .map_err(|e| format!("GetFolder('{}') failed: {:?}", folder_str, e))?
                };
                unsafe {
                    folder
                        .DeleteTask(&BSTR::from(&meta.source_name), 0)
                        .map_err(|e| format!("DeleteTask('{}') failed: {:?}", meta.source_name, e))?;
                }
                Ok(())
            })(),
            "Services" => {
                let _ = crate::winapi::services::stop_service(&meta.source_name);
                crate::winapi::services::configure_service(&meta.source_name, 4) // SERVICE_DISABLED
            }
            "User Startup Folder" | "Common Startup Folder" => {
                let p = Path::new(&meta.source_path);
                if p.exists() {
                    fs::remove_file(p)
                        .map_err(|e| format!("Failed to remove startup file '{}': {}", meta.source_path, e))
                } else {
                    Ok(())
                }
            }
            "WMI" => {
                let source_name = escape_ps_single_quoted(&meta.source_name)?;
                let removal_script = format!(
                    "$ErrorActionPreference = 'Stop'; Get-CimInstance -Namespace root\\subscription -ClassName __EventConsumer | Where-Object {{ $_.Name -eq '{source_name}' }} | Remove-CimInstance"
                );
                run_ps_script_checked(&removal_script).map(|_| ())
            }
            "Session Manager BootExecute" => {
                return Err("Refusing to remove critical Session Manager BootExecute key".to_string());
            }
            _ => (|| {
                let (hive, subpath) = parse_reg_hive_subpath(&meta.source_path)
                    .ok_or_else(|| format!("Unsupported registry path '{}'", meta.source_path))?;
                let key = RegKey::predef(hive)
                    .open_subkey_with_flags(subpath, KEY_SET_VALUE | KEY_WOW64_64KEY)
                    .map_err(|e| format!("Failed to open registry key '{}': {}", meta.source_path, e))?;
                key.delete_value(&meta.source_name)
                    .map_err(|e| format!("Failed to remove registry value '{}': {}", meta.source_name, e))
            })(),
        };

        if let Err(e) = removal_res {
            return Ok(QuarantineResult {
                entry_id: clean_id,
                quarantined_path: quarantined_binary_path,
                backup_registry_key: backup_key_file.to_string_lossy().to_string(),
                success: false,
                error: Some(format!("Backup created, but failed to remove persistence entry: {}", e)),
            });
        }
    }

    Ok(QuarantineResult {
        entry_id: clean_id,
        quarantined_path: quarantined_binary_path,
        backup_registry_key: backup_key_file.to_string_lossy().to_string(),
        success: true,
        error: None,
    })
}

fn chrono_timestamp() -> String {
    let now = std::time::SystemTime::now();
    let datetime: std::time::Duration = now.duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    format!("{}", datetime.as_secs())
}

/// Test-only dataset covering autostart locations and signature statuses.
#[cfg(test)]
pub fn get_mock_autorun_entries() -> Vec<AutorunEntry> {
    vec![
        AutorunEntry {
            id: "reg_hkcu_run_discord".to_string(),
            location: "HKCU Run".to_string(),
            name: "Discord".to_string(),
            image_path: r"C:\Users\User\AppData\Local\Discord\Update.exe --processStart Discord.exe".to_string(),
            publisher: "Discord Inc.".to_string(),
            signature_status: "Valid".to_string(),
            enabled: true,
            risk_score: calculate_risk_score(
                "HKCU Run",
                r"C:\Users\User\AppData\Local\Discord\Update.exe",
                "Valid",
                "Discord Inc.",
            ),
        },
        AutorunEntry {
            id: "reg_hkcu_run_crypto_miner".to_string(),
            location: "HKCU Run".to_string(),
            name: "XMRigMiner".to_string(),
            image_path: r"C:\Users\Public\AppData\Local\Temp\xmrig.exe --o pool.supportxmr.com:3333".to_string(),
            publisher: "Unsigned".to_string(),
            signature_status: "Unsigned".to_string(),
            enabled: true,
            risk_score: calculate_risk_score(
                "HKCU Run",
                r"C:\Users\Public\AppData\Local\Temp\xmrig.exe",
                "Unsigned",
                "Unsigned",
            ),
        },
        AutorunEntry {
            id: "task_telemetry_updater".to_string(),
            location: "ScheduledTasks".to_string(),
            name: "NVTelemetryContainer".to_string(),
            image_path: r"C:\Program Files\NVIDIA Corporation\NvContainer\nvcontainer.exe".to_string(),
            publisher: "NVIDIA Corporation".to_string(),
            signature_status: "Valid".to_string(),
            enabled: true,
            risk_score: calculate_risk_score(
                "ScheduledTasks",
                r"C:\Program Files\NVIDIA Corporation\NvContainer\nvcontainer.exe",
                "Valid",
                "NVIDIA Corporation",
            ),
        },
        AutorunEntry {
            id: "service_sys_driver".to_string(),
            location: "Services".to_string(),
            name: "WiScriptsDriverService".to_string(),
            image_path: r"C:\Windows\System32\drivers\wiscripts.sys".to_string(),
            publisher: "WiScripts Team".to_string(),
            signature_status: "Valid".to_string(),
            enabled: true,
            risk_score: calculate_risk_score(
                "Services",
                r"C:\Windows\System32\drivers\wiscripts.sys",
                "Valid",
                "WiScripts Team",
            ),
        },
        AutorunEntry {
            id: "wmi_consumer_backdoor".to_string(),
            location: "WMI".to_string(),
            name: "WmiPersistConsumer".to_string(),
            image_path: r"powershell.exe -NoP -NonI -W Hidden -Enc aWYoKDE9PTEp...".to_string(),
            publisher: "Unsigned".to_string(),
            signature_status: "Unsigned".to_string(),
            enabled: true,
            risk_score: calculate_risk_score(
                "WMI",
                r"powershell.exe -NoP -NonI -W Hidden -Enc aWYoKDE9PTEp...",
                "Unsigned",
                "Unsigned",
            ),
        },
        AutorunEntry {
            id: "ifeo_debugger_cmd".to_string(),
            location: "IFEO".to_string(),
            name: "sethc.exe Debugger".to_string(),
            image_path: r"C:\Windows\System32\cmd.exe".to_string(),
            publisher: "Microsoft Corporation".to_string(),
            signature_status: "Valid".to_string(),
            enabled: true,
            risk_score: calculate_risk_score(
                "IFEO",
                r"C:\Windows\System32\cmd.exe",
                "Unsigned",
                "Microsoft Corporation",
            ),
        },
        AutorunEntry {
            id: "winlogon_userinit_extra".to_string(),
            location: "Winlogon Userinit".to_string(),
            name: "Winlogon Userinit Extra".to_string(),
            image_path: r"C:\Windows\Temp\userinit_hook.exe".to_string(),
            publisher: "Malicious Corp".to_string(),
            signature_status: "InvalidCertificate".to_string(),
            enabled: true,
            risk_score: calculate_risk_score(
                "Winlogon Userinit",
                r"C:\Windows\Temp\userinit_hook.exe",
                "InvalidCertificate",
                "Malicious Corp",
            ),
        },
        AutorunEntry {
            id: "folder_user_startup".to_string(),
            location: "User Startup Folder".to_string(),
            name: "Steam".to_string(),
            image_path: r"C:\Program Files (x86)\Steam\steam.exe -silent".to_string(),
            publisher: "Valve Corporation".to_string(),
            signature_status: "Valid".to_string(),
            enabled: true,
            risk_score: calculate_risk_score(
                "User Startup Folder",
                r"C:\Program Files (x86)\Steam\steam.exe",
                "Valid",
                "Valve Corporation",
            ),
        },
        AutorunEntry {
            id: "appinit_dll_loader".to_string(),
            location: "AppInit_DLLs".to_string(),
            name: "AppInit Hook DLL".to_string(),
            image_path: r"C:\Users\User\AppData\Local\Temp\hook64.dll".to_string(),
            publisher: "Unsigned".to_string(),
            signature_status: "Unsigned".to_string(),
            enabled: true,
            risk_score: calculate_risk_score(
                "AppInit_DLLs",
                r"C:\Users\User\AppData\Local\Temp\hook64.dll",
                "Unsigned",
                "Unsigned",
            ),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_risk_score_calculation_signed_valid() {
        let score = calculate_risk_score(
            "HKLM Run",
            r"C:\Program Files\Microsoft OneDrive\OneDrive.exe",
            "Valid",
            "Microsoft Corporation",
        );
        assert_eq!(score, 0, "Valid signed Microsoft binary should have 0 risk score");
    }

    #[test]
    fn test_risk_score_calculation_unsigned_temp() {
        let score = calculate_risk_score(
            "HKCU Run",
            r"C:\Users\Public\AppData\Local\Temp\payload.exe",
            "Unsigned",
            "Unsigned",
        );
        assert!(score >= 90, "Unsigned binary in Temp should have high risk score >= 90, got {}", score);
    }

    #[test]
    fn test_risk_score_calculation_wmi_and_encoded() {
        let score = calculate_risk_score(
            "WMI",
            r"powershell.exe -EncodedCommand aWYoKDE9PTEp...",
            "Unsigned",
            "Unsigned",
        );
        assert_eq!(score, 100, "WMI persistence with encoded command should cap at 100 risk score");
    }

    #[test]
    fn test_risk_score_calculation_ifeo_debugger() {
        let score = calculate_risk_score(
            "IFEO",
            r"cmd.exe",
            "Unsigned",
            "Unknown Vendor",
        );
        assert!(score >= 70, "IFEO debugger entry should have high risk score, got {}", score);
    }

    #[test]
    fn test_scan_autorun_entries_no_mock_fallback() {
        let entries = scan_autorun_entries().expect("Scanning autorun entries should succeed");
        assert!(
            !entries.iter().any(|e| e.name == "XMRigMiner" && e.image_path.contains("pool.supportxmr.com")),
            "Production scanner must never return mock XMRigMiner fallback data"
        );
    }

    #[test]
    fn test_verify_file_authenticode_handles_empty() {
        let res = verify_file_authenticode("".to_string()).unwrap();
        assert_eq!(res, "Unknown");
    }

    #[test]
    fn test_toggle_autorun_entry_unknown_id_returns_error() {
        let res = toggle_autorun_entry("nonexistent_autorun_entry_xyz".to_string(), false);
        assert!(res.is_err());
    }

    #[test]
    fn test_toggle_autorun_entry_empty_id() {
        let res = toggle_autorun_entry("".to_string(), true);
        assert!(res.is_err());
    }

    #[test]
    fn test_quarantine_autorun_entry_unknown_id_returns_error() {
        let res = quarantine_autorun_entry("nonexistent_autorun_entry_xyz".to_string());
        assert!(res.is_err());
    }

    #[test]
    fn test_quarantine_helpers_and_system_binary_guard() {
        assert!(is_protected_system_binary(Path::new(r"C:\Windows\System32\cmd.exe")));
        assert!(is_protected_system_binary(Path::new(r"C:\Windows\explorer.exe")));
        assert!(!is_protected_system_binary(Path::new(r"C:\Users\Public\Temp\miner.exe")));

        assert_eq!(
            extract_executable_path(r#""C:\Program Files\App\app.exe" --silent"#).as_deref(),
            Some(r"C:\Program Files\App\app.exe")
        );

        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("payload.exe");
        let dst = dir.path().join("payload.quarantine");
        fs::write(&src, b"dummy binary").unwrap();
        let hash = sha256_file(&src).unwrap();
        assert_eq!(hash.len(), 64);
        move_file_to_quarantine(&src, &dst).unwrap();
        assert!(!src.exists());
        assert!(dst.exists());
    }

    #[test]
    fn test_quarantine_autorun_entry_empty_id() {
        let res = quarantine_autorun_entry("   ".to_string());
        assert!(res.is_err());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn test_native_authenticode_cache_and_unsigned_file() {
        let dir = tempfile::tempdir().unwrap();
        let spaced_dir = dir.path().join("My Test App");
        fs::create_dir_all(&spaced_dir).unwrap();
        let fake_exe = spaced_dir.join("non_pe_test.exe");
        fs::write(&fake_exe, b"MZ_FAKE_NON_PE").unwrap();
        let path_str = fake_exe.to_string_lossy().to_string();

        let status = verify_file_authenticode(path_str.clone()).unwrap();
        assert_eq!(status, "Unknown");

        // Quoted command with spaces + arguments must resolve to the same file
        let quoted_cmd_with_args = format!("\"{}\" --background --silent", path_str);
        let resolved = resolve_existing_file_for_sig(&quoted_cmd_with_args)
            .expect("Quoted command with spaces and args must resolve");
        assert_eq!(resolved.0, fake_exe);

        let cached_res = verify_authenticode_cached(&quoted_cmd_with_args);
        assert_eq!(cached_res.status, "Unknown");

        // %SystemRoot% quoted command with args must resolve to notepad.exe
        let sysroot_cmd = r#""%SystemRoot%\System32\notepad.exe" /A"#;
        let resolved_sys = resolve_existing_file_for_sig(sysroot_cmd)
            .expect("%SystemRoot% quoted path with args must resolve");
        assert!(resolved_sys.0.exists());

        // Real Windows executable should verify without error and populate cache
        let explorer_res = verify_authenticode_cached(r"C:\Windows\explorer.exe");
        assert!(
            explorer_res.status == "Valid" || explorer_res.status == "Unsigned",
            "Unexpected explorer status: {:?}",
            explorer_res
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn test_scan_autorun_entries_native_populates_entries_and_cache() {
        let entries = scan_autorun_entries().expect("Native autorun scan should succeed");
        assert!(!entries.is_empty(), "Expected at least one autorun entry on Windows");
        for e in &entries {
            assert!(!e.id.is_empty(), "Entry id must not be empty");
            assert!(!e.location.is_empty(), "Entry location must not be empty");
        }
        let cache_len = meta_cache().lock().unwrap().len();
        assert!(cache_len > 0, "Expected meta_cache to be populated after scan");
    }
}
