//! Where the keys to the services are kept: the ones to the models the
//! assistant asks, and what lets the app into the user's Feishu.
//!
//! They are in files of their own beside the settings, which only the user
//! may read: the settings can then be shown, copied and shared without a key
//! in them. The system's keychain would guard them better, and is where
//! they belong once the app is signed with an identity that stays the same
//! from one build to the next. Signed ad hoc as it is now, every build is a
//! stranger to the keychain, which would ask for the login password each
//! time a new one reads a key.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

/// The file the keys to the models are in.
const FILE_NAME: &str = "ai-keys.json";

/// The keys the user gave, each under the address of the service it is for,
/// or under whatever else it is called.
#[derive(Debug)]
pub struct KeyStore {
    path: PathBuf,
    keys: BTreeMap<String, String>,
}

impl KeyStore {
    /// Reads the keys to the models kept in `directory`. A file that is
    /// missing or cannot be read means there are none yet.
    pub fn open(directory: &Path) -> Self {
        Self::open_file(directory, FILE_NAME)
    }

    /// Reads the keys kept in the file called `name` in `directory`: a file
    /// of its own for what belongs together, so that two stores never
    /// write over what the other keeps.
    pub fn open_file(directory: &Path, name: &str) -> Self {
        let path = directory.join(name);
        let keys = std::fs::read_to_string(&path)
            .ok()
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default();
        Self { path, keys }
    }

    /// The key for the service at `base_url`.
    pub fn get(&self, base_url: &str) -> Option<&str> {
        self.keys.get(&service(base_url)).map(String::as_str)
    }

    /// Keeps `key` for the service at `base_url`, or forgets the one kept
    /// when `key` is empty.
    pub fn set(&mut self, base_url: &str, key: &str) -> std::io::Result<()> {
        let (service, key) = (service(base_url), key.trim());
        let changed = if key.is_empty() {
            self.keys.remove(&service).is_some()
        } else {
            self.keys.insert(service, key.to_string()).as_deref() != Some(key)
        };
        if changed { self.write() } else { Ok(()) }
    }

    /// Forgets every key kept here, and the file with them.
    pub fn clear(&mut self) -> std::io::Result<()> {
        self.keys.clear();
        self.write()
    }

    fn write(&self) -> std::io::Result<()> {
        if self.keys.is_empty() {
            return match std::fs::remove_file(&self.path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            };
        }
        if let Some(directory) = self.path.parent() {
            std::fs::create_dir_all(directory)?;
        }
        let json = serde_json::to_string_pretty(&self.keys).map_err(std::io::Error::other)?;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            // Closed to everyone else from the moment it exists.
            options.mode(0o600);
        }
        let mut file = options.open(&self.path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            // A file from before, however it came to be more open.
            file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
        std::io::Write::write_all(&mut file, json.as_bytes())
    }
}

/// An address as keys are filed under it: the same however it was typed.
fn service(base_url: &str) -> String {
    base_url.trim().trim_end_matches('/').to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let directory =
            std::env::temp_dir().join(format!("fasttext-keys-{name}-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&directory);
        directory
    }

    #[test]
    fn keys_are_kept_by_service_and_come_back() {
        let directory = scratch("kept");
        let mut store = KeyStore::open(&directory);
        assert_eq!(store.get("https://api.deepseek.com/v1"), None);

        store
            .set("https://api.deepseek.com/v1", " sk-deep ")
            .unwrap();
        store.set("https://api.openai.com/v1/", "sk-open").unwrap();

        let reopened = KeyStore::open(&directory);
        assert_eq!(
            reopened.get("https://api.deepseek.com/v1/"),
            Some("sk-deep")
        );
        assert_eq!(reopened.get("HTTPS://API.OPENAI.COM/v1"), Some("sk-open"));
        assert_eq!(reopened.get("https://api.moonshot.cn/v1"), None);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_key_cleared_is_forgotten_and_the_last_one_takes_the_file_along() {
        let directory = scratch("cleared");
        let mut store = KeyStore::open(&directory);
        store.set("https://a.example/v1", "one").unwrap();
        store.set("https://b.example/v1", "two").unwrap();

        store.set("https://a.example/v1", "").unwrap();
        assert_eq!(KeyStore::open(&directory).get("https://a.example/v1"), None);
        assert_eq!(
            KeyStore::open(&directory).get("https://b.example/v1"),
            Some("two")
        );

        store.set("https://b.example/v1", "  ").unwrap();
        assert!(!directory.join(FILE_NAME).exists());
        // Clearing what is not there is not an error.
        store.set("https://b.example/v1", "").unwrap();
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_file_of_another_name_keeps_its_own() {
        let directory = scratch("named");
        let mut models = KeyStore::open(&directory);
        let mut feishu = KeyStore::open_file(&directory, "feishu-keys.json");
        models.set("https://a.example/v1", "one").unwrap();
        feishu.set("app-secret", "two").unwrap();
        // Each writes all it holds, and neither holds the other's.
        models.set("https://b.example/v1", "three").unwrap();

        assert_eq!(
            KeyStore::open_file(&directory, "feishu-keys.json").get("app-secret"),
            Some("two")
        );
        assert_eq!(KeyStore::open(&directory).get("app-secret"), None);
        assert_eq!(
            KeyStore::open(&directory).get("https://a.example/v1"),
            Some("one")
        );
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn the_file_is_closed_to_everyone_but_the_user() {
        use std::os::unix::fs::PermissionsExt as _;

        let directory = scratch("closed");
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join(FILE_NAME);
        // One that was left open to all is closed when next written.
        std::fs::write(&path, "{}").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();

        let mut store = KeyStore::open(&directory);
        store.set("https://a.example/v1", "secret").unwrap();

        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        std::fs::remove_dir_all(directory).unwrap();
    }
}
