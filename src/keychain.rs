use std::fmt::{self, Display};
use std::time::Duration;

use crate::secret::{CommandFailure, output_of, single_line};

const SECURITY_PROGRAM: &str = "/usr/bin/security";
const SECURITY_ITEM_NOT_FOUND: i32 = 44;

#[derive(Debug, Clone, PartialEq)]
pub struct KeychainItem {
    service: String,
    account: String,
}

impl KeychainItem {
    pub fn new(service: impl Into<String>, account: impl Into<String>) -> Option<KeychainItem> {
        let (service, account) = (service.into(), account.into());
        (!service.is_empty() && !service.contains('/') && !account.is_empty())
            .then_some(KeychainItem { service, account })
    }

    pub fn service(&self) -> &str {
        &self.service
    }

    pub fn account(&self) -> &str {
        &self.account
    }

    fn windows_target(&self) -> String {
        format!("{}/{}", self.service, self.account)
    }
}

impl Display for KeychainItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "(service `{}`, account `{}`)",
            self.service, self.account
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Presence {
    Present,
    Missing,
    Unknown(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum KeychainFailure {
    NotFound,
    #[cfg(not(windows))]
    Unsupported,
    Empty,
    #[cfg(any(windows, test))]
    LineBreak,
    TimedOut(Duration),
    Tool {
        program: String,
        failure: CommandFailure,
    },
    #[cfg(windows)]
    Platform(&'static str),
}

impl Display for KeychainFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KeychainFailure::NotFound => write!(f, "was not found"),
            #[cfg(not(windows))]
            KeychainFailure::Unsupported => write!(
                f,
                "can not be read: `keychain` works only on macOS and Windows; use `cmd` with `secret-tool` or `pass`"
            ),
            KeychainFailure::Empty => write!(f, "is empty"),
            #[cfg(any(windows, test))]
            KeychainFailure::LineBreak => write!(f, "contains a line break"),
            KeychainFailure::TimedOut(limit) => write!(
                f,
                "did not answer in {} seconds (see --timeout)",
                limit.as_secs()
            ),
            KeychainFailure::Tool { program, failure } => {
                write!(f, "can not be read: the command `{}` {}", program, failure)
            }
            #[cfg(windows)]
            KeychainFailure::Platform(reason) => write!(f, "can not be read: {}", reason),
        }
    }
}

#[cfg(any(windows, test))]
fn without_line_breaks(value: String) -> Result<String, KeychainFailure> {
    if value.contains(['\n', '\r']) {
        Err(KeychainFailure::LineBreak)
    } else {
        Ok(value)
    }
}

pub fn registration_hint(item: &KeychainItem) -> String {
    if cfg!(windows) {
        format!(
            "Add a generic credential with the network address `{}` in Credential Manager.",
            item.windows_target()
        )
    } else {
        format!(
            "Add it with: security add-generic-password -s {} -a {} -w",
            shell_word(item.service()),
            shell_word(item.account())
        )
    }
}

