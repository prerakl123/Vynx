//! Where our own files are, following the habits of each system.

use crate::NAME;
use std::{
    env,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug)]
pub struct Paths {
    /// Files people write: settings, shortcuts and themes.
    config: PathBuf,
    /// Can be deleted at any time.
    cache: PathBuf,
    /// What the editor remembers: unsaved work, workspaces, trusted projects.
    state: PathBuf,
}

impl Paths {
    pub fn usual() -> Option<Self> {
        let folder = |name: &str| env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        let name = NAME.to_lowercase();
        Some(if cfg!(windows) {
            let local = folder("LOCALAPPDATA")?.join(&name);
            let config = folder("APPDATA").map_or_else(|| local.clone(), |f| f.join(&name));
            Self { config, cache: local.join("cache"), state: local }
        } else if cfg!(target_os = "macos") {
            let library = folder("HOME")?.join("Library");
            let support = library.join("Application Support").join(&name);
            Self { config: support.clone(), cache: library.join("Caches").join(&name), state: support }
        } else {
            // The standard says to ignore relative paths here.
            let base = |set: &str, usual: &str| {
                let set = folder(set).filter(|f| f.is_absolute());
                Some(set.or_else(|| Some(folder("HOME")?.join(usual)))?.join(&name))
            };
            Self {
                config: base("XDG_CONFIG_HOME", ".config")?,
                cache: base("XDG_CACHE_HOME", ".cache")?,
                state: base("XDG_STATE_HOME", ".local/state")?,
            }
        })
    }

    /// Everything in one folder, for tests.
    pub fn inside(folder: &Path) -> Self {
        Self { config: folder.into(), cache: folder.join("cache"), state: folder.join("state") }
    }

    pub fn settings(&self) -> PathBuf {
        self.config.join("settings.toml")
    }

    /// Kept apart from the user's file, which may be shared between machines.
    pub fn machine(&self) -> PathBuf {
        self.config.join("machine.toml")
    }

    pub fn keys(&self) -> PathBuf {
        self.config.join("keys.toml")
    }

    pub fn themes(&self) -> PathBuf {
        self.config.join("themes")
    }

    pub fn recovery(&self) -> PathBuf {
        self.state.join("recovery")
    }

    pub fn trusted(&self) -> PathBuf {
        self.state.join("trusted")
    }

    /// Commands chosen most often.
    pub fn used_commands(&self) -> PathBuf {
        self.state.join("used-commands")
    }

    pub fn used_files(&self, project: &Path) -> PathBuf {
        self.state.join("used-files").join(id(project))
    }

    pub fn workspace(&self, project: &Path) -> PathBuf {
        self.state.join("workspaces").join(id(project))
    }

    pub fn settings_cache(&self, project: Option<&Path>) -> PathBuf {
        self.cache.join(format!("settings-{}", project.map_or("none".into(), id)))
    }

    pub fn keys_cache(&self) -> PathBuf {
        self.cache.join("keys")
    }

    /// Display language packs.
    pub fn languages(&self) -> PathBuf {
        self.config.join("languages")
    }

    pub fn language_cache(&self) -> PathBuf {
        self.cache.join("language")
    }

    pub fn theme_cache(&self) -> PathBuf {
        self.cache.join("theme")
    }
}

/// The settings a project brings along.
pub fn project_settings(project: &Path) -> PathBuf {
    project.join(format!(".{}", NAME.to_lowercase())).join("settings.toml")
}

/// A file name for a project: a hash (FNV-1a) that stays the same in every version.
fn id(project: &Path) -> String {
    let bytes = project.as_os_str().as_encoded_bytes();
    let mix = |hash: u64, b: &u8| (hash ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3);
    format!("{:016x}", bytes.iter().fold(0xcbf2_9ce4_8422_2325, mix))
}
