use serde_json::{Map, Value, json};

use crate::oauth2::OAuth2Config;
use crate::profile::{Inspection, ProfileData, ProfileKey};
use crate::report::Format;
use crate::secret::SecretRef;
use crate::secret::toml::{Arguments, Masking, masked};
use crate::version::Version;

const REDACTED: &str = "<redacted>";

fn secret_json(secret: &SecretRef) -> Value {
    match secret {
        SecretRef::Literal(_) => json!(REDACTED),
        SecretRef::Env(name) => json!({ "env": name }),
        SecretRef::Command(line) => json!({ "cmd": line.program() }),
        SecretRef::Keychain(item) => {
            json!({ "keychain": { "service": item.service(), "account": item.account() } })
        }
    }
}

fn secret_text(secret: &SecretRef) -> String {
    masked(
        secret,
        Masking {
            literal: REDACTED,
            arguments: Arguments::Hidden,
        },
    )
}

fn version_entry(version: Version) -> (ProfileKey, Value, String) {
    let text = version.to_string();
    (
        ProfileKey::MinAurlVersion,
        json!(text),
        format!("{:?}", text),
    )
}

fn entries(data: &ProfileData) -> Vec<(ProfileKey, Value, String)> {
    let string = |v: &Option<String>| v.as_ref().map(|s| (json!(s), format!("{:?}", s)));
    let list = |v: &Option<Vec<String>>| v.as_ref().map(|l| (json!(l), format!("{:?}", l)));
    let secret = |v: &Option<SecretRef>| v.as_ref().map(|s| (secret_json(s), secret_text(s)));
    let count = |v: &Option<usize>| v.map(|n| (json!(n), n.to_string()));
    ProfileKey::ALL
        .into_iter()
        .filter_map(|key| {
            let found = match key {
                ProfileKey::MinAurlVersion => data.min_aurl_version.map(|v| {
                    let (_, value, text) = version_entry(v);
                    (value, text)
                }),
                ProfileKey::AuthServer => string(&data.auth_server),
                ProfileKey::GrantType => string(&data.grant_type),
                ProfileKey::ClientId => string(&data.client_id),
                ProfileKey::ClientSecret => secret(&data.client_secret),
                ProfileKey::Username => string(&data.username),
                ProfileKey::Password => secret(&data.password),
                ProfileKey::Scopes => string(&data.scopes),
                ProfileKey::Redirect => string(&data.redirect),
                ProfileKey::AuthServerAuthEndpoint => string(&data.auth_server_auth_endpoint),
                ProfileKey::AuthServerDeviceEndpoint => string(&data.auth_server_device_endpoint),
                ProfileKey::AuthServerTokenEndpoint => string(&data.auth_server_token_endpoint),
                ProfileKey::DefaultContentType => string(&data.default_content_type),
                ProfileKey::DefaultUserAgent => string(&data.default_user_agent),
                ProfileKey::DefaultAuthHeaderTemplate => string(&data.default_auth_header_template),
                ProfileKey::RedirectPolicy => string(&data.redirect_policy),
                ProfileKey::RedirectAllow => list(&data.redirect_allow),
                ProfileKey::MaxRedirects => count(&data.max_redirects),
                ProfileKey::AllowedHosts => list(&data.allowed_hosts),
            };
            found.map(|(value, text)| (key, value, text))
        })
        .collect()
}

pub fn list(names: &[String], format: Format) -> String {
    match format {
        Format::Plain => names.join("\n"),
        Format::Json => json!({ "profiles": names }).to_string(),
    }
}

pub fn show(name: &str, inspection: &Inspection, format: Format) -> String {
    let (entries, unreadable, unsupported) = match inspection {
        Inspection::Supported(data) => (entries(data), None, None),
        Inspection::Unsupported {
            requirement,
            data: Ok(data),
        } => (entries(data), None, Some(requirement.to_string())),
        Inspection::Unsupported {
            requirement,
            data: Err(e),
        } => (
            vec![version_entry(requirement.required)],
            Some(e.to_string()),
            Some(requirement.to_string()),
        ),
    };
    match format {
        Format::Plain => {
            let mut lines: Vec<String> = entries
                .into_iter()
                .map(|(key, _, text)| format!("{} = {}", key.as_str(), text))
                .collect();
            lines.extend(unreadable.map(|message| format!("# other keys not shown: {}", message)));
            lines.extend(unsupported.map(|message| format!("# unsupported: {}", message)));
            lines.join("\n")
        }
        Format::Json => {
            let settings: Map<String, Value> = entries
                .into_iter()
                .map(|(key, value, _)| (key.as_str().to_string(), value))
                .collect();
            let mut shown = json!({ "profile": name, "settings": settings });
            if let Some(message) = unreadable {
                shown["unreadable"] = json!(message);
            }
            if let Some(message) = unsupported {
                shown["unsupported"] = json!(message);
            }
            shown.to_string()
        }
    }
}

