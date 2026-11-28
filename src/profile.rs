//! プロファイルの保存（`<profiles_dir>/<name>.toml`、1 プロファイル 1 ファイル）。
//!
//! 1 ファイルに 1 プロファイルだけを入れるので、1 つの更新が他のプロファイルに及ぶことがない。
//! キー単位の更新（[`ProfileStore::update`]）は `toml_edit` で行い、コメントと、
//! 触らなかったキーの書式をそのまま残す。書き込みは同じディレクトリの一時ファイルを
//! 書いてから `rename` するので、途中で止まっても壊れたファイルは残らない。
//!
//! 値はすべて文字列。`client_secret` と `password` だけは、平文の文字列か、
//! 参照のテーブル（例: `{ env = "NAME" }`）で書ける（[`crate::secret`]）。

use std::fmt::Display;
use std::fs;
use std::path::PathBuf;

use log::warn;
use toml_edit::{DocumentMut, InlineTable, Item, Value};

use crate::fsutil::write_private_atomic;
use crate::secret::SecretRef;

#[derive(Debug, PartialEq)]
pub enum ProfileError {
    InvalidName(String),
    Exists(String),
    NotFound(String),
    Io(String),
    Syntax(String),
    /// キーの値の型や形が不正
    InvalidField {
        key: String,
        message: String,
    },
    /// grant_type などに必要なキーが足りない
    MissingField(String),
    InvalidGrantType(String),
}

impl Display for ProfileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProfileError::InvalidName(s) => write!(
                f,
                "Invalid profile name `{}` (use letters, digits, `.`, `_` and `-`; start with a letter or digit; at most {} characters)",
                s, MAX_NAME_LEN
            ),
            ProfileError::Exists(s) => write!(f, "Profile already exists: {}", s),
            ProfileError::NotFound(s) => write!(f, "Profile not found: {}", s),
            ProfileError::Io(s) => write!(f, "{}", s),
            ProfileError::Syntax(s) => write!(f, "Invalid profile (TOML syntax): {}", s),
            ProfileError::InvalidField { key, message } => {
                write!(f, "Invalid profile: `{}` {}", key, message)
            }
            ProfileError::MissingField(s) => write!(
                f,
                "Missing Configuration Field. Check Your Profile Configuration: {}",
                s
            ),
            ProfileError::InvalidGrantType(s) => write!(f, "Invalid GrantType: {}", s),
        }
    }
}

const MAX_NAME_LEN: usize = 64;

/// プロファイル名がファイル名として安全か（パスの区切りや `..` を含めない）
pub fn is_valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_alphanumeric());
    first_ok
        && name.len() <= MAX_NAME_LEN
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// プロファイル 1 件分の、ファイルに書かれたままの値。足りない項目の検証は
/// `OAuth2Config::from_profile` が、使う grant に合わせて行う
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProfileData {
    /// 認可サーバの URL（OIDC でいう issuer）。エンドポイントはここから引く
    pub auth_server: Option<String>,
    pub grant_type: Option<String>,
    pub client_id: Option<String>,
    pub client_secret: Option<SecretRef>,
    pub username: Option<String>,
    pub password: Option<SecretRef>,
    pub scopes: Option<String>,
    pub redirect: Option<String>,
    /// 明示すると、`auth_server` から得た値より優先される
    pub auth_server_auth_endpoint: Option<String>,
    pub auth_server_token_endpoint: Option<String>,
    pub default_content_type: Option<String>,
    pub default_user_agent: Option<String>,
    pub default_auth_header_template: Option<String>,
}

/// プロファイルに書けるキー。名前の綴りはここだけに持つ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileKey {
    AuthServer,
    GrantType,
    ClientId,
    ClientSecret,
    Username,
    Password,
    Scopes,
    Redirect,
    AuthServerAuthEndpoint,
    AuthServerTokenEndpoint,
    DefaultContentType,
    DefaultUserAgent,
    DefaultAuthHeaderTemplate,
}

