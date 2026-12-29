//! Native Win32 system tray icon, hidden message window and context menu.
//!
//! The tray window lives on the main thread next to the `global-hotkey`
//! message window. Menu picks are stashed in `PENDING_ACTION` and executed by
//! the main loop, so window procedures never hold borrows or run modal UI.

use std::cell::Cell;
use std::mem::{size_of, zeroed};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    GetCursorPos, KillTimer, LoadIconW, PostMessageW, PostQuitMessage, RegisterClassW,
    RegisterWindowMessageW, SetForegroundWindow, SetTimer, TrackPopupMenu, HICON, HMENU,
    IDI_APPLICATION, MENU_ITEM_FLAGS, MF_SEPARATOR, MF_STRING, TPM_NONOTIFY, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_CREATE, WM_DESTROY, WM_LBUTTONDBLCLK,
    WM_NULL, WM_RBUTTONUP, WM_TIMER, WNDCLASSW, WS_EX_TOOLWINDOW, WS_OVERLAPPED,
};

use crate::win::wide;

/// Menu command IDs (also the action codes queued for the main loop).
pub const ACTION_NONE: u32 = 0;
pub const ACTION_SET_FOLDER: u32 = 1001;
pub const ACTION_SET_HOTKEY: u32 = 1002;
pub const ACTION_OPEN_FOLDER: u32 = 1003;
pub const ACTION_EXIT: u32 = 1004;

const TRAY_CLASS: &str = "WinSnapTrayWindow";
const TRAY_UID: u32 = 1;
const WM_TRAYICON: u32 = WM_APP + 1;
const IDT_TRAY_RETRY: usize = 1;
const TRAY_RETRY_MS: u32 = 2000;

static PENDING_ACTION: AtomicU32 = AtomicU32::new(ACTION_NONE);

/// Returns the queued tray action, if any (and clears it).
pub fn take_pending_action() -> u32 {
    PENDING_ACTION.swap(ACTION_NONE, Ordering::AcqRel)
}

fn queue_action(action: u32) {
    PENDING_ACTION.store(action, Ordering::Release);
}

#[derive(Clone, Copy)]
struct TrayInfo {
    hicon: HICON,
    tip: [u16; 128],
    taskbar_created_msg: u32,
}

thread_local! {
    static TRAY: Cell<Option<TrayInfo>> = const { Cell::new(None) };
}

fn tray_info() -> Option<TrayInfo> {
    TRAY.with(Cell::get)
}

/// Loads the tray icon and stores the initial tooltip. Call before creating
/// the tray window.
pub fn init(tip_text: &str) {
    let mut tip = [0u16; 128];
    set_tip_buf(&mut tip, tip_text);
    let info = unsafe {
        TrayInfo {
            hicon: LoadIconW(std::ptr::null_mut(), IDI_APPLICATION),
            tip,
            taskbar_created_msg: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
        }
    };
    TRAY.with(|cell| cell.set(Some(info)));
}

pub fn register_class(hinstance: HINSTANCE) -> bool {
    static CLASS_NAME: OnceLock<Vec<u16>> = OnceLock::new();
    let class_name = CLASS_NAME.get_or_init(|| wide(TRAY_CLASS));
    let wc = WNDCLASSW {
        style: 0,
        lpfnWndProc: Some(tray_wnd_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinstance,
        hIcon: std::ptr::null_mut(),
        hCursor: std::ptr::null_mut(),
        hbrBackground: std::ptr::null_mut(),
        lpszMenuName: std::ptr::null(),
        lpszClassName: class_name.as_ptr(),
    };
    unsafe { RegisterClassW(&wc) != 0 }
}

/// Creates the hidden top-level window that receives tray and TaskbarCreated
/// messages.
pub fn create_window(hinstance: HINSTANCE) -> HWND {
    let class_name = wide(TRAY_CLASS);
    let title = wide("win_snap");
    unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinstance,
            std::ptr::null(),
        )
    }
}

/// Updates the tooltip in memory and on the existing tray icon.
pub fn set_tip(hwnd: HWND, text: &str) {
    let updated = TRAY.with(|cell| {
        let mut info = cell.get()?;
        set_tip_buf(&mut info.tip, text);
        cell.set(Some(info));
        Some(info.tip)
    });
    if let Some(tip) = updated {
        let nid = make_nid(hwnd, std::ptr::null_mut(), &tip, NIF_TIP);
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }
}

