//! `config.txt` next to `win_snap.exe`:
//!
//! ```text
//! folder=C:\Users\me\Pictures\Screenshots
//! hotkey=Ctrl+Shift+S
//! ```
//!
//! Missing or invalid values fall back to `./screenshots` next to the exe and
//! `Ctrl+Shift+S`.

use std::fs;
use std::path::{Path, PathBuf};

use global_hotkey::hotkey::{Code, HotKey, Modifiers};

/// Keys offered by the "Set Hotkey..." dialog.
pub const KEY_OPTIONS: &[(&str, Code)] = &[
    ("PrintScreen", Code::PrintScreen),
    ("F1", Code::F1),
    ("F2", Code::F2),
    ("F3", Code::F3),
    ("F4", Code::F4),
    ("F5", Code::F5),
    ("F6", Code::F6),
    ("F7", Code::F7),
    ("F8", Code::F8),
    ("F9", Code::F9),
    ("F10", Code::F10),
    ("F11", Code::F11),
    ("F12", Code::F12),
    ("A", Code::KeyA),
    ("B", Code::KeyB),
    ("C", Code::KeyC),
    ("D", Code::KeyD),
    ("E", Code::KeyE),
    ("F", Code::KeyF),
    ("G", Code::KeyG),
    ("H", Code::KeyH),
    ("I", Code::KeyI),
    ("J", Code::KeyJ),
    ("K", Code::KeyK),
    ("L", Code::KeyL),
    ("M", Code::KeyM),
    ("N", Code::KeyN),
    ("O", Code::KeyO),
    ("P", Code::KeyP),
    ("Q", Code::KeyQ),
    ("R", Code::KeyR),
    ("S", Code::KeyS),
    ("T", Code::KeyT),
    ("U", Code::KeyU),
    ("V", Code::KeyV),
    ("W", Code::KeyW),
    ("X", Code::KeyX),
    ("Y", Code::KeyY),
    ("Z", Code::KeyZ),
    ("0", Code::Digit0),
    ("1", Code::Digit1),
    ("2", Code::Digit2),
    ("3", Code::Digit3),
    ("4", Code::Digit4),
    ("5", Code::Digit5),
    ("6", Code::Digit6),
    ("7", Code::Digit7),
    ("8", Code::Digit8),
    ("9", Code::Digit9),
];

pub struct Config {
    pub folder: PathBuf,
    pub hotkey: HotKey,
}

pub fn default_hotkey() -> HotKey {
    HotKey::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyS)
}

pub fn load(base_dir: &Path) -> Config {
    let mut folder = None;
    let mut hotkey = None;

    if let Ok(bytes) = fs::read(base_dir.join("config.txt")) {
        let text = decode(&bytes);
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                // Backwards compatibility with the original config.txt
                // format, where the first line was just the folder path.
                if folder.is_none() && hotkey.is_none() {
                    folder = parse_folder(base_dir, line);
                }
                continue;
            };
            match key.trim().to_ascii_lowercase().as_str() {
                "folder" => folder = parse_folder(base_dir, value),
                "hotkey" => hotkey = parse_hotkey(value),
                _ => {}
            }
        }
    }

    Config {
        folder: folder.unwrap_or_else(|| base_dir.join("screenshots")),
        hotkey: hotkey.unwrap_or_else(default_hotkey),
    }
}

pub fn save(base_dir: &Path, folder: &Path, hotkey: &HotKey) -> std::io::Result<()> {
    let body = format!(
        "folder={}\r\nhotkey={}\r\n",
        folder.to_string_lossy(),
        format_hotkey(hotkey)
    );
    fs::write(base_dir.join("config.txt"), body)
}

/// Human-readable, reloadable form such as `Ctrl+Shift+S`.
pub fn format_hotkey(hotkey: &HotKey) -> String {
    let mut out = String::new();
    if hotkey.mods.contains(Modifiers::CONTROL) {
        out.push_str("Ctrl+");
    }
    if hotkey.mods.contains(Modifiers::SHIFT) {
        out.push_str("Shift+");
    }
    if hotkey.mods.contains(Modifiers::ALT) {
        out.push_str("Alt+");
    }
    if hotkey.mods.contains(Modifiers::META) {
        out.push_str("Super+");
    }
    out.push_str(&key_label(hotkey.key));
    out
}

/// Display/config name for a key (falls back to global-hotkey's own name).
pub fn key_label(code: Code) -> String {
    KEY_OPTIONS
        .iter()
        .find(|(_, candidate)| *candidate == code)
        .map(|(label, _)| (*label).to_owned())
        .unwrap_or_else(|| code.to_string())
}

fn parse_hotkey(value: &str) -> Option<HotKey> {
    let value = unquote(value);
    if value.is_empty() {
        return None;
    }
    let hotkey: HotKey = value.parse().ok()?;
    // A modifier-less letter/number would hijack normal typing; only a bare
    // PrintScreen is accepted without Ctrl/Shift/Alt.
    if hotkey.mods.is_empty() && hotkey.key != Code::PrintScreen {
        return None;
    }
    Some(hotkey)
}