impl ProfileKey {
    pub const ALL: [ProfileKey; 13] = [
        ProfileKey::AuthServer,
        ProfileKey::GrantType,
        ProfileKey::ClientId,
        ProfileKey::ClientSecret,
        ProfileKey::Username,
        ProfileKey::Password,
        ProfileKey::Scopes,
        ProfileKey::Redirect,
        ProfileKey::AuthServerAuthEndpoint,
        ProfileKey::AuthServerTokenEndpoint,
        ProfileKey::DefaultContentType,
        ProfileKey::DefaultUserAgent,
        ProfileKey::DefaultAuthHeaderTemplate,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ProfileKey::AuthServer => "auth_server",
            ProfileKey::GrantType => "grant_type",
            ProfileKey::ClientId => "client_id",
            ProfileKey::ClientSecret => "client_secret",
            ProfileKey::Username => "username",
            ProfileKey::Password => "password",
            ProfileKey::Scopes => "scopes",
            ProfileKey::Redirect => "redirect",
            ProfileKey::AuthServerAuthEndpoint => "auth_server_auth_endpoint",
            ProfileKey::AuthServerTokenEndpoint => "auth_server_token_endpoint",
            ProfileKey::DefaultContentType => "default_content_type",
            ProfileKey::DefaultUserAgent => "default_user_agent",
            ProfileKey::DefaultAuthHeaderTemplate => "default_auth_header_template",
        }
    }
}

impl ProfileData {
    pub fn parse(text: &str) -> Result<ProfileData, ProfileError> {
        let doc: DocumentMut = text
            .parse()
            .map_err(|e: toml_edit::TomlError| ProfileError::Syntax(e.to_string()))?;
        for (key, _) in doc.iter() {
            if !ProfileKey::ALL.iter().any(|k| k.as_str() == key) {
                warn!("unknown key in the profile (ignored): {}", key);
            }
        }
        let string = |key: ProfileKey| string_field(&doc, key);
        let secret = |key: ProfileKey| secret_field(&doc, key);
        Ok(ProfileData {
            auth_server: string(ProfileKey::AuthServer)?,
            grant_type: string(ProfileKey::GrantType)?,
            client_id: string(ProfileKey::ClientId)?,
            client_secret: secret(ProfileKey::ClientSecret)?,
            username: string(ProfileKey::Username)?,
            password: secret(ProfileKey::Password)?,
            scopes: string(ProfileKey::Scopes)?,
            redirect: string(ProfileKey::Redirect)?,
            auth_server_auth_endpoint: string(ProfileKey::AuthServerAuthEndpoint)?,
            auth_server_token_endpoint: string(ProfileKey::AuthServerTokenEndpoint)?,
            default_content_type: string(ProfileKey::DefaultContentType)?,
            default_user_agent: string(ProfileKey::DefaultUserAgent)?,
            default_auth_header_template: string(ProfileKey::DefaultAuthHeaderTemplate)?,
        })
    }
}

fn invalid(key: &str, message: &str) -> ProfileError {
    ProfileError::InvalidField {
        key: key.to_string(),
        message: message.to_string(),
    }
}

fn string_field(doc: &DocumentMut, key: ProfileKey) -> Result<Option<String>, ProfileError> {
    let key = key.as_str();
    match doc.get(key) {
        None => Ok(None),
        Some(item) => item
            .as_str()
            .map(|s| Some(s.to_string()))
            .ok_or_else(|| invalid(key, "must be a string")),
    }
}

fn secret_field(doc: &DocumentMut, key: ProfileKey) -> Result<Option<SecretRef>, ProfileError> {
    let key = key.as_str();
    let Some(item) = doc.get(key) else {
        return Ok(None);
    };
    if let Some(value) = item.as_str() {
        return Ok(Some(SecretRef::Literal(value.to_string())));
    }
    let Some(table) = item.as_table_like() else {
        return Err(invalid(
            key,
            "must be a string or a reference such as { env = \"NAME\" }",
        ));
    };
    let mut entries = table.iter();
    match (entries.next(), entries.next()) {
        (Some(("env", value)), None) => value
            .as_str()
            .map(|name| Some(SecretRef::Env(name.to_string())))
            .ok_or_else(|| invalid(key, "`env` must be a string (the variable name)")),
        (Some((source, _)), None) => Err(invalid(
            key,
            &format!("has an unsupported source `{}` (supported: env)", source),
        )),
        _ => Err(invalid(
            key,
            "must have exactly one source such as { env = \"NAME\" }",
        )),
    }
}

