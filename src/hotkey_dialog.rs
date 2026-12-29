//! Tiny native Win32 modal popup for choosing a hotkey.
//!
//! Built from plain child controls (three modifier checkboxes, a key combo box,
//! OK and Cancel) inside a popup window with its own message loop.

use std::ffi::c_void;
use std::mem::zeroed;
use std::ptr::{null, null_mut};

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    GetStockObject, GetSysColorBrush, COLOR_BTNFACE, DEFAULT_GUI_FONT, HBRUSH, HGDIOBJ,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{
    CheckDlgButton, IsDlgButtonChecked, BST_CHECKED, BST_UNCHECKED,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetMessageW, GetSystemMetrics, GetWindowLongPtrW, IsDialogMessageW, IsWindow, LoadCursorW,
    MessageBoxW, PostQuitMessage, RegisterClassW, SendMessageW, SetForegroundWindow,
    SetWindowLongPtrW, ShowWindow, TranslateMessage, BS_AUTOCHECKBOX, BS_DEFPUSHBUTTON,
    BS_PUSHBUTTON, CBS_DROPDOWNLIST, CB_ADDSTRING, CB_GETCURSEL, CB_SETCURSEL, CREATESTRUCTW,
    GWLP_USERDATA, HMENU, IDCANCEL, IDC_ARROW, IDOK, MB_ICONINFORMATION, MB_OK, MSG, SM_CXSCREEN,
    SM_CYSCREEN, SW_SHOW, WM_CLOSE, WM_COMMAND, WM_CREATE, WM_CTLCOLORSTATIC, WM_DESTROY,
    WM_NCCREATE, WM_NCDESTROY, WM_SETFONT, WNDCLASSW, WS_CAPTION, WS_CHILD, WS_EX_CONTROLPARENT,
    WS_EX_DLGMODALFRAME, WS_POPUP, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};

use crate::config::{key_label, KEY_OPTIONS};
use crate::win::wide;

const CLASS: &str = "WinSnapHotkeyDialog";
const DLG_WIDTH: i32 = 300;
const DLG_HEIGHT: i32 = 132;

const IDC_CTRL: i32 = 101;
const IDC_SHIFT: i32 = 102;
const IDC_ALT: i32 = 103;
const IDC_KEY: i32 = 104;

struct DialogState {
    combo: HWND,
    /// Keys in combo-box order (normally `KEY_OPTIONS`; a configured key not
    /// in that list is prepended so the popup always reflects the current key).
    keys: Vec<Code>,
    result: HotKey,
    accepted: bool,
}

