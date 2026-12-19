use crate::error::StoreError;
use std::collections::HashMap;
use std::sync::Mutex;

/// Where passwords live. The production implementation is the OS keychain.
pub trait SecretStore: Send + Sync {
    fn get(&self, profile_id: &str) -> Result<Option<String>, StoreError>;
    fn set(&self, profile_id: &str, password: &str) -> Result<(), StoreError>;
    /// Deleting a password that does not exist is not an error.
    fn delete(&self, profile_id: &str) -> Result<(), StoreError>;
}

const SERVICE: &str = "olifant";

/// macOS Keychain, Windows Credential Manager, or the Secret Service on Linux.
#[derive(Default)]
pub struct KeychainStore;

impl KeychainStore {
    fn entry(id: &str) -> Result<keyring::Entry, StoreError> {
        keyring::Entry::new(SERVICE, id).map_err(map_err)
    }
}

fn map_err(e: keyring::Error) -> StoreError {
    match e {
        keyring::Error::NoStorageAccess(_) | keyring::Error::PlatformFailure(_) => {
            StoreError::KeychainUnavailable
        }
        other => StoreError::Keychain(other.to_string()),
    }
}

/// Debug builds on macOS talk to the keychain through `/usr/bin/security`. Every rebuild is a
/// "new" app to the keychain, which would ask for the login password again and again; the
/// `security` tool is already trusted by the entries and never asks. Release builds use the
/// keychain API directly.
#[cfg(all(debug_assertions, target_os = "macos"))]
mod dev_mac {
    use super::{SERVICE, StoreError};
    use std::process::Command;

    pub fn get(id: &str) -> Result<Option<String>, StoreError> {
        let out = Command::new("/usr/bin/security")
            .args(["find-generic-password", "-s", SERVICE, "-a", id, "-w"])
            .output()
            .map_err(|_| StoreError::KeychainUnavailable)?;
        if out.status.success() {
            Ok(Some(String::from_utf8_lossy(&out.stdout).trim_end_matches('\n').to_string()))
        } else {
            Ok(None)
        }
    }

    pub fn set(id: &str, password: &str) -> Result<(), StoreError> {
        let st = Command::new("/usr/bin/security")
            .args(["add-generic-password", "-U", "-s", SERVICE, "-a", id, "-w", password])
            .status()
            .map_err(|_| StoreError::KeychainUnavailable)?;
        if st.success() { Ok(()) } else { Err(StoreError::KeychainUnavailable) }
    }

    pub fn delete(id: &str) -> Result<(), StoreError> {
        let _ = Command::new("/usr/bin/security").args(["delete-generic-password", "-s", SERVICE, "-a", id]).status();
        Ok(())
    }
}

impl SecretStore for KeychainStore {
    fn get(&self, id: &str) -> Result<Option<String>, StoreError> {
        #[cfg(all(debug_assertions, target_os = "macos"))]
        return dev_mac::get(id);
        #[allow(unreachable_code)]
        match Self::entry(id)?.get_password() {
            Ok(p) => Ok(Some(p)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(map_err(e)),
        }
    }

    fn set(&self, id: &str, password: &str) -> Result<(), StoreError> {
        #[cfg(all(debug_assertions, target_os = "macos"))]
        return dev_mac::set(id, password);
        #[allow(unreachable_code)]
        Self::entry(id)?.set_password(password).map_err(map_err)
    }

    fn delete(&self, id: &str) -> Result<(), StoreError> {
        #[cfg(all(debug_assertions, target_os = "macos"))]
        return dev_mac::delete(id);
        #[allow(unreachable_code)]
        match Self::entry(id)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(map_err(e)),
        }
    }
}

/// In-memory store for tests and for systems without a keychain.
#[derive(Default)]
pub struct MemoryStore(Mutex<HashMap<String, String>>);

impl SecretStore for MemoryStore {
    fn get(&self, id: &str) -> Result<Option<String>, StoreError> {
        Ok(self.0.lock().unwrap().get(id).cloned())
    }
    fn set(&self, id: &str, password: &str) -> Result<(), StoreError> {
        self.0.lock().unwrap().insert(id.into(), password.into());
        Ok(())
    }
    fn delete(&self, id: &str) -> Result<(), StoreError> {
        self.0.lock().unwrap().remove(id);
        Ok(())
    }
}

/// A store that always fails as "no keychain": models a Linux box with no
/// Secret Service. The caller then asks for the password at connect time.
#[derive(Default)]
pub struct UnavailableStore;

impl SecretStore for UnavailableStore {
    fn get(&self, _: &str) -> Result<Option<String>, StoreError> {
        Err(StoreError::KeychainUnavailable)
    }
    fn set(&self, _: &str, _: &str) -> Result<(), StoreError> {
        Err(StoreError::KeychainUnavailable)
    }
    fn delete(&self, _: &str) -> Result<(), StoreError> {
        Err(StoreError::KeychainUnavailable)
    }
}

/// Resolve the password for a connect attempt.
///
/// Order: a password typed by the user, then the keychain. If the keychain is
/// unavailable, returns `Ok(None)` so the UI asks; nothing is stored.
pub fn resolve_password(
    store: &dyn SecretStore,
    profile_id: &str,
    remember: bool,
    typed: Option<String>,
) -> Result<Option<String>, StoreError> {
    if typed.is_some() {
        return Ok(typed);
    }
    if !remember {
        return Ok(None);
    }
    match store.get(profile_id) {
        Ok(p) => Ok(p),
        Err(StoreError::KeychainUnavailable) => Ok(None),
        Err(e) => Err(e),
    }
}
