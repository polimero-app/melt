use std::{
    io::Write,
    path::{Path, PathBuf},
};

#[cfg(not(target_os = "android"))]
use keyring::Entry;
use sha2::{Digest, Sha256};
use thiserror::Error;

pub const SERVICE: &str = "melt";

#[derive(Debug, Error, Eq, PartialEq)]
pub enum SecretError {
    #[error("secret not found")]
    NotFound,
    #[error("keychain operation failed: {0}")]
    Unavailable(String),
}

pub trait SecretStore {
    fn get(&self, service: &str, account: &str) -> Result<String, SecretError>;
    fn set(&self, service: &str, account: &str, secret: &str) -> Result<(), SecretError>;
    fn delete(&self, service: &str, account: &str) -> Result<(), SecretError>;
}

/// The platform credential store: the OS keychain on desktop, and on Android
/// sealed files encrypted with a key Android Keystore holds (keyring's Android
/// build is an in-memory mock that loses every secret on exit).
#[derive(Debug, Default)]
pub struct SystemKeychain;

#[cfg(not(target_os = "android"))]
impl SecretStore for SystemKeychain {
    fn get(&self, service: &str, account: &str) -> Result<String, SecretError> {
        self.entry(service, account)?
            .get_password()
            .map_err(map_keyring_error)
    }

    fn set(&self, service: &str, account: &str, secret: &str) -> Result<(), SecretError> {
        self.entry(service, account)?
            .set_password(secret)
            .map_err(map_keyring_error)
    }

    fn delete(&self, service: &str, account: &str) -> Result<(), SecretError> {
        self.entry(service, account)?
            .delete_credential()
            .map_err(map_keyring_error)
    }
}

#[cfg(not(target_os = "android"))]
impl SystemKeychain {
    fn entry(&self, service: &str, account: &str) -> Result<Entry, SecretError> {
        Entry::new(service, account).map_err(map_keyring_error)
    }
}

#[cfg(target_os = "android")]
static SEALER: std::sync::OnceLock<Box<dyn Sealer>> = std::sync::OnceLock::new();

/// Installs the Android Keystore sealer once, at startup. Until then every
/// secret operation fails as unavailable rather than falling back to memory.
#[cfg(target_os = "android")]
pub fn set_sealer(sealer: Box<dyn Sealer>) -> bool {
    SEALER.set(sealer).is_ok()
}

#[cfg(target_os = "android")]
impl SystemKeychain {
    fn sealed(&self) -> Result<SealedFileStore<'static>, SecretError> {
        let sealer = SEALER.get().ok_or_else(|| {
            SecretError::Unavailable("Android Keystore is not initialised".into())
        })?;
        let dir = crate::config::config_dir()
            .map_err(|error| SecretError::Unavailable(error.to_string()))?;
        Ok(SealedFileStore::new(dir.join("secrets"), sealer.as_ref()))
    }
}

#[cfg(target_os = "android")]
impl SecretStore for SystemKeychain {
    fn get(&self, service: &str, account: &str) -> Result<String, SecretError> {
        self.sealed()?.get(service, account)
    }

    fn set(&self, service: &str, account: &str, secret: &str) -> Result<(), SecretError> {
        self.sealed()?.set(service, account, secret)
    }

    fn delete(&self, service: &str, account: &str) -> Result<(), SecretError> {
        self.sealed()?.delete(service, account)
    }
}

/// Encrypts with a key the platform keeps outside the process. Errors carry no
/// secret material.
pub trait Sealer: Send + Sync {
    fn seal(&self, aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, String>;
    fn open(&self, aad: &[u8], sealed: &[u8]) -> Result<Vec<u8>, String>;
}

/// One sealed file per secret in a private directory. Files are named by a hash
/// so account names stay off disk, and the service and account are the
/// authenticated data, so a file copied onto another account does not open.
pub struct SealedFileStore<'a> {
    dir: PathBuf,
    sealer: &'a dyn Sealer,
}

impl<'a> SealedFileStore<'a> {
    pub fn new(dir: PathBuf, sealer: &'a dyn Sealer) -> Self {
        Self { dir, sealer }
    }

    fn path(&self, service: &str, account: &str) -> PathBuf {
        let digest = Sha256::digest(Self::aad(service, account));
        let name: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        self.dir.join(name)
    }

    fn aad(service: &str, account: &str) -> Vec<u8> {
        [service.as_bytes(), b"\0", account.as_bytes()].concat()
    }
}

