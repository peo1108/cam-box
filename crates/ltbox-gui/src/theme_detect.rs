//! OS theme detection — `true` when the host OS is in dark mode.
//!
//! Backed by the `dark-light` crate (Windows registry, macOS NSAppearance, GNOME,
//! KDE and the freedesktop portal), so this crate needs no platform FFI for it.

use std::sync::atomic::{AtomicBool, Ordering};

pub fn system_prefers_dark() -> bool {
    // An undetectable or `Unspecified` mode falls back to light.
    matches!(dark_light::detect(), Ok(dark_light::Mode::Dark))
}

static STILL: AtomicBool = AtomicBool::new(false);

/// The user's own choice, not that of the system: Windows machines tuned for
/// speed have system animations off, and the switch in Settings is in reach.
pub fn set_motion(on: bool) {
    STILL.store(!on, Ordering::Relaxed);
}

/// Read on animation frames.
pub fn reduced_motion() -> bool {
    STILL.load(Ordering::Relaxed)
}
