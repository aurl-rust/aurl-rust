use std::fmt::{Debug, Display};
use std::fs;
use std::fs::{File, OpenOptions};
use std::io::{self, BufReader, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use log::{debug, warn};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::fsutil::{warn_if_others_can_access, write_private_atomic};

const EXPIRY_LEEWAY_SECS: u64 = 30;

#[derive(Deserialize, Serialize)]
pub struct AccessToken {
    pub access_token: String,
    token_type: String,
    refresh_token: Option<String>,
    #[serde(default, deserialize_with = "expires_in_seconds")]
    expires_in: Option<u64>,
    scope: Option<String>,
    id_token: Option<String>,
    ttl: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TokenState {
    Valid { expires_in: u64 },
    Expired,
    Absent,
}

impl TokenState {
    pub fn as_str(self) -> &'static str {
        match self {
            TokenState::Valid { .. } => "valid",
            TokenState::Expired => "expired",
            TokenState::Absent => "none",
        }
    }
}

pub struct CachedToken {
    pub state: TokenState,
    pub refresh_token: bool,
}

pub struct RefreshToken(String);

impl RefreshToken {
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl Debug for RefreshToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "RefreshToken(<redacted>)")
    }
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
            "AccessToken {{ token_type: {}, expires_in: {:?}, scope: {:?} }}",
            self.token_type, self.expires_in, self.scope
        )
    }
}

impl AccessToken {
    fn refresh_token(&self) -> Option<RefreshToken> {
        self.refresh_token
            .as_ref()
            .filter(|token| !token.is_empty())
            .map(|token| RefreshToken(token.clone()))
    }

    // RFC 6749 §6: 新しい refresh token が返らなければ、使ったものを引き続き使う
    pub fn keep_refresh_token(&mut self, used: &RefreshToken) {
        if self.refresh_token().is_none() {
            self.refresh_token = Some(used.0.clone());
        }
    }

    fn state_at(&self, now: u64) -> TokenState {
        match self.ttl {
            Some(ttl) if self.is_valid_at(now) => TokenState::Valid {
                expires_in: ttl.saturating_sub(now),
            },
            _ => TokenState::Expired,
        }
    }

    fn is_valid_at(&self, now: u64) -> bool {
        self.ttl
            .is_some_and(|ttl| now.saturating_add(EXPIRY_LEEWAY_SECS) < ttl)
    }
}

