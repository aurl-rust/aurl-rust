use crate::digest::sha256_hex;
use crate::profile::{ProfileData, ProfileError};
use crate::secret::SecretRef;

#[derive(Debug, Clone)]
pub struct OAuth2Config {
    pub grant: Grant,
    pub token_endpoint: String,
    pub client_id: String,
    pub client_secret: Option<SecretRef>,
    pub scopes: String,
    pub default_content_type: Option<String>,
    pub default_user_agent: Option<String>,
    pub default_auth_header_template: Option<String>,
    pub fingerprint: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Grant {
    Password {
        username: String,
        password: SecretRef,
    },
    ClientCredentials,
    AuthorizationCode {
        auth_endpoint: String,
        redirect: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GrantType {
    AuthorizationCode,
    ClientCredentials,
    Password,
}

impl GrantType {
    pub fn as_str(self) -> &'static str {
        match self {
            GrantType::AuthorizationCode => "authorization_code",
            GrantType::ClientCredentials => "client_credentials",
            GrantType::Password => "password",
        }
    }

    pub fn parse(value: &str) -> Option<GrantType> {
        match value {
            "authorization_code" | "auth" => Some(GrantType::AuthorizationCode),
            "client_credentials" | "client" => Some(GrantType::ClientCredentials),
            "password" => Some(GrantType::Password),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Endpoints {
    pub token: Option<String>,
    pub authorization: Option<String>,
}

pub fn fingerprint(data: &ProfileData) -> String {
    let grant = data
        .grant_type
        .as_deref()
        .and_then(GrantType::parse)
        .map(GrantType::as_str)
        .unwrap_or_default();
    sha256_hex(&[
        data.auth_server.as_deref().unwrap_or_default(),
        data.auth_server_token_endpoint
            .as_deref()
            .unwrap_or_default(),
        data.client_id.as_deref().unwrap_or_default(),
        data.username.as_deref().unwrap_or_default(),
        grant,
        data.scopes.as_deref().unwrap_or_default(),
    ])
}

pub fn needs_discovery(data: &ProfileData) -> bool {
    let needs_authorization_endpoint = data.grant_type.as_deref().and_then(GrantType::parse)
        == Some(GrantType::AuthorizationCode)
        && data.auth_server_auth_endpoint.is_none();
    data.auth_server.is_some()
        && (data.auth_server_token_endpoint.is_none() || needs_authorization_endpoint)
}

impl OAuth2Config {
    pub fn from_profile(
        data: &ProfileData,
        discovered: &Endpoints,
    ) -> Result<OAuth2Config, ProfileError> {
        let missing = |key: &str| ProfileError::MissingField(key.to_string());
        let required =
            |value: &Option<String>, key: &str| value.clone().ok_or_else(|| missing(key));

        let grant_type = required(&data.grant_type, "grant_type")?;
        let grant = match GrantType::parse(&grant_type) {
            Some(GrantType::Password) => Grant::Password {
                username: required(&data.username, "username")?,
                password: data.password.clone().ok_or_else(|| missing("password"))?,
            },
            Some(GrantType::ClientCredentials) => Grant::ClientCredentials,
            Some(GrantType::AuthorizationCode) => Grant::AuthorizationCode {
                auth_endpoint: data
                    .auth_server_auth_endpoint
                    .clone()
                    .or_else(|| discovered.authorization.clone())
                    .ok_or_else(|| missing("auth_server_auth_endpoint (or set auth_server)"))?,
                redirect: required(&data.redirect, "redirect")?,
            },
            None => return Err(ProfileError::InvalidGrantType(grant_type)),
        };

        Ok(OAuth2Config {
            grant,
            token_endpoint: data
                .auth_server_token_endpoint
                .clone()
                .or_else(|| discovered.token.clone())
                .ok_or_else(|| missing("auth_server_token_endpoint (or set auth_server)"))?,
            client_id: required(&data.client_id, "client_id")?,
            client_secret: data.client_secret.clone(),
            scopes: required(&data.scopes, "scopes")?,
            default_content_type: data.default_content_type.clone(),
            default_user_agent: data.default_user_agent.clone(),
            default_auth_header_template: data.default_auth_header_template.clone(),
            fingerprint: fingerprint(data),
        })
    }
}

#[cfg(test)]
mod test {
    use super::*;

    fn load(toml: &str, discovered: &Endpoints) -> Result<OAuth2Config, ProfileError> {
        OAuth2Config::from_profile(&ProfileData::parse(toml).unwrap(), discovered)
    }

    const COMMON: &str = "
        auth_server_token_endpoint = \"https://auth.example.com/token\"
        client_id = \"cid\"
        scopes = \"read\"
    ";

    fn with(extra: &str) -> String {
        format!("{}\n{}", COMMON, extra)
    }

    fn none() -> Endpoints {
        Endpoints::default()
    }

    #[test]
    fn client_credentials() {
        let c = load(&with("grant_type = \"client\""), &none()).unwrap();
        assert_eq!(c.grant, Grant::ClientCredentials);
        assert_eq!(c.client_id, "cid");
        assert_eq!(c.client_secret, None);
    }

    #[test]
    fn password_requires_username_and_password() {
        let c = load(
            &with("grant_type = \"password\"\nusername = \"u\"\npassword = { env = \"PW\" }"),
            &none(),
        )
        .unwrap();
        assert_eq!(
            c.grant,
            Grant::Password {
                username: "u".to_string(),
                password: SecretRef::Env("PW".to_string())
            }
        );
        assert!(matches!(
            load(&with("grant_type = \"password\"\nusername = \"u\""), &none()),
            Err(ProfileError::MissingField(f)) if f == "password"
        ));
    }

    #[test]
    fn authorization_code_requires_endpoint_and_redirect() {
        let c = load(
            &with(
                "grant_type = \"auth\"\nauth_server_auth_endpoint = \"https://auth.example.com/authorize\"\nredirect = \"http://localhost:8080/callback\"",
            ),
            &none(),
        )
        .unwrap();
        assert!(matches!(c.grant, Grant::AuthorizationCode { .. }));
        assert!(matches!(
            load(&with("grant_type = \"auth\"\nredirect = \"http://localhost/cb\""), &none()),
            Err(ProfileError::MissingField(f)) if f.starts_with("auth_server_auth_endpoint")
        ));
    }

    #[test]
    fn common_fields_are_required() {
        assert!(matches!(
            load("grant_type = \"client\"\nclient_id = \"cid\"\nscopes = \"read\"", &none()),
            Err(ProfileError::MissingField(f)) if f.starts_with("auth_server_token_endpoint")
        ));
    }

    #[test]
    fn unknown_grant_type_is_error() {
        assert!(matches!(
            load(&with("grant_type = \"implicit\""), &none()),
            Err(ProfileError::InvalidGrantType(_))
        ));
        assert!(
            matches!(load(COMMON, &none()), Err(ProfileError::MissingField(f)) if f == "grant_type")
        );
    }

    #[test]
    fn discovered_endpoints_fill_in_and_explicit_ones_win() {
        let discovered = Endpoints {
            token: Some("https://idp/token".to_string()),
            authorization: Some("https://idp/authorize".to_string()),
        };
        let toml = "grant_type = \"auth\"\nclient_id = \"cid\"\nscopes = \"read\"\nredirect = \"http://localhost/cb\"";
        let c = load(toml, &discovered).unwrap();
        assert_eq!(c.token_endpoint, "https://idp/token");
        assert_eq!(
            c.grant,
            Grant::AuthorizationCode {
                auth_endpoint: "https://idp/authorize".to_string(),
                redirect: "http://localhost/cb".to_string()
            }
        );

        let explicit = format!(
            "{}\nauth_server_token_endpoint = \"https://own/token\"\nauth_server_auth_endpoint = \"https://own/authorize\"",
            toml
        );
        let c = load(&explicit, &discovered).unwrap();
        assert_eq!(c.token_endpoint, "https://own/token");
        assert!(matches!(
            c.grant,
            Grant::AuthorizationCode { auth_endpoint, .. } if auth_endpoint == "https://own/authorize"
        ));
    }

    #[test]
    fn grant_type_names_round_trip_and_accept_the_short_aliases() {
        for grant in [
            GrantType::AuthorizationCode,
            GrantType::ClientCredentials,
            GrantType::Password,
        ] {
            assert_eq!(GrantType::parse(grant.as_str()), Some(grant));
        }
        assert_eq!(GrantType::parse("auth"), Some(GrantType::AuthorizationCode));
        assert_eq!(
            GrantType::parse("client"),
            Some(GrantType::ClientCredentials)
        );
        assert_eq!(GrantType::parse("implicit"), None);
    }

    #[test]
    fn discovery_is_needed_exactly_when_from_profile_would_use_it() {
        let needs = |toml: &str| needs_discovery(&ProfileData::parse(toml).unwrap());
        let server = "auth_server = \"https://idp\"\n";
        assert!(!needs("grant_type = \"client\""));
        assert!(needs(&format!("{server}grant_type = \"client\"")));
        let token = "auth_server_token_endpoint = \"https://own/token\"\n";
        assert!(!needs(&format!("{server}{token}grant_type = \"client\"")));
        assert!(!needs(&format!("{server}{token}grant_type = \"password\"")));
        assert!(needs(&format!("{server}{token}grant_type = \"auth\"")));
        let both = format!(
            "{server}{token}auth_server_auth_endpoint = \"https://own/authorize\"\ngrant_type = \"auth\"\n"
        );
        assert!(!needs(&both));
    }

    fn fingerprint_with(changes: &[(&str, &str)]) -> String {
        let mut fields = vec![
            ("grant_type", "client_credentials"),
            ("auth_server", "https://idp"),
            ("client_id", "cid"),
            ("scopes", "read"),
        ];
        for (key, value) in changes {
            match fields.iter_mut().find(|(k, _)| k == key) {
                Some(field) => field.1 = value,
                None => fields.push((key, value)),
            }
        }
        let toml: String = fields
            .iter()
            .map(|(k, v)| format!("{} = {:?}\n", k, v))
            .collect();
        let discovered = Endpoints {
            token: Some("https://discovered/token".to_string()),
            authorization: Some("https://discovered/authorize".to_string()),
        };
        load(&toml, &discovered).unwrap().fingerprint
    }

    #[test]
    fn the_fingerprint_follows_what_identifies_the_token_and_nothing_else() {
        let reference = fingerprint_with(&[]);
        let identity_changes: [&[(&str, &str)]; 5] = [
            &[("auth_server", "https://other")],
            &[("auth_server_token_endpoint", "https://own/token")],
            &[("client_id", "other")],
            &[("scopes", "read write")],
            &[
                ("grant_type", "password"),
                ("username", "u"),
                ("password", "p"),
            ],
        ];
        for changes in identity_changes {
            assert_ne!(fingerprint_with(changes), reference, "{:?}", changes);
        }

        let unrelated: [&[(&str, &str)]; 3] = [
            &[("client_secret", "s3cret")],
            &[("default_content_type", "application/json")],
            &[("redirect", "http://localhost/cb")],
        ];
        for changes in unrelated {
            assert_eq!(fingerprint_with(changes), reference, "{:?}", changes);
        }
        assert_eq!(fingerprint_with(&[("grant_type", "client")]), reference);
    }

    #[test]
    fn the_password_grants_user_is_part_of_the_fingerprint() {
        let with_user = |user: &'static str| {
            fingerprint_with(&[
                ("grant_type", "password"),
                ("username", user),
                ("password", "p"),
            ])
        };
        assert_ne!(with_user("alice"), with_user("bob"));
    }
}