/// 書き込む値
#[derive(Debug, Clone, PartialEq)]
pub enum FieldValue {
    Str(String),
    Secret(SecretRef),
}

/// キー単位の変更
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub key: ProfileKey,
    pub value: FieldValue,
}

impl Change {
    pub fn set(key: ProfileKey, value: impl Into<String>) -> Change {
        Change {
            key,
            value: FieldValue::Str(value.into()),
        }
    }

    pub fn set_secret(key: ProfileKey, value: SecretRef) -> Change {
        Change {
            key,
            value: FieldValue::Secret(value),
        }
    }
}

fn to_value(value: &FieldValue) -> Value {
    match value {
        FieldValue::Str(s) => Value::from(s.as_str()),
        FieldValue::Secret(SecretRef::Literal(s)) => Value::from(s.as_str()),
        FieldValue::Secret(SecretRef::Env(name)) => {
            let mut table = InlineTable::new();
            table.insert("env", Value::from(name.as_str()));
            Value::InlineTable(table)
        }
    }
}

fn apply(doc: &mut DocumentMut, changes: &[Change]) {
    for change in changes {
        let key = change.key.as_str();
        let mut new = to_value(&change.value);
        if let Some(old) = doc.get_mut(key) {
            // 行末のコメントなど、値まわりの書式を引き継ぐ。キーの前のコメントは、キーを置き換えないので残る
            if let Some(old_value) = old.as_value() {
                *new.decor_mut() = old_value.decor().clone();
            }
            *old = Item::Value(new);
        } else {
            doc.insert(key, Item::Value(new));
        }
    }
}

pub struct ProfileStore {
    dir: PathBuf,
}

impl ProfileStore {
    pub fn new(dir: PathBuf) -> ProfileStore {
        ProfileStore { dir }
    }

    fn file(&self, name: &str) -> Result<PathBuf, ProfileError> {
        if !is_valid_name(name) {
            return Err(ProfileError::InvalidName(name.to_string()));
        }
        Ok(self.dir.join(format!("{}.toml", name)))
    }

    /// 指定したプロファイルだけを読む。他のプロファイルに不備があっても影響しない。なければ `Ok(None)`
    pub fn read(&self, name: &str) -> Result<Option<ProfileData>, ProfileError> {
        let file = self.file(name)?;
        match fs::read_to_string(&file) {
            Ok(text) => ProfileData::parse(&text).map(Some),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(ProfileError::Io(format!("{}: {}", file.display(), e))),
        }
    }

    /// 新しいプロファイルを作る。同名があればエラー。`header` は先頭に書くコメント。
    /// 存在の確認と書き込みは別の操作なので、同時に 2 つ実行したときは後の書き込みが勝つ（CLI の用途では許容する）
    pub fn create(&self, name: &str, header: &str, changes: &[Change]) -> Result<(), ProfileError> {
        let file = self.file(name)?;
        if file.exists() {
            return Err(ProfileError::Exists(name.to_string()));
        }
        let mut doc = DocumentMut::new();
        apply(&mut doc, changes);
        let comment: String = header.lines().map(|l| format!("# {}\n", l)).collect();
        write_private_atomic(&file, &format!("{}{}", comment, doc)).map_err(ProfileError::Io)
    }