fn shell_word(word: &str) -> String {
    let plain = word
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "._/@:+=-".contains(c));
    if plain {
        word.to_string()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

pub trait SecretStore {
    async fn read(&self, item: &KeychainItem) -> Result<String, KeychainFailure>;
    async fn presence(&self, item: &KeychainItem) -> Presence;
}

pub struct OsKeychain;

impl SecretStore for OsKeychain {
    async fn read(&self, item: &KeychainItem) -> Result<String, KeychainFailure> {
        if cfg!(target_os = "macos") {
            SecurityTool::system().read(item).await
        } else {
            platform::read(item).await
        }
    }

    async fn presence(&self, item: &KeychainItem) -> Presence {
        if cfg!(target_os = "macos") {
            SecurityTool::system().presence(item).await
        } else {
            platform::presence(item).await
        }
    }
}

#[derive(Clone, Copy)]
enum Lookup {
    Attributes,
    Password,
}

fn security_args(item: &KeychainItem, lookup: Lookup) -> Vec<String> {
    let mut args = vec![
        "find-generic-password".to_string(),
        "-s".to_string(),
        item.service().to_string(),
        "-a".to_string(),
        item.account().to_string(),
    ];
    if matches!(lookup, Lookup::Password) {
        args.push("-w".to_string());
    }
    args
}

pub struct SecurityTool {
    program: String,
}

impl SecurityTool {
    pub fn system() -> SecurityTool {
        SecurityTool {
            program: SECURITY_PROGRAM.to_string(),
        }
    }

    async fn run(&self, item: &KeychainItem, lookup: Lookup) -> Result<Vec<u8>, KeychainFailure> {
        output_of(&self.program, &security_args(item, lookup))
            .await
            .map_err(|failure| match failure {
                CommandFailure::Exited {
                    code: Some(SECURITY_ITEM_NOT_FOUND),
                    ..
                } => KeychainFailure::NotFound,
                failure => KeychainFailure::Tool {
                    program: self.program.clone(),
                    failure,
                },
            })
    }

    async fn read(&self, item: &KeychainItem) -> Result<String, KeychainFailure> {
        let output = self.run(item, Lookup::Password).await?;
        single_line(output).map_err(|failure| match failure {
            CommandFailure::Empty => KeychainFailure::Empty,
            failure => KeychainFailure::Tool {
                program: self.program.clone(),
                failure,
            },
        })
    }

    async fn presence(&self, item: &KeychainItem) -> Presence {
        match self.run(item, Lookup::Attributes).await {
            Ok(_) => Presence::Present,
            Err(KeychainFailure::NotFound) => Presence::Missing,
            Err(failure) => Presence::Unknown(failure.to_string()),
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::{KeychainFailure, KeychainItem, Presence};

    fn entry(item: &KeychainItem) -> Result<keyring::Entry, KeychainFailure> {
        keyring::Entry::new_with_target(&item.windows_target(), item.service(), item.account())
            .map_err(|e| KeychainFailure::Platform(reason(&e)))
    }

    fn reason(error: &keyring::Error) -> &'static str {
        match error {
            keyring::Error::NoStorageAccess(_) => "Credential Manager denied access",
            keyring::Error::PlatformFailure(_) => "Credential Manager failed",
            keyring::Error::BadEncoding(_) => "the credential is not UTF-8 text",
            keyring::Error::TooLong(..) | keyring::Error::Invalid(..) => {
                "the service or account is not valid for Credential Manager"
            }
            keyring::Error::Ambiguous(_) => "more than one credential matches",
            _ => "Credential Manager could not be read",
        }
    }

    pub async fn read(item: &KeychainItem) -> Result<String, KeychainFailure> {
        let item = item.clone();
        tokio::task::spawn_blocking(move || match entry(&item)?.get_password() {
            Ok(value) => super::without_line_breaks(value),
            Err(keyring::Error::NoEntry) => Err(KeychainFailure::NotFound),
            Err(e) => Err(KeychainFailure::Platform(reason(&e))),
        })
        .await
        .unwrap_or(Err(KeychainFailure::Platform("the read was interrupted")))
    }

    pub async fn presence(item: &KeychainItem) -> Presence {
        let item = item.clone();
        tokio::task::spawn_blocking(move || match entry(&item).map(|e| e.get_attributes()) {
            Ok(Ok(_)) => Presence::Present,
            Ok(Err(keyring::Error::NoEntry)) => Presence::Missing,
            Ok(Err(e)) => Presence::Unknown(reason(&e).to_string()),
            Err(failure) => Presence::Unknown(failure.to_string()),
        })
        .await
        .unwrap_or(Presence::Unknown("the check was interrupted".to_string()))
    }
}

#[cfg(not(windows))]
mod platform {
    use super::{KeychainFailure, KeychainItem, Presence};

    pub async fn read(_item: &KeychainItem) -> Result<String, KeychainFailure> {
        Err(KeychainFailure::Unsupported)
    }

    pub async fn presence(_item: &KeychainItem) -> Presence {
        Presence::Unknown(KeychainFailure::Unsupported.to_string())
    }
}

#[cfg(test)]
pub mod fake {
    use super::*;

    pub struct FakeStore {
        pub read: Result<String, KeychainFailure>,
        pub presence: Presence,
    }

    impl SecretStore for FakeStore {
        async fn read(&self, _item: &KeychainItem) -> Result<String, KeychainFailure> {
            self.read.clone()
        }

        async fn presence(&self, _item: &KeychainItem) -> Presence {
            self.presence.clone()
        }
    }

    pub struct NoStore;

    impl SecretStore for NoStore {
        async fn read(&self, _item: &KeychainItem) -> Result<String, KeychainFailure> {
            Err(KeychainFailure::NotFound)
        }

        async fn presence(&self, _item: &KeychainItem) -> Presence {
            Presence::Missing
        }
    }

    pub struct HangingStore;

    impl SecretStore for HangingStore {
        async fn read(&self, _item: &KeychainItem) -> Result<String, KeychainFailure> {
            std::future::pending().await
        }

        async fn presence(&self, _item: &KeychainItem) -> Presence {
            std::future::pending().await
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;
    #[cfg(unix)]
    use crate::test_support::TempDir;
    use proptest::prelude::*;

    fn item(service: &str, account: &str) -> KeychainItem {
        KeychainItem::new(service, account).unwrap()
    }

    #[test]
    fn an_item_needs_a_service_and_an_account() {
        assert_eq!(KeychainItem::new("", "a"), None);
        assert_eq!(KeychainItem::new("s", ""), None);
        assert!(KeychainItem::new("s", "a").is_some());
    }

    #[test]
    fn the_hint_quotes_what_a_shell_would_split() {
        let hint = registration_hint(&item("my service", "it's"));
        if !cfg!(windows) {
            assert!(
                hint.contains("-s 'my service' -a 'it'\\''s' -w"),
                "{}",
                hint
            );
        }
    }

    #[test]
    fn a_service_can_not_contain_a_slash_but_an_account_can() {
        assert_eq!(KeychainItem::new("a/b", "c"), None);
        assert!(KeychainItem::new("a", "b/c").is_some());
    }

    proptest! {
        #[test]
        fn the_windows_target_splits_back_at_the_first_slash(
            service in "[^/]+",
            account in ".+",
        ) {
            let item = item(&service, &account);
            let target = item.windows_target();
            let (head, tail) = target.split_once('/').unwrap();
            prop_assert_eq!(head, service.as_str());
            prop_assert_eq!(tail, account.as_str());
        }

        #[test]
        fn a_value_without_a_line_break_is_accepted_unchanged(value in "[^\\r\\n]*") {
            prop_assert_eq!(without_line_breaks(value.clone()), Ok(value));
        }

        #[test]
        fn a_value_with_a_line_break_is_rejected_without_showing_it(
            head in ".*",
            tail in ".*",
            line_break in prop::sample::select(vec!["\n", "\r", "\r\n"]),
        ) {
            let value = format!("SECRET-{}{}{}", head, line_break, tail);
            let failure = without_line_breaks(value).unwrap_err();
            prop_assert_eq!(&failure, &KeychainFailure::LineBreak);
            prop_assert!(!failure.to_string().contains("SECRET-"));
        }

        #[test]
        fn security_args_keep_service_and_account_as_the_values_of_their_flags(
            service in "[^/]+",
            account in ".+",
        ) {
            let item = item(&service, &account);
            let password = security_args(&item, Lookup::Password);
            prop_assert_eq!(password.len(), 6);
            prop_assert_eq!(&password[0], "find-generic-password");
            prop_assert_eq!(&password[1], "-s");
            prop_assert_eq!(&password[2], &service);
            prop_assert_eq!(&password[3], "-a");
            prop_assert_eq!(&password[4], &account);
            prop_assert_eq!(&password[5], "-w");
            let attributes = security_args(&item, Lookup::Attributes);
            prop_assert_eq!(&attributes[..], &password[..5]);
        }

        #[test]
        fn a_value_that_looks_like_a_flag_stays_one_argument(
            flag in prop::sample::select(vec!["-w", "--", "-g", "-s", "-a", "-"]),
            tail in "[a-z]{0,4}",
        ) {
            let value = format!("{}{}", flag, tail);
            let args = security_args(&item(&value, &value), Lookup::Password);
            prop_assert_eq!(&args[2], &value);
            prop_assert_eq!(&args[4], &value);
        }
    }

    #[cfg(unix)]
    fn script(dir: &TempDir, body: &str) -> SecurityTool {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(dir.path()).unwrap();
        let path = dir.path().join("security");
        std::fs::write(&path, format!("#!/bin/sh\n{}\n", body)).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        SecurityTool {
            program: path.to_string_lossy().into_owned(),
        }
    }

    #[cfg(unix)]
    const FAKE_SECURITY: &str = r#"
[ "$1" = find-generic-password ] || exit 2
[ "$2" = -s ] && [ "$4" = -a ] || exit 2
[ "$3" = missing ] && exit 44
[ "$3" = broken ] && exit 1
[ "$3" = empty ] && [ "$6" = -w ] && exit 0
[ "$3" = many ] && printf 'a\nb\n' && exit 0
if [ "$6" = -w ]; then printf '%s\n' "SECRET-$3/$5"; else printf 'keychain: "acct"<blob>="%s"\n' "$5"; fi
"#;

    #[cfg(unix)]
    #[tokio::test]
    async fn the_security_tool_reads_the_value_by_service_and_account() {
        let dir = TempDir::new("security-read");
        let tool = script(&dir, FAKE_SECURITY);
        assert_eq!(
            tool.read(&item("aurl", "idp/client_secret")).await,
            Ok("SECRET-aurl/idp/client_secret".to_string())
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn exit_code_44_means_the_item_is_missing() {
        let dir = TempDir::new("security-missing");
        let tool = script(&dir, FAKE_SECURITY);
        let missing = item("missing", "a");
        assert_eq!(tool.read(&missing).await, Err(KeychainFailure::NotFound));
        assert_eq!(tool.presence(&missing).await, Presence::Missing);
        assert_eq!(tool.presence(&item("aurl", "a")).await, Presence::Present);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn other_failures_name_the_program_but_not_the_item_values() {
        let dir = TempDir::new("security-broken");
        let tool = script(&dir, FAKE_SECURITY);
        let failure = tool.read(&item("broken", "a")).await.unwrap_err();
        assert!(matches!(failure, KeychainFailure::Tool { .. }));
        assert!(matches!(
            tool.presence(&item("broken", "a")).await,
            Presence::Unknown(_)
        ));
        assert_eq!(
            tool.read(&item("empty", "a")).await,
            Err(KeychainFailure::Empty)
        );
        assert!(matches!(
            tool.read(&item("many", "a")).await,
            Err(KeychainFailure::Tool {
                failure: CommandFailure::ManyLines,
                ..
            })
        ));
    }

    #[tokio::test]
    async fn a_missing_security_program_is_an_error_that_names_it() {
        let tool = SecurityTool {
            program: "/aurl-test/no-such-security".to_string(),
        };
        let failure = tool.read(&item("s", "a")).await.unwrap_err();
        assert!(failure.to_string().contains("/aurl-test/no-such-security"));
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    #[tokio::test]
    async fn other_systems_say_which_systems_work() {
        let message = OsKeychain
            .read(&item("s", "a"))
            .await
            .unwrap_err()
            .to_string();
        assert!(message.contains("macOS and Windows") && message.contains("secret-tool"));
        assert!(matches!(
            OsKeychain.presence(&item("s", "a")).await,
            Presence::Unknown(_)
        ));
    }
}