pub fn validated(name: &str, config: &OAuth2Config, format: Format) -> String {
    let grant = config.grant.kind().as_str();
    match format {
        Format::Plain => format!(
            "Profile {} is valid (grant: {}, token endpoint: {})",
            name, grant, config.token_endpoint
        ),
        Format::Json => json!({
            "profile": name,
            "valid": true,
            "grant": grant,
            "token_endpoint": config.token_endpoint,
        })
        .to_string(),
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::profile::{NewerAurlRequired, ProfileError};

    fn data() -> ProfileData {
        ProfileData::parse(
            r#"
            client_id = "cid"
            client_secret = "SECRET-literal"
            password = { env = "PW" }
            allowed_hosts = ["api.example.com"]
            "#,
        )
        .unwrap()
    }

    #[test]
    fn a_literal_secret_is_never_shown() {
        for format in [Format::Plain, Format::Json] {
            let text = show("dev", &Inspection::Supported(data()), format);
            assert!(!text.contains("SECRET-literal"), "{}", text);
            assert!(text.contains("<redacted>"), "{}", text);
            assert!(text.contains("PW"), "{}", text);
        }
    }

    #[test]
    fn a_command_secret_shows_only_the_program() {
        let data =
            ProfileData::parse(r#"client_secret = { cmd = ["pass", "SECRET-arg"] }"#).unwrap();
        for format in [Format::Plain, Format::Json] {
            let text = show("dev", &Inspection::Supported(data.clone()), format);
            assert!(text.contains("pass"), "{}", text);
            assert!(!text.contains("SECRET-arg"), "{}", text);
        }
    }

    #[test]
    fn a_keychain_secret_shows_the_item_in_both_formats() {
        let data = ProfileData::parse(
            r#"client_secret = { keychain = { service = "aurl", account = "idp" } }"#,
        )
        .unwrap();
        let plain = show("dev", &Inspection::Supported(data.clone()), Format::Plain);
        assert!(plain.contains("service = \"aurl\"") && plain.contains("account = \"idp\""));
        let json = show("dev", &Inspection::Supported(data.clone()), Format::Json);
        assert!(
            json.contains(r#""keychain":{"account":"idp","service":"aurl"}"#),
            "{}",
            json
        );
    }

    #[test]
    fn a_name_with_non_ascii_characters_is_quoted_as_toml_not_as_rust() {
        let data = ProfileData::parse("client_secret = { env = \"名前\\t\" }").unwrap();
        let text = show("dev", &Inspection::Supported(data), Format::Plain);
        assert_eq!(text, "client_secret = { env = \"名前\\t\" }");
    }

    #[test]
    fn show_lists_only_the_keys_that_are_set() {
        let text = show("dev", &Inspection::Supported(data()), Format::Plain);
        assert_eq!(text.lines().count(), 4, "{}", text);
        assert!(text.starts_with("client_id = \"cid\""), "{}", text);
    }

    fn too_old(data: Result<ProfileData, ProfileError>) -> Inspection {
        Inspection::Unsupported {
            requirement: NewerAurlRequired {
                name: "idp".to_string(),
                required: Version::new(1, 2, 0),
                running: Version::new(1, 1, 0),
            },
            data,
        }
    }

    const UNSUPPORTED: &str =
        "# unsupported: profile `idp` requires aurl 1.2.0 or later (running 1.1.0)";

    #[test]
    fn show_says_when_this_aurl_is_too_old_for_the_profile() {
        let data = ProfileData::parse("min_aurl_version = \"1.2.0\"\nclient_id = \"cid\"").unwrap();
        let old = too_old(Ok(data.clone()));
        let plain = show("idp", &old, Format::Plain);
        assert!(plain.contains("min_aurl_version = \"1.2.0\""), "{}", plain);
        assert!(plain.contains("client_id = \"cid\""), "{}", plain);
        assert!(plain.ends_with(UNSUPPORTED), "{}", plain);
        let json: Value = serde_json::from_str(&show("idp", &old, Format::Json)).unwrap();
        assert_eq!(json["settings"]["min_aurl_version"], "1.2.0");
        assert!(json["unsupported"].as_str().unwrap().contains("1.2.0"));
        assert!(json.get("unreadable").is_none(), "{}", json);
        let met = show("idp", &Inspection::Supported(data), Format::Json);
        assert!(!met.contains("unsupported"), "{}", met);
    }

    #[test]
    fn show_says_the_profile_is_too_new_even_when_the_other_keys_can_not_be_read() {
        let old = too_old(Err(ProfileError::InvalidField {
            key: "client_secret".to_string(),
            message: "has an unsupported source `vault`".to_string(),
        }));
        let plain = show("idp", &old, Format::Plain);
        assert!(
            plain.starts_with("min_aurl_version = \"1.2.0\"\n"),
            "{}",
            plain
        );
        assert!(plain.contains("# other keys not shown: "), "{}", plain);
        assert!(plain.ends_with(UNSUPPORTED), "{}", plain);
        let json: Value = serde_json::from_str(&show("idp", &old, Format::Json)).unwrap();
        assert_eq!(json["settings"], json!({ "min_aurl_version": "1.2.0" }));
        assert!(json["unreadable"].as_str().unwrap().contains("`vault`"));
        assert!(json["unsupported"].as_str().unwrap().contains("1.2.0"));
    }

    #[test]
    fn list_is_one_name_per_line_or_a_json_array() {
        let names = vec!["a".to_string(), "b".to_string()];
        assert_eq!(list(&names, Format::Plain), "a\nb");
        assert_eq!(list(&names, Format::Json), r#"{"profiles":["a","b"]}"#);
    }
}
