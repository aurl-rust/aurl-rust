use std::time::Duration;

use reqwest::StatusCode;
use reqwest::header::HeaderMap;
use serde_json::{Map, Value, json};

use crate::cli::AppError;
use crate::exec::ExecError;
use crate::init::InitError;
use crate::oauth2::{AccessTokenError, TokenState};
use crate::profile::{NewerAurlRequired, ProfileError};
use crate::request::{RequestError, TokenSource};
use crate::session::Session;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Format {
    Plain,
    Json,
}

pub fn response(
    status: StatusCode,
    headers: &HeaderMap,
    body: &str,
    elapsed: Duration,
    token: TokenSource,
) -> String {
    let mut by_name = Map::new();
    for name in headers.keys() {
        let values = headers
            .get_all(name)
            .iter()
            .map(|v| Value::String(String::from_utf8_lossy(v.as_bytes()).into_owned()))
            .collect();
        by_name.insert(name.to_string(), Value::Array(values));
    }
    json!({
        "status": status.as_u16(),
        "headers": by_name,
        "body": body,
        "duration_ms": u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
        "token": token.as_str(),
    })
    .to_string()
}

pub fn snippet(curl: &str, token: TokenSource) -> String {
    json!({ "curl": curl, "token": token.as_str() }).to_string()
}

pub fn session(session: &Session) -> String {
    let mut out = json!({
        "profile": session.profile,
        "grant": session.grant.as_str(),
        "state": session.state.as_str(),
        "refresh_token": session.refresh_token,
        "sign_in_needed": session.sign_in_needed(),
    });
    if let TokenState::Valid { expires_in } = session.state {
        out["expires_in"] = expires_in.into();
    }
    out.to_string()
}

pub fn logout(profile: &str, removed: bool) -> String {
    json!({ "profile": profile, "removed": removed }).to_string()
}

pub fn error(e: &AppError) -> String {
    let mut error = Map::new();
    error.insert("code".into(), code(e).into());
    error.insert("message".into(), e.to_string().into());
    if let Some(next) = next_action(e) {
        error.insert("next".into(), next.into());
    }
    json!({ "error": error }).to_string()
}

fn newer_aurl_required(e: &AppError) -> Option<&NewerAurlRequired> {
    match e {
        AppError::Profile(ProfileError::RequiresNewerAurl(requirement))
        | AppError::Init(InitError::Profile(ProfileError::RequiresNewerAurl(requirement))) => {
            Some(requirement)
        }
        _ => None,
    }
}

fn code(e: &AppError) -> &'static str {
    if newer_aurl_required(e).is_some() {
        return "aurl_too_old";
    }
    match e {
        AppError::Paths(_) => "paths",
        AppError::Config(_) => "invalid_config",
        AppError::Profile(_) => "profile",
        AppError::Init(_) => "init",
        AppError::Skill(_) => "skill",
        AppError::Exec(ExecError::RestrictedProfile(_)) => "host_not_allowed",
        AppError::Exec(ExecError::Spawn { .. }) => "exec_failed",
        AppError::Discovery(_) => "discovery_failed",
        AppError::InvalidOption(_) => "invalid_option",
        AppError::TokenCache(_) => "token_cache",
        AppError::RequestError(RequestError::OAuth(AccessTokenError::InteractionRequired(_))) => {
            "auth_required"
        }
        AppError::RequestError(RequestError::OAuth(_)) => "oauth_failed",
        AppError::RequestError(RequestError::Http(_)) => "http_failed",
        AppError::RequestError(RequestError::InvalidHeader(_)) => "invalid_header",
        AppError::RequestError(RequestError::HostNotAllowed(_)) => "host_not_allowed",
    }
}

