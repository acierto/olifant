use crate::error::StoreError;
use crate::profile::Profile;
use crate::secrets::SecretStore;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const SCHEMA_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct FileFormat {
    schema: u32,
    #[serde(default, rename = "profile")]
    profiles: Vec<Profile>,
}

/// Profiles in a plain TOML file. Passwords are never written here; they go
/// to the [`SecretStore`].
pub struct ProfileStore {
    path: PathBuf,
    secrets: Arc<dyn SecretStore>,
    profiles: Vec<Profile>,
}

/// Default location: `<OS config dir>/olifant/profiles.toml`.
///
/// Debug builds honour `OLIFANT_PROFILES` (a file path) so manual and
/// automated runs never touch the real profile file.
pub fn default_profiles_path() -> Option<PathBuf> {
    if cfg!(debug_assertions)
        && let Some(p) = std::env::var_os("OLIFANT_PROFILES")
    {
        return Some(PathBuf::from(p));
    }
    directories::ProjectDirs::from("", "", "olifant").map(|d| d.config_dir().join("profiles.toml"))
}

impl ProfileStore {
    /// Open the store, reading the file if it exists.
    pub fn open(path: impl Into<PathBuf>, secrets: Arc<dyn SecretStore>) -> Result<Self, StoreError> {
        let path = path.into();
        let profiles = match std::fs::read_to_string(&path) {
            Ok(text) => {
                let f: FileFormat =
                    toml::from_str(&text).map_err(|e| StoreError::Parse(e.to_string()))?;
                if f.schema > SCHEMA_VERSION {
                    return Err(StoreError::NewerSchema(f.schema));
                }
                f.profiles
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e.into()),
        };
        Ok(Self { path, secrets, profiles })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn list(&self) -> &[Profile] {
        &self.profiles
    }

    pub fn get(&self, id: &str) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.id == id)
    }

    fn check_name(&self, name: &str, except_id: Option<&str>) -> Result<(), StoreError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(StoreError::EmptyName);
        }
        let taken = self
            .profiles
            .iter()
            .any(|p| p.name.eq_ignore_ascii_case(name) && Some(p.id.as_str()) != except_id);
        if taken {
            return Err(StoreError::DuplicateName(name.to_string()));
        }
        Ok(())
    }

    /// Add a new profile. `password` is stored in the keychain only when the
    /// profile has `remember_password` set.
    pub fn create(&mut self, mut profile: Profile, password: Option<&str>) -> Result<(), StoreError> {
        self.check_name(&profile.name, None)?;
        self.save_password(&mut profile, password)?;
        self.profiles.push(profile);
        self.write()
    }

    /// Replace a profile with the same id. `password` of `None` leaves the
    /// stored password alone; turning off `remember_password` deletes it.
    pub fn update(&mut self, mut profile: Profile, password: Option<&str>) -> Result<(), StoreError> {
        self.check_name(&profile.name, Some(&profile.id))?;
        let idx = self
            .profiles
            .iter()
            .position(|p| p.id == profile.id)
            .ok_or_else(|| StoreError::NotFound(profile.id.clone()))?;
        if profile.remember_password {
            self.save_password(&mut profile, password)?;
        } else {
            self.forget(&profile.id)?;
        }
        self.profiles[idx] = profile;
        self.write()
    }

    /// Copy a profile under a new unique name, including its stored password.
    pub fn duplicate(&mut self, id: &str) -> Result<Profile, StoreError> {
        let src = self.get(id).cloned().ok_or_else(|| StoreError::NotFound(id.into()))?;
        let mut name = format!("{} copy", src.name);
        let mut n = 2;
        while self.check_name(&name, None).is_err() {
            name = format!("{} copy {n}", src.name);
            n += 1;
        }
        let mut copy = src.clone();
        copy.id = uuid::Uuid::new_v4().to_string();
        copy.name = name;
        let pw = if copy.remember_password { self.secrets.get(&src.id)? } else { None };
        self.save_password(&mut copy, pw.as_deref())?;
        self.profiles.push(copy.clone());
        self.write()?;
        Ok(copy)
    }

    /// Delete a profile and its stored password.
    pub fn delete(&mut self, id: &str) -> Result<(), StoreError> {
        let idx = self
            .profiles
            .iter()
            .position(|p| p.id == id)
            .ok_or_else(|| StoreError::NotFound(id.into()))?;
        self.forget(id)?;
        self.profiles.remove(idx);
        self.write()
    }

    /// The remembered password for a profile, if any.
    pub fn password(&self, id: &str) -> Result<Option<String>, StoreError> {
        self.secrets.get(id)
    }

    /// Store the password if the profile asks for it. With no keychain on
    /// the system nothing is stored and the profile stops asking to remember.
    fn save_password(&self, profile: &mut Profile, password: Option<&str>) -> Result<(), StoreError> {
        if profile.remember_password
            && let Some(pw) = password
        {
            match self.secrets.set(&profile.id, pw) {
                Ok(()) => {}
                Err(StoreError::KeychainUnavailable) => profile.remember_password = false,
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    fn forget(&self, id: &str) -> Result<(), StoreError> {
        match self.secrets.delete(id) {
            Ok(()) | Err(StoreError::KeychainUnavailable) => Ok(()),
            Err(e) => Err(e),
        }
    }

    fn write(&self) -> Result<(), StoreError> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = toml::to_string_pretty(&FileFormat {
            schema: SCHEMA_VERSION,
            profiles: self.profiles.clone(),
        })
        .map_err(|e| StoreError::Parse(e.to_string()))?;
        // Write to a temp file in the same directory and rename, so a crash
        // never leaves a half-written profile file.
        let tmp = self.path.with_extension("toml.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, &self.path)?;
        Ok(())
    }
}
