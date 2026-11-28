//! シークレット（client_secret、password）の参照と、解決した値。
//!
//! プロファイルには値そのものではなく「参照」を書ける。解決は、値が必要になる直前
//! （トークンを取りに行くとき）に行う。キャッシュのトークンが有効なら、参照先を呼ばない。
//!
//! | 書き方（TOML）                    | 意味                            |
//! |-----------------------------------|---------------------------------|
//! | `client_secret = "value"`         | 平文（非推奨）                  |
//! | `client_secret = { env = "NAME" }`| 環境変数 `NAME` の値            |
//!
//! 文字列は常に平文として扱い、参照は必ずテーブルで書く（値と参照を取り違えないため）。
//! 外部コマンドやキーチェーンなどの参照は、同じ形式でキーを足して対応する（#105）。

use std::fmt::{self, Display};

/// 解決済みのシークレット。`Debug` には値を出さない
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

/// プロファイルに書かれたシークレットの参照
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
    /// 値を取り出す。`get_env` は環境変数の読み方（テストで実際の環境に触れないため引数にしている）
    pub fn resolve(&self, get_env: impl Fn(&str) -> Option<String>) -> Result<Secret, SecretError> {
        match self {
            SecretRef::Literal(value) => Ok(Secret(value.clone())),
            SecretRef::Env(name) => get_env(name)
                .filter(|v| !v.is_empty())
                .map(Secret)
                .ok_or_else(|| SecretError::EnvNotSet(name.clone())),
        }
    }

    /// 実際の環境変数から取り出す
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
