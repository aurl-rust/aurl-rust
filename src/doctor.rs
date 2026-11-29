use serde_json::json;

use crate::discovery::AuthServerMetadata;
use crate::keychain::{Presence, registration_hint};
use crate::oauth2::GrantType;
use crate::profile::ProfileData;
use crate::report::Format;
use crate::secret::SecretRef;
use crate::session::Session;
use crate::version::Version;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Status {
    Ok,
    Warn,
    Fail,
}

impl Status {
    fn as_str(self) -> &'static str {
        match self {
            Status::Ok => "ok",
            Status::Warn => "warn",
            Status::Fail => "fail",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    pub name: &'static str,
    pub status: Status,
    pub detail: String,
}

impl Check {
    pub fn new(name: &'static str, status: Status, detail: impl Into<String>) -> Check {
        Check {
            name,
            status,
            detail: detail.into(),
        }
    }
}

pub fn healthy(checks: &[Check]) -> bool {
    checks.iter().all(|c| c.status != Status::Fail)
}

pub fn server_support(grant: GrantType, metadata: &AuthServerMetadata) -> Vec<Check> {
    let mut checks = vec![if metadata.supports_grant(grant.metadata_name()) {
        Check::new(
            "grant supported",
            Status::Ok,
            format!("the server lists {}", grant.as_str()),
        )
    } else {
        Check::new(
            "grant supported",
            Status::Fail,
            format!(
                "the server does not list {} in grant_types_supported",
                grant.as_str()
            ),
        )
    }];
    if grant == GrantType::AuthorizationCode {
        checks.push(if metadata.supports_pkce_s256() {
            Check::new("PKCE", Status::Ok, "the server lists S256")
        } else {
            Check::new(
                "PKCE",
                Status::Warn,
                "the server does not list S256 in code_challenge_methods_supported, but aurl always uses PKCE (S256)",
            )
        });
    }
    checks
}

pub fn secret_available(
    name: &'static str,
    secret: Option<&SecretRef>,
    env_is_set: impl Fn(&str) -> bool,
    keychain: Option<&Presence>,
) -> Check {
    match secret {
        None => Check::new(name, Status::Ok, "not set"),
        Some(SecretRef::Literal(_)) => Check::new(name, Status::Ok, "stored in the profile"),
        Some(SecretRef::Env(var)) if env_is_set(var) => Check::new(
            name,
            Status::Ok,
            format!("environment variable {} is set", var),
        ),
        Some(SecretRef::Env(var)) => Check::new(
            name,
            Status::Fail,
            format!("environment variable {} is not set", var),
        ),
        Some(SecretRef::Keychain(item)) => match keychain {
            Some(Presence::Present) => {
                Check::new(name, Status::Ok, format!("keychain item {} exists", item))
            }
            Some(Presence::Missing) => Check::new(
                name,
                Status::Fail,
                format!(
                    "keychain item {} was not found. {}",
                    item,
                    registration_hint(item)
                ),
            ),
            Some(Presence::Unknown(reason)) => Check::new(
                name,
                Status::Warn,
                format!("not checked: keychain item {} ({})", item, reason),
            ),
            None => Check::new(
                name,
                Status::Warn,
                format!("not checked: keychain item {}", item),
            ),
        },
        Some(SecretRef::Command(line)) => Check::new(
            name,
            Status::Ok,
            format!("read by running {} when needed", line.program()),
        ),
    }
}

pub fn aurl_version(name: &str, data: &ProfileData, running: Version) -> Option<Check> {
    let required = data.min_aurl_version?;
    Some(match data.check_aurl_version(name, running) {
        Ok(()) => Check::new(
            "aurl version",
            Status::Ok,
            format!(
                "the profile needs {} or later (running {})",
                required, running
            ),
        ),
        Err(e) => Check::new("aurl version", Status::Fail, e.to_string()),
    })
}

pub fn token_cache(session: &Session) -> Check {
    if session.sign_in_needed() {
        Check::new(
            "cached token",
            Status::Warn,
            format!(
                "a person must sign in: run `aurl login {}`",
                session.profile
            ),
        )
    } else {
        Check::new("cached token", Status::Ok, session.state.as_str())
    }
}

pub fn render(profile: &str, checks: &[Check], format: Format) -> String {
    match format {
        Format::Plain => {
            let mut lines: Vec<String> = checks
                .iter()
                .map(|c| format!("[{}] {}: {}", c.status.as_str(), c.name, c.detail))
                .collect();
            lines.push(if healthy(checks) {
                format!("Profile {} looks healthy", profile)
            } else {
                format!("Profile {} has problems", profile)
            });
            lines.join("\n")
        }
        Format::Json => json!({
            "profile": profile,
            "healthy": healthy(checks),
            "checks": checks
                .iter()
                .map(|c| json!({ "name": c.name, "status": c.status.as_str(), "detail": c.detail }))
                .collect::<Vec<_>>(),
        })
        .to_string(),
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::keychain::KeychainItem;

    fn metadata(grants: Option<&[&str]>, pkce: Option<&[&str]>) -> AuthServerMetadata {
        let list = |l: Option<&[&str]>| l.map(|l| l.iter().map(|s| s.to_string()).collect());
        AuthServerMetadata {
            issuer: "https://idp.example.com".to_string(),
            authorization_endpoint: None,
            device_authorization_endpoint: None,
            token_endpoint: None,
            registration_endpoint: None,
            grant_types_supported: list(grants),
            code_challenge_methods_supported: list(pkce),
            scopes_supported: None,
            token_endpoint_auth_methods_supported: None,
        }
    }

    fn statuses(checks: &[Check]) -> Vec<Status> {
        checks.iter().map(|c| c.status).collect()
    }

    #[test]
    fn an_unlisted_grant_fails_and_a_missing_pkce_only_warns() {
        let server = metadata(Some(&["authorization_code"]), Some(&["S256"]));
        assert_eq!(
            statuses(&server_support(GrantType::AuthorizationCode, &server)),
            vec![Status::Ok, Status::Ok]
        );
        let server = metadata(Some(&["authorization_code"]), None);
        assert_eq!(
            statuses(&server_support(GrantType::AuthorizationCode, &server)),
            vec![Status::Ok, Status::Warn]
        );
        let server = metadata(Some(&["authorization_code"]), Some(&["S256"]));
        assert_eq!(
            statuses(&server_support(GrantType::ClientCredentials, &server)),
            vec![Status::Fail]
        );
    }

    #[test]
    fn a_secret_variable_that_is_not_set_fails_without_showing_any_value() {
        let secret = SecretRef::Env("IDP_SECRET".to_string());
        let missing = secret_available("client_secret", Some(&secret), |_| false, None);
        assert_eq!(missing.status, Status::Fail);
        let set = secret_available("client_secret", Some(&secret), |v| v == "IDP_SECRET", None);
        assert_eq!(set.status, Status::Ok);
        let literal = SecretRef::Literal("SECRET-literal".to_string());
        let check = secret_available("client_secret", Some(&literal), |_| false, None);
        assert!(!check.detail.contains("SECRET-literal"));
    }

    #[test]
    fn an_aurl_older_than_the_profile_requires_fails_the_check() {
        let data = ProfileData::parse("min_aurl_version = \"1.2.0\"").unwrap();
        let check = |running: Version| aurl_version("idp", &data, running).unwrap();
        let old = check(Version::new(1, 1, 0));
        assert_eq!(old.status, Status::Fail);
        assert_eq!(
            old.detail,
            "profile `idp` requires aurl 1.2.0 or later (running 1.1.0)"
        );
        assert_eq!(check(Version::new(1, 2, 0)).status, Status::Ok);
        let none = ProfileData::parse("").unwrap();
        assert_eq!(aurl_version("idp", &none, Version::ZERO), None);
    }

    #[test]
    fn a_keychain_item_is_checked_only_as_far_as_the_store_could_tell() {
        let item = KeychainItem::new("aurl", "idp").unwrap();
        let secret = SecretRef::Keychain(item);
        let status = |presence: Option<Presence>| {
            secret_available("client_secret", Some(&secret), |_| false, presence.as_ref()).status
        };
        assert_eq!(status(Some(Presence::Present)), Status::Ok);
        assert_eq!(status(Some(Presence::Missing)), Status::Fail);
        assert_eq!(
            status(Some(Presence::Unknown("denied".into()))),
            Status::Warn
        );
        assert_eq!(status(None), Status::Warn);
        let missing = secret_available(
            "client_secret",
            Some(&secret),
            |_| false,
            Some(&Presence::Missing),
        );
        assert!(missing.detail.contains("`aurl`") && missing.detail.contains("`idp`"));
    }

    #[test]
    fn only_a_failed_check_makes_the_report_unhealthy() {
        let ok = Check::new("a", Status::Ok, "");
        let warn = Check::new("b", Status::Warn, "");
        let fail = Check::new("c", Status::Fail, "");
        assert!(healthy(&[ok.clone(), warn.clone()]));
        assert!(!healthy(&[ok, warn, fail]));
    }

    #[test]
    fn the_report_names_every_check() {
        let checks = vec![
            Check::new("profile", Status::Ok, "read"),
            Check::new("token endpoint", Status::Fail, "refused"),
        ];
        let text = render("dev", &checks, Format::Plain);
        assert!(text.contains("[ok] profile: read"), "{}", text);
        assert!(text.contains("[fail] token endpoint: refused"), "{}", text);
        assert!(text.ends_with("Profile dev has problems"), "{}", text);
        let json = render("dev", &checks, Format::Json);
        assert!(json.contains(r#""healthy":false"#), "{}", json);
    }
}
