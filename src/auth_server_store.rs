use std::fs;
use std::path::PathBuf;

use log::warn;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::discovery::AuthServerMetadata;
use crate::fsutil::write_private_atomic;

#[derive(Serialize, Deserialize)]
struct Entry {
    auth_server: String,
    metadata: AuthServerMetadata,
}

pub struct AuthServerStore {
    dir: PathBuf,
}

impl AuthServerStore {
    pub fn new(dir: PathBuf) -> AuthServerStore {
        AuthServerStore { dir }
    }

    fn file(&self, auth_server: &str) -> PathBuf {
        let digest = Sha256::digest(auth_server.as_bytes());
        let hex: String = digest.iter().map(|b| format!("{:02x}", b)).collect();
        self.dir.join(format!("{}.json", hex))
    }

    pub fn load(&self, auth_server: &str) -> Option<AuthServerMetadata> {
        let file = self.file(auth_server);
        let text = fs::read_to_string(&file).ok()?;
        match serde_json::from_str::<Entry>(&text) {
            Ok(entry) if entry.auth_server == auth_server => Some(entry.metadata),
            Ok(_) => {
                warn!(
                    "ignore the metadata cache of another server: {}",
                    file.display()
                );
                None
            }
            Err(e) => {
                warn!("can not read the metadata cache {}: {}", file.display(), e);
                None
            }
        }
    }

    pub fn remove(&self, auth_server: &str) {
        let file = self.file(auth_server);
        if let Err(e) = fs::remove_file(&file)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            warn!(
                "can not remove the metadata cache {}: {}",
                file.display(),
                e
            );
        }
    }

    pub fn save(&self, auth_server: &str, metadata: &AuthServerMetadata) -> Result<(), String> {
        let entry = Entry {
            auth_server: auth_server.to_string(),
            metadata: metadata.clone(),
        };
        let json = serde_json::to_string_pretty(&entry).map_err(|e| e.to_string())?;
        write_private_atomic(&self.file(auth_server), &json)
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::test_support::TempDir;

    fn temp_store(name: &str) -> (AuthServerStore, TempDir) {
        let dir = TempDir::new(name);
        (AuthServerStore::new(dir.path().to_path_buf()), dir)
    }

    fn metadata(issuer: &str) -> AuthServerMetadata {
        AuthServerMetadata {
            issuer: issuer.to_string(),
            authorization_endpoint: None,
            token_endpoint: Some(format!("{}/token", issuer)),
            registration_endpoint: None,
            grant_types_supported: None,
            code_challenge_methods_supported: None,
            scopes_supported: None,
            token_endpoint_auth_methods_supported: None,
        }
    }

    #[test]
    fn save_then_load_round_trips() {
        let (store, _dir) = temp_store("roundtrip");
        let m = metadata("https://idp.example.com/realms/a");
        store.save("https://idp.example.com/realms/a", &m).unwrap();
        assert_eq!(store.load("https://idp.example.com/realms/a"), Some(m));
        assert_eq!(store.load("https://idp.example.com/realms/b"), None);
    }

    #[test]
    fn file_names_do_not_depend_on_url_characters() {
        let store = AuthServerStore::new(PathBuf::from("/state/auth_servers"));
        let file = store.file("https://idp.example.com/../../etc/passwd?x=1#y");
        assert_eq!(
            file.parent(),
            Some(std::path::Path::new("/state/auth_servers"))
        );
        let name = file.file_name().unwrap().to_str().unwrap();
        let hash = name.strip_suffix(".json").unwrap();
        assert_eq!(hash.len(), 64);
        assert!(hash.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn a_broken_or_foreign_cache_file_is_ignored() {
        let (store, dir) = temp_store("broken");
        let server = "https://idp.example.com";
        fs::create_dir_all(dir.path()).unwrap();
        fs::write(store.file(server), "not json").unwrap();
        assert_eq!(store.load(server), None);

        store
            .save(
                "https://other.example.com",
                &metadata("https://other.example.com"),
            )
            .unwrap();
        fs::copy(store.file("https://other.example.com"), store.file(server)).unwrap();
        assert_eq!(store.load(server), None);
    }
}
