use std::fmt::Display;

use crate::digest::sha256_hex;
use crate::discovery::check_url;
use crate::profile::ProfileData;
use crate::secret::SecretRef;

#[derive(Debug, PartialEq)]
pub enum ConfigError {
    MissingField(String),
    InvalidGrantType(String),
    InvalidEndpoint(String),
}

impl Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConfigError::MissingField(s) => write!(
                f,
                "Missing Configuration Field. Check Your Profile Configuration: {}",
                s
            ),
            ConfigError::InvalidGrantType(s) => write!(f, "Invalid GrantType: {}", s),
            ConfigError::InvalidEndpoint(s) => write!(f, "Invalid endpoint: {}", s),
        }
    }
}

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
    pub default_redirect: RedirectDefaults,
    pub allowed_hosts: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RedirectDefaults {
    pub policy: Option<String>,
    pub allow: Option<Vec<String>>,
    pub max_redirects: Option<usize>,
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
    DeviceCode {
        device_endpoint: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GrantType {
    AuthorizationCode,
    ClientCredentials,
    Password,
    DeviceCode,
}

impl GrantType {
    pub const ALL: [GrantType; 4] = [
        GrantType::AuthorizationCode,
        GrantType::ClientCredentials,
        GrantType::Password,
        GrantType::DeviceCode,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            GrantType::AuthorizationCode => "authorization_code",
            GrantType::ClientCredentials => "client_credentials",
            GrantType::Password => "password",
            GrantType::DeviceCode => "device_code",
        }
    }

    pub fn metadata_name(self) -> &'static str {
        match self {
            GrantType::DeviceCode => "urn:ietf:params:oauth:grant-type:device_code",
            other => other.as_str(),
        }
    }

    pub fn needs_person(self) -> bool {
        matches!(self, GrantType::AuthorizationCode | GrantType::DeviceCode)
    }

    pub fn parse(value: &str) -> Option<GrantType> {
        match value {
            "authorization_code" | "auth" => Some(GrantType::AuthorizationCode),
            "client_credentials" | "client" => Some(GrantType::ClientCredentials),
            "password" => Some(GrantType::Password),
            "device_code" | "device" => Some(GrantType::DeviceCode),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Endpoints {
    pub token: Option<String>,
    pub authorization: Option<String>,
    pub device: Option<String>,
}

pub fn needs_discovery(data: &ProfileData) -> bool {
    let needs_authorization_endpoint = data.grant_type.as_deref().and_then(GrantType::parse)
        == Some(GrantType::AuthorizationCode)
        && data.auth_server_auth_endpoint.is_none();
    let needs_device_endpoint = data.grant_type.as_deref().and_then(GrantType::parse)
        == Some(GrantType::DeviceCode)
        && data.auth_server_device_endpoint.is_none();
    data.auth_server.is_some()
        && (data.auth_server_token_endpoint.is_none()
            || needs_authorization_endpoint
            || needs_device_endpoint)
}

impl Grant {
    pub fn kind(&self) -> GrantType {
        match self {
            Grant::Password { .. } => GrantType::Password,
            Grant::ClientCredentials => GrantType::ClientCredentials,
            Grant::AuthorizationCode { .. } => GrantType::AuthorizationCode,
            Grant::DeviceCode { .. } => GrantType::DeviceCode,
        }
    }
}

impl OAuth2Config {
    pub fn fingerprint(&self) -> String {
        let username = match &self.grant {
            Grant::Password { username, .. } => username.as_str(),
            _ => "",
        };
        sha256_hex(&[
            self.grant.kind().as_str(),
            username,
            &self.token_endpoint,
            &self.client_id,
            &self.scopes,
        ])
    }

    pub fn needs_person(&self) -> bool {
        self.grant.kind().needs_person()
    }

    pub fn from_profile(
        data: &ProfileData,
        discovered: &Endpoints,
    ) -> Result<OAuth2Config, ConfigError> {
        let missing = |key: &str| ConfigError::MissingField(key.to_string());
        let missing_endpoint = |key: &str| {
            ConfigError::MissingField(match data.auth_server.as_deref() {
                Some(server) => format!(
                    "{} (the metadata of {} has none; set it in the profile)",
                    key, server
                ),
                None => format!("{} (or set auth_server)", key),
            })
        };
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
                    .ok_or_else(|| missing_endpoint("auth_server_auth_endpoint"))?,
                redirect: required(&data.redirect, "redirect")?,
            },
            Some(GrantType::DeviceCode) => Grant::DeviceCode {
                device_endpoint: {
                    let endpoint = data
                        .auth_server_device_endpoint
                        .clone()
                        .or_else(|| discovered.device.clone())
                        .ok_or_else(|| missing_endpoint("auth_server_device_endpoint"))?;
                    check_url(&endpoint, "the device authorization endpoint")
                        .map_err(ConfigError::InvalidEndpoint)?;
                    endpoint
                },
            },
            None => return Err(ConfigError::InvalidGrantType(grant_type)),
        };

        let token_endpoint = data
            .auth_server_token_endpoint
            .clone()
            .or_else(|| discovered.token.clone())
            .ok_or_else(|| missing_endpoint("auth_server_token_endpoint"))?;
        check_url(&token_endpoint, "the token endpoint").map_err(ConfigError::InvalidEndpoint)?;

        Ok(OAuth2Config {
            grant,
            token_endpoint,
            client_id: required(&data.client_id, "client_id")?,
            client_secret: data.client_secret.clone(),
            scopes: required(&data.scopes, "scopes")?,
            default_content_type: data.default_content_type.clone(),
            default_user_agent: data.default_user_agent.clone(),
            default_auth_header_template: data.default_auth_header_template.clone(),
            default_redirect: RedirectDefaults {
                policy: data.redirect_policy.clone(),
                allow: data.redirect_allow.clone(),
                max_redirects: data.max_redirects,
            },
            allowed_hosts: data.allowed_hosts.clone(),
        })
    }
}

#[cfg(test)]
mod test {
    use super::*;

    fn load(toml: &str, discovered: &Endpoints) -> Result<OAuth2Config, ConfigError> {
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
            Err(ConfigError::MissingField(f)) if f == "password"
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
            Err(ConfigError::MissingField(f)) if f.starts_with("auth_server_auth_endpoint")
        ));
    }

    #[test]
    fn only_authorization_code_signs_in_with_a_browser() {
        let browser = load(
            &with(
                "grant_type = \"auth\"\nauth_server_auth_endpoint = \"https://auth.example.com/authorize\"\nredirect = \"http://localhost:8080/callback\"",
            ),
            &none(),
        )
        .unwrap();
        let machine = load(&with("grant_type = \"client\""), &none()).unwrap();
        assert!(browser.needs_person());
        assert!(!machine.needs_person());
    }

    #[test]
    fn common_fields_are_required() {
        assert!(matches!(
            load("grant_type = \"client\"\nclient_id = \"cid\"\nscopes = \"read\"", &none()),
            Err(ConfigError::MissingField(f)) if f.starts_with("auth_server_token_endpoint")
        ));
    }

    #[test]
    fn unknown_grant_type_is_error() {
        assert!(matches!(
            load(&with("grant_type = \"implicit\""), &none()),
            Err(ConfigError::InvalidGrantType(_))
        ));
        assert!(
            matches!(load(COMMON, &none()), Err(ConfigError::MissingField(f)) if f == "grant_type")
        );
    }

    #[test]
    fn discovered_endpoints_fill_in_and_explicit_ones_win() {
        let discovered = Endpoints {
            token: Some("https://idp/token".to_string()),
            authorization: Some("https://idp/authorize".to_string()),
            device: None,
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

    fn base() -> OAuth2Config {
        OAuth2Config {
            grant: Grant::ClientCredentials,
            token_endpoint: "https://idp/token".to_string(),
            client_id: "cid".to_string(),
            client_secret: None,
            scopes: "read".to_string(),
            default_content_type: None,
            default_user_agent: None,
            default_auth_header_template: None,
            default_redirect: Default::default(),
            allowed_hosts: None,
        }
    }

    fn password_grant(username: &str) -> Grant {
        Grant::Password {
            username: username.to_string(),
            password: SecretRef::Literal("p".to_string()),
        }
    }

    #[test]
    fn the_fingerprint_follows_what_identifies_the_token() {
        let reference = base().fingerprint();
        let changed = [
            OAuth2Config {
                token_endpoint: "https://other/token".to_string(),
                ..base()
            },
            OAuth2Config {
                client_id: "other".to_string(),
                ..base()
            },
            OAuth2Config {
                scopes: "read write".to_string(),
                ..base()
            },
            OAuth2Config {
                grant: password_grant("alice"),
                ..base()
            },
        ];
        for config in &changed {
            assert_ne!(config.fingerprint(), reference, "{:?}", config);
        }
    }

    #[test]
    fn the_password_grants_user_is_part_of_the_fingerprint() {
        let with_user = |user: &str| {
            OAuth2Config {
                grant: password_grant(user),
                ..base()
            }
            .fingerprint()
        };
        assert_ne!(with_user("alice"), with_user("bob"));
        assert_eq!(with_user("alice"), with_user("alice"));
    }

    #[test]
    fn the_fingerprint_ignores_what_does_not_identify_the_token() {
        let reference = base().fingerprint();
        let unrelated = [
            OAuth2Config {
                client_secret: Some(SecretRef::Literal("s3cret".to_string())),
                ..base()
            },
            OAuth2Config {
                default_content_type: Some("application/json".to_string()),
                default_user_agent: Some("agent".to_string()),
                default_auth_header_template: Some("x=$token".to_string()),
                default_redirect: Default::default(),
                allowed_hosts: Some(vec!["api.example.com".to_string()]),
                ..base()
            },
        ];
        for config in &unrelated {
            assert_eq!(config.fingerprint(), reference, "{:?}", config);
        }
        let with_redirect = |redirect: &str| {
            OAuth2Config {
                grant: Grant::AuthorizationCode {
                    auth_endpoint: "https://idp/authorize".to_string(),
                    redirect: redirect.to_string(),
                },
                ..base()
            }
            .fingerprint()
        };
        assert_eq!(
            with_redirect("http://localhost:1/cb"),
            with_redirect("http://localhost:2/cb")
        );
    }

    #[test]
    fn an_explicit_token_endpoint_and_the_same_one_from_metadata_give_the_same_fingerprint() {
        let common = "grant_type = \"client\"\nclient_id = \"cid\"\nscopes = \"read\"";
        let explicit = load(
            &format!(
                "{}\nauth_server_token_endpoint = \"https://idp/token\"",
                common
            ),
            &none(),
        )
        .unwrap();
        let discovered = load(
            &format!("{}\nauth_server = \"https://idp\"", common),
            &Endpoints {
                token: Some("https://idp/token".to_string()),
                authorization: None,
                device: None,
            },
        )
        .unwrap();
        assert_eq!(explicit.fingerprint(), discovered.fingerprint());
    }

    #[test]
    fn grant_aliases_give_the_same_fingerprint() {
        let with_grant = |grant: &str| {
            load(
                &format!(
                    "grant_type = \"{}\"\nclient_id = \"cid\"\nscopes = \"read\"\nauth_server_token_endpoint = \"https://idp/token\"",
                    grant
                ),
                &none(),
            )
            .unwrap()
            .fingerprint()
        };
        assert_eq!(with_grant("client"), with_grant("client_credentials"));
    }

    #[test]
    fn the_missing_endpoint_message_depends_on_whether_auth_server_is_set() {
        let common = "grant_type = \"client\"\nclient_id = \"c\"\nscopes = \"s\"";
        let with_server = load(
            &format!("auth_server = \"https://idp\"\n{}", common),
            &none(),
        )
        .unwrap_err()
        .to_string();
        assert!(with_server.contains("metadata of https://idp has none"));
        let without = load(common, &none()).unwrap_err().to_string();
        assert!(without.contains("or set auth_server"));
    }

    fn load_with_token_endpoint(endpoint: &str) -> Result<OAuth2Config, ConfigError> {
        load(
            &format!(
                "grant_type = \"client\"\nclient_id = \"cid\"\nscopes = \"read\"\nauth_server_token_endpoint = \"{}\"",
                endpoint
            ),
            &none(),
        )
    }

    #[test]
    fn the_token_endpoint_must_be_https_or_a_loopback_http_url() {
        for ok in [
            "https://idp.example.com/token",
            "http://localhost:8080/token",
            "http://127.0.0.1:9/token",
            "http://[::1]:9/token",
        ] {
            assert!(load_with_token_endpoint(ok).is_ok(), "{}", ok);
        }
        for rejected in [
            "http://idp.example.com/token",
            "ftp://idp.example.com/token",
            "idp.example.com/token",
        ] {
            assert!(
                matches!(
                    load_with_token_endpoint(rejected),
                    Err(ConfigError::InvalidEndpoint(_))
                ),
                "{}",
                rejected
            );
        }
    }

    #[test]
    fn a_discovered_token_endpoint_is_checked_too() {
        let discovered = Endpoints {
            token: Some("http://idp.example.com/token".to_string()),
            authorization: None,
            device: None,
        };
        let result = load(
            "grant_type = \"client\"\nclient_id = \"cid\"\nscopes = \"read\"",
            &discovered,
        );
        assert!(matches!(result, Err(ConfigError::InvalidEndpoint(_))));
    }

    proptest::proptest! {
        #[test]
        fn plain_http_to_a_remote_host_is_never_accepted(host in "[a-z]{1,12}\\.example\\.com") {
            let result = load_with_token_endpoint(&format!("http://{}/token", host));
            proptest::prop_assert!(matches!(result, Err(ConfigError::InvalidEndpoint(_))));
        }
    }
    #[test]
    fn the_device_code_grant_takes_its_endpoint_from_the_profile_or_the_metadata() {
        let toml = with("grant_type = \"device\"");
        assert!(matches!(
            load(&toml, &none()),
            Err(ConfigError::MissingField(key)) if key.contains("auth_server_device_endpoint")
        ));
        let discovered = Endpoints {
            device: Some("https://idp.example.com/device".to_string()),
            ..none()
        };
        let c = load(&toml, &discovered).unwrap();
        assert_eq!(c.grant.kind(), GrantType::DeviceCode);
        assert!(matches!(
            &c.grant,
            Grant::DeviceCode { device_endpoint } if device_endpoint == "https://idp.example.com/device"
        ));
        let explicit = with(
            "grant_type = \"device_code\"\nauth_server_device_endpoint = \"https://other.example.com/device\"",
        );
        let c = load(&explicit, &discovered).unwrap();
        assert!(matches!(
            &c.grant,
            Grant::DeviceCode { device_endpoint } if device_endpoint == "https://other.example.com/device"
        ));
        let insecure = with(
            "grant_type = \"device_code\"\nauth_server_device_endpoint = \"http://idp.example.com/device\"",
        );
        assert!(matches!(
            load(&insecure, &none()),
            Err(ConfigError::InvalidEndpoint(_))
        ));
        assert!(c.needs_person());
    }
}
