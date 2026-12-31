pub mod registry;
pub mod services;

#[cfg(test)]
mod tests;

/// Encodes a Rust `&str` as a null-terminated UTF-16 vector for Win32 wide APIs.
#[cfg(windows)]
pub(crate) fn to_u16_vec(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Returns `true` when the current process token is elevated (Administrator).
pub fn check_is_elevated() -> bool {
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::Security::{
            GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
        };
        use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

        unsafe {
            let mut token = HANDLE::default();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_ok() {
                let mut elevation = TOKEN_ELEVATION::default();
                let mut size = std::mem::size_of::<TOKEN_ELEVATION>() as u32;
                let res = GetTokenInformation(
                    token,
                    TokenElevation,
                    Some((&mut elevation as *mut TOKEN_ELEVATION) as *mut _),
                    size,
                    &mut size,
                );
                let _ = windows::Win32::Foundation::CloseHandle(token);
                if res.is_ok() {
                    return elevation.TokenIsElevated != 0;
                }
            }
            false
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}
