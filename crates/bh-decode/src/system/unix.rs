#![allow(unsafe_code)]

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::ptr::NonNull;

/// Every function the library needs is looked up at once, so a missing one shows here.
const RTLD_NOW: c_int = 2;

// Before glibc 2.34 these are in a library of their own; later ones keep an empty one.
#[link(name = "dl")]
unsafe extern "C" {
    fn dlopen(path: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> c_int;
    fn dlerror() -> *mut c_char;
}

/// A loaded library. What was found in it must not be used after it is dropped.
pub(crate) struct Module(NonNull<c_void>);

// SAFETY: the handle only names the library; the system allows its functions on every thread.
unsafe impl Send for Module {}
// SAFETY: as above.
unsafe impl Sync for Module {}

impl Module {
    /// A bare name is looked for where the system keeps its libraries, a path only there.
    pub(crate) fn open(path: &Path) -> Result<Self, String> {
        let path = CString::new(path.as_os_str().as_bytes())
            .map_err(|_| "the path contains a zero character".to_owned())?;
        // SAFETY: the path ends with a zero and lives through the call.
        let handle = unsafe { dlopen(path.as_ptr(), RTLD_NOW) };
        NonNull::new(handle).map(Self).ok_or_else(last_error)
    }

    pub(crate) fn symbol(&self, name: &str) -> Option<NonNull<c_void>> {
        let name = CString::new(name).ok()?;
        // SAFETY: the library is loaded as long as `self` lives, and the name ends with a zero.
        NonNull::new(unsafe { dlsym(self.0.as_ptr(), name.as_ptr()) })
    }
}

impl Drop for Module {
    fn drop(&mut self) {
        // SAFETY: the handle came from dlopen and is given back once.
        unsafe { dlclose(self.0.as_ptr()) };
    }
}

fn last_error() -> String {
    // SAFETY: the answer is null or a text that stays until this thread calls the loader again.
    let text = unsafe {
        let text = dlerror();
        (!text.is_null()).then(|| CStr::from_ptr(text).to_string_lossy().into_owned())
    };
    text.unwrap_or_else(|| "the system gave no reason".to_owned())
}
