use std::str::FromStr;

use reqwest::Request;

use crate::redact::{is_sensitive_header, redact_url};

#[derive(Debug, Clone)]
pub enum Type {
    Curl,
    None,
}

impl FromStr for Type {
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_lowercase().as_str() {
            "curl" => Ok(Type::Curl),
            "none" => Ok(Type::None),
            _ => Err(String::from("UnknownType")),
        }
    }
    type Err = String;
}

pub trait Output {
    fn output(req: &Request) -> String;
}

const REDACTED: &str = "<redacted>";

pub struct Curl {}

impl Output for Curl {
    fn output(req: &Request) -> String {
        Curl::render(req, false)
    }
}

impl Curl {
    pub fn output_redacted(req: &Request) -> String {
        Curl::render(req, true)
    }

    fn render(req: &Request, redact: bool) -> String {
        let mut parts = vec![
            "curl".to_string(),
            "-X".to_string(),
            req.method().to_string(),
        ];
        for (name, value) in req.headers() {
            let value = if redact && is_sensitive_header(name) {
                REDACTED.into()
            } else {
                String::from_utf8_lossy(value.as_bytes())
            };
            parts.push("-H".to_string());
            parts.push(shell_quote(&format!("{}: {}", name, value)));
        }
        if let Some(body) = req.body().and_then(|b| b.as_bytes()) {
            parts.push("--data-raw".to_string());
            let body = if redact {
                REDACTED.into()
            } else {
                String::from_utf8_lossy(body)
            };
            parts.push(shell_quote(&body));
        }
        let url = if redact {
            redact_url(req.url())
        } else {
            req.url().to_string()
        };
        parts.push(shell_quote(&url));
        parts.join(" ")
    }
}

// POSIX sh: 単一引用符の中には ' を書けない（XCU 2.2.2 Single-Quotes）
pub fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

#[cfg(test)]
mod test {
    use super::*;
    use reqwest::Client;

    #[test]
    fn headers_and_url_are_quoted() {
        let req = Client::new()
            .request(reqwest::Method::GET, "https://example.com/test?a=1&b=2")
            .header("key_001", "value")
            .header("key_002", "value")
            .build()
            .unwrap();
        assert_eq!(
            Curl::output(&req),
            "curl -X GET -H 'key_001: value' -H 'key_002: value' 'https://example.com/test?a=1&b=2'"
        );
    }

    #[test]
    fn sensitive_headers_are_included() {
        let req = Client::new()
            .get("https://example.com/test")
            .basic_auth("username", Some("password"))
            .build()
            .unwrap();
        let auth = {
            use base64::Engine;
            base64::engine::general_purpose::STANDARD.encode("username:password")
        };
        assert_eq!(
            Curl::output(&req),
            format!(
                "curl -X GET -H 'authorization: Basic {}' 'https://example.com/test'",
                auth
            )
        );
    }

    #[test]
    fn body_is_passed_with_data_raw() {
        let req = Client::new()
            .post("https://example.com/test")
            .body(r#"{"name":"it's"}"#)
            .build()
            .unwrap();
        assert_eq!(
            Curl::output(&req),
            r#"curl -X POST --data-raw '{"name":"it'\''s"}' 'https://example.com/test'"#
        );
    }

    #[test]
    fn a_redacted_command_hides_credentials_query_values_and_the_body() {
        let req = Client::new()
            .post("https://example.com/test?access_token=SECRET-Q&page=2")
            .header("authorization", "Bearer SECRET-T")
            .header("x-api-key", "SECRET-K")
            .header("content-type", "application/json")
            .body("password=SECRET-D")
            .build()
            .unwrap();
        let text = Curl::output_redacted(&req);
        assert!(!text.contains("SECRET-"), "{}", text);
        assert!(
            text.contains("-H 'content-type: application/json'"),
            "{}",
            text
        );
        assert!(text.contains("-H 'authorization: <redacted>'"), "{}", text);
        assert!(
            text.contains("?access_token=<redacted>&page=<redacted>"),
            "{}",
            text
        );
        assert!(Curl::output(&req).contains("SECRET-T"));
    }

    #[test]
    fn quote_escapes_single_quote() {
        assert_eq!(shell_quote("a'b"), r#"'a'\''b'"#);
    }
}
