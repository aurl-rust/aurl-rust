//! 認可サーバのメタデータのキャッシュ（`<dir>/<sha256(auth_server)>.json`）。
//!
//! 取得し直せる値なので、設定ではなく状態として扱う。消しても、次の `aurl init` か実行時の
//! ディスカバリで作り直される。ファイル名にはハッシュを使うので、URL の文字がパスに影響しない。

use std::fs;
use std::path::PathBuf;

use log::warn;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::discovery::AuthServerMetadata;
use crate::fsutil::write_private_atomic;

#[derive(Serialize, Deserialize)]
struct Entry {
    /// キャッシュのキー（ハッシュの衝突や、ファイルの取り違えを検出するために本体にも持つ）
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

    /// キャッシュがあれば返す。読めない・別の認可サーバのものなら、なかったことにする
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

    pub fn save(&self, auth_server: &str, metadata: &AuthServerMetadata) -> Result<(), String> {
        let entry = Entry {
            auth_server: auth_server.to_string(),
            metadata: metadata.clone(),
        };
        let json = serde_json::to_string_pretty(&entry).map_err(|e| e.to_string())?;
        write_private_atomic(&self.dir, &self.file(auth_server), &json)
    }
}

#[cfg(test)]
mod test {
    use super::*;

    // テストごとに一時ディレクトリを使い、本物の状態ディレクトリには書き込まない
    fn temp_store(name: &str) -> (AuthServerStore, PathBuf) {
        let mut dir = std::env::temp_dir();
        dir.push(format!(
            "aurl-auth-server-test-{}-{}",
            std::process::id(),
            name
        ));
        let _ = fs::remove_dir_all(&dir);
        (AuthServerStore::new(dir.clone()), dir)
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
        let (store, dir) = temp_store("roundtrip");
        let m = metadata("https://idp.example.com/realms/a");
        store.save("https://idp.example.com/realms/a", &m).unwrap();
        assert_eq!(store.load("https://idp.example.com/realms/a"), Some(m));
        assert_eq!(store.load("https://idp.example.com/realms/b"), None);
        let _ = fs::remove_dir_all(dir);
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
        fs::create_dir_all(&dir).unwrap();
        fs::write(store.file(server), "not json").unwrap();
        assert_eq!(store.load(server), None);

        // 別の認可サーバのキャッシュを、このキーのファイル名で置かれても使わない
        store
            .save(
                "https://other.example.com",
                &metadata("https://other.example.com"),
            )
            .unwrap();
        fs::copy(store.file("https://other.example.com"), store.file(server)).unwrap();
        assert_eq!(store.load(server), None);
        let _ = fs::remove_dir_all(dir);
    }
}
