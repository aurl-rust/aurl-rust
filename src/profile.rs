use std::fmt::Display;
use std::fs;
use std::path::PathBuf;

use log::warn;
use toml_edit::{Array, DocumentMut, InlineTable, Item, Value};

use crate::fsutil::{
    CreateError, create_private_new, warn_if_others_can_access, write_private_atomic,
};
use crate::keychain::KeychainItem;
use crate::secret::{CommandLine, SecretRef};
use crate::version::Version;

#[derive(Debug, PartialEq)]
pub enum ProfileError {
    InvalidName(String),
    Exists(String),
    NotFound { name: String, file: PathBuf },
    Io(String),
    Syntax(String),
    InvalidField { key: String, message: String },
    RequiresNewerAurl(NewerAurlRequired),
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewerAurlRequired {
    pub name: String,
    pub required: Version,
    pub running: Version,
}

impl Display for NewerAurlRequired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "profile `{}` requires aurl {} or later (running {})",
            self.name, self.required, self.running
        )
    }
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
            ProfileError::NotFound { name, file } => write!(
                f,
                "Profile not found: {} (looked for {}). Create it with `aurl init --auth-server <URL> --client-id <ID> -p {}`",
                name,
                file.display(),
                name
            ),
            ProfileError::Io(s) => write!(f, "{}", s),
            ProfileError::Syntax(s) => write!(f, "Invalid profile (TOML syntax): {}", s),
            ProfileError::InvalidField { key, message } => {
                write!(f, "Invalid profile: `{}` {}", key, message)
            }
            ProfileError::RequiresNewerAurl(e) => write!(f, "{}", e),
        }
    }
}

const MAX_NAME_LEN: usize = 64;

