#![allow(unsafe_code)]

use std::ffi::{CString, c_void};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::{NonNull, null_mut};

use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};

/// A loaded library. What was found in it must not be used after it is dropped.
pub(crate) struct Module(HMODULE);

// SAFETY: the handle only names the library; Windows allows its functions on every thread.
unsafe impl Send for Module {}
// SAFETY: as above.
unsafe impl Sync for Module {}

impl Module {
    /// `path` is absolute. What the library needs itself is looked for in its own folder and in
    /// that of Windows, nowhere else.
    pub(crate) fn open(path: &Path) -> Result<Self, String> {
        let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
        if wide.contains(&0) {
            return Err("the path contains a zero character".to_owned());
        }
        wide.push(0);
        let flags = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32;
        // SAFETY: the path ends with a zero and lives through the call; the reserved handle is
        // null, as it has to be.
        let handle = unsafe { LoadLibraryExW(wide.as_ptr(), null_mut(), flags) };
        if handle.is_null() {
            return Err(io::Error::last_os_error().to_string());
        }
        Ok(Self(handle))
    }

    pub(crate) fn symbol(&self, name: &str) -> Option<NonNull<c_void>> {
        let name = CString::new(name).ok()?;
        // SAFETY: the library is loaded as long as `self` lives, and the name ends with a zero.
        let found = unsafe { GetProcAddress(self.0, name.as_ptr().cast()) }?;
        NonNull::new(found as *mut c_void)
    }
}

impl Drop for Module {
    fn drop(&mut self) {
        // SAFETY: the handle came from LoadLibraryExW and is given back once.
        unsafe { FreeLibrary(self.0) };
    }
}
