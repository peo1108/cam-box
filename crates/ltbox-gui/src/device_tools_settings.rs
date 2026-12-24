//! Saved choices of the device-tool pages.

use serde::{Deserialize, Serialize};

use crate::{
    App, MIRROR_BITRATES, MIRROR_FPS, MIRROR_SIZES, MirrorOptions, SETUP_LOCALES, SETUP_RATES,
    SETUP_STEPS, SetupLocale,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeviceToolsSettings {
    pub apps_hide_system: bool,
    pub apps_bloat_only: bool,
    pub apps_keep_data: bool,
    pub apps_replace: bool,
    pub apps_grant: bool,
    pub mirror_max_size: Option<u32>,
    pub mirror_bitrate_mbps: u32,
    pub mirror_max_fps: Option<u32>,
    pub mirror_screen_off: bool,
    pub mirror_stay_awake: bool,
    pub mirror_show_touches: bool,
    pub mirror_fullscreen: bool,
    pub mirror_audio: bool,
    /// Ticked steps, in run order.
    pub setup_steps: [bool; 6],
    pub setup_rate: u16,
    pub setup_lock_refresh: bool,
    pub setup_locale: String,
    pub setup_custom_locale: String,
    pub setup_use_custom_locale: bool,
    pub setup_persist_locale: bool,
}

impl Default for DeviceToolsSettings {
    fn default() -> Self {
        let mirror = MirrorOptions::default();
        Self {
            apps_hide_system: true,
            apps_bloat_only: false,
            apps_keep_data: false,
            apps_replace: true,
            apps_grant: false,
            mirror_max_size: mirror.max_size,
            mirror_bitrate_mbps: mirror.bitrate_mbps,
            mirror_max_fps: mirror.max_fps,
            mirror_screen_off: mirror.screen_off,
            mirror_stay_awake: mirror.stay_awake,
            mirror_show_touches: mirror.show_touches,
            mirror_fullscreen: mirror.fullscreen,
            mirror_audio: mirror.audio,
            setup_steps: [true; 6],
            setup_rate: SETUP_RATES[0],
            setup_lock_refresh: false,
            setup_locale: SETUP_LOCALES[0].0.to_string(),
            setup_custom_locale: String::new(),
            setup_use_custom_locale: false,
            setup_persist_locale: false,
        }
    }
}

impl DeviceToolsSettings {
    /// A saved value the page does not offer becomes its default.
    pub(crate) fn mirror_options(&self) -> MirrorOptions {
        let default = MirrorOptions::default();
        MirrorOptions {
            max_size: if MIRROR_SIZES.contains(&self.mirror_max_size) {
                self.mirror_max_size
            } else {
                default.max_size
            },
            bitrate_mbps: if MIRROR_BITRATES.contains(&self.mirror_bitrate_mbps) {
                self.mirror_bitrate_mbps
            } else {
                default.bitrate_mbps
            },
            max_fps: if MIRROR_FPS.contains(&self.mirror_max_fps) {
                self.mirror_max_fps
            } else {
                default.max_fps
            },
            screen_off: self.mirror_screen_off,
            stay_awake: self.mirror_stay_awake,
            show_touches: self.mirror_show_touches,
            fullscreen: self.mirror_fullscreen,
            audio: self.mirror_audio,
        }
    }
}

impl App {
    pub(crate) fn device_tools_settings(&self) -> DeviceToolsSettings {
        let mirror = &self.mirror.options;
        DeviceToolsSettings {
            apps_hide_system: self.apps.hide_system,
            apps_bloat_only: self.apps.bloat_only,
            apps_keep_data: self.apps.keep_data,
            apps_replace: self.apps.flags.replace,
            apps_grant: self.apps.flags.grant,
            mirror_max_size: mirror.max_size,
            mirror_bitrate_mbps: mirror.bitrate_mbps,
            mirror_max_fps: mirror.max_fps,
            mirror_screen_off: mirror.screen_off,
            mirror_stay_awake: mirror.stay_awake,
            mirror_show_touches: mirror.show_touches,
            mirror_fullscreen: mirror.fullscreen,
            mirror_audio: mirror.audio,
            setup_steps: SETUP_STEPS.map(|step| self.setup.ticked.contains(&step)),
            setup_rate: self.setup.rate,
            setup_lock_refresh: self.setup.lock_refresh,
            setup_locale: self.setup.preset.to_string(),
            setup_custom_locale: self.setup.custom_locale.clone(),
            setup_use_custom_locale: self.setup.locale == SetupLocale::Custom,
            setup_persist_locale: self.setup.persist_locale,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::settings_store::PersistedSettings;

    #[test]
    fn settings_without_device_tools_load_with_apps_defaults() {
        let settings: PersistedSettings = serde_json::from_str("{}").unwrap();
        assert!(settings.device_tools.apps_hide_system);
        assert!(!settings.device_tools.apps_bloat_only);
        assert!(!settings.device_tools.apps_keep_data);
        let partial: PersistedSettings =
            serde_json::from_str(r#"{"device_tools":{"apps_keep_data":true}}"#).unwrap();
        assert!(partial.device_tools.apps_hide_system);
        assert!(partial.device_tools.apps_keep_data);
    }
}