fn expires_in_seconds<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u64>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    let seconds = match &value {
        Value::Null => return Ok(None),
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.parse().ok(),
        _ => None,
    };
    seconds.map(Some).ok_or_else(|| {
        D::Error::custom(format!("expires_in is not a number of seconds: {}", value))
    })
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

    fn stored_for(&self, profile: &str, fingerprint: &str) -> Option<AccessToken> {
        let file = File::open(self.file(profile)).ok()?;
        serde_json::from_reader::<_, StoredToken>(BufReader::new(file))
            .ok()
            .filter(|stored| stored.fingerprint.as_deref() == Some(fingerprint))
            .map(|stored| stored.token)
    }

    pub fn refresh_token(&self, profile: &str, fingerprint: &str) -> Option<RefreshToken> {
        self.stored_for(profile, fingerprint)?.refresh_token()
    }

    pub fn expire(&self, profile: &str, fingerprint: &str, rejected: &str) {
        let Some(mut token) = self.stored_for(profile, fingerprint) else {
            return;
        };
        if token.access_token != rejected {
            return;
        }
        if token.refresh_token().is_none() {
            self.remove(profile);
            return;
        }
        token.ttl = Some(0);
        if let Err(e) = self.save(profile, fingerprint, &mut token) {
            warn!("can not save cache. {}", e);
            self.remove(profile);
        }
    }

    pub fn inspect(&self, profile: &str, fingerprint: &str) -> CachedToken {
        warn_if_others_can_access("token file", &self.file(profile));
        match self.stored_for(profile, fingerprint) {
            Some(token) => CachedToken {
                state: token.state_at(now()),
                refresh_token: token.refresh_token().is_some(),
            },
            None => CachedToken {
                state: TokenState::Absent,
                refresh_token: false,
            },
        }
    }

    pub fn contains(&self, profile: &str) -> bool {
        self.file(profile).exists()
    }

    pub fn delete(&self, profile: &str) -> Result<bool, CacheError> {
        let file = self.file(profile);
        match fs::remove_file(&file) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
            Err(e) => Err(CacheError::Io(format!(
                "can not remove {}: {}",
                file.display(),
                e
            ))),
        }
    }

    pub async fn lock(&self, profile: &str) -> Option<File> {
        let path = self.dir.join(format!("{}.lock", profile));
        let locked = tokio::task::spawn_blocking(move || open_locked(&path))
            .await
            .map_err(io::Error::other)
            .and_then(|result| result);
        locked
            .inspect_err(|e| warn!("can not lock the token cache: {}", e))
            .ok()
    }

    pub fn load(&self, profile: &str, fingerprint: &str) -> Option<AccessToken> {
        let path = self.file(profile);
        let file = File::open(&path).ok()?;
        warn_if_others_can_access("token file", &path);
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
            match token.expires_in {
                Some(expires_in) => token.ttl = Some(expires_at(now(), expires_in)),
                None if token.refresh_token().is_some() => warn!(
                    "the token response has no expires_in. only the refresh token is reused: {}",
                    profile
                ),
                None => {
                    warn!(
                        "the token response has no expires_in. the token is not cached: {}",
                        profile
                    );
                    self.remove(profile);
                    return Ok(());
                }
            }
        }
        let json = serde_json::to_string(&StoredTokenRef { fingerprint, token })
            .map_err(|e| CacheError::Io(e.to_string()))?;
        write_private_atomic(&self.file(profile), &json).map_err(CacheError::Io)
    }

    pub fn remove(&self, profile: &str) {
        if let Err(e) = self.delete(profile) {
            warn!("{}", e);
        }
    }
}

