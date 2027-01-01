//! The reader of the runtime is a library out of the program's folder or Windows's, and runs in here: only Microsoft's
//! is taken.

use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use windows_sys::Win32::Security::Cryptography::{CERT_NAME_ATTR_TYPE, CertGetNameStringW, szOID_ORGANIZATION_NAME};
use windows_sys::Win32::Security::WinTrust::*;
use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows_sys::core::GUID;

pub type Create = unsafe extern "system" fn(*const GUID, *const std::ffi::c_void, *mut *mut std::ffi::c_void) -> i32;

pub fn load(path: &Path) -> Result<Create, String> {
    let shown = path.display();
    // Nothing can change the file between the check and the loading while it is held like this.
    let held = std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(path);
    let _held = held.map_err(|e| format!("{shown}, which reads this runtime, cannot be opened: {e}"))?;
    let windows = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    // Those of Windows are signed by a list beside them, and only an administrator can put one there.
    let of_windows = format!(r"{windows}\microsoft.net\").to_lowercase();
    let full = path.to_string_lossy().to_lowercase();
    let is_of_windows = full.starts_with(&of_windows) && !full.contains("..");
    let wide: Vec<u16> = path.to_string_lossy().encode_utf16().chain([0]).collect();
    if !is_of_windows && !is_microsofts(&wide) {
        return Err(format!("{shown} is not run: it has no valid signature of Microsoft"));
    }
    // SAFETY: The path ends with a zero, and the function has the documented type.
    unsafe {
        // What it needs comes from Windows only: nothing beside it in the program's folder is trusted.
        let library = LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        let found = (!library.is_null()).then(|| GetProcAddress(library, c"CLRDataCreateInstance".as_ptr().cast()));
        let found = found.flatten().ok_or_else(|| format!("{shown} cannot be loaded"))?;
        Ok(std::mem::transmute::<unsafe extern "system" fn() -> isize, Create>(found))
    }
}

/// Whether the file is unchanged since Microsoft signed it.
fn is_microsofts(path: &[u16]) -> bool {
    // SAFETY: The structs are as the functions want them, and the state is closed after what is taken from it.
    unsafe {
        let mut file: WINTRUST_FILE_INFO = std::mem::zeroed();
        file.cbStruct = size_of::<WINTRUST_FILE_INFO>() as u32;
        file.pcwszFilePath = path.as_ptr();
        let mut data: WINTRUST_DATA = std::mem::zeroed();
        data.cbStruct = size_of::<WINTRUST_DATA>() as u32;
        data.dwUIChoice = WTD_UI_NONE;
        data.fdwRevocationChecks = WTD_REVOKE_NONE;
        data.dwUnionChoice = WTD_CHOICE_FILE;
        data.Anonymous.pFile = &mut file;
        data.dwStateAction = WTD_STATEACTION_VERIFY;
        // Without asking the internet.
        data.dwProvFlags = WTD_CACHE_ONLY_URL_RETRIEVAL;
        let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
        let none = std::ptr::null_mut();
        let trusted = WinVerifyTrust(none, &mut action, (&raw mut data).cast()) == 0;
        let signer = || {
            let provider = WTHelperProvDataFromStateData(data.hWVTStateData);
            let signer = (!provider.is_null()).then(|| WTHelperGetProvSignerFromChain(provider, 0, 0, 0))?;
            if signer.is_null() || (*signer).csCertChain == 0 || (*signer).pasCertChain.is_null() {
                return None;
            }
            let mut name = [0u16; 128];
            let cert = (*(*signer).pasCertChain).pCert;
            // The organization, which the authority behind the certificate has checked. Its own name differs.
            let organization = szOID_ORGANIZATION_NAME.cast();
            let len = CertGetNameStringW(cert, CERT_NAME_ATTR_TYPE, 0, organization, name.as_mut_ptr(), 128);
            Some(String::from_utf16_lossy(&name[..(len as usize).saturating_sub(1)]))
        };
        let is_theirs = trusted && signer().is_some_and(|name| name == "Microsoft Corporation");
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(none, &mut action, (&raw mut data).cast());
        is_theirs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_library_that_microsoft_did_not_sign_is_not_loaded() {
        let path = std::env::temp_dir().join(format!("scry-unsigned-{}.dll", std::process::id()));
        std::fs::write(&path, b"MZ, and then nothing that anyone signed").unwrap();
        let refused = load(&path).err();
        _ = std::fs::remove_file(&path);
        assert!(refused.is_some_and(|why| why.contains("no valid signature of Microsoft")));
    }
}
