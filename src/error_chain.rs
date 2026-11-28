use std::error::Error;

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
    use std::fmt::Display;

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
