use crate::features::home::converter::OutputFormat;
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_FILE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct AppSettings {
    pub format: OutputFormat,
    pub output_dir: Option<String>,
    pub custom_output_dir: bool,
    pub jpeg_quality: u8,
    pub png_compression: u8,
    pub gif_colors: usize,
    pub ico_sizes: Vec<u16>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            format: OutputFormat::Png,
            output_dir: None,
            custom_output_dir: false,
            jpeg_quality: 90,
            png_compression: 6,
            gif_colors: 256,
            ico_sizes: vec![16, 32, 48, 64, 128, 256],
        }
    }
}

pub fn settings_path() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("LOCALAPPDATA"))
        .map(PathBuf::from)
        .or_else(|| {
            std::env::current_exe()
                .ok()
                .and_then(|path| path.parent().map(PathBuf::from))
        })
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    base.join("ImageConverter").join("settings.toml")
}

pub fn load_settings(path: &PathBuf) -> (AppSettings, Option<String>) {
    match fs::read_to_string(path) {
        Ok(contents) => match toml::from_str::<AppSettings>(&contents) {
            Ok(settings) => {
                let has_legacy_settings_to_remove = contents
                    .parse::<toml::Value>()
                    .ok()
                    .and_then(|value| {
                        value.as_table().map(|table| {
                            table.contains_key("name_template")
                                || table.contains_key("output_width")
                                || table.contains_key("output_height")
                                || table.contains_key("crop_x")
                                || table.contains_key("crop_y")
                                || table.contains_key("crop_width")
                                || table.contains_key("crop_height")
                        })
                    })
                    .unwrap_or(false);
                if has_legacy_settings_to_remove {
                    match save_settings(path, &settings) {
                        Ok(()) => (settings, None),
                        Err(error) => (
                            settings,
                            Some(format!(
                                "不要になった出力サイズ・トリミング設定を削除できませんでした: {error}"
                            )),
                        ),
                    }
                } else {
                    (settings, None)
                }
            }
            Err(error) => (
                AppSettings::default(),
                Some(format!(
                    "設定ファイルを読み込めません。初期設定で起動します: {error}"
                )),
            ),
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let settings = AppSettings::default();
            match save_settings(path, &settings) {
                Ok(()) => (settings, None),
                Err(error) => (
                    settings,
                    Some(format!("設定ファイルを作成できません: {error}")),
                ),
            }
        }
        Err(error) => (
            AppSettings::default(),
            Some(format!(
                "設定ファイルを読み込めません。初期設定で起動します: {error}"
            )),
        ),
    }
}

pub fn save_settings(path: &PathBuf, settings: &AppSettings) -> Result<(), String> {
    let contents = toml::to_string_pretty(settings).map_err(|error| error.to_string())?;
    let parent = path
        .parent()
        .ok_or_else(|| "設定ファイルの保存先フォルダがありません".to_string())?;
    fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let file_name = path
        .file_name()
        .ok_or_else(|| "設定ファイル名がありません".to_string())?
        .to_string_lossy();
    let mut temporary_path = None;
    for _ in 0..10 {
        let sequence = TEMP_FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(
            ".{file_name}.{}.{}.tmp",
            std::process::id(),
            sequence
        ));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(mut file) => {
                if let Err(error) = file.write_all(contents.as_bytes()) {
                    let _ = fs::remove_file(&candidate);
                    return Err(error.to_string());
                }
                if let Err(error) = file.sync_all() {
                    let _ = fs::remove_file(&candidate);
                    return Err(error.to_string());
                }
                temporary_path = Some(candidate);
                break;
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.to_string()),
        }
    }
    let temporary_path =
        temporary_path.ok_or_else(|| "一時設定ファイルを作成できませんでした".to_string())?;
    if let Err(error) = fs::rename(&temporary_path, path) {
        let _ = fs::remove_file(temporary_path);
        return Err(error.to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_format_and_conversion_options() {
        let settings = AppSettings {
            format: OutputFormat::Ico,
            output_dir: Some("C:\\Images\\out".to_string()),
            custom_output_dir: true,
            jpeg_quality: 75,
            png_compression: 8,
            gif_colors: 64,
            ico_sizes: vec![16, 32, 256],
        };
        let toml = toml::to_string(&settings).unwrap();
        assert!(toml.contains("format = \"ico\""));
        let restored: AppSettings = toml::from_str(&toml).unwrap();
        assert_eq!(restored.format, OutputFormat::Ico);
        assert_eq!(restored.output_dir, settings.output_dir);
        assert!(restored.custom_output_dir);
        assert_eq!(restored.ico_sizes, vec![16, 32, 256]);
        assert!(!toml.contains("name_template"));
        assert!(!toml.contains("output_width"));
        assert!(!toml.contains("output_height"));
        assert!(!toml.contains("crop_width"));
        assert!(!toml.contains("crop_height"));
    }

    #[test]
    fn legacy_output_dimensions_are_removed_from_existing_settings() {
        let path = std::env::temp_dir().join(format!(
            "image-converter-settings-legacy-size-{}.toml",
            std::process::id()
        ));
        fs::write(
            &path,
            r#"
output_width = 320
output_height = 240
crop_x = 10
crop_y = 20
crop_width = 300
crop_height = 200
name_template = "persisted_custom_name"
"#,
        )
        .unwrap();
        let (_, warning) = load_settings(&path);
        assert!(warning.is_none());
        let saved = fs::read_to_string(&path).unwrap();
        assert!(!saved.contains("output_width"));
        assert!(!saved.contains("output_height"));
        assert!(!saved.contains("crop_x"));
        assert!(!saved.contains("crop_y"));
        assert!(!saved.contains("crop_width"));
        assert!(!saved.contains("crop_height"));
        assert!(!saved.contains("name_template"));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn legacy_name_template_is_removed_from_existing_settings() {
        let path = std::env::temp_dir().join(format!(
            "image-converter-settings-legacy-name-{}.toml",
            std::process::id()
        ));
        fs::write(&path, "name_template = \"previous_custom_name\"\n").unwrap();
        let (_, warning) = load_settings(&path);
        assert!(warning.is_none());
        let saved = fs::read_to_string(&path).unwrap();
        assert!(!saved.contains("name_template"));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn empty_output_directory_is_supported_as_a_default() {
        let settings: AppSettings = toml::from_str(
            r#"
format = "jpg"
output_dir = ""
"#,
        )
        .unwrap();
        assert_eq!(settings.format, OutputFormat::Jpeg);
        assert_eq!(settings.output_dir.as_deref(), Some(""));
    }

    #[test]
    fn saves_and_reloads_settings_file() {
        let path = std::env::temp_dir().join(format!(
            "image-converter-settings-{}.toml",
            std::process::id()
        ));
        let settings = AppSettings {
            format: OutputFormat::Gif,
            ..AppSettings::default()
        };
        save_settings(&path, &settings).unwrap();
        let (loaded, warning) = load_settings(&path);
        assert!(warning.is_none());
        assert_eq!(loaded.format, OutputFormat::Gif);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn replacing_settings_keeps_the_file_valid() {
        let path = std::env::temp_dir().join(format!(
            "image-converter-settings-replace-{}.toml",
            std::process::id()
        ));
        save_settings(&path, &AppSettings::default()).unwrap();
        let updated = AppSettings {
            format: OutputFormat::Webp,
            ..AppSettings::default()
        };
        save_settings(&path, &updated).unwrap();
        let (loaded, warning) = load_settings(&path);
        assert!(warning.is_none());
        assert_eq!(loaded.format, OutputFormat::Webp);
        fs::remove_file(path).unwrap();
    }
}
