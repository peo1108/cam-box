//! Mirror-page state: the saved choices and the running session.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

pub(crate) use ltbox_device::mirror::{MirrorOptions, MirrorState};

/// Longest side of the mirrored picture; `None` keeps the tablet's own.
pub(crate) const MIRROR_SIZES: [Option<u32>; 6] = [
    None,
    Some(1920),
    Some(1600),
    Some(1280),
    Some(1024),
    Some(800),
];
pub(crate) const MIRROR_BITRATES: [u32; 4] = [2, 4, 8, 16];
/// `None` does not limit the frame rate.
pub(crate) const MIRROR_FPS: [Option<u32>; 4] = [None, Some(30), Some(60), Some(120)];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MirrorToggle {
    ScreenOff,
    StayAwake,
    ShowTouches,
    Fullscreen,
    Audio,
}

impl MirrorToggle {
    pub(crate) const ALL: [Self; 5] = [
        Self::ScreenOff,
        Self::StayAwake,
        Self::ShowTouches,
        Self::Fullscreen,
        Self::Audio,
    ];

    pub(crate) fn label_key(self) -> &'static str {
        match self {
            Self::ScreenOff => "mirror_screen_off",
            Self::StayAwake => "mirror_stay_awake",
            Self::ShowTouches => "mirror_show_touches",
            Self::Fullscreen => "mirror_fullscreen",
            Self::Audio => "mirror_audio",
        }
    }

    pub(crate) fn value(self, options: &mut MirrorOptions) -> &mut bool {
        match self {
            Self::ScreenOff => &mut options.screen_off,
            Self::StayAwake => &mut options.stay_awake,
            Self::ShowTouches => &mut options.show_touches,
            Self::Fullscreen => &mut options.fullscreen,
            Self::Audio => &mut options.audio,
        }
    }
}

pub(crate) fn mirror_state_key(state: Option<MirrorState>) -> &'static str {
    match state {
        None => "mirror_state_preparing",
        Some(MirrorState::Connecting) => "mirror_state_connecting",
        Some(MirrorState::AwaitingAuthorization) => "mirror_state_authorization",
        Some(MirrorState::Mirroring) => "mirror_state_mirroring",
        Some(MirrorState::Closing) => "mirror_state_closing",
    }
}

pub(crate) struct MirrorPageState {
    pub(crate) options: MirrorOptions,
    /// Set to end the running session; `None` without one.
    pub(crate) stop: Option<Arc<AtomicBool>>,
    /// The window was closed during the session and closes once it has ended.
    pub(crate) close_after: bool,
    /// `None` until the worker has scrcpy ready.
    pub(crate) state: Option<MirrorState>,
    /// Why the last session failed, with scrcpy's own words.
    pub(crate) error: Option<String>,
}

impl MirrorPageState {
    pub(crate) fn new(options: MirrorOptions) -> Self {
        Self {
            options,
            stop: None,
            close_after: false,
            state: None,
            error: None,
        }
    }
}
