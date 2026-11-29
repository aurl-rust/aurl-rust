use serde_json::{Map, Value, json};

use crate::oauth2::OAuth2Config;
use crate::profile::{ProfileData, ProfileKey};
use crate::report::Format;
use crate::secret::SecretRef;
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
    match secret {
        SecretRef::Literal(_) => REDACTED.to_string(),
        SecretRef::Env(name) => format!("{{ env = {:?} }}", name),
        SecretRef::Command(line) => format!("{{ cmd = {:?} }} (arguments hidden)", line.program()),
        SecretRef::Keychain(item) => format!(
            "{{ keychain = {{ service = {:?}, account = {:?} }} }}",
            item.service(),
            item.account()
        ),
    }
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
                ProfileKey::MinAurlVersion => data
                    .min_aurl_version
                    .map(|v| (json!(v.to_string()), format!("{:?}", v.to_string()))),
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

pub fn show(name: &str, data: &ProfileData, running: Version, format: Format) -> String {
    let entries = entries(data);
    let unsupported = data
        .check_aurl_version(name, running)
        .err()
        .map(|e| e.to_string());
    match format {
        Format::Plain => {
            let mut lines: Vec<String> = entries
                .into_iter()
                .map(|(key, _, text)| format!("{} = {}", key.as_str(), text))
                .collect();
            lines.extend(unsupported.map(|message| format!("# unsupported: {}", message)));
            lines.join("\n")
        }
        Format::Json => {
            let settings: Map<String, Value> = entries
                .into_iter()
                .map(|(key, value, _)| (key.as_str().to_string(), value))
                .collect();
            let mut shown = json!({ "profile": name, "settings": settings });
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
            let text = show("dev", &data(), Version::running(), format);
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
            let text = show("dev", &data, Version::running(), format);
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
        let plain = show("dev", &data, Version::running(), Format::Plain);
        assert!(plain.contains("service = \"aurl\"") && plain.contains("account = \"idp\""));
        let json = show("dev", &data, Version::running(), Format::Json);
        assert!(
            json.contains(r#""keychain":{"account":"idp","service":"aurl"}"#),
            "{}",
            json
        );
    }

    #[test]
    fn show_lists_only_the_keys_that_are_set() {
        let text = show("dev", &data(), Version::running(), Format::Plain);
        assert_eq!(text.lines().count(), 4, "{}", text);
        assert!(text.starts_with("client_id = \"cid\""), "{}", text);
    }

    #[test]
    fn show_says_when_this_aurl_is_too_old_for_the_profile() {
        let data = ProfileData::parse("min_aurl_version = \"1.2.0\"\nclient_id = \"cid\"").unwrap();
        let old = Version::new(1, 1, 0);
        let plain = show("idp", &data, old, Format::Plain);
        assert!(plain.contains("min_aurl_version = \"1.2.0\""), "{}", plain);
        assert!(
            plain.ends_with(
                "# unsupported: profile `idp` requires aurl 1.2.0 or later (running 1.1.0)"
            ),
            "{}",
            plain
        );
        let json: Value = serde_json::from_str(&show("idp", &data, old, Format::Json)).unwrap();
        assert_eq!(json["settings"]["min_aurl_version"], "1.2.0");
        assert!(json["unsupported"].as_str().unwrap().contains("1.2.0"));
        let met = show("idp", &data, Version::new(1, 2, 0), Format::Json);
        assert!(!met.contains("unsupported"), "{}", met);
    }

    #[test]
    fn list_is_one_name_per_line_or_a_json_array() {
        let names = vec!["a".to_string(), "b".to_string()];
        assert_eq!(list(&names, Format::Plain), "a\nb");
        assert_eq!(list(&names, Format::Json), r#"{"profiles":["a","b"]}"#);
    }
}