impl SecretStore for SealedFileStore<'_> {
    fn get(&self, service: &str, account: &str) -> Result<String, SecretError> {
        let sealed = std::fs::read(self.path(service, account)).map_err(io_error)?;
        let plaintext = self
            .sealer
            .open(&Self::aad(service, account), &sealed)
            .map_err(SecretError::Unavailable)?;
        String::from_utf8(plaintext)
            .map_err(|_| SecretError::Unavailable("stored secret is not UTF-8".into()))
    }

    fn set(&self, service: &str, account: &str, secret: &str) -> Result<(), SecretError> {
        let sealed = self
            .sealer
            .seal(&Self::aad(service, account), secret.as_bytes())
            .map_err(SecretError::Unavailable)?;
        create_private_dir(&self.dir).map_err(io_error)?;
        // tempfile creates 0600 files; the rename replaces the old secret atomically.
        let mut temp = tempfile::NamedTempFile::new_in(&self.dir).map_err(io_error)?;
        temp.write_all(&sealed).map_err(io_error)?;
        temp.as_file().sync_all().map_err(io_error)?;
        temp.persist(self.path(service, account))
            .map_err(|error| io_error(error.error))?;
        sync_dir(&self.dir);
        Ok(())
    }

    fn delete(&self, service: &str, account: &str) -> Result<(), SecretError> {
        std::fs::remove_file(self.path(service, account)).map_err(io_error)?;
        sync_dir(&self.dir);
        Ok(())
    }
}

fn io_error(error: std::io::Error) -> SecretError {
    match error.kind() {
        std::io::ErrorKind::NotFound => SecretError::NotFound,
        _ => SecretError::Unavailable(error.to_string()),
    }
}

fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    let _ = std::fs::File::open(dir).and_then(|dir| dir.sync_all());
    #[cfg(not(unix))]
    let _ = dir;
}

pub fn account(driver: &str, profile: &str, key: &str) -> String {
    format!("{driver}:{profile}:{key}")
}

