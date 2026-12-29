//! win_snap - a minimal Windows 10 screenshot utility.
//!
//! A hidden Win32 window owns the system tray icon and its context menu, while
//! `global-hotkey`'s hidden window receives the global hotkey on the same
//! thread. One `GetMessageW` loop pumps both, so idle CPU is zero. Captures run
//! on a short-lived background thread and are saved as timestamped PNGs.

#![windows_subsystem = "windows"]

mod capture;
mod config;
mod folder_picker;
mod hotkey_dialog;
mod tray;
mod win;

use std::mem::zeroed;
use std::path::{Path, PathBuf};

use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, DispatchMessageW, GetMessageW, TranslateMessage, MSG, SW_SHOWNORMAL,
};

use crate::config::Config;
use crate::win::{path_wide, show_error, show_warning, wide};

struct App {
    base_dir: PathBuf,
    output_dir: PathBuf,
    hotkey_manager: GlobalHotKeyManager,
    hotkey: HotKey,
    hotkey_registered: bool,
    tray_hwnd: HWND,
}

fn main() {
    let base_dir = exe_dir();
    let Config {
        folder,
        hotkey: configured_hotkey,
    } = config::load(&base_dir);

    let hinstance = unsafe { GetModuleHandleW(std::ptr::null()) };
    if !tray::register_class(hinstance) || !hotkey_dialog::register_class(hinstance) {
        show_error(
            std::ptr::null_mut(),
            "win_snap could not register its window classes.",
        );
        return;
    }

    // Created on this thread: the Win32 message loop below pumps both
    // global-hotkey's hidden window and the tray window.
    let hotkey_manager = match GlobalHotKeyManager::new() {
        Ok(manager) => manager,
        Err(err) => {
            show_error(
                std::ptr::null_mut(),
                &format!("Could not initialize the global hotkey manager:\n\n{err}"),
            );
            return;
        }
    };

    let mut hotkey = configured_hotkey;
    let mut hotkey_registered = hotkey_manager.register(hotkey).is_ok();
    if !hotkey_registered {
        let failed = config::format_hotkey(&hotkey);
        let fallback = config::default_hotkey();
        if fallback.id() != hotkey.id() && hotkey_manager.register(fallback).is_ok() {
            hotkey = fallback;
            hotkey_registered = true;
            show_warning(
                std::ptr::null_mut(),
                &format!(
                    "The hotkey {failed} could not be registered (it may be in use by another program).\n\n\
                     win_snap is using {} instead. You can change it from the tray icon menu.",
                    config::format_hotkey(&hotkey)
                ),
            );
        } else {
            show_warning(
                std::ptr::null_mut(),
                &format!(
                    "The hotkey {failed} could not be registered (it may be in use by another program).\n\n\
                     Use the tray icon menu to choose a different hotkey."
                ),
            );
        }
    }

    let mut app = App {
        base_dir,
        output_dir: folder,
        hotkey_manager,
        hotkey,
        hotkey_registered,
        tray_hwnd: std::ptr::null_mut(),
    };

    tray::init(&app.tooltip());
    let tray_hwnd = tray::create_window(hinstance);
    if tray_hwnd.is_null() {
        show_error(
            std::ptr::null_mut(),
            "win_snap could not create its tray window.",
        );
        return;
    }
    app.tray_hwnd = tray_hwnd;

    run_message_loop(&mut app);

    if !app.tray_hwnd.is_null() {
        tray::delete_icon(app.tray_hwnd);
        unsafe {
            DestroyWindow(app.tray_hwnd);
        }
        app.tray_hwnd = std::ptr::null_mut();
    }
    // Dropping `app` drops the hotkey manager, which destroys its hidden
    // window and unregisters its hotkeys.
}

fn run_message_loop(app: &mut App) {
    let mut msg: MSG = unsafe { zeroed() };
    loop {
        // Tray commands are queued by the window procedure and handled here,
        // where the hotkey manager is available. (A command can also be queued
        // while one of the modal pickers below is running its own message loop.)
        let action = tray::take_pending_action();
        if action != tray::ACTION_NONE {
            if action == tray::ACTION_EXIT {
                app.exit();
                break;
            }
            app.handle_action(action);
            continue;
        }

        // DispatchMessageW delivered WM_HOTKEY to global-hotkey's window
        // procedure, which queued the event on its channel. Drain it here.
        let mut capture_now = false;
        while let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
            if event.state() == HotKeyState::Pressed
                && app.hotkey_registered
                && event.id() == app.hotkey.id()
            {
                capture_now = true;
            }
        }
        if capture_now {
            capture::spawn(app.output_dir.clone());
        }

        // GetMessageW blocks, so idle CPU usage is zero.
        let result = unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) };
        if result <= 0 {
            // 0 = WM_QUIT, -1 = error
            break;
        }
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

