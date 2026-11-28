use std::error::Error;
use std::fmt::{self, Display, Formatter};

use crate::redact::redact_url;

#[derive(Debug)]
pub struct HttpError {
    error: reqwest::Error,
    url: Option<String>,
}

impl HttpError {
    pub fn is_connect(&self) -> bool {
        self.error.is_connect()
    }

    pub fn status(&self) -> Option<reqwest::StatusCode> {
        self.error.status()
    }
}

impl From<reqwest::Error> for HttpError {
    fn from(error: reqwest::Error) -> Self {
        let url = error.url().map(redact_url);
        HttpError {
            error: error.without_url(),
            url,
        }
    }
}

impl Display for HttpError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        Display::fmt(&self.error, f)?;
        match &self.url {
            Some(url) => write!(f, " for url ({})", url),
            None => Ok(()),
        }
    }
}

impl Error for HttpError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.error.source()
    }
}

/// reqwest の `Error` の `Display` は原因を含まない（reqwest src/error.rs `impl fmt::Display for Error`）
pub fn with_causes(e: &dyn Error) -> String {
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
    use crate::test_support::client;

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

    #[tokio::test]
    async fn an_http_error_shows_no_query_value_in_display_or_debug() {
        let error = client()
            .get("http://127.0.0.1:9/api?access_token=hidden")
            .send()
            .await
            .unwrap_err();

        let error = HttpError::from(error);

        for text in [with_causes(&error), format!("{:?}", error)] {
            assert!(!text.contains("hidden"), "{}", text);
        }
        assert!(
            with_causes(&error).contains("/api?access_token=<redacted>"),
            "{}",
            error
        );
        assert!(error.is_connect());
    }

    #[test]
    fn duplicated_cause_is_skipped() {
        let e = E("connect error: refused", Some(Box::new(E("refused", None))));
        assert_eq!(with_causes(&e), "connect error: refused");
    }
}
