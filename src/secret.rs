use std::fmt::{self, Display};
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncReadExt;
use tokio::process::Command;

use crate::keychain::{KeychainFailure, KeychainItem, OsKeychain, SecretStore, registration_hint};

pub(crate) const MAX_COMMAND_OUTPUT: usize = 64 * 1024;

#[derive(Clone, PartialEq)]
pub struct Secret(String);

impl Secret {
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Secret(<redacted>)")
    }
}

#[derive(Clone, PartialEq)]
pub struct CommandLine {
    program: String,
    args: Vec<String>,
}

impl CommandLine {
    pub fn new(words: Vec<String>) -> Option<CommandLine> {
        let mut words = words.into_iter();
        let program = words.next().filter(|p| !p.is_empty())?;
        Some(CommandLine {
            program,
            args: words.collect(),
        })
    }

    pub fn program(&self) -> &str {
        &self.program
    }

    pub fn args(&self) -> &[String] {
        &self.args
    }
}

impl fmt::Debug for CommandLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let CommandLine { program, args } = self;
        write!(f, "{:?} with {} redacted arguments", program, args.len())
    }
}

#[derive(Clone, PartialEq)]
pub enum SecretRef {
    Literal(String),
    Env(String),
    Command(CommandLine),
    Keychain(KeychainItem),
}

impl fmt::Debug for SecretRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SecretRef::Literal(_) => write!(f, "Literal(<redacted>)"),
            SecretRef::Env(name) => write!(f, "Env({})", name),
            SecretRef::Command(line) => write!(f, "Command({:?})", line),
            SecretRef::Keychain(item) => write!(f, "Keychain({:?})", item),
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum SecretError {
    EnvNotSet(String),
    Command {
        program: String,
        failure: CommandFailure,
    },
    Keychain {
        item: KeychainItem,
        failure: KeychainFailure,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum CommandFailure {
    NotStarted(String),
    Unreadable(String),
    Exited { code: Option<i32>, status: String },
    TimedOut(Duration),
    Empty,
    TooLong,
    NotText,
    ManyLines,
}

impl Display for CommandFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CommandFailure::NotStarted(reason) => write!(f, "can not be started: {}", reason),
            CommandFailure::Unreadable(reason) => write!(f, "can not be read: {}", reason),
            CommandFailure::Exited { status, .. } => write!(f, "failed ({})", status),
            CommandFailure::TimedOut(limit) => write!(
                f,
                "did not finish in {} seconds (see --timeout)",
                limit.as_secs()
            ),
            CommandFailure::Empty => write!(f, "printed nothing"),
            CommandFailure::TooLong => {
                write!(f, "printed more than {} bytes", MAX_COMMAND_OUTPUT)
            }
            CommandFailure::NotText => write!(f, "printed something that is not UTF-8 text"),
            CommandFailure::ManyLines => write!(f, "printed more than one line"),
        }
    }
}

impl Display for SecretError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SecretError::EnvNotSet(name) => {
                write!(f, "environment variable {} is not set or empty", name)
            }
            SecretError::Command { program, failure } => {
                write!(f, "the command `{}` {}", program, failure)
            }
            SecretError::Keychain { item, failure } => {
                write!(f, "the keychain item {} {}", item, failure)?;
                if *failure == KeychainFailure::NotFound {
                    write!(f, ". {}", registration_hint(item))?;
                }
                Ok(())
            }
        }
    }
}

impl SecretRef {
    pub async fn resolve(
        &self,
        get_env: impl Fn(&str) -> Option<String>,
        store: &impl SecretStore,
        command_timeout: Duration,
    ) -> Result<Secret, SecretError> {
        match self {
            SecretRef::Literal(value) => Ok(Secret(value.clone())),
            SecretRef::Env(name) => get_env(name)
                .filter(|v| !v.is_empty())
                .map(Secret)
                .ok_or_else(|| SecretError::EnvNotSet(name.clone())),
            SecretRef::Command(line) => {
                tokio::time::timeout(command_timeout, output_of(&line.program, &line.args))
                    .await
                    .unwrap_or(Err(CommandFailure::TimedOut(command_timeout)))
                    .and_then(single_line)
                    .map(Secret)
                    .map_err(|failure| SecretError::Command {
                        program: line.program.clone(),
                        failure,
                    })
            }
            SecretRef::Keychain(item) => tokio::time::timeout(command_timeout, store.read(item))
                .await
                .unwrap_or(Err(KeychainFailure::TimedOut(command_timeout)))
                .and_then(|value| {
                    if value.is_empty() {
                        Err(KeychainFailure::Empty)
                    } else {
                        Ok(Secret(value))
                    }
                })
                .map_err(|failure| SecretError::Keychain {
                    item: item.clone(),
                    failure,
                }),
        }
    }

