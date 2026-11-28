use std::fmt::Display;
use std::str::FromStr;

use url::{Host, Url};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostPattern {
    Exact(Host<String>),
    SubdomainsOf(String),
}

#[derive(Debug, PartialEq, Eq)]
pub struct HostPatternError(String);

impl Display for HostPatternError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "invalid host pattern {:?}: expected a host such as example.com, or *.example.com for its subdomains",
            self.0
        )
    }
}

impl FromStr for HostPattern {
    type Err = HostPatternError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let invalid = || HostPatternError(s.to_string());
        let (wildcard, name) = match s.strip_prefix("*.") {
            Some(rest) => (true, rest),
            None => (false, s),
        };
        let host = Host::parse(name).map_err(|_| invalid())?;
        match &host {
            Host::Domain(domain) if domain.starts_with('.') || domain.contains('*') => {
                Err(invalid())
            }
            Host::Domain(domain) if wildcard => Ok(HostPattern::SubdomainsOf(domain.clone())),
            _ if wildcard => Err(invalid()),
            _ => Ok(HostPattern::Exact(host)),
        }
    }
}

impl HostPattern {
    pub fn matches(&self, host: &Host<&str>) -> bool {
        match self {
            HostPattern::Exact(expected) => expected == host,
            HostPattern::SubdomainsOf(parent) => {
                matches!(host, Host::Domain(domain) if is_subdomain(domain, parent))
            }
        }
    }
}

pub fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(domain)) => domain == "localhost",
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

pub fn is_subdomain(domain: &str, parent: &str) -> bool {
    domain
        .strip_suffix(parent)
        .and_then(|rest| rest.strip_suffix('.'))
        .is_some_and(|labels| !labels.is_empty())
}

#[cfg(test)]
mod test {
    use super::*;
    use proptest::prelude::*;

    fn pattern(s: &str) -> HostPattern {
        s.parse().unwrap()
    }

    fn matches(p: &str, host: &str) -> bool {
        let url = Url::parse(&format!("http://{}/", host)).unwrap();
        pattern(p).matches(&url.host().unwrap())
    }

    #[test]
    fn a_plain_pattern_matches_only_that_host() {
        assert!(matches("example.com", "example.com"));
        assert!(matches("EXAMPLE.com", "example.COM"));
        assert!(!matches("example.com", "api.example.com"));
        assert!(!matches("example.com", "evilexample.com"));
        assert!(!matches("example.com", "example.com.evil.test"));
        assert!(matches("127.0.0.1", "127.0.0.1"));
        assert!(matches("[::1]", "[::1]"));
        assert!(!matches("localhost", "127.0.0.1"));
    }

    #[test]
    fn a_wildcard_matches_subdomains_but_not_the_domain_itself() {
        assert!(matches("*.example.com", "api.example.com"));
        assert!(matches("*.example.com", "eu.api.example.com"));
        assert!(!matches("*.example.com", "example.com"));
        assert!(!matches("*.example.com", "evilexample.com"));
        assert!(!matches("*.example.com", "api.example.com.evil.test"));
    }

    #[test]
    fn rejects_what_is_not_a_host_or_a_leading_wildcard() {
        for s in [
            "",
            "*",
            "*.",
            "*..com",
            ".example.com",
            "a*.example.com",
            "*.*.example.com",
            "example.*",
            "*.127.0.0.1",
            "*.[::1]",
            "example.com:443",
            "https://example.com",
            "example.com/path",
            "user@example.com",
        ] {
            assert!(s.parse::<HostPattern>().is_err(), "{:?}", s);
        }
    }

    proptest! {
        #[test]
        fn parsing_never_panics(s in any::<String>()) {
            let _ = s.parse::<HostPattern>();
        }

        #[test]
        fn a_wildcard_requires_a_dot_before_the_parent(
            parent in "[a-z]{1,8}\\.(com|test)",
            label in "[a-z]{1,8}",
        ) {
            let p = pattern(&format!("*.{}", parent));
            let subdomain = format!("{}.{}", label, parent);
            let glued = format!("{}{}", label, parent);
            let suffixed = format!("{}.evil.invalid", parent);
            prop_assert!(p.matches(&Host::Domain(&subdomain)));
            prop_assert!(!p.matches(&Host::Domain(&glued)));
            prop_assert!(!p.matches(&Host::Domain(&suffixed)));
        }
    }
}
