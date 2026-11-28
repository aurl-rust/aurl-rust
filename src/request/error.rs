use crate::oauth2::AccessTokenError;
use std::fmt::Display;

#[derive(Debug)]
pub enum RequestError {
    OAuth(AccessTokenError),
    Http(reqwest::Error),
    InvalidHeader(String),
}

impl std::error::Error for RequestError {}

impl Display for RequestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RequestError::OAuth(e) => write!(f, "OAuth Process Error. {}", e),
            RequestError::Http(e) => write!(f, "Http Process Error. {}", with_causes(e)),
            RequestError::InvalidHeader(s) => write!(f, "Invalid Request Header. {}", s),
        }
    }
}

/// エラーと、その原因（source）をつなげて表示する。
/// reqwest のエラーは「error sending request」のように要約だけを表示するため、
/// 証明書の検証失敗などの本当の原因が見えるようにする。
pub fn with_causes(e: &dyn std::error::Error) -> String {
    let mut message = e.to_string();
    let mut source = e.source();
    while let Some(cause) = source {
        let text = cause.to_string();
        if !message.contains(&text) {
            message.push_str(": ");
            message.push_str(&text);
        }
        source = cause.source();
    }
    message
}

#[cfg(test)]
mod test {
    use super::*;

    #[derive(Debug)]
    struct E(&'static str, Option<Box<E>>);
    impl Display for E {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "{}", self.0)
        }
    }
    impl std::error::Error for E {
        fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
            self.1.as_deref().map(|e| e as _)
        }
    }

    #[test]
    fn causes_are_joined() {
        let e = E(
            "error sending request",
            Some(Box::new(E("invalid peer certificate: UnknownIssuer", None))),
        );
        assert_eq!(
            with_causes(&e),
            "error sending request: invalid peer certificate: UnknownIssuer"
        );
    }

    #[test]
    fn duplicated_cause_is_skipped() {
        let e = E("connect error: refused", Some(Box::new(E("refused", None))));
        assert_eq!(with_causes(&e), "connect error: refused");
    }
}
