use std::str::FromStr;

use reqwest::Request;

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

pub struct Curl {}

impl Output for Curl {
    /// リクエストを、そのままシェルに貼り付けられる curl コマンドにする
    /// （値は単一引用符で囲み、本文は --data-raw で渡す）
    fn output(req: &Request) -> String {
        let mut parts = vec![
            "curl".to_string(),
            "-X".to_string(),
            req.method().to_string(),
        ];
        for (name, value) in req.headers() {
            let value = String::from_utf8_lossy(value.as_bytes());
            parts.push("-H".to_string());
            parts.push(shell_quote(&format!("{}: {}", name, value)));
        }
        if let Some(body) = req.body().and_then(|b| b.as_bytes()) {
            parts.push("--data-raw".to_string());
            parts.push(shell_quote(&String::from_utf8_lossy(body)));
        }
        parts.push(shell_quote(req.url().as_str()));
        parts.join(" ")
    }
}

// POSIX シェル向けに単一引用符で囲む（' は '\'' に置き換える）
fn shell_quote(s: &str) -> String {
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
    fn quote_escapes_single_quote() {
        assert_eq!(shell_quote("a'b"), r#"'a'\''b'"#);
    }
}
