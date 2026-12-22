//! What the tray app asks of Windows: message box, file dialog, administrator rights, the folders
//! of the user, the web view. The only unsafe code of this crate for Windows.
#![allow(unsafe_code)]

use std::ffi::{OsStr, OsString};
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::{null, null_mut};

use bh_model::error::ApiError;
use tao::platform::windows::WindowBuilderExtWindows;
use tao::window::{Icon, Window, WindowBuilder};
use windows_sys::Win32::Foundation::{ERROR_CANCELLED, HWND};
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows_sys::Win32::UI::Controls::Dialogs::{
    CommDlgExtendedError, GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_HIDEREADONLY,
    OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows_sys::Win32::UI::Shell::{IsUserAnAdmin, ShellExecuteW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetSystemMetrics, GetWindowThreadProcessId, MB_ICONERROR, MB_OK,
    MB_SETFOREGROUND, MessageBoxW, SM_CXSMICON, SW_SHOWNORMAL,
};
use wry::{WebView, WebViewBuilder, WebViewBuilderExtWindows};

use crate::protocol::Refusal;
use crate::texts::Language;

/// The files a certificate comes in. The patterns are their own names, in every language.
const CERTIFICATES: &str = "*.pfx;*.p12;*.pem;*.crt;*.cer";
/// The longest path Windows knows, in UTF-16 units.
const MAX_PATH_UNITS: u32 = 32_768;

/// Where the tray app keeps files of this user.
pub(crate) fn user_folder() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .filter(|value| !value.is_empty())
        .map(|base| PathBuf::from(base).join("Blickholm VMS").join("tray"))
}

/// Where the lock of the running instance lies.
pub(crate) fn runtime_folder() -> Option<PathBuf> {
    user_folder()
}

/// Whether this process has administrator rights now. A person who could get them has not.
pub(crate) fn is_administrator() -> bool {
    // SAFETY: takes nothing and only looks at the token of this process.
    unsafe { IsUserAnAdmin() != 0 }
}

/// The language Windows itself is shown in, when the tray app has it.
pub(crate) fn language() -> Option<Language> {
    // SAFETY: takes nothing and returns a number.
    let id = unsafe { GetUserDefaultUILanguage() };
    // The lower ten bits are the language, the others the country.
    match id & 0x3ff {
        0x07 => Some(Language::De),
        0x09 => Some(Language::En),
        _ => None,
    }
}

/// Whether the taskbar is light. A Windows without this setting has a dark one.
pub(crate) fn is_taskbar_light() -> bool {
    let folder = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let name = wide("SystemUsesLightTheme");
    let mut value = 0_u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: both names end with a zero and outlive the call. `value` has the `size` bytes that
    // are said, and the flag lets nothing but a number of that size through. The type is optional.
    let error = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            folder.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            std::ptr::from_mut(&mut value).cast(),
            &mut size,
        )
    };
    error == 0 && value != 0
}

/// How many pixels wide and high Windows shows an icon in the tray.
pub(crate) fn tray_icon_side() -> u32 {
    // SAFETY: takes a number and returns one.
    let side = unsafe { GetSystemMetrics(SM_CXSMICON) };
    u32::try_from(side).unwrap_or_default().clamp(16, 64)
}

/// The taskbar has an icon of its own beside that of the title bar.
pub(crate) fn with_taskbar_icon(builder: WindowBuilder, icon: Option<Icon>) -> WindowBuilder {
    builder.with_taskbar_icon(icon)
}

/// Puts the web view into the window.
pub(crate) fn build_view<'a>(
    builder: WebViewBuilder<'a>,
    window: &'a Window,
) -> wry::Result<WebView> {
    builder
        // The address `is_own_page` knows, and one that counts as secure.
        .with_https_scheme(true)
        // No reload, print or search as in a browser.
        .with_browser_accelerator_keys(cfg!(debug_assertions))
        .with_default_context_menus(cfg!(debug_assertions))
        .build(window)
}

/// Shows a message and waits until it is closed.
pub(crate) fn show_error(sentence: &str) {
    let text = wide(sentence);
    let title = wide("Blickholm VMS");
    // SAFETY: both texts end with a zero and outlive the call; no owner window is allowed.
    unsafe {
        MessageBoxW(
            null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
        );
    }
}

pub(crate) fn open_folder(folder: &Path) -> io::Result<()> {
    // By its whole path, so that no other program of this name is found first.
    let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    // Its exit code says nothing, and nothing is left behind when nobody waits for it.
    Command::new(PathBuf::from(windows).join("explorer.exe"))
        .arg(folder)
        .spawn()
        .map(|_| ())
}