pub fn is_valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_alphanumeric());
    first_ok
        && name.len() <= MAX_NAME_LEN
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProfileData {
    pub min_aurl_version: Option<Version>,
    pub auth_server: Option<String>,
    pub grant_type: Option<String>,
    pub client_id: Option<String>,
    pub client_secret: Option<SecretRef>,
    pub username: Option<String>,
    pub password: Option<SecretRef>,
    pub scopes: Option<String>,
    pub redirect: Option<String>,
    pub auth_server_auth_endpoint: Option<String>,
    pub auth_server_device_endpoint: Option<String>,
    pub auth_server_token_endpoint: Option<String>,
    pub default_content_type: Option<String>,
    pub default_user_agent: Option<String>,
    pub default_auth_header_template: Option<String>,
    pub redirect_policy: Option<String>,
    pub redirect_allow: Option<Vec<String>>,
    pub max_redirects: Option<usize>,
    pub allowed_hosts: Option<Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileKey {
    MinAurlVersion,
    AuthServer,
    GrantType,
    ClientId,
    ClientSecret,
    Username,
    Password,
    Scopes,
    Redirect,
    AuthServerAuthEndpoint,
    AuthServerDeviceEndpoint,
    AuthServerTokenEndpoint,
    DefaultContentType,
    DefaultUserAgent,
    DefaultAuthHeaderTemplate,
    RedirectPolicy,
    RedirectAllow,
    MaxRedirects,
    AllowedHosts,
}

impl ProfileKey {
    pub const ALL: [ProfileKey; 19] = [
        ProfileKey::MinAurlVersion,
        ProfileKey::AuthServer,
        ProfileKey::GrantType,
        ProfileKey::ClientId,
        ProfileKey::ClientSecret,
        ProfileKey::Username,
        ProfileKey::Password,
        ProfileKey::Scopes,
        ProfileKey::Redirect,
        ProfileKey::AuthServerAuthEndpoint,
        ProfileKey::AuthServerDeviceEndpoint,
        ProfileKey::AuthServerTokenEndpoint,
        ProfileKey::DefaultContentType,
        ProfileKey::DefaultUserAgent,
        ProfileKey::DefaultAuthHeaderTemplate,
        ProfileKey::RedirectPolicy,
        ProfileKey::RedirectAllow,
        ProfileKey::MaxRedirects,
        ProfileKey::AllowedHosts,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ProfileKey::MinAurlVersion => "min_aurl_version",
            ProfileKey::AuthServer => "auth_server",
            ProfileKey::GrantType => "grant_type",
            ProfileKey::ClientId => "client_id",
            ProfileKey::ClientSecret => "client_secret",
            ProfileKey::Username => "username",
            ProfileKey::Password => "password",
            ProfileKey::Scopes => "scopes",
            ProfileKey::Redirect => "redirect",
            ProfileKey::AuthServerAuthEndpoint => "auth_server_auth_endpoint",
            ProfileKey::AuthServerDeviceEndpoint => "auth_server_device_endpoint",
            ProfileKey::AuthServerTokenEndpoint => "auth_server_token_endpoint",
            ProfileKey::DefaultContentType => "default_content_type",
            ProfileKey::DefaultUserAgent => "default_user_agent",
            ProfileKey::DefaultAuthHeaderTemplate => "default_auth_header_template",
            ProfileKey::RedirectPolicy => "redirect_policy",
            ProfileKey::RedirectAllow => "redirect_allow",
            ProfileKey::MaxRedirects => "max_redirects",
            ProfileKey::AllowedHosts => "allowed_hosts",
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Inspection {
    Supported(ProfileData),
    Unsupported {
        requirement: NewerAurlRequired,
        data: Result<ProfileData, ProfileError>,
    },
}

impl ProfileData {
    #[cfg(test)]
    pub fn parse(text: &str) -> Result<ProfileData, ProfileError> {
        ProfileData::from_document(&document(text)?)
    }

    fn parse_for(name: &str, text: &str, running: Version) -> Result<ProfileData, ProfileError> {
        let doc = document(text)?;
        match unmet_requirement(name, &doc, running)? {
            Some(requirement) => Err(ProfileError::RequiresNewerAurl(requirement)),
            None => ProfileData::from_document(&doc),
        }
    }

    fn inspect(name: &str, text: &str, running: Version) -> Result<Inspection, ProfileError> {
        let doc = document(text)?;
        let unmet = unmet_requirement(name, &doc, running)?;
        let data = ProfileData::from_document(&doc);
        match unmet {
            Some(requirement) => Ok(Inspection::Unsupported { requirement, data }),
            None => data.map(Inspection::Supported),
        }
    }

    fn from_document(doc: &DocumentMut) -> Result<ProfileData, ProfileError> {
        for (key, _) in doc.iter() {
            if !ProfileKey::ALL.iter().any(|k| k.as_str() == key) {
                warn!("unknown key in the profile (ignored): {}", key);
            }
        }
        let string = |key: ProfileKey| string_field(doc, key);
        let secret = |key: ProfileKey| secret_field(doc, key);
        Ok(ProfileData {
            min_aurl_version: version_field(doc, ProfileKey::MinAurlVersion)?,
            auth_server: string(ProfileKey::AuthServer)?,
            grant_type: string(ProfileKey::GrantType)?,
            client_id: string(ProfileKey::ClientId)?,
            client_secret: secret(ProfileKey::ClientSecret)?,
            username: string(ProfileKey::Username)?,
            password: secret(ProfileKey::Password)?,
            scopes: string(ProfileKey::Scopes)?,
            redirect: string(ProfileKey::Redirect)?,
            auth_server_auth_endpoint: string(ProfileKey::AuthServerAuthEndpoint)?,
            auth_server_device_endpoint: string(ProfileKey::AuthServerDeviceEndpoint)?,
            auth_server_token_endpoint: string(ProfileKey::AuthServerTokenEndpoint)?,
            default_content_type: string(ProfileKey::DefaultContentType)?,
            default_user_agent: string(ProfileKey::DefaultUserAgent)?,
            default_auth_header_template: string(ProfileKey::DefaultAuthHeaderTemplate)?,
            redirect_policy: string(ProfileKey::RedirectPolicy)?,
            redirect_allow: string_list_field(doc, ProfileKey::RedirectAllow)?,
            max_redirects: count_field(doc, ProfileKey::MaxRedirects)?,
            allowed_hosts: string_list_field(doc, ProfileKey::AllowedHosts)?,
        })
    }
}

fn document(text: &str) -> Result<DocumentMut, ProfileError> {
    text.parse()
        .map_err(|e: toml_edit::TomlError| ProfileError::Syntax(e.to_string()))
}

fn unmet_requirement(
    name: &str,
    doc: &DocumentMut,
    running: Version,
) -> Result<Option<NewerAurlRequired>, ProfileError> {
    Ok(version_field(doc, ProfileKey::MinAurlVersion)?
        .filter(|required| running < *required)
        .map(|required| NewerAurlRequired {
            name: name.to_string(),
            required,
            running,
        }))
}

fn version_field(doc: &DocumentMut, key: ProfileKey) -> Result<Option<Version>, ProfileError> {
    let key = key.as_str();
    let Some(item) = doc.get(key) else {
        return Ok(None);
    };
    item.as_str()
        .and_then(|text| text.parse().ok())
        .map(Some)
        .ok_or_else(|| {
            invalid(
                key,
                "must be a string of three decimal numbers such as \"1.2.0\" (no pre-release or build part)",
            )
        })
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

fn string_list_field(
    doc: &DocumentMut,
    key: ProfileKey,
) -> Result<Option<Vec<String>>, ProfileError> {
    let key = key.as_str();
    let Some(item) = doc.get(key) else {
        return Ok(None);
    };
    item.as_array()
        .and_then(|array| {
            array
                .iter()
                .map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .map(Some)
        .ok_or_else(|| invalid(key, "must be an array of strings"))
}

fn count_field(doc: &DocumentMut, key: ProfileKey) -> Result<Option<usize>, ProfileError> {
    let key = key.as_str();
    let Some(item) = doc.get(key) else {
        return Ok(None);
    };
    item.as_integer()
        .and_then(|n| usize::try_from(n).ok())
        .map(Some)
        .ok_or_else(|| invalid(key, "must be a whole number, 0 or more"))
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
        (Some(("cmd", value)), None) => value
            .as_array()
            .and_then(|array| {
                array
                    .iter()
                    .map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .and_then(CommandLine::new)
            .map(|line| Some(SecretRef::Command(line)))
            .ok_or_else(|| {
                invalid(
                    key,
                    "`cmd` must be an array of strings: the program and its arguments",
                )
            }),
        (Some(("keychain", value)), None) => keychain_item(value)
            .map(|item| Some(SecretRef::Keychain(item)))
            .ok_or_else(|| {
                invalid(
                    key,
                    "`keychain` must be a table with a non-empty `service` (without `/`) and a non-empty `account` (strings), for example { keychain = { service = \"aurl\", account = \"idp\" } }",
                )
            }),
        (Some((source, _)), None) => Err(invalid(
            key,
            &format!(
                "has an unsupported source `{}` (supported: env, cmd, keychain)",
                source
            ),
        )),
        _ => Err(invalid(
            key,
            "must have exactly one source such as { env = \"NAME\" }",
        )),
    }
}

fn keychain_item(value: &Item) -> Option<KeychainItem> {
    let table = value.as_table_like()?;
    if table.len() != 2 {
        return None;
    }
    let text = |name: &str| table.get(name)?.as_str();
    KeychainItem::new(text("service")?, text("account")?)
}

#[derive(Debug, Clone, PartialEq)]
pub enum FieldValue {
    Str(String),
    Secret(SecretRef),
}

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
        FieldValue::Secret(SecretRef::Command(line)) => {
            let words = std::iter::once(line.program())
                .chain(line.args().iter().map(String::as_str))
                .collect::<Array>();
            let mut table = InlineTable::new();
            table.insert("cmd", Value::Array(words));
            Value::InlineTable(table)
        }
        FieldValue::Secret(SecretRef::Keychain(item)) => {
            let mut inner = InlineTable::new();
            inner.insert("service", Value::from(item.service()));
            inner.insert("account", Value::from(item.account()));
            let mut table = InlineTable::new();
            table.insert("keychain", Value::InlineTable(inner));
            Value::InlineTable(table)
        }
    }
}

fn apply(doc: &mut DocumentMut, changes: &[Change]) {
    for change in changes {
        let key = change.key.as_str();
        let mut new = to_value(&change.value);
        if let Some(old) = doc.get_mut(key) {
            // toml_edit: 新しい Value は元の値の decor（行末コメント）を引き継がない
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
    running: Version,
}

impl ProfileStore {
    pub fn new(dir: PathBuf) -> ProfileStore {
        ProfileStore {
            dir,
            running: Version::running(),
        }
    }

    fn file(&self, name: &str) -> Result<PathBuf, ProfileError> {
        if !is_valid_name(name) {
            return Err(ProfileError::InvalidName(name.to_string()));
        }
        Ok(self.dir.join(format!("{}.toml", name)))
    }

    fn text(&self, name: &str) -> Result<String, ProfileError> {
        let file = self.file(name)?;
        match fs::read_to_string(&file) {
            Ok(text) => {
                warn_if_others_can_access("profile", &file);
                Ok(text)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(ProfileError::NotFound {
                name: name.to_string(),
                file,
            }),
            Err(e) => Err(ProfileError::Io(format!("{}: {}", file.display(), e))),
        }
    }

    pub fn read(&self, name: &str) -> Result<Option<ProfileData>, ProfileError> {
        match self.require(name) {
            Ok(data) => Ok(Some(data)),
            Err(ProfileError::NotFound { .. }) => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn require(&self, name: &str) -> Result<ProfileData, ProfileError> {
        ProfileData::parse_for(name, &self.text(name)?, self.running)
    }

    pub fn inspect(&self, name: &str) -> Result<Inspection, ProfileError> {
        ProfileData::inspect(name, &self.text(name)?, self.running)
    }

    pub fn names(&self) -> Result<Vec<String>, ProfileError> {
        let entries = match fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(ProfileError::Io(format!("{}: {}", self.dir.display(), e))),
        };
        let mut names: Vec<String> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let file = entry.file_name().into_string().ok()?;
                file.strip_suffix(".toml")
                    .filter(|name| is_valid_name(name))
                    .map(str::to_string)
            })
            .collect();
        names.sort();
        Ok(names)
    }

    pub fn contains(&self, name: &str) -> Result<bool, ProfileError> {
        Ok(self.file(name)?.exists())
    }

    pub fn not_found(&self, name: &str) -> ProfileError {
        match self.file(name) {
            Ok(file) => ProfileError::NotFound {
                name: name.to_string(),
                file,
            },
            Err(e) => e,
        }
    }

    pub fn create(&self, name: &str, header: &str, changes: &[Change]) -> Result<(), ProfileError> {
        let file = self.file(name)?;
        let mut doc = DocumentMut::new();
        apply(&mut doc, changes);
        let comment: String = header.lines().map(|l| format!("# {}\n", l)).collect();
        create_private_new(&file, &format!("{}{}", comment, doc)).map_err(|e| match e {
            CreateError::Exists => ProfileError::Exists(name.to_string()),
            CreateError::Io(message) => ProfileError::Io(message),
        })
    }

    pub fn update(&self, name: &str, changes: &[Change]) -> Result<(), ProfileError> {
        let file = self.file(name)?;
        let mut doc = document(&self.text(name)?)?;
        if let Some(requirement) = unmet_requirement(name, &doc, self.running)? {
            return Err(ProfileError::RequiresNewerAurl(requirement));
        }
        apply(&mut doc, changes);
        write_private_atomic(&file, &doc.to_string()).map_err(ProfileError::Io)
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::test_support::TempDir;
    use proptest::prelude::*;
    use std::path::Path;

    struct TempStore {
        dir: TempDir,
        store: ProfileStore,
    }

    impl TempStore {
        fn new(name: &str) -> TempStore {
            let dir = TempDir::new(name);
            TempStore {
                store: ProfileStore::new(dir.path().join("profiles")),
                dir,
            }
        }

        fn path(&self, file: &str) -> PathBuf {
            self.dir.path().join("profiles").join(file)
        }
    }

    #[test]
    fn names_are_the_sorted_valid_profile_files() {
        let t = TempStore::new("names");
        assert_eq!(t.store.names(), Ok(vec![]));
        fs::create_dir_all(t.path("")).unwrap();
        for file in [
            "b.toml",
            "a.toml",
            "notes.txt",
            ".hidden.toml",
            "bad name.toml",
        ] {
            fs::write(t.path(file), "").unwrap();
        }
        assert_eq!(t.store.names(), Ok(vec!["a".to_string(), "b".to_string()]));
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
    fn parse_reads_redirect_settings() {
        let data = ProfileData::parse(
            "redirect_policy = \"allow-list\"\nredirect_allow = [\"a.test\", \"*.b.test\"]\nmax_redirects = 0\n",
        )
        .unwrap();
        assert_eq!(data.redirect_policy.as_deref(), Some("allow-list"));
        assert_eq!(
            data.redirect_allow,
            Some(vec!["a.test".to_string(), "*.b.test".to_string()])
        );
        assert_eq!(data.max_redirects, Some(0));
    }

    #[test]
    fn parse_rejects_redirect_settings_of_the_wrong_type() {
        for text in [
            "redirect_policy = 1",
            "redirect_allow = \"a.test\"",
            "redirect_allow = [\"a.test\", 1]",
            "max_redirects = -1",
            "max_redirects = \"5\"",
        ] {
            assert!(
                matches!(
                    ProfileData::parse(text),
                    Err(ProfileError::InvalidField { .. })
                ),
                "{}",
                text
            );
        }
    }

    #[test]
    fn parse_reads_allowed_hosts() {
        let data = ProfileData::parse("allowed_hosts = [\"a.test\", \"*.b.test\"]\n").unwrap();
        assert_eq!(
            data.allowed_hosts,
            Some(vec!["a.test".to_string(), "*.b.test".to_string()])
        );
    }

    #[test]
    fn parse_rejects_allowed_hosts_that_are_not_a_list_of_strings() {
        for text in ["allowed_hosts = \"a.test\"", "allowed_hosts = [1]"] {
            assert!(
                matches!(
                    ProfileData::parse(text),
                    Err(ProfileError::InvalidField { .. })
                ),
                "{}",
                text
            );
        }
    }

    fn command(words: &[&str]) -> SecretRef {
        SecretRef::Command(CommandLine::new(words.iter().map(|w| w.to_string()).collect()).unwrap())
    }

    #[test]
    fn parse_reads_a_secret_command() {
        let data = ProfileData::parse(
            "client_secret = { cmd = [\"op\", \"read\", \"op://v/i/f\"] }\n[password]\ncmd = [\"pw\"]\n",
        )
        .unwrap();
        assert_eq!(
            data.client_secret,
            Some(command(&["op", "read", "op://v/i/f"]))
        );
        assert_eq!(data.password, Some(command(&["pw"])));
    }

    #[test]
    fn parse_rejects_a_secret_command_that_is_not_a_list_with_a_program() {
        for value in [
            "\"op read s3cret\"",
            "[]",
            "[\"\"]",
            "[\"op\", 1, \"s3cret\"]",
        ] {
            let error = ProfileData::parse(&format!("client_secret = {{ cmd = {} }}", value))
                .unwrap_err()
                .to_string();
            assert!(error.contains("`cmd` must be an array"), "{}", error);
            assert!(!error.contains("s3cret"), "{}", error);
        }
    }

    #[test]
    fn a_written_secret_command_is_read_back() {
        let t = TempStore::new("secret-command");
        let secret = command(&["op", "read", "a \"quoted\" value"]);
        t.store
            .create(
                "dev",
                "",
                &[Change::set_secret(ProfileKey::ClientSecret, secret.clone())],
            )
            .unwrap();
        assert_eq!(t.store.require("dev").unwrap().client_secret, Some(secret));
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
        let (key, message) = key_message("client_secret = { vault = \"item\" }");
        assert_eq!(key, "client_secret");
        assert!(message.contains("`vault`") && message.contains("env, cmd, keychain"));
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
    fn parse_reads_the_minimum_aurl_version() {
        let data = ProfileData::parse("min_aurl_version = \"1.2.0\"\n").unwrap();
        assert_eq!(data.min_aurl_version, Some(Version::new(1, 2, 0)));
        assert_eq!(ProfileData::parse("").unwrap().min_aurl_version, None);
    }

    #[test]
    fn parse_rejects_a_minimum_aurl_version_that_is_not_three_numbers() {
        for text in [
            "min_aurl_version = 1",
            "min_aurl_version = 1.2",
            "min_aurl_version = \"1.2\"",
            "min_aurl_version = \"1.2.0-rc.1\"",
            "min_aurl_version = \"1.2.0+b\"",
            "min_aurl_version = \"v1.2.0\"",
            "min_aurl_version = \"\"",
        ] {
            match ProfileData::parse(text) {
                Err(ProfileError::InvalidField { key, .. }) => {
                    assert_eq!(key, "min_aurl_version", "{}", text)
                }
                other => panic!("{}: {:?}", text, other),
            }
        }
    }

    #[test]
    fn a_profile_needs_an_aurl_that_is_at_least_the_minimum_version() {
        let text = "min_aurl_version = \"1.2.0\"\n";
        let parse = |running: Version| ProfileData::parse_for("idp", text, running);
        assert_eq!(
            parse(Version::new(1, 1, 9)).unwrap_err().to_string(),
            "profile `idp` requires aurl 1.2.0 or later (running 1.1.9)"
        );
        for running in [
            Version::new(1, 2, 0),
            Version::new(1, 2, 1),
            Version::new(2, 0, 0),
        ] {
            assert_eq!(
                parse(running).unwrap().min_aurl_version,
                Some(Version::new(1, 2, 0))
            );
        }
        assert!(ProfileData::parse_for("idp", "", Version::ZERO).is_ok());
    }

    const NEWER_THAN_ANY_KEY: [&str; 4] = [
        "client_secret = { vault = { path = \"x\" } }",
        "scopes = [\"a\", \"b\"]",
        "max_redirects = -1",
        "[client_id]\nfuture = 1",
    ];

    fn too_old(name: &str) -> ProfileError {
        ProfileError::RequiresNewerAurl(NewerAurlRequired {
            name: name.to_string(),
            required: Version::new(1, 2, 0),
            running: Version::new(1, 1, 0),
        })
    }

    #[test]
    fn an_unmet_minimum_version_is_reported_before_any_other_key_is_read() {
        let old = Version::new(1, 1, 0);
        for rest in NEWER_THAN_ANY_KEY {
            let text = format!("min_aurl_version = \"1.2.0\"\n{}\n", rest);
            assert_eq!(
                ProfileData::parse_for("idp", &text, old),
                Err(too_old("idp")),
                "{}",
                rest
            );
            let met = ProfileData::parse_for("idp", &text, Version::new(1, 2, 0));
            assert!(
                matches!(met, Err(ProfileError::InvalidField { .. })),
                "{}: {:?}",
                rest,
                met
            );
        }
        assert!(matches!(
            ProfileData::parse_for("idp", "min_aurl_version = \"1.2\"\nscopes = [1]", old),
            Err(ProfileError::InvalidField { key, .. }) if key == "min_aurl_version"
        ));
    }

    #[test]
    fn inspect_keeps_the_unmet_version_and_whatever_the_other_keys_parse_to() {
        let old = Version::new(1, 1, 0);
        let unreadable = format!("min_aurl_version = \"1.2.0\"\n{}", NEWER_THAN_ANY_KEY[0]);
        match ProfileData::inspect("idp", &unreadable, old) {
            Ok(Inspection::Unsupported {
                requirement,
                data: Err(ProfileError::InvalidField { key, .. }),
            }) => {
                assert_eq!(ProfileError::RequiresNewerAurl(requirement), too_old("idp"));
                assert_eq!(key, "client_secret");
            }
            other => panic!("{:?}", other),
        }
        let readable = "min_aurl_version = \"1.2.0\"\nclient_id = \"cid\"";
        match ProfileData::inspect("idp", readable, old) {
            Ok(Inspection::Unsupported { data: Ok(data), .. }) => {
                assert_eq!(data.client_id.as_deref(), Some("cid"))
            }
            other => panic!("{:?}", other),
        }
        let met = ProfileData::inspect("idp", readable, Version::new(1, 2, 0)).unwrap();
        assert!(matches!(met, Inspection::Supported(_)), "{:?}", met);
        assert!(matches!(
            ProfileData::inspect("idp", &unreadable, Version::new(1, 2, 0)),
            Err(ProfileError::InvalidField { .. })
        ));
    }

    fn store_running(t: &TempStore, running: Version) -> ProfileStore {
        ProfileStore {
            dir: t.path(""),
            running,
        }
    }

    #[test]
    fn every_read_of_the_store_but_inspect_refuses_a_profile_for_a_newer_aurl() {
        let t = TempStore::new("store-min-version");
        fs::create_dir_all(t.path("")).unwrap();
        let text = format!("min_aurl_version = \"1.2.0\"\n{}\n", NEWER_THAN_ANY_KEY[1]);
        fs::write(t.path("dev.toml"), &text).unwrap();
        let store = store_running(&t, Version::new(1, 1, 0));
        assert_eq!(store.require("dev"), Err(too_old("dev")));
        assert_eq!(store.read("dev"), Err(too_old("dev")));
        assert_eq!(
            store.update("dev", &[Change::set(ProfileKey::ClientId, "b")]),
            Err(too_old("dev"))
        );
        assert_eq!(fs::read_to_string(t.path("dev.toml")).unwrap(), text);
        assert!(matches!(
            store.inspect("dev"),
            Ok(Inspection::Unsupported { data: Err(_), .. })
        ));
        assert_eq!(store.contains("dev"), Ok(true));
        assert_eq!(store.names(), Ok(vec!["dev".to_string()]));
        assert!(matches!(
            store.inspect("nope"),
            Err(ProfileError::NotFound { .. })
        ));
    }

    #[test]
    fn update_keeps_the_minimum_aurl_version() {
        let t = TempStore::new("update-min-version");
        fs::create_dir_all(t.path("")).unwrap();
        fs::write(
            t.path("dev.toml"),
            "min_aurl_version = \"1.2.0\" # needs a newer aurl\nclient_id = \"a\"\n",
        )
        .unwrap();
        let store = store_running(&t, Version::new(1, 2, 0));
        store
            .update("dev", &[Change::set(ProfileKey::ClientId, "b")])
            .unwrap();
        let text = fs::read_to_string(t.path("dev.toml")).unwrap();
        assert!(text.contains("min_aurl_version = \"1.2.0\" # needs a newer aurl"));
        assert_eq!(
            store.require("dev").unwrap().min_aurl_version,
            Some(Version::new(1, 2, 0))
        );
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
            Err(ProfileError::NotFound {
                name: "nope".into(),
                file: t.path("nope.toml")
            })
        );
    }

    #[test]
    fn a_missing_profile_is_reported_with_the_file_and_how_to_create_it() {
        let t = TempStore::new("require");
        t.store.create("here", "", &[]).unwrap();
        assert!(t.store.require("here").is_ok());
        let message = t.store.require("nope").unwrap_err().to_string();
        assert!(message.contains(&t.path("nope.toml").display().to_string()));
        assert!(message.contains("aurl init --auth-server <URL> --client-id <ID> -p nope"));
        assert_eq!(
            t.store.require("../x"),
            Err(ProfileError::InvalidName("../x".to_string()))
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

    fn keychain_key_message(text: &str) -> String {
        match ProfileData::parse(text) {
            Err(ProfileError::InvalidField { key, message }) => {
                assert_eq!(key, "client_secret");
                message
            }
            other => panic!("expected InvalidField, got {:?}", other),
        }
    }

    #[test]
    fn a_keychain_reference_needs_a_non_empty_service_and_account_and_nothing_else() {
        let data = ProfileData::parse(
            "client_secret = { keychain = { service = \"aurl\", account = \"idp/client_secret\" } }",
        )
        .unwrap();
        assert_eq!(
            data.client_secret,
            Some(SecretRef::Keychain(
                KeychainItem::new("aurl", "idp/client_secret").unwrap()
            ))
        );
        for bad in [
            "{ keychain = \"item\" }",
            "{ keychain = { service = \"aurl\" } }",
            "{ keychain = { account = \"idp\" } }",
            "{ keychain = { service = \"\", account = \"idp\" } }",
            "{ keychain = { service = \"aurl\", account = \"\" } }",
            "{ keychain = { service = \"aurl\", account = 1 } }",
            "{ keychain = { service = \"a/b\", account = \"c\" } }",
            "{ keychain = { service = \"aurl\", account = \"idp\", extra = \"x\" } }",
        ] {
            let message = keychain_key_message(&format!("client_secret = {}", bad));
            assert!(message.contains("`keychain`"), "{}: {}", bad, message);
        }
    }

    proptest! {
        #[test]
        fn a_keychain_reference_round_trips_for_any_service_and_account(
            service in "[^/]+",
            account in ".+",
        ) {
            let item = KeychainItem::new(service, account).unwrap();
            let value = to_value(&FieldValue::Secret(SecretRef::Keychain(item.clone())));
            let data = ProfileData::parse(&format!("client_secret = {}", value)).unwrap();
            prop_assert_eq!(data.client_secret, Some(SecretRef::Keychain(item)));
        }

        #[test]
        fn a_valid_name_always_stays_inside_the_profiles_dir(name in "\\PC{0,80}") {
            let store = ProfileStore::new(PathBuf::from("/base/profiles"));
            if let Ok(file) = store.file(&name) {
                prop_assert_eq!(file.parent(), Some(Path::new("/base/profiles")));
                prop_assert!(!name.contains('/') && !name.contains('\\'));
            }
        }

        #[test]
        fn parse_never_panics(text in "\\PC{0,200}") {
            let _ = ProfileData::parse(&text);
        }

        #[test]
        fn an_unmet_minimum_version_wins_over_whatever_follows_it(
            lines in prop::collection::vec(
                prop_oneof![
                    prop::sample::select(NEWER_THAN_ANY_KEY.to_vec()).prop_map(str::to_string),
                    "[a-z_]{1,12} = (\"[a-z]{0,5}\"|-?[0-9]{1,3}|\\[[0-9, ]{0,6}\\]|\\{ [a-z]{1,5} = 1 \\})",
                    "\\PC{0,30}",
                ],
                0..8,
            ),
        ) {
            let text = format!("min_aurl_version = \"1.2.0\"\n{}", lines.join("\n"));
            let result = ProfileData::parse_for("idp", &text, Version::new(1, 1, 0));
            prop_assert!(
                matches!(
                    result,
                    Err(ProfileError::RequiresNewerAurl(_)) | Err(ProfileError::Syntax(_))
                ),
                "{:?}",
                result
            );
        }
    }
}
