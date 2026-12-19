use crate::Result;
pub const DEFAULT_PARALLEL: usize = 3;
pub const MAX_PARALLEL: usize = 8;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub folder: PathBuf,
    pub sound: bool,
    pub parallel: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            folder: dirs::audio_dir()
                .or_else(dirs::download_dir)
                .or_else(dirs::home_dir)
                .unwrap_or_else(|| PathBuf::from("."))
                .join("Яндекс Музыка"),
            sound: true,
            parallel: DEFAULT_PARALLEL,
        }
    }
}

fn settings_path() -> Option<PathBuf> {
    Some(
        dirs::config_local_dir()?
            .join("MusicSaver")
            .join("settings.json"),
    )
}

impl Settings {
    pub fn load() -> Self {
        settings_path()
            .and_then(|path| Self::read(&path))
            .unwrap_or_default()
    }

    fn read(path: &Path) -> Option<Self> {
        let data = fs::read(path).ok()?;
        let json: serde_json::Value = serde_json::from_slice(&data).ok()?;
        let folder = PathBuf::from(json["folder"].as_str()?);
        if !folder.is_absolute() {
            return None;
        }
        Some(Self {
            folder,
            sound: json["sound"].as_bool()?,
            parallel: json["parallel"]
                .as_u64()
                .unwrap_or(DEFAULT_PARALLEL as u64)
                .clamp(1, MAX_PARALLEL as u64) as usize,
        })
    }

    pub fn store(&self) -> Result<()> {
        let path = settings_path().ok_or("Нет папки настроек")?;
        self.write(&path)
            .map_err(|e| format!("Настройки не сохранены ({e})"))
    }

    fn write(&self, path: &Path) -> std::io::Result<()> {
        let dir = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
        fs::create_dir_all(dir)?;
        let json =
            serde_json::json!({"folder":self.folder,"sound":self.sound,"parallel":self.parallel});
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(json.to_string().as_bytes())?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }
}

#[cfg(windows)]
pub fn chime() {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBeep(kind: u32) -> i32;
    }
    // MB_ICONINFORMATION, respecting Windows sound settings.
    unsafe {
        MessageBeep(0x40);
    }
}
#[cfg(not(windows))]
pub fn chime() {
    print!("\x07");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn remembers_preferences_and_reads_old_settings() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("prefs.json");
        let mut settings = Settings {
            folder: dir.path().join("Другой диск"),
            sound: false,
            parallel: 5,
        };
        settings.write(&file).unwrap();
        assert_eq!(Settings::read(&file), Some(settings.clone()));
        settings.sound = true;
        settings.write(&file).unwrap();
        assert_eq!(Settings::read(&file), Some(settings));
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&fs::read(&file).unwrap())
                .unwrap()
                .as_object()
                .unwrap()
                .len(),
            3
        );
        fs::write(
            &file,
            serde_json::json!({"folder":dir.path(),"sound":false}).to_string(),
        )
        .unwrap();
        assert_eq!(Settings::read(&file).unwrap().parallel, 3);
        fs::write(
            &file,
            serde_json::json!({"folder":dir.path(),"sound":false,"parallel":9999}).to_string(),
        )
        .unwrap();
        assert_eq!(Settings::read(&file).unwrap().parallel, MAX_PARALLEL);
    }
}
