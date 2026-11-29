use std::fmt::Display;
use std::process::ExitStatus;

pub const DEFAULT_ENV: &str = "AURL_ACCESS_TOKEN";

pub fn is_valid_env_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

#[cfg(unix)]
pub fn exit_code(status: ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    status
        .code()
        .or_else(|| status.signal().map(|signal| 128 + signal))
        .unwrap_or(1)
}

#[cfg(not(unix))]
pub fn exit_code(status: ExitStatus) -> i32 {
    status.code().unwrap_or(1)
}

#[derive(Debug, PartialEq)]
pub enum ExecError {
    RestrictedProfile(String),
    Spawn { program: String, message: String },
}

impl Display for ExecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ExecError::RestrictedProfile(profile) => write!(
                f,
                "The profile {} sets allowed_hosts, but aurl can not limit where a command it starts sends the token. Send the request with aurl itself, or remove allowed_hosts from the profile",
                profile
            ),
            ExecError::Spawn { program, message } => {
                write!(f, "Can not run {}: {}", program, message)
            }
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn only_shell_safe_names_are_environment_variables() {
        for name in ["AURL_ACCESS_TOKEN", "_x", "token1", "A"] {
            assert!(is_valid_env_name(name), "{}", name);
        }
        for name in ["", "1A", "A-B", "A B", "A=B", "A\0B", "é"] {
            assert!(!is_valid_env_name(name), "{:?}", name);
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_exit_code_of_the_command_is_passed_on() {
        use std::os::unix::process::ExitStatusExt;
        assert_eq!(exit_code(ExitStatus::from_raw(3 << 8)), 3);
        assert_eq!(exit_code(ExitStatus::from_raw(9)), 128 + 9);
        assert_eq!(exit_code(ExitStatus::from_raw(0)), 0);
    }
}
