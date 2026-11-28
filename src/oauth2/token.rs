use std::fmt::{Debug, Display};
use std::fs;
use std::fs::File;
use std::io::BufReader;
use std::path::PathBuf;
use std::time::SystemTime;

use log::{debug, warn};
use serde::{Deserialize, Serialize};

use crate::fsutil::write_private_atomic;

#[derive(Deserialize, Serialize)]
pub struct AccessToken {
    pub access_token: String,
    token_type: String,
    refresh_token: Option<String>,
    expires_in: u64,
    scope: Option<String>,
    id_token: Option<String>,
    ttl: Option<u64>,
}

impl Debug for AccessToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        Display::fmt(self, f)
    }
}

impl Display for AccessToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "AccessToken {{ token_type: {}, expires_in: {}, scope: {:?} }}",
            self.token_type, self.expires_in, self.scope
        )
    }
}

impl AccessToken {
    fn is_valid_at(&self, now: u64) -> bool {
        self.ttl.map(|ttl| ttl > now).unwrap_or(false)
    }
}

#[derive(Debug)]
pub enum CacheError {
    Io(String),
}

impl Display for CacheError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CacheError::Io(s) => write!(f, "{}", s),
        }
    }
}

#[derive(Deserialize)]
struct StoredToken {
    fingerprint: Option<String>,
    #[serde(flatten)]
    token: AccessToken,
}

#[derive(Serialize)]
struct StoredTokenRef<'a> {
    fingerprint: &'a str,
    #[serde(flatten)]
    token: &'a AccessToken,
}

pub struct TokenCache {
    dir: PathBuf,
}

impl TokenCache {
    pub fn new(dir: PathBuf) -> TokenCache {
        TokenCache { dir }
    }

    // `Path::set_extension` は最後のドット以降を置き換えるので、`dev.prod` が `dev.json` になる
    fn file(&self, profile: &str) -> PathBuf {
        self.dir.join(format!("{}.json", profile))
    }

    pub fn load(&self, profile: &str, fingerprint: &str) -> Option<AccessToken> {
        let file = File::open(self.file(profile)).ok()?;
        match serde_json::from_reader::<_, StoredToken>(BufReader::new(file)) {
            Ok(stored) if stored.fingerprint.as_deref() != Some(fingerprint) => {
                debug!("cache was made for another configuration: {}", profile);
                None
            }
            Ok(stored) if stored.token.is_valid_at(now()) => {
                debug!("cache is valid. use cache!");
                Some(stored.token)
            }
            Ok(_) => {
                debug!("cache is expired: {}", profile);
                None
            }
            Err(e) => {
                warn!("can not read cache file: {}: {}", profile, e);
                None
            }
        }
    }

    pub fn save(
        &self,
        profile: &str,
        fingerprint: &str,
        token: &mut AccessToken,
    ) -> Result<(), CacheError> {
        if token.ttl.is_none() {
            token.ttl = Some(expires_at(now(), token.expires_in));
        }
        let json = serde_json::to_string(&StoredTokenRef { fingerprint, token })
            .map_err(|e| CacheError::Io(e.to_string()))?;
        write_private_atomic(&self.file(profile), &json).map_err(CacheError::Io)
    }

    pub fn remove(&self, profile: &str) {
        if let Err(e) = fs::remove_file(self.file(profile)) {
            warn!("can not remove cache: {}", e);
        }
    }
}

