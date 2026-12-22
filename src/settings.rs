//! Choices made in the widget menu, saved beside the accounts file.
use crate::refresh;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Placement {
    /// Inside the Windows taskbar, so it hides behind full-screen apps with it.
    Taskbar,
    /// A free window above everything else.
    Floating,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub minutes: u64,
    pub placement: Placement,
    /// Distance from the notification area, in pixels at 100% scaling.
    pub taskbar_offset: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            minutes: refresh::DEFAULT_MINUTES,
            placement: Placement::Taskbar,
            taskbar_offset: 0,
        }
    }
}

/// Kept apart from the accounts file, which QuotaBar never rewrites.
pub fn path(accounts: &Path) -> PathBuf {
    accounts.with_file_name("quotabar.settings.json")
}

/// Each missing or invalid value falls back to its default on its own.
pub fn load(path: &Path) -> Settings {
    let mut settings = Settings::default();
    let Ok(data) = fs::read(path) else {
        return settings;
    };
    let data = data.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&data);
    let Ok(json) = serde_json::from_slice::<serde_json::Value>(data) else {
        return settings;
    };
    if let Some(m) = json["refresh_minutes"]
        .as_u64()
        .filter(|m| refresh::MINUTES.contains(m))
    {
        settings.minutes = m;
    }
    if json["placement"] == "floating" {
        settings.placement = Placement::Floating;
    }
    if let Some(offset) = json["taskbar_offset"].as_u64().filter(|o| *o <= 10_000) {
        settings.taskbar_offset = offset as u32;
    }
    settings
}

pub fn save(path: &Path, settings: &Settings) -> io::Result<()> {
    let json = serde_json::json!({
        "refresh_minutes": settings.minutes,
        "placement": match settings.placement {
            Placement::Taskbar => "taskbar",
            Placement::Floating => "floating",
        },
        "taskbar_offset": settings.taskbar_offset,
    });
    fs::write(path, format!("{json:#}\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_and_bad_values_use_the_default() {
        let dir = std::env::temp_dir().join(format!("quotabar-settings-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let file = path(&dir.join("accounts.json"));
        assert_eq!(file, dir.join("quotabar.settings.json"));
        assert_eq!(load(&file), Settings::default());
        for minutes in refresh::MINUTES {
            for placement in [Placement::Taskbar, Placement::Floating] {
                let settings = Settings {
                    minutes,
                    placement,
                    taskbar_offset: 340,
                };
                save(&file, &settings).unwrap();
                assert_eq!(load(&file), settings);
            }
        }
        for bad in [
            "",
            "[]",
            r#"{"refresh_minutes":0}"#,
            r#"{"refresh_minutes":7,"placement":"moon","taskbar_offset":-4}"#,
        ] {
            fs::write(&file, bad).unwrap();
            assert_eq!(load(&file), Settings::default());
        }
        // Files from before placement existed keep their interval.
        fs::write(&file, r#"{"refresh_minutes":30}"#).unwrap();
        assert_eq!(load(&file).minutes, 30);
        assert_eq!(load(&file).placement, Placement::Taskbar);
        fs::remove_dir_all(dir).unwrap();
    }
}