pub fn register_class(hinstance: HINSTANCE) -> bool {
    let class = wide(CLASS);
    let wc = WNDCLASSW {
        style: 0,
        lpfnWndProc: Some(dialog_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinstance,
        hIcon: null_mut(),
        hCursor: unsafe { LoadCursorW(null_mut(), IDC_ARROW) },
        hbrBackground: ((COLOR_BTNFACE + 1) as usize) as HBRUSH,
        lpszMenuName: null(),
        lpszClassName: class.as_ptr(),
    };
    unsafe { RegisterClassW(&wc) != 0 }
}

/// Shows the hotkey popup. Returns the chosen hotkey, or `None` if cancelled.
pub fn pick_hotkey(owner: HWND, current: HotKey) -> Option<HotKey> {
    let state_ptr = Box::into_raw(Box::new(DialogState {
        combo: null_mut(),
        keys: Vec::new(),
        result: current,
        accepted: false,
    }));

    unsafe {
        let hinstance = GetModuleHandleW(null());
        let style = WS_POPUP | WS_CAPTION | WS_SYSMENU;
        let ex_style = WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT;

        let mut rect = RECT {
            left: 0,
            top: 0,
            right: DLG_WIDTH,
            bottom: DLG_HEIGHT,
        };
        AdjustWindowRectEx(&mut rect, style, 0, ex_style);
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        let x = (GetSystemMetrics(SM_CXSCREEN) - width) / 2;
        let y = (GetSystemMetrics(SM_CYSCREEN) - height) / 2;

        let class = wide(CLASS);
        let title = wide("Set Hotkey");
        let hwnd = CreateWindowExW(
            ex_style,
            class.as_ptr(),
            title.as_ptr(),
            style,
            x,
            y,
            width,
            height,
            owner,
            null_mut(),
            hinstance,
            state_ptr as *const c_void,
        );
        if hwnd.is_null() {
            drop(Box::from_raw(state_ptr));
            return None;
        }

        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        let combo = (*state_ptr).combo;
        if !combo.is_null() {
            SetFocus(combo);
        }

        // Modal loop until the popup is destroyed.
        let mut msg: MSG = zeroed();
        while IsWindow(hwnd) != 0 {
            let result = GetMessageW(&mut msg, null_mut(), 0, 0);
            if result == 0 {
                // Keep WM_QUIT for the outer loop.
                PostQuitMessage(msg.wParam as i32);
                break;
            }
            if result == -1 {
                break;
            }
            if IsDialogMessageW(hwnd, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if IsWindow(hwnd) != 0 {
            DestroyWindow(hwnd);
        }

        let state = Box::from_raw(state_ptr);
        if state.accepted {
            Some(state.result)
        } else {
            None
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn create_child(
    parent: HWND,
    class: &str,
    text: &str,
    style: u32,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    id: i32,
    font: HGDIOBJ,
    hinstance: HINSTANCE,
) -> HWND {
    let class = wide(class);
    let text = wide(text);
    unsafe {
        let control = CreateWindowExW(
            0,
            class.as_ptr(),
            text.as_ptr(),
            style,
            x,
            y,
            width,
            height,
            parent,
            (id as usize) as HMENU,
            hinstance,
            null(),
        );
        if !control.is_null() && !font.is_null() {
            SendMessageW(control, WM_SETFONT, font as usize, 1);
        }
        control
    }
}

fn state(hwnd: HWND) -> *mut DialogState {
    unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DialogState }
}

unsafe extern "system" fn dialog_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            let create = &*(lparam as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CREATE => {
            let state = &mut *state(hwnd);
            let hinstance = GetModuleHandleW(null());
            let font = GetStockObject(DEFAULT_GUI_FONT);
            let mods = state.result.mods;

            create_child(
                hwnd,
                "BUTTON",
                "Ctrl",
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_AUTOCHECKBOX as u32,
                16,
                14,
                78,
                24,
                IDC_CTRL,
                font,
                hinstance,
            );
            create_child(
                hwnd,
                "BUTTON",
                "Shift",
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_AUTOCHECKBOX as u32,
                100,
                14,
                78,
                24,
                IDC_SHIFT,
                font,
                hinstance,
            );
            create_child(
                hwnd,
                "BUTTON",
                "Alt",
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_AUTOCHECKBOX as u32,
                184,
                14,
                78,
                24,
                IDC_ALT,
                font,
                hinstance,
            );
            CheckDlgButton(
                hwnd,
                IDC_CTRL,
                if mods.contains(Modifiers::CONTROL) {
                    BST_CHECKED
                } else {
                    BST_UNCHECKED
                },
            );
            CheckDlgButton(
                hwnd,
                IDC_SHIFT,
                if mods.contains(Modifiers::SHIFT) {
                    BST_CHECKED
                } else {
                    BST_UNCHECKED
                },
            );
            CheckDlgButton(
                hwnd,
                IDC_ALT,
                if mods.contains(Modifiers::ALT) {
                    BST_CHECKED
                } else {
                    BST_UNCHECKED
                },
            );

            create_child(
                hwnd,
                "STATIC",
                "Key:",
                WS_CHILD | WS_VISIBLE,
                16,
                54,
                34,
                22,
                0,
                font,
                hinstance,
            );
            let combo = create_child(
                hwnd,
                "COMBOBOX",
                "",
                (CBS_DROPDOWNLIST as u32) | WS_CHILD | WS_VISIBLE | WS_VSCROLL | WS_TABSTOP,
                54,
                50,
                226,
                240,
                IDC_KEY,
                font,
                hinstance,
            );
            let mut keys: Vec<Code> = KEY_OPTIONS.iter().map(|(_, code)| *code).collect();
            if !keys.contains(&state.result.key) {
                keys.insert(0, state.result.key);
            }
            for code in &keys {
                let label = wide(&key_label(*code));
                SendMessageW(combo, CB_ADDSTRING, 0, label.as_ptr() as LPARAM);
            }
            let selected = keys
                .iter()
                .position(|code| *code == state.result.key)
                .unwrap_or(0);
            SendMessageW(combo, CB_SETCURSEL, selected, 0);
            state.keys = keys;
            state.combo = combo;

            create_child(
                hwnd,
                "BUTTON",
                "OK",
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
                132,
                92,
                75,
                26,
                IDOK,
                font,
                hinstance,
            );
            create_child(
                hwnd,
                "BUTTON",
                "Cancel",
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON as u32,
                212,
                92,
                72,
                26,
                IDCANCEL,
                font,
                hinstance,
            );
            0
        }
        WM_COMMAND => {
            let id = (wparam & 0xFFFF) as i32;
            let state = &mut *state(hwnd);
            match id {
                IDOK => {
                    let checked = |id| IsDlgButtonChecked(hwnd, id) == BST_CHECKED;
                    let mut mods = Modifiers::empty();
                    if checked(IDC_CTRL) {
                        mods |= Modifiers::CONTROL;
                    }
                    if checked(IDC_SHIFT) {
                        mods |= Modifiers::SHIFT;
                    }
                    if checked(IDC_ALT) {
                        mods |= Modifiers::ALT;
                    }
                    if mods.is_empty() {
                        let text = wide("Select at least one modifier (Ctrl, Shift or Alt).");
                        let caption = wide("Set Hotkey");
                        MessageBoxW(
                            hwnd,
                            text.as_ptr(),
                            caption.as_ptr(),
                            MB_OK | MB_ICONINFORMATION,
                        );
                        return 0;
                    }
                    let index = SendMessageW(state.combo, CB_GETCURSEL, 0, 0);
                    let Some(key) = usize::try_from(index)
                        .ok()
                        .and_then(|index| state.keys.get(index))
                        .copied()
                    else {
                        return 0;
                    };
                    state.result = HotKey::new(Some(mods), key);
                    state.accepted = true;
                    DestroyWindow(hwnd);
                }
                IDCANCEL => {
                    state.accepted = false;
                    DestroyWindow(hwnd);
                }
                _ => {}
            }
            0
        }
        WM_CLOSE => {
            (*state(hwnd)).accepted = false;
            DestroyWindow(hwnd);
            0
        }
        WM_CTLCOLORSTATIC => GetSysColorBrush(COLOR_BTNFACE) as LRESULT,
        WM_DESTROY => 0,
        WM_NCDESTROY => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
