use std::fmt::{self, Display};
use std::future::Future;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncReadExt;
use tokio::process::Command;

pub(crate) const MAX_COMMAND_OUTPUT: usize = 64 * 1024;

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

pub(crate) async fn within<T>(
    limit: Duration,
    future: impl Future<Output = T>,
    on_timeout: impl FnOnce() -> T,
) -> T {
    tokio::time::timeout(limit, future)
        .await
        .unwrap_or_else(|_| on_timeout())
}

#[cfg(test)]
mod test {
    use super::*;
    use proptest::prelude::*;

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