/// Lets the person choose the file of a certificate; nothing when they cancel. It waits for them.
pub(crate) fn choose_certificate() -> Result<Option<PathBuf>, Refusal> {
    let _com = Com::begin();
    // Pairs of name and pattern, each with a zero at its end, and one more zero at the end of all.
    let filter = wide(&format!("{CERTIFICATES}\0{CERTIFICATES}\0*.*\0*.*\0"));
    let mut path: Vec<u16> = vec![0; MAX_PATH_UNITS as usize];
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: own_window(),
        lpstrFilter: filter.as_ptr(),
        lpstrFile: path.as_mut_ptr(),
        nMaxFile: MAX_PATH_UNITS,
        Flags: OFN_EXPLORER
            | OFN_FILEMUSTEXIST
            | OFN_PATHMUSTEXIST
            | OFN_HIDEREADONLY
            | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    // SAFETY: the structure is complete, with its true size. `filter` and `path` outlive the call,
    // `path` has the `nMaxFile` units that are said and begins with a zero, for no first choice.
    let chosen = unsafe { GetOpenFileNameW(&mut dialog) };
    if chosen != 0 {
        let units: Vec<u16> = path.into_iter().take_while(|unit| *unit != 0).collect();
        return Ok(Some(PathBuf::from(OsString::from_wide(&units))));
    }
    // SAFETY: takes nothing and reads the last error of the dialogs of this thread.
    let error = unsafe { CommDlgExtendedError() };
    if error == 0 {
        return Ok(None);
    }
    let sentence = format!(
        "Windows could not show the window to choose a file (dialog error {error:#06x}): type the \
         path instead."
    );
    let reason = format!("{error:#06x}");
    let error = ApiError::new("tray.dialog_failed", sentence).with("reason", reason);
    Err(Refusal::new(500, error))
}

/// Starts this program again with administrator rights. Windows asks the person first, and this
/// waits for the answer.
pub(crate) fn elevate(service: &str) -> Result<(), Refusal> {
    if is_administrator() {
        return Err(Refusal::new(
            409,
            ApiError::new(
                "tray.already_administrator",
                "The tray app already runs with administrator rights.",
            ),
        ));
    }
    let failed = |reason: String| {
        let sentence = format!("The tray app could not be started as administrator: {reason}.");
        let error = ApiError::new("tray.elevation_failed", sentence).with("reason", reason);
        Refusal::new(500, error)
    };
    let program = std::env::current_exe().map_err(|error| failed(error.to_string()))?;
    let arguments = format!("--service {service} --show");
    let Err(error) = shell_execute("runas", program.as_os_str(), &arguments) else {
        return Ok(());
    };
    if error.raw_os_error() == i32::try_from(ERROR_CANCELLED).ok() {
        return Err(Refusal::new(
            409,
            ApiError::new(
                "tray.elevation_declined",
                "The question of Windows was answered with no: the tray app goes on without \
                 administrator rights.",
            ),
        ));
    }
    Err(failed(error.to_string()))
}

/// Opens an address in the browser the person has chosen in Windows.
pub(crate) fn open_address(address: &str) -> io::Result<()> {
    shell_execute("open", OsStr::new(address), "")
}

/// Has the shell of Windows do something with a program or an address.
fn shell_execute(verb: &str, what: &OsStr, arguments: &str) -> io::Result<()> {
    let verb = wide(verb);
    let what: Vec<u16> = what.encode_wide().chain(Some(0)).collect();
    let arguments = wide(arguments);
    let _com = Com::begin();
    // SAFETY: the texts end with a zero and outlive the call; the folder is optional, and the owner
    // is null or a window of this process.
    let started = unsafe {
        ShellExecuteW(
            own_window(),
            verb.as_ptr(),
            what.as_ptr(),
            arguments.as_ptr(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    let error = io::Error::last_os_error();
    // The result is a number in the shape of a handle: above 32 it worked.
    if started.addr() > 32 {
        Ok(())
    } else {
        Err(error)
    }
}

/// The window in front, when it is ours: a dialog then opens above it. Otherwise null, which means
/// no owner.
fn own_window() -> HWND {
    let mut process = 0;
    // SAFETY: the first call takes nothing. The second one gets its answer, for which null and a
    // window that has gone are allowed, and a place for one number.
    let window = unsafe {
        let window = GetForegroundWindow();
        GetWindowThreadProcessId(window, &mut process);
        window
    };
    if process == std::process::id() {
        window
    } else {
        null_mut()
    }
}

/// While it lives, this thread may use the parts of the shell that are COM objects.
struct Com {
    is_begun: bool,
}

impl Com {
    fn begin() -> Self {
        // SAFETY: the first parameter must be null. The end is in `drop`, on the same thread,
        // because the value never leaves the function that made it.
        let result = unsafe { CoInitializeEx(null(), COINIT_APARTMENTTHREADED.cast_unsigned()) };
        Self {
            is_begun: result >= 0,
        }
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.is_begun {
            // SAFETY: ends the one successful beginning above.
            unsafe { CoUninitialize() }
        }
    }
}

/// UTF-16 with a zero at its end.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wide_text_ends_with_a_zero() {
        assert_eq!(wide("aé"), [0x61, 0xe9, 0]);
    }

    #[test]
    fn the_folder_belongs_to_the_product() {
        let folder = user_folder().unwrap();
        assert!(folder.ends_with(Path::new("Blickholm VMS").join("tray")));
    }
}
