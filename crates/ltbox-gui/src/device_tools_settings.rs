//! Saved choices of the device-tool pages.

use serde::{Deserialize, Serialize};

use crate::App;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeviceToolsSettings {
    pub apps_hide_system: bool,
    pub apps_bloat_only: bool,
    pub apps_keep_data: bool,
    pub apps_replace: bool,
    pub apps_grant: bool,
}

impl Default for DeviceToolsSettings {
    fn default() -> Self {
        Self {
            apps_hide_system: true,
            apps_bloat_only: false,
            apps_keep_data: false,
            apps_replace: true,
            apps_grant: false,
        }
    }
}

impl App {
    pub(crate) fn device_tools_settings(&self) -> DeviceToolsSettings {
        DeviceToolsSettings {
            apps_hide_system: self.apps.hide_system,
            apps_bloat_only: self.apps.bloat_only,
            apps_keep_data: self.apps.keep_data,
            apps_replace: self.apps.flags.replace,
            apps_grant: self.apps.flags.grant,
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