fn expires_at(now: u64, expires_in: u64) -> u64 {
    now.saturating_add(expires_in)
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::test_support::TempDir;

    fn temp_cache(name: &str) -> (TokenCache, TempDir) {
        let dir = TempDir::new(name);
        (TokenCache::new(dir.path().to_path_buf()), dir)
    }

    fn token(expires_in: u64) -> AccessToken {
        AccessToken {
            access_token: "aaaaaa".to_string(),
            token_type: "bearer".to_string(),
            refresh_token: None,
            expires_in,
            scope: Some("root".to_string()),
            id_token: None,
            ttl: None,
        }
    }

    #[test]
    fn profiles_with_dots_in_their_names_do_not_share_a_cache_file() {
        let cache = TokenCache::new(PathBuf::from("/tmp/aurl-token"));
        assert_eq!(
            cache.file("dev.prod"),
            PathBuf::from("/tmp/aurl-token/dev.prod.json")
        );
        assert_ne!(cache.file("dev"), cache.file("dev.prod"));
        assert_ne!(cache.file("dev.prod"), cache.file("dev.staging"));
    }

    #[cfg(unix)]
    #[test]
    fn saved_tokens_are_readable_only_by_the_owner() {
        use std::os::unix::fs::PermissionsExt;
        let (cache, _dir) = temp_cache("private");
        let mut t = token(3600);
        cache.save("p", "fp", &mut t).unwrap();
        let mode = fs::metadata(cache.file("p")).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        cache.remove("p");
    }

    #[test]
    fn cache_file_is_profile_json_under_dir() {
        let cache = TokenCache::new(PathBuf::from("/tmp/aurl-token"));
        assert_eq!(
            cache.file("test"),
            PathBuf::from("/tmp/aurl-token/test.json")
        );
    }

    #[test]
    fn save_then_load_valid_token() {
        let (cache, _dir) = temp_cache("valid");
        let mut t = token(3600);
        cache.save("p", "fp", &mut t).unwrap();
        assert!(t.ttl.is_some());
        assert_eq!(cache.load("p", "fp").unwrap().access_token, "aaaaaa");
        cache.remove("p");
        assert!(cache.load("p", "fp").is_none());
    }

    #[test]
    fn expired_token_is_not_loaded() {
        let (cache, _dir) = temp_cache("expired");
        let mut t = token(3600);
        t.ttl = Some(now() - 1);
        cache.save("p", "fp", &mut t).unwrap();
        assert!(cache.load("p", "fp").is_none());
        cache.remove("p");
    }

    #[test]
    fn missing_or_broken_cache_is_none() {
        let (cache, _dir) = temp_cache("broken");
        assert!(cache.load("nothing", "fp").is_none());
        fs::create_dir_all(&cache.dir).unwrap();
        fs::write(cache.file("broken"), "not json").unwrap();
        assert!(cache.load("broken", "fp").is_none());
        cache.remove("broken");
    }

    #[test]
    fn huge_expires_in_does_not_overflow() {
        assert_eq!(expires_at(10, u64::MAX), u64::MAX);
        let (cache, _dir) = temp_cache("huge");
        let mut t = token(u64::MAX);
        cache.save("p", "fp", &mut t).unwrap();
        assert!(cache.load("p", "fp").is_some());
        cache.remove("p");
    }

    #[test]
    fn a_token_saved_for_another_configuration_is_not_loaded() {
        let (cache, _dir) = temp_cache("fingerprint");
        let mut t = token(3600);
        cache.save("p", "fp-a", &mut t).unwrap();
        assert!(cache.load("p", "fp-a").is_some());
        assert!(cache.load("p", "fp-b").is_none());
        assert!(cache.load("p", "").is_none());
    }

    #[test]
    fn a_cache_file_without_a_fingerprint_is_not_loaded() {
        let (cache, _dir) = temp_cache("legacy");
        let mut t = token(3600);
        t.ttl = Some(now() + 3600);
        fs::create_dir_all(&cache.dir).unwrap();
        fs::write(cache.file("p"), serde_json::to_string(&t).unwrap()).unwrap();
        assert!(cache.load("p", "fp").is_none());
    }

    #[test]
    fn the_file_keeps_the_token_fields_next_to_the_fingerprint() {
        let (cache, _dir) = temp_cache("layout");
        let mut t = token(3600);
        cache.save("p", "fp", &mut t).unwrap();
        let text = fs::read_to_string(cache.file("p")).unwrap();
        assert!(text.contains("\"fingerprint\":\"fp\""));
        assert!(text.contains("\"access_token\":\"aaaaaa\""));
    }

    #[test]
    fn display_and_debug_do_not_leak_token() {
        assert!(!format!("{}", token(1)).contains("aaaaaa"));
        assert!(!format!("{:?}", token(1)).contains("aaaaaa"));
    }
}

#[cfg(kani)]
mod verification {
    use super::*;

    fn token_with_ttl(ttl: Option<u64>) -> AccessToken {
        AccessToken {
            access_token: String::new(),
            token_type: String::new(),
            refresh_token: None,
            expires_in: 0,
            scope: None,
            id_token: None,
            ttl,
        }
    }

    #[kani::proof]
    fn expires_at_is_total_and_not_before_now() {
        let now: u64 = kani::any();
        let expires_in: u64 = kani::any();
        let at = expires_at(now, expires_in);
        assert!(at >= now);
        if let Some(sum) = now.checked_add(expires_in) {
            assert_eq!(at, sum);
        }
    }

    /// expires_in > 0 で保存した直後のトークンは有効（巨大な値で一周して期限切れにならない）
    #[kani::proof]
    fn fresh_token_is_valid() {
        // now == u64::MAX だけは ttl が now に張り付いて無効になる（Kani の反例）。
        // 現在時刻（UNIX 秒）がそこに届くことはないので前提として除く
        let now: u64 = kani::any_where(|n: &u64| *n < u64::MAX);
        let expires_in: u64 = kani::any_where(|e: &u64| *e > 0);
        let token = token_with_ttl(Some(expires_at(now, expires_in)));
        assert!(token.is_valid_at(now));
    }

    /// ある時刻に有効なら、それより前の時刻でも有効（期限は一度切れたら戻らない）。ttl なしは常に無効
    #[kani::proof]
    fn validity_is_monotonic() {
        let token = token_with_ttl(kani::any());
        let (t1, t2): (u64, u64) = (kani::any(), kani::any());
        kani::assume(t1 <= t2);
        if token.is_valid_at(t2) {
            assert!(token.is_valid_at(t1));
        }
        if token.ttl.is_none() {
            assert!(!token.is_valid_at(t1));
        }
    }
}
