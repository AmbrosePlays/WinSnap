//! Screenshot capture on a short-lived background thread.
//!
//! Nothing stays resident: a thread is spawned on hotkey press and exits as
//! soon as the PNG has been written.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use chrono::Local;

/// Prevents stacking captures when the hotkey is pressed repeatedly.
static CAPTURING: AtomicBool = AtomicBool::new(false);

struct CaptureGuard;

impl Drop for CaptureGuard {
    fn drop(&mut self) {
        CAPTURING.store(false, Ordering::Release);
    }
}

/// Captures the primary monitor into `output_dir` without blocking the caller.
pub fn spawn(output_dir: PathBuf) {
    if CAPTURING.swap(true, Ordering::AcqRel) {
        return;
    }

    let spawned = thread::Builder::new()
        .name("win-snap-capture".into())
        .spawn(move || {
            let _guard = CaptureGuard;
            let _ = take_screenshot(&output_dir);
        });

    if spawned.is_err() {
        CAPTURING.store(false, Ordering::Release);
    }
}

fn take_screenshot(output_dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let monitors = xcap::Monitor::all()?;
    let monitor = monitors
        .iter()
        .find(|monitor| monitor.is_primary().unwrap_or(false))
        .or_else(|| monitors.first())
        .ok_or("no monitor found")?;

    let image = monitor.capture_image()?;
    fs::create_dir_all(output_dir)?;

    let filename = format!(
        "win_snap_{}.png",
        Local::now().format("%Y%m%d_%H%M%S_%3f")
    );
    image.save_with_format(output_dir.join(filename), image::ImageFormat::Png)?;
    Ok(())
}