fn open_locked(path: &Path) -> io::Result<File> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path)?;
    file.lock()?;
    Ok(file)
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

    fn temp_cache(dir_label: &str) -> (TokenCache, TempDir) {
        let dir = TempDir::new(dir_label);
        (TokenCache::new(dir.path().to_path_buf()), dir)
    }

    fn token(expires_in: u64) -> AccessToken {
        AccessToken {
            access_token: "aaaaaa".to_string(),
            token_type: "bearer".to_string(),
            refresh_token: None,
            expires_in: Some(expires_in),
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

    fn response(expires_in: &str) -> Result<AccessToken, serde_json::Error> {
        serde_json::from_str(&format!(
            r#"{{"access_token":"aaaaaa","token_type":"bearer"{}}}"#,
            expires_in
        ))
    }

    #[test]
    fn expires_in_may_be_omitted_or_null() {
        assert!(response("").is_ok());
        assert!(response(r#","expires_in":null"#).is_ok());
    }

    #[test]
    fn expires_in_may_be_a_numeric_string() {
        let (cache, _dir) = temp_cache("numeric-string");
        let mut t = response(r#","expires_in":"3600""#).unwrap();
        let before = now();
        cache.save("p", "fp", &mut t).unwrap();
        let ttl = t.ttl.unwrap();
        assert!((before + 3600..=now() + 3600).contains(&ttl), "{}", ttl);
    }

    #[test]
    fn an_expires_in_that_is_not_a_number_of_seconds_is_an_error() {
        for value in [
            r#""soon""#,
            r#""""#,
            r#""-1""#,
            "-1",
            "1.5",
            "true",
            "[]",
            "{}",
        ] {
            let parsed = response(&format!(r#","expires_in":{}"#, value));
            let error = parsed.err().map(|e| e.to_string()).unwrap_or_default();
            assert!(error.contains("expires_in"), "{}: {:?}", value, error);
        }
    }

    #[test]
    fn a_token_without_expires_in_is_not_saved() {
        let (cache, _dir) = temp_cache("no-expiry");
        let mut t = response("").unwrap();
        cache.save("p", "fp", &mut t).unwrap();
        assert!(!cache.file("p").exists());
        assert!(cache.load("p", "fp").is_none());
    }

    #[test]
    fn a_token_is_invalid_within_30_seconds_of_its_expiry() {
        let mut t = token(3600);
        t.ttl = Some(1000);
        assert!(t.is_valid_at(969));
        assert!(!t.is_valid_at(970));
        assert!(!t.is_valid_at(999));
        assert!(!t.is_valid_at(u64::MAX));
    }

    #[test]
    fn a_cache_file_with_a_numeric_expires_in_and_a_ttl_is_loaded() {
        let (cache, _dir) = temp_cache("existing-file");
        fs::create_dir_all(&cache.dir).unwrap();
        let file = format!(
            r#"{{"fingerprint":"fp","access_token":"aaaaaa","token_type":"bearer","refresh_token":null,"expires_in":3600,"scope":null,"id_token":null,"ttl":{}}}"#,
            now() + 3600
        );
        fs::write(cache.file("p"), file).unwrap();
        assert_eq!(cache.load("p", "fp").unwrap().access_token, "aaaaaa");
    }

    #[test]
    fn display_and_debug_do_not_leak_token() {
        assert!(!format!("{}", token(1)).contains("aaaaaa"));
        assert!(!format!("{:?}", token(1)).contains("aaaaaa"));
    }
}

#[cfg(test)]
mod properties {
    use super::*;
    use proptest::prelude::*;
    use serde_json::json;

    fn parse(expires_in: Value) -> Result<Option<u64>, String> {
        serde_json::from_value::<AccessToken>(json!({
            "access_token": "a",
            "token_type": "bearer",
            "expires_in": expires_in,
        }))
        .map(|t| t.expires_in)
        .map_err(|e| e.to_string())
    }

    proptest! {
        #[test]
        fn a_number_and_its_string_mean_the_same_seconds(n in any::<u64>()) {
            prop_assert_eq!(parse(json!(n)), Ok(Some(n)));
            prop_assert_eq!(parse(json!(n.to_string())), Ok(Some(n)));
        }

        #[test]
        fn a_string_with_a_non_digit_is_an_error(s in "\\PC*[a-zA-Z .,:_-]\\PC*") {
            let error = parse(json!(s)).err().unwrap_or_default();
            prop_assert!(error.contains("expires_in"), "{:?}", error);
        }

        #[test]
        fn a_negative_or_fractional_number_is_an_error(
            negative in i64::MIN..0,
            fraction in 0u32..1_000_000,
        ) {
            prop_assert!(parse(json!(negative)).is_err());
            prop_assert!(parse(json!(f64::from(fraction) + 0.5)).is_err());
        }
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
            expires_in: None,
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

    #[kani::proof]
    fn fresh_token_is_valid() {
        // now >= u64::MAX - leeway では、飽和した ttl が now + leeway を超えられず無効になる。
        // 現在時刻（UNIX 秒）がそこに届くことはないので前提として除く
        let now: u64 = kani::any_where(|n: &u64| *n < u64::MAX - EXPIRY_LEEWAY_SECS);
        let expires_in: u64 = kani::any();
        let token = token_with_ttl(Some(expires_at(now, expires_in)));
        if expires_in > EXPIRY_LEEWAY_SECS {
            assert!(token.is_valid_at(now));
        }
    }

    #[kani::proof]
    fn short_lived_token_is_never_reused() {
        let now: u64 = kani::any();
        let expires_in: u64 = kani::any();
        let token = token_with_ttl(Some(expires_at(now, expires_in)));
        if expires_in <= EXPIRY_LEEWAY_SECS {
            assert!(!token.is_valid_at(now));
        }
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
