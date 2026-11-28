use std::fmt::{self, Display};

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
pub enum SecretRef {
    Literal(String),
    Env(String),
}

impl fmt::Debug for SecretRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SecretRef::Literal(_) => write!(f, "Literal(<redacted>)"),
            SecretRef::Env(name) => write!(f, "Env({})", name),
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum SecretError {
    EnvNotSet(String),
}

impl Display for SecretError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SecretError::EnvNotSet(name) => {
                write!(f, "environment variable {} is not set or empty", name)
            }
        }
    }
}

impl SecretRef {
    pub fn resolve(&self, get_env: impl Fn(&str) -> Option<String>) -> Result<Secret, SecretError> {
        match self {
            SecretRef::Literal(value) => Ok(Secret(value.clone())),
            SecretRef::Env(name) => get_env(name)
                .filter(|v| !v.is_empty())
                .map(Secret)
                .ok_or_else(|| SecretError::EnvNotSet(name.clone())),
        }
    }

    pub fn resolve_from_env(&self) -> Result<Secret, SecretError> {
        self.resolve(|name| std::env::var(name).ok())
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn literal_resolves_to_itself() {
        let secret = SecretRef::Literal("s3cret".into())
            .resolve(|_| None)
            .unwrap();
        assert_eq!(secret.expose(), "s3cret");
    }

    #[test]
    fn env_resolves_from_the_given_environment() {
        let secret = SecretRef::Env("IDP_SECRET".into())
            .resolve(|k| (k == "IDP_SECRET").then(|| "from-env".to_string()))
            .unwrap();
        assert_eq!(secret.expose(), "from-env");
    }

    #[test]
    fn missing_or_empty_env_is_an_error_that_names_the_variable() {
        let r = SecretRef::Env("IDP_SECRET".into());
        assert_eq!(
            r.resolve(|_| None),
            Err(SecretError::EnvNotSet("IDP_SECRET".into()))
        );
        assert_eq!(
            r.resolve(|_| Some(String::new())),
            Err(SecretError::EnvNotSet("IDP_SECRET".into()))
        );
    }

    #[test]
    fn debug_never_shows_the_value() {
        let literal = SecretRef::Literal("s3cret".into());
        assert!(!format!("{:?}", literal).contains("s3cret"));
        let resolved = literal.resolve(|_| None).unwrap();
        assert!(!format!("{:?}", resolved).contains("s3cret"));
    }
}
