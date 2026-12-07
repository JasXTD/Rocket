//! Windows owns MSIX servicing. Never try to swap an installed package in place.
use crate::{Error, Result};

pub fn identity() -> std::result::Result<bool, u32> {
    #[cfg(windows)]
    {
        static IDENTITY: std::sync::OnceLock<std::result::Result<bool, u32>> =
            std::sync::OnceLock::new();
        *IDENTITY.get_or_init(|| {
            #[link(name = "kernel32")]
            unsafe extern "system" {
                fn GetCurrentPackageFullName(length: *mut u32, name: *mut u16) -> i32;
            }
            let mut length = 0;
            // No buffer is supplied: Windows only reports whether an identity exists.
            classify(unsafe { GetCurrentPackageFullName(&mut length, std::ptr::null_mut()) } as u32)
        })
    }
    #[cfg(not(windows))]
    {
        Ok(false)
    }
}

#[cfg(any(windows, test))]
fn classify(code: u32) -> std::result::Result<bool, u32> {
    match code {
        122 => Ok(true),     // ERROR_INSUFFICIENT_BUFFER: identity buffer needed
        15700 => Ok(false),  // APPMODEL_ERROR_NO_PACKAGE
        other => Err(other), // Unknown identity must not enable self-replacement.
    }
}

pub fn require_unmanaged() -> Result<()> {
    match identity() {
        Ok(false) => Ok(()),
        Ok(true) => Err(Error::InvalidInput("Windows manages this MSIX installation. Update it through Microsoft Store or install a newer signed MSIX package.".into())),
        Err(code) => Err(Error::InvalidInput(format!("Could not determine Windows package identity (error {code}); self-update is disabled."))),
    }
}

/// The physical, Windows-owned profile for an MSIX process. Portable callers use
/// their existing profile. Resolve the redirection before passing paths to tools
/// outside the package, and refuse an identity/query failure instead of opening
/// the portable user's settings.
pub fn data_directory() -> std::io::Result<Option<std::path::PathBuf>> {
    #[cfg(windows)]
    {
        use std::io;
        match identity().map_err(|code| io::Error::from_raw_os_error(code as i32))? {
            false => Ok(None),
            true => {
                let redirected = storage::local_app_data(0x0004_0000)?;
                let ordinary = storage::local_app_data(0x0001_0000)?;
                if !redirected.is_absolute() || redirected == ordinary {
                    return Err(io::Error::other(
                        "Windows did not provide a separate Store profile. Reinstall the complete MSIX package.",
                    ));
                }
                Ok(Some(redirected.join("Rocket")))
            }
        }
    }
    #[cfg(not(windows))]
    Ok(None)
}

#[cfg(windows)]
mod storage {
    use std::{
        ffi::{OsString, c_void},
        io,
        os::windows::ffi::OsStringExt,
        path::PathBuf,
    };

    #[repr(C)]
    struct Guid {
        first: u32,
        second: u16,
        third: u16,
        last: [u8; 8],
    }
    // FOLDERID_LocalAppData, as declared by the Windows SDK's KnownFolders.h.
    const LOCAL_APP_DATA: Guid = Guid {
        first: 0xf1b32785,
        second: 0x6fba,
        third: 0x4fcf,
        last: [0x9d, 0x55, 0x7b, 0x8e, 0x7f, 0x15, 0x70, 0x91],
    };
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHGetKnownFolderPath(
            id: *const Guid,
            flags: u32,
            token: *mut c_void,
            path: *mut *mut u16,
        ) -> i32;
    }
    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoTaskMemFree(memory: *mut c_void);
    }

    pub(super) fn local_app_data(flags: u32) -> io::Result<PathBuf> {
        let mut path = std::ptr::null_mut();
        // RETURN_FILTER_REDIRECTION_TARGET resolves the package's physical
        // LocalCache path. NO_PACKAGE_REDIRECTION supplies the comparison only.
        // SAFETY: fixed SDK GUID, current-user token and writable output pointer.
        let result = unsafe {
            SHGetKnownFolderPath(&LOCAL_APP_DATA, flags, std::ptr::null_mut(), &mut path)
        };
        if result < 0 || path.is_null() {
            // The API requires freeing any allocated result even after failure.
            unsafe { CoTaskMemFree(path.cast()) };
            return Err(io::Error::other(format!(
                "Windows application storage is unavailable (HRESULT {result:#x})."
            )));
        }
        // SAFETY: successful SHGetKnownFolderPath returns a NUL-terminated UTF-16
        // allocation. Copy it before releasing it with the matching allocator.
        let value = unsafe {
            let mut length = 0;
            while *path.add(length) != 0 {
                length += 1;
            }
            let value = OsString::from_wide(std::slice::from_raw_parts(path, length));
            CoTaskMemFree(path.cast());
            value
        };
        Ok(PathBuf::from(value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_package_identity_fails_closed() {
        assert_eq!(classify(122), Ok(true));
        assert_eq!(classify(15700), Ok(false));
        for code in [0, 5, 87, 123, u32::MAX] {
            assert_eq!(classify(code), Err(code));
        }
    }

    #[test]
    fn unpackaged_process_keeps_existing_profile_selection() {
        assert_eq!(identity(), Ok(false));
        assert_eq!(data_directory().unwrap(), None);
    }
}