impl App {
    fn tooltip(&self) -> String {
        if self.hotkey_registered {
            format!("win_snap - {}", config::format_hotkey(&self.hotkey))
        } else {
            "win_snap - hotkey unavailable".to_owned()
        }
    }

    fn refresh_tooltip(&self) {
        tray::set_tip(self.tray_hwnd, &self.tooltip());
    }

    fn handle_action(&mut self, action: u32) {
        match action {
            tray::ACTION_SET_FOLDER => self.set_folder(),
            tray::ACTION_SET_HOTKEY => self.set_hotkey(),
            tray::ACTION_OPEN_FOLDER => self.open_folder(),
            _ => {}
        }
    }

    /// "Set Screenshot Folder...": pick a folder, apply it immediately and
    /// persist it to config.txt.
    fn set_folder(&mut self) {
        // Makes the initial selection work even before the first screenshot.
        let _ = std::fs::create_dir_all(&self.output_dir);
        let Some(folder) = folder_picker::pick_folder(self.tray_hwnd, &self.output_dir) else {
            return;
        };
        self.output_dir = folder;
        if let Err(err) = config::save(&self.base_dir, &self.output_dir, &self.hotkey) {
            show_warning(
                self.tray_hwnd,
                &format!(
                    "The screenshot folder was changed, but config.txt could not be saved:\n\n{err}"
                ),
            );
        }
    }

    /// "Set Hotkey...": pick a hotkey, swap the registration live and persist
    /// it to config.txt.
    fn set_hotkey(&mut self) {
        let Some(new_hotkey) = hotkey_dialog::pick_hotkey(self.tray_hwnd, self.hotkey) else {
            return;
        };

        let unchanged = new_hotkey.id() == self.hotkey.id();
        if !(unchanged && self.hotkey_registered) {
            if self.hotkey_registered {
                let _ = self.hotkey_manager.unregister(self.hotkey);
                self.hotkey_registered = false;
            }
            match self.hotkey_manager.register(new_hotkey) {
                Ok(()) => {
                    self.hotkey = new_hotkey;
                    self.hotkey_registered = true;
                }
                Err(err) => {
                    // Restore the previous hotkey so the app is never left
                    // without a shortcut when the old one still works.
                    self.hotkey_registered = self.hotkey_manager.register(self.hotkey).is_ok();
                    let new_label = config::format_hotkey(&new_hotkey);
                    let old_label = config::format_hotkey(&self.hotkey);
                    let recovery = if self.hotkey_registered {
                        format!("The previous hotkey ({old_label}) was restored.")
                    } else {
                        "The previous hotkey could not be restored either; choose another hotkey from the tray menu."
                            .to_owned()
                    };
                    self.refresh_tooltip();
                    show_error(
                        self.tray_hwnd,
                        &format!("Could not register {new_label}:\n\n{err}\n\n{recovery}"),
                    );
                    return;
                }
            }
        }

        self.refresh_tooltip();
        if let Err(err) = config::save(&self.base_dir, &self.output_dir, &self.hotkey) {
            show_warning(
                self.tray_hwnd,
                &format!("The hotkey was changed, but config.txt could not be saved:\n\n{err}"),
            );
        }
    }

    /// "Open Screenshots Folder": open the configured folder in File Explorer.
    fn open_folder(&self) {
        if let Err(err) = std::fs::create_dir_all(&self.output_dir) {
            show_error(
                self.tray_hwnd,
                &format!(
                    "Could not create the screenshots folder:\n{}\n\n{err}",
                    self.output_dir.display()
                ),
            );
            return;
        }
        let verb = wide("open");
        let path = path_wide(&self.output_dir);
        let result = unsafe {
            ShellExecuteW(
                self.tray_hwnd,
                verb.as_ptr(),
                path.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if (result as isize) <= 32 {
            show_error(
                self.tray_hwnd,
                &format!(
                    "Could not open the screenshots folder:\n{}",
                    self.output_dir.display()
                ),
            );
        }
    }

    /// "Exit": remove the tray icon and close the tray window, which posts
    /// WM_QUIT so the message loop ends cleanly.
    fn exit(&mut self) {
        if !self.tray_hwnd.is_null() {
            tray::delete_icon(self.tray_hwnd);
            unsafe {
                DestroyWindow(self.tray_hwnd);
            }
            self.tray_hwnd = std::ptr::null_mut();
        }
    }
}

/// Directory containing the running executable (falls back to the cwd).
fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}
