use serde_json::json;

use crate::discovery::AuthServerMetadata;
use crate::keychain::{Presence, registration_hint};
use crate::oauth2::GrantType;
use crate::profile::{Inspection, ProfileData, ProfileError};
use crate::report::Format;
use crate::secret::SecretRef;
use crate::session::Session;
use crate::version::Version;

pub mod probe;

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
    observed: Option<Presence>,
) -> Check {
    match (secret, observed) {
        (None, _) => Check::new(name, Status::Ok, "not set"),
        (Some(SecretRef::Literal(_)), _) => Check::new(name, Status::Ok, "stored in the profile"),
        (Some(SecretRef::Command(line)), _) => Check::new(
            name,
            Status::Ok,
            format!("read by running {} when needed", line.program()),
        ),
        (Some(SecretRef::Env(var)), Some(Presence::Present)) => Check::new(
            name,
            Status::Ok,
            format!("environment variable {} is set", var),
        ),
        (Some(SecretRef::Env(var)), Some(Presence::Missing)) => Check::new(
            name,
            Status::Fail,
            format!("environment variable {} is not set", var),
        ),
        (Some(SecretRef::Env(var)), unconfirmed) => {
            not_checked(name, format!("environment variable {}", var), unconfirmed)
        }
        (Some(SecretRef::Keychain(item)), Some(Presence::Present)) => {
            Check::new(name, Status::Ok, format!("keychain item {} exists", item))
        }
        (Some(SecretRef::Keychain(item)), Some(Presence::Missing)) => Check::new(
            name,
            Status::Fail,
            format!(
                "keychain item {} was not found. {}",
                item,
                registration_hint(item)
            ),
        ),
        (Some(SecretRef::Keychain(item)), unconfirmed) => {
            not_checked(name, format!("keychain item {}", item), unconfirmed)
        }
    }
}

fn not_checked(name: &'static str, source: String, observed: Option<Presence>) -> Check {
    let detail = match observed {
        Some(Presence::Unknown(reason)) => format!("not checked: {} ({})", source, reason),
        _ => format!("not checked: {}", source),
    };
    Check::new(name, Status::Warn, detail)
}

pub fn read_profile(
    inspection: Result<Inspection, ProfileError>,
    running: Version,
) -> (Vec<Check>, Option<ProfileData>) {
    let read = Check::new("profile", Status::Ok, "read");
    match inspection {
        Err(e) => (
            vec![Check::new("profile", Status::Fail, e.to_string())],
            None,
        ),
        Ok(Inspection::Supported(data)) => {
            let mut checks = vec![read];
            checks.extend(data.min_aurl_version.map(|required| {
                Check::new(
                    "aurl version",
                    Status::Ok,
                    format!(
                        "the profile needs {} or later (running {})",
                        required, running
                    ),
                )
            }));
            (checks, Some(data))
        }
        Ok(Inspection::Unsupported { requirement, data }) => {
            let profile = match data {
                Ok(_) => read,
                Err(e) => Check::new(
                    "profile",
                    Status::Warn,
                    format!("{} (the profile is for a newer aurl)", e),
                ),
            };
            let version = Check::new("aurl version", Status::Fail, requirement.to_string());
            (vec![profile, version], None)
        }
    }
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
    use crate::profile::NewerAurlRequired;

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
        let missing = secret_available("client_secret", Some(&secret), Some(Presence::Missing));
        assert_eq!(missing.status, Status::Fail);
        let set = secret_available("client_secret", Some(&secret), Some(Presence::Present));
        assert_eq!(set.status, Status::Ok);
        let literal = SecretRef::Literal("SECRET-literal".to_string());
        let check = secret_available("client_secret", Some(&literal), None);
        assert!(!check.detail.contains("SECRET-literal"));
    }

    fn unsupported(data: Result<ProfileData, ProfileError>) -> Inspection {
        Inspection::Unsupported {
            requirement: NewerAurlRequired {
                name: "idp".to_string(),
                required: Version::new(1, 2, 0),
                running: Version::new(1, 1, 0),
            },
            data,
        }
    }

    fn named(checks: &[Check]) -> Vec<(&'static str, Status)> {
        checks.iter().map(|c| (c.name, c.status)).collect()
    }

    #[test]
    fn an_aurl_older_than_the_profile_requires_fails_the_check_and_stops() {
        let unreadable = Err(ProfileError::InvalidField {
            key: "client_secret".to_string(),
            message: "has an unsupported source `vault`".to_string(),
        });
        let (checks, data) = read_profile(Ok(unsupported(unreadable)), Version::new(1, 1, 0));
        assert_eq!(data, None);
        assert_eq!(
            named(&checks),
            vec![("profile", Status::Warn), ("aurl version", Status::Fail)]
        );
        assert!(checks[0].detail.contains("`vault`"), "{:?}", checks);
        assert_eq!(
            checks[1].detail,
            "profile `idp` requires aurl 1.2.0 or later (running 1.1.0)"
        );

        let readable = ProfileData::parse("min_aurl_version = \"1.2.0\"").unwrap();
        let (checks, data) = read_profile(Ok(unsupported(Ok(readable))), Version::new(1, 1, 0));
        assert_eq!(data, None);
        assert_eq!(
            named(&checks),
            vec![("profile", Status::Ok), ("aurl version", Status::Fail)]
        );
    }

    #[test]
    fn a_supported_profile_is_read_and_its_minimum_version_is_shown_when_set() {
        let data = ProfileData::parse("min_aurl_version = \"1.2.0\"").unwrap();
        let (checks, read) = read_profile(
            Ok(Inspection::Supported(data.clone())),
            Version::new(1, 2, 0),
        );
        assert_eq!(read, Some(data));
        assert_eq!(
            named(&checks),
            vec![("profile", Status::Ok), ("aurl version", Status::Ok)]
        );
        let none = ProfileData::parse("").unwrap();
        let (checks, _) = read_profile(Ok(Inspection::Supported(none)), Version::ZERO);
        assert_eq!(named(&checks), vec![("profile", Status::Ok)]);
        let (checks, read) = read_profile(Err(ProfileError::Syntax("x".into())), Version::ZERO);
        assert_eq!(read, None);
        assert_eq!(named(&checks), vec![("profile", Status::Fail)]);
    }

    #[test]
    fn a_keychain_item_is_checked_only_as_far_as_the_store_could_tell() {
        let item = KeychainItem::new("aurl", "idp").unwrap();
        let secret = SecretRef::Keychain(item);
        let status = |presence: Option<Presence>| {
            secret_available("client_secret", Some(&secret), presence).status
        };
        assert_eq!(status(Some(Presence::Present)), Status::Ok);
        assert_eq!(status(Some(Presence::Missing)), Status::Fail);
        assert_eq!(
            status(Some(Presence::Unknown("denied".into()))),
            Status::Warn
        );
        assert_eq!(status(None), Status::Warn);
        let missing = secret_available("client_secret", Some(&secret), Some(Presence::Missing));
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
