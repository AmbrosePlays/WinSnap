//! Native folder picker using `SHBrowseForFolderW`.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows_sys::Win32::UI::Shell::{
    SHBrowseForFolderW, SHGetPathFromIDListW, BFFM_INITIALIZED, BFFM_SETSELECTIONW, BIF_EDITBOX,
    BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS, BROWSEINFOW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;

use crate::win::{path_wide, wide};

/// Shows the folder picker starting at `initial`. Returns `None` if cancelled.
pub fn pick_folder(owner: HWND, initial: &Path) -> Option<PathBuf> {
    unsafe {
        // BIF_NEWDIALOGSTYLE requires COM to be initialized in an STA.
        let hr = CoInitializeEx(
            std::ptr::null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        );
        let com_initialized = hr >= 0;

        let initial_w = path_wide(initial);
        let title_w = wide("Choose a folder for screenshots");
        let mut display_name = [0u16; 260];

        let browse = BROWSEINFOW {
            hwndOwner: owner,
            pidlRoot: std::ptr::null_mut(),
            pszDisplayName: display_name.as_mut_ptr(),
            lpszTitle: title_w.as_ptr(),
            ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE | BIF_EDITBOX,
            lpfn: Some(browse_callback),
            lParam: initial_w.as_ptr() as LPARAM,
            iImage: 0,
        };

        let pidl = SHBrowseForFolderW(&browse);
        let picked = if pidl.is_null() {
            None
        } else {
            let mut buf = vec![0u16; 4096];
            let ok = SHGetPathFromIDListW(pidl, buf.as_mut_ptr());
            // SHBrowseForFolderW returns a PIDL allocated by the shell task
            // allocator; the caller owns it.
            CoTaskMemFree(pidl as *const std::ffi::c_void);
            if ok != 0 {
                let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                Some(PathBuf::from(OsString::from_wide(&buf[..end])))
            } else {
                None
            }
        };

        if com_initialized {
            CoUninitialize();
        }
        picked
    }
}

/// Selects the current screenshot folder when the dialog initializes.
unsafe extern "system" fn browse_callback(
    hwnd: HWND,
    umsg: u32,
    _lparam: LPARAM,
    data: LPARAM,
) -> i32 {
    if umsg == BFFM_INITIALIZED {
        // `data` is BROWSEINFOW::lParam, the path pointer. wParam TRUE tells
        // BFFM_SETSELECTIONW that lParam is a string (not a PIDL).
        SendMessageW(hwnd, BFFM_SETSELECTIONW, 1, data);
    }
    0
}
