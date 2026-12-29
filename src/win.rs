//! Tiny helpers for UTF-16 strings and message boxes.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, MB_ICONERROR, MB_ICONWARNING, MB_OK, MB_SETFOREGROUND,
};

/// NUL-terminated UTF-16 for a `&str`.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// NUL-terminated UTF-16 for a filesystem path (preserves non-Unicode names).
pub fn path_wide(path: &Path) -> Vec<u16> {
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

pub fn show_error(owner: HWND, text: &str) {
    show_message(owner, text, "win_snap - Error", MB_OK | MB_ICONERROR);
}

pub fn show_warning(owner: HWND, text: &str) {
    show_message(owner, text, "win_snap", MB_OK | MB_ICONWARNING);
}

fn show_message(owner: HWND, text: &str, caption: &str, flags: u32) {
    let text = wide(text);
    let caption = wide(caption);
    unsafe {
        MessageBoxW(
            owner,
            text.as_ptr(),
            caption.as_ptr(),
            flags | MB_SETFOREGROUND,
        );
    }
}