#[cfg(not(target_os = "android"))]
fn map_keyring_error(error: keyring::Error) -> SecretError {
    match error {
        keyring::Error::NoEntry => SecretError::NotFound,
        other => SecretError::Unavailable(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_name_matches_the_existing_keychain_contract() {
        assert_eq!(
            account("bambu-lan", "garage-x1c", "access-code"),
            "bambu-lan:garage-x1c:access-code"
        );
    }

    // `keyring` silently compiles an in-memory mock store when no platform
    // backend feature is enabled: every write appears to succeed and every
    // secret is lost when the process exits. Guard the manifest so a dropped
    // feature cannot quietly take the credential store away again.
    #[test]
    fn keyring_enables_a_real_platform_backend_on_every_target() {
        let manifest = include_str!("../../../Cargo.toml");
        let entry = manifest
            .lines()
            .find(|line| line.starts_with("keyring "))
            .expect("workspace manifest pins keyring");
        for feature in ["apple-native", "windows-native", "sync-secret-service"] {
            assert!(
                entry.contains(feature),
                "keyring must enable {feature:?} or secrets fall back to the mock store: {entry}"
            );
        }
    }

    #[test]
    fn missing_secret_has_a_distinct_recovery_error() {
        assert_eq!(
            map_keyring_error(keyring::Error::NoEntry),
            SecretError::NotFound
        );
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::{
        collections::BTreeMap,
        sync::{
            Mutex,
            atomic::{AtomicBool, Ordering},
        },
    };

    use super::{Sealer, SecretError, SecretStore};

    /// Stands in for Android Keystore: reversible, tied to the account, and
    /// able to fail like a locked or wiped key.
    #[derive(Default)]
    pub(crate) struct TestSealer {
        pub(crate) broken: AtomicBool,
    }

    impl Sealer for TestSealer {
        fn seal(&self, aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, String> {
            if self.broken.load(Ordering::Relaxed) {
                return Err("key unavailable".into());
            }
            let mut sealed = aad.to_vec();
            sealed.push(0);
            sealed.extend(plaintext.iter().map(|byte| byte ^ 0x5a));
            Ok(sealed)
        }
        fn open(&self, aad: &[u8], sealed: &[u8]) -> Result<Vec<u8>, String> {
            if self.broken.load(Ordering::Relaxed) {
                return Err("key unavailable".into());
            }
            let body = sealed
                .strip_prefix(aad)
                .and_then(|rest| rest.strip_prefix(&[0]))
                .ok_or("authentication failed")?;
            Ok(body.iter().map(|byte| byte ^ 0x5a).collect())
        }
    }

    #[derive(Default)]
    pub(crate) struct MemoryStore(pub(crate) Mutex<BTreeMap<String, String>>);

    impl SecretStore for MemoryStore {
        fn get(&self, _: &str, account: &str) -> Result<String, SecretError> {
            self.0
                .lock()
                .unwrap()
                .get(account)
                .cloned()
                .ok_or(SecretError::NotFound)
        }
        fn set(&self, _: &str, account: &str, secret: &str) -> Result<(), SecretError> {
            self.0.lock().unwrap().insert(account.into(), secret.into());
            Ok(())
        }
        fn delete(&self, _: &str, account: &str) -> Result<(), SecretError> {
            self.0
                .lock()
                .unwrap()
                .remove(account)
                .map(|_| ())
                .ok_or(SecretError::NotFound)
        }
    }
}

#[cfg(test)]
mod sealed_tests {
    use std::sync::atomic::Ordering;

    use super::{test_support::TestSealer, *};

    fn files(dir: &std::path::Path) -> Vec<Vec<u8>> {
        std::fs::read_dir(dir)
            .map(|entries| {
                entries
                    .map(|entry| std::fs::read(entry.unwrap().path()).unwrap())
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn creates_replaces_and_deletes_sealed_secrets() {
        let dir = tempfile::tempdir().unwrap();
        let sealer = TestSealer::default();
        let store = SealedFileStore::new(dir.path().join("secrets"), &sealer);
        let account = account("bambu-lan", "garage", "access-code");

        assert_eq!(store.get(SERVICE, &account), Err(SecretError::NotFound));
        assert_eq!(store.delete(SERVICE, &account), Err(SecretError::NotFound));
        store.set(SERVICE, &account, "12345678").unwrap();
        assert_eq!(store.get(SERVICE, &account).unwrap(), "12345678");
        store.set(SERVICE, &account, "87654321").unwrap();
        assert_eq!(store.get(SERVICE, &account).unwrap(), "87654321");
        assert_eq!(files(&dir.path().join("secrets")).len(), 1);
        store.delete(SERVICE, &account).unwrap();
        assert_eq!(store.get(SERVICE, &account), Err(SecretError::NotFound));
        assert!(files(&dir.path().join("secrets")).is_empty());
    }

    #[test]
    fn keeps_plaintext_and_account_names_off_disk() {
        let dir = tempfile::tempdir().unwrap();
        let sealer = TestSealer::default();
        let store = SealedFileStore::new(dir.path().to_path_buf(), &sealer);
        store
            .set(SERVICE, "bambu-lan:garage:access-code", "s3cret-code")
            .unwrap();
        let name = std::fs::read_dir(dir.path())
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .file_name();
        assert!(!name.to_string_lossy().contains("garage"));
        for bytes in files(dir.path()) {
            assert!(!bytes.windows(11).any(|window| window == b"s3cret-code"));
        }
    }

    #[test]
    fn a_secret_moved_to_another_account_does_not_open() {
        let dir = tempfile::tempdir().unwrap();
        let sealer = TestSealer::default();
        let store = SealedFileStore::new(dir.path().to_path_buf(), &sealer);
        store.set(SERVICE, "a", "first").unwrap();
        store.set(SERVICE, "b", "second").unwrap();
        let (a, b) = (store.path(SERVICE, "a"), store.path(SERVICE, "b"));
        std::fs::copy(&a, &b).unwrap();
        assert!(matches!(
            store.get(SERVICE, "b"),
            Err(SecretError::Unavailable(_))
        ));
    }

    #[test]
    fn storage_and_key_failures_surface_as_unavailable() {
        let dir = tempfile::tempdir().unwrap();
        let blocker = dir.path().join("not-a-directory");
        std::fs::write(&blocker, b"").unwrap();
        let sealer = TestSealer::default();
        let store = SealedFileStore::new(blocker.join("secrets"), &sealer);
        assert!(matches!(
            store.set(SERVICE, "a", "secret"),
            Err(SecretError::Unavailable(_))
        ));

        let store = SealedFileStore::new(dir.path().join("secrets"), &sealer);
        store.set(SERVICE, "a", "secret").unwrap();
        sealer.broken.store(true, Ordering::Relaxed);
        assert!(matches!(
            store.get(SERVICE, "a"),
            Err(SecretError::Unavailable(_))
        ));
        assert!(matches!(
            store.set(SERVICE, "a", "replacement"),
            Err(SecretError::Unavailable(_))
        ));
        sealer.broken.store(false, Ordering::Relaxed);
        assert_eq!(store.get(SERVICE, "a").unwrap(), "secret");
    }
}