    pub async fn resolve_from_env(&self, command_timeout: Duration) -> Result<Secret, SecretError> {
        self.resolve(
            |name| std::env::var(name).ok(),
            &OsKeychain,
            command_timeout,
        )
        .await
    }
}

pub(crate) async fn output_of(program: &str, args: &[String]) -> Result<Vec<u8>, CommandFailure> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| CommandFailure::NotStarted(e.to_string()))?;
    let unreadable = |e: std::io::Error| CommandFailure::Unreadable(e.to_string());
    let mut output = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        stdout
            .take(MAX_COMMAND_OUTPUT as u64 + 1)
            .read_to_end(&mut output)
            .await
            .map_err(unreadable)?;
    }
    if output.len() > MAX_COMMAND_OUTPUT {
        return Err(CommandFailure::TooLong);
    }
    let status = child.wait().await.map_err(unreadable)?;
    if !status.success() {
        return Err(CommandFailure::Exited {
            code: status.code(),
            status: status.to_string(),
        });
    }
    Ok(output)
}

pub(crate) fn single_line(output: Vec<u8>) -> Result<String, CommandFailure> {
    let text = String::from_utf8(output).map_err(|_| CommandFailure::NotText)?;
    let line = text
        .strip_suffix('\n')
        .map(|rest| rest.strip_suffix('\r').unwrap_or(rest))
        .unwrap_or(&text);
    if line.is_empty() {
        return Err(CommandFailure::Empty);
    }
    if line.contains(['\n', '\r']) {
        return Err(CommandFailure::ManyLines);
    }
    Ok(line.to_string())
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::keychain::fake::{FakeStore, NoStore};
    use proptest::prelude::*;

    const LIMIT: Duration = Duration::from_secs(5);

    fn command(words: &[&str]) -> SecretRef {
        SecretRef::Command(CommandLine::new(words.iter().map(|w| w.to_string()).collect()).unwrap())
    }

    #[tokio::test]
    async fn literal_resolves_to_itself() {
        let secret = SecretRef::Literal("s3cret".into())
            .resolve(|_| None, &NoStore, LIMIT)
            .await
            .unwrap();
        assert_eq!(secret.expose(), "s3cret");
    }

    #[tokio::test]
    async fn env_resolves_from_the_given_environment() {
        let secret = SecretRef::Env("IDP_SECRET".into())
            .resolve(
                |k| (k == "IDP_SECRET").then(|| "from-env".to_string()),
                &NoStore,
                LIMIT,
            )
            .await
            .unwrap();
        assert_eq!(secret.expose(), "from-env");
    }

    #[tokio::test]
    async fn missing_or_empty_env_is_an_error_that_names_the_variable() {
        let r = SecretRef::Env("IDP_SECRET".into());
        assert_eq!(
            r.resolve(|_| None, &NoStore, LIMIT).await,
            Err(SecretError::EnvNotSet("IDP_SECRET".into()))
        );
        assert_eq!(
            r.resolve(|_| Some(String::new()), &NoStore, LIMIT).await,
            Err(SecretError::EnvNotSet("IDP_SECRET".into()))
        );
    }

    #[tokio::test]
    async fn debug_never_shows_the_value() {
        let literal = SecretRef::Literal("s3cret".into());
        assert!(!format!("{:?}", literal).contains("s3cret"));
        let resolved = literal.resolve(|_| None, &NoStore, LIMIT).await.unwrap();
        assert!(!format!("{:?}", resolved).contains("s3cret"));
    }

    #[test]
    fn a_command_needs_a_program() {
        assert_eq!(CommandLine::new(vec![]), None);
        assert_eq!(CommandLine::new(vec![String::new(), "x".into()]), None);
    }

    #[test]
    fn debug_shows_the_program_but_no_argument() {
        let shown = format!("{:?}", command(&["op", "read", "s3cret"]));
        assert!(shown.contains("\"op\""), "{}", shown);
        assert!(!shown.contains("s3cret"), "{}", shown);
    }

    #[test]
    fn only_the_final_line_break_is_removed() {
        for (output, expected) in [
            ("secret", "secret"),
            ("secret\n", "secret"),
            ("secret\r\n", "secret"),
            (" secret \n", " secret "),
        ] {
            assert_eq!(single_line(output.into()), Ok(expected.to_string()));
        }
        for output in ["", "\n", "\r\n"] {
            assert_eq!(single_line(output.into()), Err(CommandFailure::Empty));
        }
        for output in ["a\nb", "a\n\n", "a\r", "\na"] {
            assert_eq!(single_line(output.into()), Err(CommandFailure::ManyLines));
        }
        assert_eq!(single_line(vec![0xff]), Err(CommandFailure::NotText));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn arguments_reach_the_program_without_a_shell() {
        let secret = command(&["printf", "%s", "$HOME; echo `id`"])
            .resolve(|_| None, &NoStore, LIMIT)
            .await
            .unwrap();
        assert_eq!(secret.expose(), "$HOME; echo `id`");
    }

    #[tokio::test]
    async fn a_program_that_does_not_exist_is_an_error_that_names_it() {
        let result = command(&["aurl-test-no-such-program", "s3cret"])
            .resolve(|_| None, &NoStore, LIMIT)
            .await;
        let message = result.unwrap_err().to_string();
        assert!(message.contains("aurl-test-no-such-program"), "{}", message);
        assert!(!message.contains("s3cret"), "{}", message);
    }

    fn keychain() -> (SecretRef, KeychainItem) {
        let item = KeychainItem::new("aurl", "idp/client_secret").unwrap();
        (SecretRef::Keychain(item.clone()), item)
    }

    fn store(read: Result<&str, KeychainFailure>) -> FakeStore {
        FakeStore {
            read: read.map(str::to_string),
            presence: crate::keychain::Presence::Present,
        }
    }

    #[tokio::test]
    async fn a_keychain_item_resolves_to_what_the_store_returns() {
        let (reference, _) = keychain();
        let secret = reference
            .resolve(|_| None, &store(Ok("from-keychain")), LIMIT)
            .await
            .unwrap();
        assert_eq!(secret.expose(), "from-keychain");
    }

    #[tokio::test]
    async fn a_missing_keychain_item_names_the_item_and_how_to_add_it() {
        let (reference, _) = keychain();
        let message = reference
            .resolve(|_| None, &store(Err(KeychainFailure::NotFound)), LIMIT)
            .await
            .unwrap_err()
            .to_string();
        assert!(
            message.contains("`aurl`") && message.contains("`idp/client_secret`"),
            "{}",
            message
        );
        assert!(
            message.contains("add-generic-password") || message.contains("Credential Manager"),
            "{}",
            message
        );
    }

    #[tokio::test]
    async fn an_empty_value_or_a_refusal_is_an_error_that_shows_no_value() {
        let (reference, item) = keychain();
        for failure in [
            Ok(""),
            #[cfg(windows)]
            Err(KeychainFailure::Platform(
                "Credential Manager denied access",
            )),
            #[cfg(not(windows))]
            Err(KeychainFailure::Unsupported),
        ] {
            let error = reference
                .resolve(|_| None, &store(failure), LIMIT)
                .await
                .unwrap_err();
            assert!(matches!(&error, SecretError::Keychain { item: i, .. } if *i == item));
            assert!(error.to_string().contains("`idp/client_secret`"));
        }
    }

    #[tokio::test]
    async fn a_store_that_does_not_answer_times_out() {
        let (reference, _) = keychain();
        let limit = Duration::from_millis(50);
        let error = reference
            .resolve(|_| None, &crate::keychain::fake::HangingStore, limit)
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            SecretError::Keychain {
                failure: KeychainFailure::TimedOut(l),
                ..
            } if l == limit
        ));
    }

    #[test]
    fn debug_of_a_keychain_reference_shows_the_item_only() {
        let (reference, _) = keychain();
        assert_eq!(
            format!("{:?}", reference),
            "Keychain(KeychainItem { service: \"aurl\", account: \"idp/client_secret\" })"
        );
    }

    proptest! {
        #[test]
        fn an_accepted_output_is_one_non_empty_line_of_the_output(
            output in proptest::collection::vec(any::<u8>(), 0..64),
        ) {
            if let Ok(line) = single_line(output.clone()) {
                prop_assert!(!line.is_empty());
                prop_assert!(!line.contains(['\n', '\r']));
                prop_assert!(output.starts_with(line.as_bytes()));
                prop_assert!(output.len() - line.len() <= 2);
            }
        }
    }
}
