use directories::ProjectDirs;
use forge_common::{ForgeError, ForgeResult};
use std::path::PathBuf;

/// Standard OS-appropriate config, data, and cache paths for FORGE.
#[derive(Debug, Clone)]
pub struct ForgePaths {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub themes_dir: PathBuf,
    pub config_file: PathBuf,
    pub db_file: PathBuf,
}

impl ForgePaths {
    pub fn resolve() -> ForgeResult<Self> {
        let dirs = ProjectDirs::from("dev", "forge", "forge").ok_or_else(|| {
            ForgeError::Storage("unable to resolve OS config/data directories".into())
        })?;
        Ok(Self::from_dirs(
            dirs.config_dir().to_path_buf(),
            dirs.data_local_dir().to_path_buf(),
        ))
    }

    pub fn from_dirs(config_dir: PathBuf, data_dir: PathBuf) -> Self {
        let themes_dir = config_dir.join("themes");
        let config_file = config_dir.join("config.toml");
        let db_file = data_dir.join("forge.db");
        Self {
            config_dir,
            data_dir,
            themes_dir,
            config_file,
            db_file,
        }
    }

    pub fn ensure_dirs(&self) -> ForgeResult<()> {
        std::fs::create_dir_all(&self.config_dir)?;
        std::fs::create_dir_all(&self.data_dir)?;
        std::fs::create_dir_all(&self.themes_dir)?;
        Ok(())
    }
}