fn parse_folder(base_dir: &Path, value: &str) -> Option<PathBuf> {
    let value = unquote(value);
    if value.is_empty() {
        return None;
    }
    // Reject characters Windows never allows in a path. Colons are left alone
    // so drive letters such as `C:\...` work.
    if value
        .chars()
        .any(|c| c.is_control() || matches!(c, '<' | '>' | '"' | '|' | '?' | '*'))
    {
        return None;
    }
    let path = PathBuf::from(value);
    Some(if path.is_absolute() {
        path
    } else {
        base_dir.join(path)
    })
}

fn unquote(value: &str) -> &str {
    let value = value.trim();
    match value.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
        Some(inner) => inner.trim(),
        None => value,
    }
}

#[allow(clippy::chunks_exact_to_as_chunks)]
fn decode(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        // UTF-16 LE with BOM (old Notepad "Unicode").
        let units: Vec<u16> = rest
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        // UTF-16 BE with BOM.
        let units: Vec<u16> = rest
            .chunks_exact(2)
            .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    String::from_utf8_lossy(bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "win_snap_config_test_{}_{}",
            std::process::id(),
            name
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn defaults_when_missing() {
        let base = temp_dir("missing");
        let cfg = load(&base);
        assert_eq!(cfg.folder, base.join("screenshots"));
        assert_eq!(cfg.hotkey.id(), default_hotkey().id());
        assert_eq!(format_hotkey(&cfg.hotkey), "Ctrl+Shift+S");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn loads_and_saves_round_trip() {
        let base = temp_dir("roundtrip");
        let folder = base.join("My Shots");
        let hotkey: HotKey = "Ctrl+Alt+F5".parse().unwrap();
        save(&base, &folder, &hotkey).unwrap();
        let text = fs::read_to_string(base.join("config.txt")).unwrap();
        assert!(text.contains("folder="));
        assert!(text.contains("hotkey=Ctrl+Alt+F5"));
        let cfg = load(&base);
        assert_eq!(cfg.folder, folder);
        assert_eq!(cfg.hotkey.id(), hotkey.id());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn parses_relative_folder_and_ignores_noise() {
        let base = temp_dir("relative");
        fs::write(
            base.join("config.txt"),
            "\u{feff}# comment\r\n\r\nfolder=./screenshots\r\nhotkey = Ctrl+Shift+P\r\n",
        )
        .unwrap();
        let cfg = load(&base);
        assert_eq!(cfg.folder, base.join("./screenshots"));
        assert_eq!(format_hotkey(&cfg.hotkey), "Ctrl+Shift+P");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn invalid_values_fall_back() {
        let base = temp_dir("invalid");
        fs::write(
            base.join("config.txt"),
            "folder=C:\\bad<name>?\nhotkey=NotAKey\n",
        )
        .unwrap();
        let cfg = load(&base);
        assert_eq!(cfg.folder, base.join("screenshots"));
        assert_eq!(format_hotkey(&cfg.hotkey), "Ctrl+Shift+S");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn bare_letter_hotkey_is_invalid_but_printscreen_is_allowed() {
        let base = temp_dir("bare");
        fs::write(base.join("config.txt"), "hotkey=S\n").unwrap();
        assert_eq!(format_hotkey(&load(&base).hotkey), "Ctrl+Shift+S");
        fs::write(base.join("config.txt"), "hotkey=PrintScreen\n").unwrap();
        assert_eq!(format_hotkey(&load(&base).hotkey), "PrintScreen");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn utf16_config_is_decoded() {
        let base = temp_dir("utf16");
        let text = "folder=Shots\r\nhotkey=Shift+P\r\n";
        let mut bytes = vec![0xFF, 0xFE];
        bytes.extend(text.encode_utf16().flat_map(|u| u.to_le_bytes()));
        fs::write(base.join("config.txt"), bytes).unwrap();
        let cfg = load(&base);
        assert_eq!(cfg.folder, base.join("Shots"));
        assert_eq!(format_hotkey(&cfg.hotkey), "Shift+P");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn legacy_bare_folder_line_is_loaded() {
        let base = temp_dir("legacy");
        fs::write(base.join("config.txt"), "LegacyShots\r\n").unwrap();
        let cfg = load(&base);
        assert_eq!(cfg.folder, base.join("LegacyShots"));
        assert_eq!(cfg.hotkey.id(), default_hotkey().id());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn format_hotkey_round_trips() {
        for label in [
            "Ctrl+Shift+S",
            "Ctrl+Shift+P",
            "Ctrl+Alt+F12",
            "Alt+PrintScreen",
            "Shift+9",
            "Ctrl+Shift+A",
            "Ctrl+Q",
        ] {
            let hotkey: HotKey = label.parse().unwrap();
            let formatted = format_hotkey(&hotkey);
            let reparsed: HotKey = formatted.parse().unwrap();
            assert_eq!(hotkey.id(), reparsed.id(), "{label} -> {formatted}");
        }
    }
}
