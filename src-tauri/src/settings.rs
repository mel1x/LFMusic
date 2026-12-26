use std::collections::HashMap;
use std::path::Path;

use tauri::State;

use crate::audio_player::EqSettings;
use crate::enhance::EnhanceSettings;
use crate::fx::FxSettings;
use crate::json_store;
use crate::SettingsState;

pub const DEFAULT_ARTIST_SEPARATORS: &[&str] = &["; ", ", "];

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, Default)]
pub struct AppSettings {
    #[serde(flatten)]
    pub options: HashMap<String, serde_json::Value>,

    #[serde(default)]
    pub eq_settings: EqSettings,

    /// Auto sound enhancement (device profile, normalization).
    #[serde(default)]
    pub enhance_settings: EnhanceSettings,

    /// Sound menu effects: speed, space, bitcrusher, vinyl.
    #[serde(default)]
    pub fx_settings: FxSettings,

    /// Download folder; own field (not in `options`) because save_settings replaces `options`
    /// wholesale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub download_dir: Option<String>,

    #[serde(default, skip_serializing)]
    pub proxy_mode: Option<String>,
    #[serde(default, skip_serializing)]
    pub proxy_url: Option<String>,

    /// Track downloader options.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub downloader: Option<DownloaderSettings>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct DownloaderSettings {
    pub auto_update: bool,
}

impl Default for DownloaderSettings {
    fn default() -> Self {
        Self {
            auto_update: true,
        }
    }
}

impl AppSettings {
    pub fn downloader(&self) -> DownloaderSettings {
        self.downloader.clone().unwrap_or_default()
    }
}

pub fn load(app_data_dir: &Path) -> AppSettings {
    json_store::load_or_default(&app_data_dir.join("settings.json"))
}

pub fn save(app_data_dir: &Path, settings: &AppSettings) -> Result<(), String> {
    json_store::save_pretty(&app_data_dir.join("settings.json"), settings)
}

pub fn option_bool(settings: &AppSettings, key: &str, default: bool) -> bool {
    settings
        .options
        .get(key)
        .and_then(|v| v.as_bool())
        .unwrap_or(default)
}

/// Reads artist separators from settings, falling back to the default if missing or malformed.
pub fn get_artist_separators(state: &State<SettingsState>) -> Vec<String> {
    let guard = match state.0.lock() {
        Ok(g) => g,
        Err(_) => {
            return DEFAULT_ARTIST_SEPARATORS
                .iter()
                .map(|s| s.to_string())
                .collect()
        }
    };
    if let Some(serde_json::Value::Array(arr)) = guard.0.options.get("artist_separators") {
        let parsed: Vec<String> = arr
            .iter()
            .filter_map(|v| v.as_str().map(|s| s.to_string()))
            .filter(|s| !s.is_empty())
            .collect();
        if !parsed.is_empty() {
            return parsed;
        }
    }
    DEFAULT_ARTIST_SEPARATORS
        .iter()
        .map(|s| s.to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `download_dir` must not leak into `options`, or save_settings would wipe it.
    #[test]
    fn download_dir_is_separate_from_options() {
        let json = r##"{
            "crossfade_on_seek": true,
            "static_accent_color": "#3D3D3D",
            "download_dir": "D:/Music/My Downloads"
        }"##;
        let s: AppSettings = serde_json::from_str(json).unwrap();
        assert_eq!(s.download_dir.as_deref(), Some("D:/Music/My Downloads"));
        assert!(
            !s.options.contains_key("download_dir"),
            "download_dir утёк в options"
        );
        assert!(s.options.contains_key("crossfade_on_seek"));
        assert!(s.options.contains_key("static_accent_color"));
    }

    #[test]
    fn download_dir_defaults_to_none_and_skips_when_empty() {
        let s: AppSettings = serde_json::from_str(r#"{"show_github_badge": false}"#).unwrap();
        assert_eq!(s.download_dir, None);
        let out = serde_json::to_string(&s).unwrap();
        assert!(
            !out.contains("download_dir"),
            "пустой download_dir не должен сериализоваться"
        );
    }

    #[test]
    fn proxy_fields_round_trip_and_are_absent_when_none() {
        let s: AppSettings = serde_json::from_str(
            r#"{"proxy_mode": "custom", "proxy_url": "socks5://127.0.0.1:1080"}"#,
        )
        .unwrap();
        assert_eq!(s.proxy_mode.as_deref(), Some("custom"));
        assert_eq!(s.proxy_url.as_deref(), Some("socks5://127.0.0.1:1080"));
        assert!(!s.options.contains_key("proxy_mode"));
        assert!(!s.options.contains_key("proxy_url"));

        let empty: AppSettings = serde_json::from_str("{}").unwrap();
        let out = serde_json::to_string(&empty).unwrap();
        assert!(!out.contains("proxy_mode"));
        assert!(!out.contains("proxy_url"));
    }

    #[test]
    fn eq_settings_defaults_when_absent_from_json() {
        let s: AppSettings = serde_json::from_str("{}").unwrap();
        assert!(!s.eq_settings.enabled);
        assert_eq!(s.eq_settings.bands.len(), 10);
        assert!(s.eq_settings.bands.iter().all(|&b| b == 0.0));
    }

    #[test]
    fn option_bool_reads_present_value() {
        let mut s = AppSettings::default();
        s.options
            .insert("crossfade_on_seek".to_string(), serde_json::Value::Bool(true));
        assert!(option_bool(&s, "crossfade_on_seek", false));
    }

    #[test]
    fn option_bool_falls_back_to_default_when_missing_or_wrong_type() {
        let mut s = AppSettings::default();
        assert!(!option_bool(&s, "missing_key", false));
        assert!(option_bool(&s, "missing_key", true));

        s.options.insert(
            "static_accent_color".to_string(),
            serde_json::Value::String("#3D3D3D".to_string()),
        );
        assert!(!option_bool(&s, "static_accent_color", false));
        assert!(option_bool(&s, "static_accent_color", true));
    }

    #[test]
    fn load_missing_file_returns_default_settings() {
        let dir = std::env::temp_dir().join(format!(
            "lfmusic_settings_missing_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let s = load(&dir);
        assert!(s.options.is_empty());
        assert_eq!(s.download_dir, None);
    }

    #[test]
    fn save_then_load_round_trips_settings() {
        let dir = std::env::temp_dir().join(format!(
            "lfmusic_settings_roundtrip_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");

        let mut original = AppSettings::default();
        original
            .options
            .insert("show_github_badge".to_string(), serde_json::Value::Bool(false));
        original.download_dir = Some("D:/Music/Downloads".to_string());
        original.downloader = Some(DownloaderSettings {
            auto_update: false,
        });

        save(&dir, &original).expect("save settings");
        let loaded = load(&dir);

        assert_eq!(loaded.download_dir, original.download_dir);
        assert!(!loaded.downloader().auto_update);
        assert_eq!(
            loaded.options.get("show_github_badge"),
            Some(&serde_json::Value::Bool(false))
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_network_options_are_ignored() {
        let dir = std::env::temp_dir().join(format!(
            "lfmusic_settings_legacy_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        std::fs::write(
            dir.join("settings.json"),
            r#"{"proxy_mode":"custom","proxy_url":"socks5://127.0.0.1:1080"}"#,
        )
        .expect("write legacy settings");

        let loaded = load(&dir);
        assert!(loaded.downloader().auto_update);

        save(&dir, &loaded).expect("save");
        assert!(!std::fs::read_to_string(dir.join("settings.json")).unwrap().contains("proxy"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
