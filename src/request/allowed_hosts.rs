use std::fmt::{self, Display, Formatter};

use reqwest::Url;
use reqwest::header::{HOST, HeaderName};

use crate::host_pattern::{HostPattern, is_loopback};

#[derive(Debug, Clone, PartialEq)]
pub struct AllowedHosts(Vec<HostPattern>);

#[derive(Debug, PartialEq)]
pub enum Refusal {
    InvalidUrl,
    NotListed(String),
    NotHttps(String),
    HostHeader,
}

impl Display for Refusal {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::InvalidUrl => write!(
                f,
                "the URL is not valid, so it can not be checked against `allowed_hosts`"
            ),
            Refusal::NotListed(host) => {
                write!(f, "{} is not in `allowed_hosts` of the profile", host)
            }
            Refusal::NotHttps(host) => write!(
                f,
                "`allowed_hosts` requires https for {} (http is allowed only for localhost)",
                host
            ),
            Refusal::HostHeader => write!(
                f,
                "a Host header can not be set when the profile has `allowed_hosts`"
            ),
        }
    }
}

impl AllowedHosts {
    pub fn new(patterns: Vec<HostPattern>) -> AllowedHosts {
        AllowedHosts(patterns)
    }

    pub fn check<'a>(
        &self,
        url: &str,
        mut header_names: impl Iterator<Item = &'a HeaderName>,
    ) -> Result<(), Refusal> {
        let url = Url::parse(url).map_err(|_| Refusal::InvalidUrl)?;
        let host = url.host().ok_or(Refusal::InvalidUrl)?;
        if !self.0.iter().any(|pattern| pattern.matches(&host)) {
            return Err(Refusal::NotListed(host.to_string()));
        }
        let protected = match url.scheme() {
            "https" => true,
            "http" => is_loopback(&url),
            _ => false,
        };
        if !protected {
            return Err(Refusal::NotHttps(host.to_string()));
        }
        if header_names.any(|name| name == HOST) {
            return Err(Refusal::HostHeader);
        }
        Ok(())
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use proptest::prelude::*;
    use reqwest::header::ACCEPT;

    fn allowed(patterns: &[&str]) -> AllowedHosts {
        AllowedHosts::new(patterns.iter().map(|p| p.parse().unwrap()).collect())
    }

    fn check(patterns: &[&str], url: &str) -> Result<(), Refusal> {
        allowed(patterns).check(url, std::iter::empty())
    }

    #[test]
    fn a_listed_host_is_allowed_on_any_port_and_path() {
        for url in [
            "https://api.example.com",
            "https://API.example.com:8443/a?b=c#d",
            "https://user:pass@api.example.com/",
        ] {
            assert_eq!(check(&["api.example.com"], url), Ok(()), "{}", url);
        }
        assert_eq!(
            check(
                &["*.example.com", "other.test"],
                "https://eu.api.example.com/"
            ),
            Ok(())
        );
    }

    #[test]
    fn urls_that_only_look_like_a_listed_host_are_refused() {
        for (url, host) in [
            ("https://example.com/", "example.com"),
            ("https://evilapi.example.com/", "evilapi.example.com"),
            (
                "https://api.example.com.evil.test/",
                "api.example.com.evil.test",
            ),
            ("https://api.example.com@evil.test/", "evil.test"),
            ("https://evil.test\\@api.example.com/", "evil.test"),
            ("https://evil.test/https://api.example.com/", "evil.test"),
            ("https://evil.test#@api.example.com", "evil.test"),
            ("https://api.example.com./", "api.example.com."),
        ] {
            assert_eq!(
                check(&["api.example.com"], url),
                Err(Refusal::NotListed(host.to_string())),
                "{}",
                url
            );
        }
    }

    #[test]
    fn http_is_allowed_only_for_loopback() {
        let hosts = ["api.example.com", "localhost", "127.0.0.1", "[::1]"];
        for url in [
            "http://localhost:8080/",
            "http://127.0.0.1/",
            "http://[::1]:1/",
        ] {
            assert_eq!(check(&hosts, url), Ok(()), "{}", url);
        }
        for url in ["http://api.example.com/", "ftp://api.example.com/"] {
            assert_eq!(
                check(&hosts, url),
                Err(Refusal::NotHttps("api.example.com".to_string())),
                "{}",
                url
            );
        }
    }

    #[test]
    fn a_url_without_a_host_is_refused() {
        for url in ["", "api.example.com", "/path", "mailto:a@api.example.com"] {
            assert_eq!(
                check(&["api.example.com"], url),
                Err(Refusal::InvalidUrl),
                "{}",
                url
            );
        }
    }

    #[test]
    fn a_host_header_is_refused_even_for_a_listed_host() {
        let hosts = allowed(&["api.example.com"]);
        let url = "https://api.example.com/";

        assert_eq!(hosts.check(url, [ACCEPT].iter()), Ok(()));
        assert_eq!(
            hosts.check(url, [ACCEPT, HOST].iter()),
            Err(Refusal::HostHeader)
        );
    }

    proptest! {
        #[test]
        fn checking_never_panics(url in any::<String>()) {
            let _ = check(&["example.com", "*.example.com"], &url);
        }

        #[test]
        fn what_is_allowed_is_a_listed_host_over_a_protected_connection(
            scheme in "(https|http|ftp)",
            userinfo in "([a-z.]{1,12}@)?",
            host in "(example\\.com|api\\.example\\.com|evilexample\\.com|example\\.com\\.test|localhost|127\\.0\\.0\\.1)",
            separator in "[/\\\\?#]",
            rest in "[a-z@./:\\\\]{0,16}",
        ) {
            let url = format!("{scheme}://{userinfo}{host}{separator}{rest}");
            if check(&["example.com", "*.example.com", "localhost"], &url).is_ok() {
                let parsed = Url::parse(&url).unwrap();
                let sent_to = parsed.host_str().unwrap();
                prop_assert!(["example.com", "api.example.com", "localhost"].contains(&sent_to), "{}", url);
                prop_assert!(parsed.scheme() == "https" || sent_to == "localhost", "{}", url);
            }
        }
    }
}