    /// 既存のプロファイルのキーを変更する。触らなかったキーとコメントはそのまま残る
    pub fn update(&self, name: &str, changes: &[Change]) -> Result<(), ProfileError> {
        let file = self.file(name)?;
        let text = fs::read_to_string(&file).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                ProfileError::NotFound(name.to_string())
            } else {
                ProfileError::Io(format!("{}: {}", file.display(), e))
            }
        })?;
        let mut doc: DocumentMut = text
            .parse()
            .map_err(|e: toml_edit::TomlError| ProfileError::Syntax(e.to_string()))?;
        apply(&mut doc, changes);
        write_private_atomic(&file, &doc.to_string()).map_err(ProfileError::Io)
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use proptest::prelude::*;
    use std::path::Path;

    // テストごとに一時ディレクトリを使い、本物の設定ディレクトリには書き込まない
    struct TempStore {
        dir: PathBuf,
        store: ProfileStore,
    }

    impl TempStore {
        fn new(name: &str) -> TempStore {
            let mut dir = std::env::temp_dir();
            dir.push(format!("aurl-profile-test-{}-{}", std::process::id(), name));
            let _ = fs::remove_dir_all(&dir);
            TempStore {
                store: ProfileStore::new(dir.join("profiles")),
                dir,
            }
        }

        fn path(&self, file: &str) -> PathBuf {
            self.dir.join("profiles").join(file)
        }
    }

    impl Drop for TempStore {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn parse_reads_strings_and_secret_references() {
        let data = ProfileData::parse(
            r#"
            auth_server = "https://idp.example.com"
            grant_type = "client_credentials"
            client_id = "cid"
            client_secret = { env = "IDP_SECRET" }
            password = "plain"
            scopes = "read"
            "#,
        )
        .unwrap();
        assert_eq!(data.auth_server.as_deref(), Some("https://idp.example.com"));
        assert_eq!(
            data.client_secret,
            Some(SecretRef::Env("IDP_SECRET".into()))
        );
        assert_eq!(data.password, Some(SecretRef::Literal("plain".into())));
        assert_eq!(data.username, None);
    }

    #[test]
    fn parse_accepts_a_secret_reference_as_a_standard_table() {
        let data = ProfileData::parse("[client_secret]\nenv = \"X\"\n").unwrap();
        assert_eq!(data.client_secret, Some(SecretRef::Env("X".into())));
    }

    #[test]
    fn parse_rejects_bad_types_and_unknown_secret_sources() {
        let key_message = |text: &str| match ProfileData::parse(text) {
            Err(ProfileError::InvalidField { key, message }) => (key, message),
            other => panic!("expected InvalidField, got {:?}", other),
        };
        assert_eq!(key_message("client_id = 1").0, "client_id");
        let (key, message) = key_message("client_secret = { cmd = [\"op\"] }");
        assert_eq!(key, "client_secret");
        assert!(message.contains("`cmd`") && message.contains("env"));
        assert_eq!(key_message("client_secret = { }").0, "client_secret");
        assert_eq!(
            key_message("client_secret = { env = \"A\", cmd = \"b\" }").0,
            "client_secret"
        );
        assert_eq!(key_message("client_secret = 5").0, "client_secret");
        assert!(matches!(
            ProfileData::parse("this is not toml"),
            Err(ProfileError::Syntax(_))
        ));
    }

    #[test]
    fn unknown_keys_are_ignored() {
        let data = ProfileData::parse("client_id = \"a\"\nfuture_key = 1\n").unwrap();
        assert_eq!(data.client_id.as_deref(), Some("a"));
    }

    #[test]
    fn create_then_read_round_trips() {
        let t = TempStore::new("create");
        t.store
            .create(
                "dev",
                "generated by test\nsecond line",
                &[
                    Change::set(ProfileKey::AuthServer, "https://idp.example.com"),
                    Change::set(ProfileKey::ClientId, "abc"),
                    Change::set_secret(ProfileKey::ClientSecret, SecretRef::Env("S".into())),
                ],
            )
            .unwrap();
        let data = t.store.read("dev").unwrap().unwrap();
        assert_eq!(data.client_id.as_deref(), Some("abc"));
        assert_eq!(data.client_secret, Some(SecretRef::Env("S".into())));
        let text = fs::read_to_string(t.path("dev.toml")).unwrap();
        assert!(text.starts_with("# generated by test\n# second line\n"));
        assert!(text.contains("client_secret = { env = \"S\" }"));
    }

    #[test]
    fn create_refuses_to_overwrite() {
        let t = TempStore::new("exists");
        t.store
            .create("dev", "", &[Change::set(ProfileKey::ClientId, "a")])
            .unwrap();
        assert_eq!(
            t.store
                .create("dev", "", &[Change::set(ProfileKey::ClientId, "b")]),
            Err(ProfileError::Exists("dev".into()))
        );
        assert_eq!(
            t.store.read("dev").unwrap().unwrap().client_id.as_deref(),
            Some("a")
        );
    }

    #[test]
    fn update_changes_only_the_named_keys_and_keeps_comments() {
        let t = TempStore::new("update");
        fs::create_dir_all(t.path("")).unwrap();
        fs::write(
            t.path("dev.toml"),
            "# my note\nclient_id = \"keep\"   # inline note\n\n# about the endpoint\nauth_server_token_endpoint = \"https://old/token\" # old\nscopes = \"openid\"\n",
        )
        .unwrap();
        t.store
            .update(
                "dev",
                &[
                    Change::set(ProfileKey::AuthServerTokenEndpoint, "https://new/token"),
                    Change::set(ProfileKey::Redirect, "http://localhost:8080/callback"),
                ],
            )
            .unwrap();
        let text = fs::read_to_string(t.path("dev.toml")).unwrap();
        assert_eq!(
            text,
            "# my note\nclient_id = \"keep\"   # inline note\n\n# about the endpoint\nauth_server_token_endpoint = \"https://new/token\" # old\nscopes = \"openid\"\nredirect = \"http://localhost:8080/callback\"\n"
        );
    }

    #[test]
    fn update_of_a_missing_profile_is_not_found() {
        let t = TempStore::new("missing");
        assert_eq!(
            t.store
                .update("nope", &[Change::set(ProfileKey::ClientId, "a")]),
            Err(ProfileError::NotFound("nope".into()))
        );
    }

    #[test]
    fn update_does_not_touch_other_profiles() {
        let t = TempStore::new("others");
        t.store
            .create("a", "", &[Change::set(ProfileKey::ClientId, "a")])
            .unwrap();
        t.store
            .create("b", "", &[Change::set(ProfileKey::ClientId, "b")])
            .unwrap();
        let before = fs::read_to_string(t.path("b.toml")).unwrap();
        t.store
            .update("a", &[Change::set(ProfileKey::ClientId, "a2")])
            .unwrap();
        assert_eq!(fs::read_to_string(t.path("b.toml")).unwrap(), before);
    }

    #[test]
    fn a_broken_profile_does_not_affect_reading_another() {
        let t = TempStore::new("broken");
        t.store
            .create("good", "", &[Change::set(ProfileKey::ClientId, "g")])
            .unwrap();
        fs::write(t.path("bad.toml"), "= not toml").unwrap();
        assert!(t.store.read("good").unwrap().is_some());
        assert!(matches!(t.store.read("bad"), Err(ProfileError::Syntax(_))));
    }

    #[test]
    fn read_of_a_missing_profile_is_none() {
        let t = TempStore::new("none");
        assert_eq!(t.store.read("nope").unwrap(), None);
    }

    #[cfg(unix)]
    #[test]
    fn written_files_are_private_and_leave_no_temp_files() {
        use std::os::unix::fs::PermissionsExt;
        let t = TempStore::new("perm");
        t.store
            .create("dev", "", &[Change::set(ProfileKey::ClientId, "a")])
            .unwrap();
        t.store
            .update("dev", &[Change::set(ProfileKey::ClientId, "b")])
            .unwrap();
        let mode = fs::metadata(t.path("dev.toml"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        let leftovers: Vec<_> = fs::read_dir(t.path(""))
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().into_string().unwrap())
            .filter(|n| n != "dev.toml")
            .collect();
        assert!(leftovers.is_empty(), "{:?}", leftovers);
    }

    #[test]
    fn invalid_names_are_rejected_before_touching_the_disk() {
        let t = TempStore::new("names");
        for name in ["", ".", "..", "../x", "a/b", "a\\b", ".hidden", "a b", "あ"] {
            assert_eq!(
                t.store.read(name),
                Err(ProfileError::InvalidName(name.to_string())),
                "{}",
                name
            );
        }
        assert!(is_valid_name("default"));
        assert!(is_valid_name("dev-1.v2_x"));
        assert!(!is_valid_name(&"a".repeat(MAX_NAME_LEN + 1)));
    }

    proptest! {
        // どんな名前でも、プロファイルのファイルは必ずプロファイルのディレクトリの直下に収まる
        #[test]
        fn a_valid_name_always_stays_inside_the_profiles_dir(name in "\\PC{0,80}") {
            let store = ProfileStore::new(PathBuf::from("/base/profiles"));
            if let Ok(file) = store.file(&name) {
                prop_assert_eq!(file.parent(), Some(Path::new("/base/profiles")));
                prop_assert!(!name.contains('/') && !name.contains('\\'));
            }
        }

        // 任意の文字列を読み込んでも panic しない
        #[test]
        fn parse_never_panics(text in "\\PC{0,200}") {
            let _ = ProfileData::parse(&text);
        }
    }
}