/// Removes the tray icon (`NIM_DELETE`).
pub fn delete_icon(hwnd: HWND) {
    if hwnd.is_null() {
        return;
    }
    let mut nid: NOTIFYICONDATAW = unsafe { zeroed() };
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_UID;
    unsafe {
        Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

fn set_tip_buf(dst: &mut [u16; 128], text: &str) {
    dst.fill(0);
    for (slot, unit) in dst.iter_mut().take(127).zip(text.encode_utf16()) {
        *slot = unit;
    }
}

fn make_nid(hwnd: HWND, hicon: HICON, tip: &[u16; 128], flags: u32) -> NOTIFYICONDATAW {
    let mut nid: NOTIFYICONDATAW = unsafe { zeroed() };
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_UID;
    nid.uFlags = flags;
    nid.uCallbackMessage = WM_TRAYICON;
    nid.hIcon = hicon;
    nid.szTip = *tip;
    nid
}

fn add_icon(hwnd: HWND, info: &TrayInfo) -> bool {
    let nid = make_nid(
        hwnd,
        info.hicon,
        &info.tip,
        NIF_MESSAGE | NIF_ICON | NIF_TIP,
    );
    unsafe { Shell_NotifyIconW(NIM_ADD, &nid) != 0 }
}

unsafe fn append_item(menu: HMENU, flags: MENU_ITEM_FLAGS, id: u32, label: &str) {
    if flags & MF_SEPARATOR != 0 {
        AppendMenuW(menu, flags, 0, std::ptr::null());
    } else {
        let label = wide(label);
        AppendMenuW(menu, flags, id as usize, label.as_ptr());
    }
}

/// Shows the right-click menu and queues the chosen action.
unsafe fn show_menu(hwnd: HWND) {
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return;
    }
    append_item(
        menu,
        MF_STRING,
        ACTION_SET_FOLDER,
        "Set Screenshot Folder...",
    );
    append_item(menu, MF_STRING, ACTION_SET_HOTKEY, "Set Hotkey...");
    append_item(
        menu,
        MF_STRING,
        ACTION_OPEN_FOLDER,
        "Open Screenshots Folder",
    );
    append_item(menu, MF_SEPARATOR, 0, "");
    append_item(menu, MF_STRING, ACTION_EXIT, "Exit");

    let mut pt = POINT { x: 0, y: 0 };
    GetCursorPos(&mut pt);
    // Required so the menu closes when the user clicks elsewhere.
    SetForegroundWindow(hwnd);

    let command = TrackPopupMenu(
        menu,
        TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
        pt.x,
        pt.y,
        0,
        hwnd,
        std::ptr::null(),
    ) as u32;

    PostMessageW(hwnd, WM_NULL, 0, 0);
    DestroyMenu(menu);

    match command {
        ACTION_SET_FOLDER | ACTION_SET_HOTKEY | ACTION_OPEN_FOLDER | ACTION_EXIT => {
            queue_action(command);
        }
        _ => {}
    }
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CREATE => {
            if let Some(info) = tray_info() {
                if !add_icon(hwnd, &info) {
                    // Explorer may not be ready yet; retry until it is.
                    SetTimer(hwnd, IDT_TRAY_RETRY, TRAY_RETRY_MS, None);
                }
            }
            0
        }
        WM_TRAYICON => {
            let mouse_message = (lparam as u32) & 0xFFFF;
            match mouse_message {
                WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(hwnd),
                WM_LBUTTONDBLCLK => queue_action(ACTION_OPEN_FOLDER),
                _ => {}
            }
            0
        }
        WM_TIMER if wparam == IDT_TRAY_RETRY => {
            if let Some(info) = tray_info() {
                if add_icon(hwnd, &info) {
                    KillTimer(hwnd, IDT_TRAY_RETRY);
                }
            }
            0
        }
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            KillTimer(hwnd, IDT_TRAY_RETRY);
            delete_icon(hwnd);
            PostQuitMessage(0);
            0
        }
        _ => {
            // Explorer restarted: put the icon back.
            if let Some(info) = tray_info() {
                if info.taskbar_created_msg != 0 && msg == info.taskbar_created_msg {
                    if add_icon(hwnd, &info) {
                        KillTimer(hwnd, IDT_TRAY_RETRY);
                    } else {
                        SetTimer(hwnd, IDT_TRAY_RETRY, TRAY_RETRY_MS, None);
                    }
                    return 0;
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }
}
