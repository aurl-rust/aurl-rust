use std::fmt::{self, Debug, Formatter};
use std::str::FromStr;

use reqwest::Url;
use reqwest::header::{CONTENT_LOCATION, HeaderMap, HeaderName, HeaderValue, LOCATION};

const REDACTED: &str = "<redacted>";

pub fn is_sensitive_header(name: &HeaderName) -> bool {
    let name = name.as_str();
    matches!(name, "cookie" | "set-cookie")
        || ["auth", "token", "secret", "key", "password", "credential"]
            .iter()
            .any(|word| name.contains(word))
}

pub fn redact_url(url: &Url) -> String {
    if url.cannot_be_a_base() {
        return REDACTED.to_string();
    }
    let mut out = format!("{}://", url.scheme());
    if !url.username().is_empty() || url.password().is_some() {
        out.push_str(REDACTED);
        out.push('@');
    }
    out.push_str(url.host_str().unwrap_or_default());
    if let Some(port) = url.port() {
        out.push_str(&format!(":{}", port));
    }
    out.push_str(url.path());
    if let Some(query) = url.query() {
        out.push('?');
        out.push_str(&redact_query(query));
    }
    if url.fragment().is_some() {
        out.push('#');
        out.push_str(REDACTED);
    }
    out
}

fn redact_query(query: &str) -> String {
    query
        .split('&')
        .map(|pair| match pair.split_once('=') {
            Some((key, _)) => format!("{}={}", key, REDACTED),
            None if pair.is_empty() => String::new(),
            None => REDACTED.to_string(),
        })
        .collect::<Vec<_>>()
        .join("&")
}

pub fn redact_url_str(url: &str) -> String {
    match Url::parse(url) {
        Ok(url) => redact_url(&url),
        Err(_) => REDACTED.to_string(),
    }
}

fn redact_location(location: &str) -> String {
    match Url::parse(location) {
        Ok(url) => redact_url(&url),
        Err(_) if location.starts_with("//") && location.contains('@') => REDACTED.to_string(),
        Err(_) => match location.split_once(['?', '#']) {
            Some((path, _)) => format!("{}?{}", path, REDACTED),
            None => location.to_string(),
        },
    }
}

pub fn redact_argument(argument: &str, separator: char) -> String {
    argument
        .split_once(separator)
        .and_then(|(name, _)| HeaderName::from_str(name.trim()).ok())
        .map_or_else(
            || REDACTED.to_string(),
            |name| format!("{}{}{}", name, separator, REDACTED),
        )
}

pub struct Redacted;

impl Debug for Redacted {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(REDACTED)
    }
}

pub struct ByteCount(pub usize);

impl Debug for ByteCount {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "<{} bytes>", self.0)
    }
}

pub struct RedactedHeaders<'a>(pub &'a HeaderMap);

impl Debug for RedactedHeaders<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_map()
            .entries(
                self.0
                    .iter()
                    .map(|(name, value)| (name.as_str(), RedactedValue(name, value))),
            )
            .finish()
    }
}

struct RedactedValue<'a>(&'a HeaderName, &'a HeaderValue);