fn next_action(e: &AppError) -> Option<String> {
    if let Some(requirement) = newer_aurl_required(e) {
        return Some(format!(
            "Install aurl {} or later, then retry. Do not remove `min_aurl_version` from the profile: the profile uses settings that this aurl does not understand.",
            requirement.required
        ));
    }
    match e {
        AppError::RequestError(RequestError::OAuth(AccessTokenError::InteractionRequired(
            profile,
        ))) => Some(format!(
            "A person must sign in once: run `aurl login {}`, then retry.",
            profile
        )),
        AppError::RequestError(RequestError::HostNotAllowed(_)) => Some(
            "Check the URL and the headers. Ask the owner of the profile before changing `allowed_hosts`."
                .to_string(),
        ),
        _ => None,
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use proptest::prelude::*;
    use reqwest::header::{HeaderValue, SET_COOKIE};

    fn parsed(s: &str) -> Value {
        serde_json::from_str(s).unwrap()
    }

    #[test]
    fn a_response_has_status_headers_body_and_duration() {
        let mut headers = HeaderMap::new();
        headers.append(SET_COOKIE, HeaderValue::from_static("a=1"));
        headers.append(SET_COOKIE, HeaderValue::from_static("b=2"));
        let out = parsed(&response(
            StatusCode::NOT_FOUND,
            &headers,
            "{\"x\":1}",
            Duration::from_millis(42),
            TokenSource::Cache,
        ));
        assert_eq!(out["status"], 404);
        assert_eq!(out["headers"]["set-cookie"], json!(["a=1", "b=2"]));
        assert_eq!(out["body"], "{\"x\":1}");
        assert_eq!(out["duration_ms"], 42);
        assert_eq!(out["token"], "cache");
    }

    #[test]
    fn a_snippet_is_wrapped_in_an_object() {
        assert_eq!(
            parsed(&snippet("curl 'https://a'", TokenSource::Issued)),
            json!({ "curl": "curl 'https://a'", "token": "issued" })
        );
    }

    #[test]
    fn needing_a_sign_in_is_auth_required_and_says_what_to_do() {
        let e = AppError::RequestError(RequestError::OAuth(AccessTokenError::InteractionRequired(
            "dev".to_string(),
        )));
        let out = parsed(&error(&e));
        assert_eq!(out["error"]["code"], "auth_required");
        assert!(
            out["error"]["message"]
                .as_str()
                .unwrap()
                .contains("browser")
        );
        assert!(
            out["error"]["next"]
                .as_str()
                .unwrap()
                .contains("`aurl login dev`")
        );
    }

    #[test]
    fn a_profile_for_a_newer_aurl_is_aurl_too_old_and_says_which_version_to_install() {
        let requirement = || {
            ProfileError::RequiresNewerAurl(NewerAurlRequired {
                name: "dev".to_string(),
                required: crate::version::Version::new(9, 1, 0),
                running: crate::version::Version::new(1, 0, 0),
            })
        };
        for e in [
            AppError::Profile(requirement()),
            AppError::Init(InitError::Profile(requirement())),
        ] {
            let out = parsed(&error(&e));
            assert_eq!(out["error"]["code"], "aurl_too_old");
            assert!(
                out["error"]["next"]
                    .as_str()
                    .unwrap()
                    .contains("Install aurl 9.1.0 or later")
            );
        }
        let other = parsed(&error(&AppError::Profile(ProfileError::Syntax("x".into()))));
        assert_eq!(other["error"]["code"], "profile");
        assert!(other["error"].get("next").is_none());
    }

    #[test]
    fn other_errors_have_a_code_and_no_next_action() {
        let e = AppError::RequestError(RequestError::InvalidHeader("x".into()));
        let out = parsed(&error(&e));
        assert_eq!(out["error"]["code"], "invalid_header");
        assert!(out["error"].get("next").is_none());
    }

    proptest! {
        #[test]
        fn any_body_survives_the_json_envelope(body in any::<String>()) {
            let out = parsed(&response(
                StatusCode::OK,
                &HeaderMap::new(),
                &body,
                Duration::ZERO,
                TokenSource::Issued,
            ));
            prop_assert_eq!(out["body"].as_str(), Some(body.as_str()));
        }
    }
}
