use capeit_core::profile::ProfileSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use tracing::{debug, info, warn};

pub const DEFAULT_PROFILES_PATH: &str = "/etc/capeit/profiles.toml";

/// Persistent storage manager for hardware power profiles.
#[derive(Debug, Clone)]
pub struct ProfileStore {
    path: PathBuf,
}

impl Default for ProfileStore {
    fn default() -> Self {
        let env_path = std::env::var("CAPEIT_PROFILES_PATH")
            .unwrap_or_else(|_| DEFAULT_PROFILES_PATH.to_string());
        Self::new(env_path)
    }
}

impl ProfileStore {
    /// Creates a new profile store targeting the specified file path.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// Target filesystem path of the profile configuration.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Loads the `ProfileSet` from disk.
    /// If the configuration file is missing, automatically generates the five
    /// standard baseline profiles, atomically saves them to disk, and returns them.
    pub fn load_or_create(&self) -> anyhow::Result<ProfileSet> {
        if self.path.exists() {
            match self.load() {
                Ok(profiles) => {
                    info!("Loaded profile configuration from {:?}", self.path);
                    return Ok(profiles);
                }
                Err(err) => {
                    warn!(
                        "Failed to parse profile configuration at {:?}: {err}. Regenerating baseline profiles.",
                        self.path
                    );
                }
            }
        }

        info!(
            "Profile file {:?} does not exist; initializing standard baseline profiles",
            self.path
        );
        let standard = ProfileSet::standard_profiles();
        self.save(&standard)?;
        Ok(standard)
    }

    /// Loads and parses the `ProfileSet` from disk.
    pub fn load(&self) -> anyhow::Result<ProfileSet> {
        let content = fs::read_to_string(&self.path)?;
        let profiles: ProfileSet = toml::from_str(&content)?;
        Ok(profiles)
    }

    /// Atomically persists the `ProfileSet` to disk using a temporary file and rename.
    pub fn save(&self, profile_set: &ProfileSet) -> anyhow::Result<()> {
        let toml_str = toml::to_string_pretty(profile_set)?;

        // Ensure parent directory exists
        if let Some(parent) = self.path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }

        // Create NamedTempFile in the same directory as destination to ensure same filesystem for atomic rename
        let parent_dir = self.path.parent().unwrap_or_else(|| Path::new("."));
        let mut temp_file = tempfile::NamedTempFile::new_in(parent_dir)?;

        temp_file.write_all(toml_str.as_bytes())?;
        temp_file.flush()?;
        temp_file.as_file().sync_all()?;

        // Persist atomically renames the temporary file to target path
        temp_file.persist(&self.path).map_err(|e| e.error)?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&self.path, fs::Permissions::from_mode(0o644));
        }

        debug!("Atomically saved profile configuration to {:?}", self.path);
        Ok(())
    }
}