impl Debug for RedactedValue<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let RedactedValue(name, value) = *self;
        if value.is_sensitive() || is_sensitive_header(name) {
            Redacted.fmt(f)
        } else if *name == LOCATION || *name == CONTENT_LOCATION {
            redact_location(&String::from_utf8_lossy(value.as_bytes())).fmt(f)
        } else {
            value.fmt(f)
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use proptest::prelude::*;

    fn sensitive(name: &str) -> bool {
        is_sensitive_header(&HeaderName::from_str(name).unwrap())
    }

    #[test]
    fn credential_headers_are_sensitive() {
        for name in [
            "Authorization",
            "Proxy-Authorization",
            "Cookie",
            "Set-Cookie",
            "X-Api-Key",
            "X-Auth-Token",
            "X-Client-Secret",
            "X-Password",
            "X-Amz-Credential",
        ] {
            assert!(sensitive(name), "{}", name);
        }
        for name in ["Accept", "Content-Type", "User-Agent", "X-Request-Id"] {
            assert!(!sensitive(name), "{}", name);
        }
    }

    #[test]
    fn url_keeps_everything_but_userinfo_values_and_fragment() {
        assert_eq!(
            redact_url_str("https://u:p@example.com:8443/a/b?access_token=x&flag&k=#frag"),
            "https://<redacted>@example.com:8443/a/b?access_token=<redacted>&<redacted>&k=<redacted>#<redacted>"
        );
        assert_eq!(redact_url_str("http://[::1]:80/p"), "http://[::1]/p");
    }

    #[test]
    fn a_url_without_an_authority_is_hidden_entirely() {
        for url in ["user:pw@example.com", "localhost:8080/a?t=x", "/a?t=x", ""] {
            assert_eq!(redact_url_str(url), REDACTED, "{}", url);
        }
    }

    #[test]
    fn headers_hide_sensitive_values_only() {
        let mut headers = HeaderMap::new();
        headers.insert("set-cookie", HeaderValue::from_static("sid=hidden-1"));
        let mut marked = HeaderValue::from_static("hidden-2");
        marked.set_sensitive(true);
        headers.insert("x-custom", marked);
        headers.insert(LOCATION, HeaderValue::from_static("/next?code=hidden-3"));
        headers.insert("accept", HeaderValue::from_static("text/plain"));

        let text = format!("{:?}", RedactedHeaders(&headers));

        assert!(!text.contains("hidden"), "{}", text);
        assert!(text.contains(r#""accept": "text/plain""#), "{}", text);
        assert!(text.contains("/next?<redacted>"), "{}", text);
    }

    #[test]
    fn location_is_redacted_in_every_form() {
        for location in [
            "https://u:hidden@example.com/a",
            "//u:hidden@example.com/a",
            "https://example.com/a?code=hidden",
            "a?code=hidden",
            "/a#hidden",
        ] {
            let text = redact_location(location);
            assert!(!text.contains("hidden"), "{} -> {}", location, text);
        }
    }

    #[test]
    fn argument_keeps_only_a_valid_name() {
        assert_eq!(redact_argument("X-A: v", ':'), "x-a:<redacted>");
        assert_eq!(redact_argument("x-a=v $token", '='), "x-a=<redacted>");
        assert_eq!(redact_argument("Authorization Bearer v", ':'), REDACTED);
        assert_eq!(redact_argument("Authorization Bearer v: w", ':'), REDACTED);
    }

    proptest! {
        #[test]
        fn sensitivity_ignores_case(name in "[a-zA-Z-]{1,30}") {
            prop_assert_eq!(sensitive(&name), sensitive(&name.to_ascii_uppercase()));
            prop_assert_eq!(sensitive(&name), sensitive(&name.to_ascii_lowercase()));
        }

        #[test]
        fn redacted_url_has_no_secret_part(
            user in "SECRET[0-9]{1,8}",
            password in "SECRET[0-9]{1,8}",
            query in prop::collection::vec(("[a-z]{0,6}", "SECRET[a-zA-Z0-9%+=?/]{0,12}"), 1..5),
            bare in "SECRET[0-9]{1,8}",
            fragment in "SECRET[0-9]{1,8}",
        ) {
            let query: Vec<String> = query.iter().map(|(k, v)| format!("{}={}", k, v)).collect();
            let url = format!(
                "https://{}:{}@example.com/p?{}&{}#{}",
                user, password, query.join("&"), bare, fragment
            );
            let redacted = redact_url_str(&url);
            prop_assert!(!redacted.contains("SECRET"), "{} -> {}", url, redacted);
        }

        #[test]
        fn redaction_never_panics(text in "\\PC{0,60}") {
            redact_url_str(&text);
            redact_location(&text);
            redact_argument(&text, ':');
        }
    }
}
