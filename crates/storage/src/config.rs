use forge_common::{EnvironmentView, ForgeError, ForgeResult, LayoutPreset};
use serde::{Deserialize, Serialize};
use std::{fs, io, io::Write, path::Path};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TypographyConfig {
    pub ui_font_family: String,
    pub mono_font_family: String,
    pub ui_font_size_px: f32,
    pub editor_font_size_px: f32,
    pub line_height_ratio: f32,
}

impl Default for TypographyConfig {
    fn default() -> Self {
        Self {
            ui_font_family: "Inter".to_string(),
            mono_font_family: "JetBrains Mono".to_string(),
            ui_font_size_px: 13.5,
            editor_font_size_px: 16.0,
            line_height_ratio: 1.59,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeybindingEntry {
    pub chord: String,
    pub command_id: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Keymap {
    #[default]
    VsCode,
    Vim,
}

/// User shortcuts are additional bindings shared by the two base keymaps.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyboardPreferences {
    pub preset: Keymap,
    pub custom: Vec<KeybindingEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayoutState {
    pub active_environment: EnvironmentView,
    pub preset: LayoutPreset,
    pub left_dock_open: bool,
    pub left_dock_width_px: f32,
    pub right_dock_open: bool,
    pub right_dock_width_px: f32,
    pub bottom_dock_open: bool,
    pub bottom_dock_height_px: f32,
    pub split_active: bool,
    pub split_ratio: f32,
    pub window_width_px: f32,
    pub window_height_px: f32,
}

impl Default for LayoutState {
    fn default() -> Self {
        Self {
            active_environment: EnvironmentView::Editor,
            preset: LayoutPreset::EditorPreview,
            left_dock_open: true,
            left_dock_width_px: 262.0,
            right_dock_open: true,
            right_dock_width_px: 372.0,
            bottom_dock_open: true,
            bottom_dock_height_px: 154.0,
            split_active: false,
            split_ratio: 0.5,
            window_width_px: 1448.0,
            window_height_px: 898.0,
        }
    }
}

impl LayoutState {
    /// Keep enough space for both tab strips when a split is resized.
    pub const MIN_SPLIT_RATIO: f32 = 0.2;

    pub fn apply_preset(&mut self, preset: LayoutPreset) {
        self.preset = preset;
        self.active_environment = match preset {
            LayoutPreset::MissionFocus => EnvironmentView::MissionControl,
            _ => EnvironmentView::Editor,
        };
        match preset {
            LayoutPreset::MissionFocus | LayoutPreset::EditorPreview => {
                self.left_dock_open = true;
                self.right_dock_open = true;
                self.bottom_dock_open = true;
                self.split_active = false;
            }
            LayoutPreset::CodeFocus => {
                self.left_dock_open = true;
                self.right_dock_open = false;
                self.bottom_dock_open = true;
                self.split_active = false;
            }
            LayoutPreset::SplitReview => {
                self.left_dock_open = false;
                self.right_dock_open = true;
                self.bottom_dock_open = false;
                self.split_active = true;
                self.split_ratio = 0.5;
            }
            LayoutPreset::Zen => {
                self.left_dock_open = false;
                self.right_dock_open = false;
                self.bottom_dock_open = false;
                self.split_active = false;
            }
        }
    }
}

/// Top-level human-editable TOML configuration (never stores secrets).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ForgeConfig {
    pub theme: String,
    #[serde(default = "default_glass_mode")]
    pub glass_mode: bool,
    #[serde(default)]
    pub reduce_motion: bool,
    #[serde(default)]
    pub word_wrap: bool,
    #[serde(default = "default_inlay_hints")]
    pub inlay_hints: bool,
    pub typography: TypographyConfig,
    pub default_layout: LayoutPreset,
    pub keybindings: Vec<KeybindingEntry>,
    #[serde(default)]
    pub keyboard: KeyboardPreferences,
}

fn default_glass_mode() -> bool {
    false
}

fn default_inlay_hints() -> bool {
    true
}

impl Default for ForgeConfig {
    fn default() -> Self {
        Self {
            theme: "forge-obsidian".to_string(),
            glass_mode: false,
            reduce_motion: false,
            word_wrap: false,
            inlay_hints: true,
            typography: TypographyConfig::default(),
            default_layout: LayoutPreset::EditorPreview,
            keyboard: KeyboardPreferences::default(),
            keybindings: vec![
                KeybindingEntry {
                    chord: "ctrl-k".into(),
                    command_id: "palette.toggle".into(),
                },
                KeybindingEntry {
                    chord: "ctrl-shift-p".into(),
                    command_id: "palette.toggle".into(),
                },
                KeybindingEntry {
                    chord: "ctrl-shift-g".into(),
                    command_id: "theme.toggle_glass".into(),
                },
                KeybindingEntry {
                    chord: "ctrl-1".into(),
                    command_id: "env.mission_control".into(),
                },
                KeybindingEntry {
                    chord: "ctrl-2".into(),
                    command_id: "env.editor".into(),
                },
                KeybindingEntry {
                    chord: "ctrl-3".into(),
                    command_id: "env.ai".into(),
                },
                KeybindingEntry {
                    chord: "ctrl-4".into(),
                    command_id: "env.collaboration".into(),
                },
                KeybindingEntry {
                    chord: "ctrl-5".into(),
                    command_id: "env.model_cockpit".into(),
                },
                KeybindingEntry {
                    chord: "ctrl-6".into(),
                    command_id: "env.extensions".into(),
                },
                KeybindingEntry {
                    chord: "ctrl-b".into(),
                    command_id: "dock.toggle_left".into(),
                },
                KeybindingEntry {
                    chord: "ctrl-shift-b".into(),
                    command_id: "dock.toggle_right".into(),
                },
                KeybindingEntry {
                    chord: "ctrl-j".into(),
                    command_id: "dock.toggle_bottom".into(),
                },
                KeybindingEntry {
                    chord: "ctrl-\\".into(),
                    command_id: "layout.toggle_split".into(),
                },
            ],
        }
    }
}

impl ForgeConfig {
    pub fn load_or_create(path: &Path) -> ForgeResult<Self> {
        let raw = match fs::read_to_string(path) {
            Ok(raw) => raw,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let config = Self::default();
                let pending = config.prepare_write(path, None)?;
                match pending.persist_noclobber(path) {
                    Ok(_) => return Ok(config),
                    // Another launch created this file while we were
                    // preparing it. Keep that profile and load its config.
                    Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
                        fs::read_to_string(path)?
                    }
                    Err(error) => return Err(error.error.into()),
                }
            }
            Err(error) => return Err(error.into()),
        };
        toml::from_str(&raw).map_err(|e| ForgeError::Storage(format!("invalid TOML config: {e}")))
    }

    pub fn save(&self, path: &Path) -> ForgeResult<()> {
        // Preserve an existing symlink to a user-managed config on save.
        let resolved;
        let path = match fs::symlink_metadata(path) {
            Ok(meta) if meta.is_symlink() => {
                resolved = path.canonicalize()?;
                resolved.as_path()
            }
            Ok(_) => path,
            Err(error) if error.kind() == io::ErrorKind::NotFound => path,
            Err(error) => return Err(error.into()),
        };
        let permissions = match fs::metadata(path) {
            Ok(meta) if meta.is_file() => {
                let permissions = meta.permissions();
                if permissions.readonly() {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "config file is read-only",
                    )
                    .into());
                }
                Some(permissions)
            }
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "config path is not a regular file",
                )
                .into());
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error.into()),
        };
        self.prepare_write(path, permissions)?
            .persist(path)
            .map_err(|error| error.error)?;
        Ok(())
    }

    fn prepare_write(
        &self,
        path: &Path,
        permissions: Option<fs::Permissions>,
    ) -> ForgeResult<tempfile::NamedTempFile> {
        let encoded = toml::to_string_pretty(self)
            .map_err(|e| ForgeError::Storage(format!("failed to serialize config: {e}")))?;
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent)?;
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        file.write_all(encoded.as_bytes())?;
        if let Some(permissions) = permissions {
            file.as_file().set_permissions(permissions)?;
        }
        file.as_file().sync_all()?;
        Ok(file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_roundtrips_toml() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let cfg_path = tmp.path().join("config.toml");
        let cfg = ForgeConfig::load_or_create(&cfg_path).expect("create default");
        assert!(cfg_path.exists());
        let loaded = ForgeConfig::load_or_create(&cfg_path).expect("reload");
        assert_eq!(cfg, loaded);
        let previous = toml::to_string(&cfg)
            .unwrap()
            .replace("reduce_motion = false", "")
            .replace("word_wrap = false", "")
            .replace("inlay_hints = true", "");
        let previous = previous.split("[keyboard]").next().unwrap();
        assert_eq!(toml::from_str::<ForgeConfig>(previous).unwrap(), cfg);
    }

    #[test]
    fn preparing_settings_preserves_the_old_file_until_persist() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let initial = ForgeConfig::load_or_create(&path).unwrap();
        let changed = ForgeConfig {
            word_wrap: !initial.word_wrap,
            ..initial.clone()
        };
        let pending = changed.prepare_write(&path, None).unwrap();
        assert_eq!(ForgeConfig::load_or_create(&path).unwrap(), initial);
        drop(pending);
        assert_eq!(dir.path().read_dir().unwrap().count(), 1);
        changed.save(&path).unwrap();
        assert_eq!(ForgeConfig::load_or_create(&path).unwrap(), changed);
        assert_eq!(dir.path().read_dir().unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn settings_save_follows_config_symlinks_and_preserves_permissions() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("user.toml");
        let path = dir.path().join("config.toml");
        let initial = ForgeConfig::load_or_create(&target).unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o640)).unwrap();
        symlink("user.toml", &path).unwrap();
        let changed = ForgeConfig {
            glass_mode: !initial.glass_mode,
            ..initial
        };
        changed.save(&path).unwrap();
        assert_eq!(fs::read_link(&path).unwrap(), Path::new("user.toml"));
        assert_eq!(ForgeConfig::load_or_create(&target).unwrap(), changed);
        assert_eq!(
            fs::metadata(&target).unwrap().permissions().mode() & 0o777,
            0o640
        );
    }
}
