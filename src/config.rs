use crate::{i18n::Language, osc::custom::Rule};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    net::{Ipv4Addr, SocketAddr, SocketAddrV4},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub address: u64,
    pub random_address: bool,
    pub name: String,
    pub paired_id: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorTheme {
    White,
    Black,
    Blue,
    Green,
    Pink,
    #[default]
    #[serde(other)]
    System,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OscFormat {
    HrOsc,
    Custom,
    #[default]
    #[serde(other)]
    Vrcosc,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub language: Language,
    pub device: Option<Device>,
    pub auto_connect: bool,
    pub simulate: bool,
    pub history_minutes: u64,
    pub timeout_minutes: u64,
    pub osc_enabled: bool,
    pub osc_format: OscFormat,
    pub osc_custom: Vec<Rule>,
    pub osc_target: SocketAddr,
    pub color_theme: ColorTheme,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: Language::default(),
            device: None,
            auto_connect: true,
            simulate: true,
            history_minutes: 3,
            timeout_minutes: 0,
            osc_enabled: true,
            osc_format: OscFormat::default(),
            osc_custom: Vec::new(),
            osc_target: SocketAddrV4::new(Ipv4Addr::LOCALHOST, 9000).into(),
            color_theme: ColorTheme::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_settings_default_when_missing_and_follow_the_executable() {
        let dirs = TestFolder::new();
        let exe = dirs.0.join("portable").join("app.exe");
        let path = exe.with_file_name("settings.json");

        let config = Config::portable(&exe);
        assert_eq!(config.load().unwrap(), Settings::default());
        assert!(!path.exists());

        let mut settings = Settings {
            language: Language::English,
            osc_enabled: false,
            ..Settings::default()
        };
        config.save(&settings).unwrap();
        assert_eq!(config.load().unwrap(), settings);

        settings.language = Language::Japanese;
        config.save(&settings).unwrap();
        assert_eq!(config.load().unwrap(), settings);

        let moved = dirs.0.join("moved");
        fs::rename(exe.parent().unwrap(), &moved).unwrap();
        let moved_config = Config::portable(&moved.join("app.exe"));
        assert_eq!(moved_config.load().unwrap(), settings);
    }

    #[test]
    fn portable_settings_returns_error_on_invalid_json() {
        let dirs = TestFolder::new();
        let exe = dirs.0.join("app.exe");
        let path = exe.with_file_name("settings.json");
        let config = Config::portable(&exe);

        fs::write(&path, b"invalid").unwrap();
        assert!(config.load().is_err());
    }

    struct TestFolder(PathBuf);

    impl TestFolder {
        fn new() -> Self {
            use std::sync::atomic::{AtomicUsize, Ordering};
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let time = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let serial = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "pulse-portable-{}-{time}-{serial}",
                std::process::id()
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TestFolder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn language_defaults_to_system_and_round_trips() {
        for json in [r#"{}"#, r#"{"language":"future-language"}"#] {
            assert_eq!(
                serde_json::from_str::<Settings>(json).unwrap().language,
                Language::System
            );
        }
        for (language, tag) in Language::CHOICES
            .into_iter()
            .zip(["system", "ja", "en", "zh-hans", "zh-hant", "ko"])
        {
            let settings = Settings {
                language,
                ..Settings::default()
            };
            let json = serde_json::to_value(&settings).unwrap();
            assert_eq!(json["language"], tag);
            assert_eq!(serde_json::from_value::<Settings>(json).unwrap(), settings);
        }
    }

    #[test]
    fn osc_format_preserves_legacy_defaults_and_round_trips() {
        for json in [
            r#"{"osc_enabled":false}"#,
            r#"{"osc_enabled":false,"osc_format":"hr"}"#,
            r#"{"osc_enabled":false,"osc_format":"unknown-format"}"#,
        ] {
            let settings: Settings = serde_json::from_str(json).unwrap();
            assert_eq!(settings.osc_format, OscFormat::Vrcosc);
            assert!(!settings.osc_enabled);
            assert_eq!(
                serde_json::to_value(&settings).unwrap()["osc_format"],
                "vrcosc"
            );
        }

        for (format, name) in [
            (OscFormat::Vrcosc, "vrcosc"),
            (OscFormat::HrOsc, "hr-osc"),
            (OscFormat::Custom, "custom"),
        ] {
            let settings = Settings {
                osc_format: format,
                osc_custom: vec![Rule {
                    name: "Custom/BPM".into(),
                    ..Rule::default()
                }],
                ..Settings::default()
            };
            let json = serde_json::to_value(&settings).unwrap();
            assert_eq!(json["osc_format"], name);
            assert_eq!(serde_json::from_value::<Settings>(json).unwrap(), settings);
        }
    }

    #[test]
    fn color_theme_round_trips_and_existing_settings_follow_the_system() {
        let old = r#"{"auto_connect":false,"osc_target":"127.0.0.1:9010"}"#;
        let mut settings: Settings = serde_json::from_str(old).unwrap();
        assert_eq!(settings.color_theme, ColorTheme::System);
        assert!(!settings.auto_connect);
        assert_eq!(settings.osc_target.port(), 9010);

        for theme in [
            ColorTheme::System,
            ColorTheme::White,
            ColorTheme::Black,
            ColorTheme::Blue,
            ColorTheme::Green,
            ColorTheme::Pink,
        ] {
            settings.color_theme = theme;
            let json = serde_json::to_string(&settings).unwrap();
            let restored: Settings = serde_json::from_str(&json).unwrap();
            assert_eq!(restored.color_theme, theme);
            assert_eq!(restored.osc_target, settings.osc_target);
        }
    }
}

pub struct Config {
    path: PathBuf,
}

impl Config {
    #[cfg(test)]
    pub(crate) fn at(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn open() -> io::Result<Self> {
        if let Some(path) = ["PLUS_KEEP_CONFIG", "VRC_PULSE_KEEP_CONFIG"]
            .into_iter()
            .find_map(|name| std::env::var_os(name).filter(|path| !path.is_empty()))
        {
            return Ok(Self { path: path.into() });
        }
        let exe = std::env::current_exe()?;
        Ok(Self::portable(&exe))
    }

    fn portable(exe: &Path) -> Self {
        Self {
            path: exe.with_file_name("settings.json"),
        }
    }

    pub fn load(&self) -> io::Result<Settings> {
        match fs::read(&self.path) {
            Ok(data) => Self::decode(&data),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Settings::default()),
            Err(error) => Err(error),
        }
    }

    fn decode(data: &[u8]) -> io::Result<Settings> {
        let mut settings: Settings = serde_json::from_slice(data)?;
        settings.history_minutes = settings.history_minutes.clamp(1, 10);
        if settings.osc_target.port() == 0 {
            settings.osc_target = Settings::default().osc_target;
        }
        Ok(settings)
    }

    pub fn save(&self, settings: &Settings) -> io::Result<()> {
        self.write(&serde_json::to_vec_pretty(settings)?)
    }

    fn write(&self, data: &[u8]) -> io::Result<()> {
        if let Some(parent) = self
            .path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
        {
            fs::create_dir_all(parent)?;
        }
        let temporary = self
            .path
            .with_extension(format!("{}.tmp", std::process::id()));
        let result = fs::write(&temporary, data).and_then(|()| fs::rename(&temporary, &self.path));
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result
    }
}
