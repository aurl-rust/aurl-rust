use crate::profile::{ProfileData, ProfileError};
use crate::secret::SecretRef;

/// プロファイル 1 件分の OAuth2 設定。グラントごとに必要な項目は `Grant` が持つ。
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

/// プロファイルの `grant_type` に書ける grant。名前の解釈はここだけで行う
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GrantType {
    AuthorizationCode,
    ClientCredentials,
    Password,
}

impl GrantType {
    /// プロファイルに書く正式な名前
    pub fn as_str(self) -> &'static str {
        match self {
            GrantType::AuthorizationCode => "authorization_code",
            GrantType::ClientCredentials => "client_credentials",
            GrantType::Password => "password",
        }
    }

    /// 正式な名前と、短い別名（`auth`、`client`）から
    pub fn parse(value: &str) -> Option<GrantType> {
        match value {
            "authorization_code" | "auth" => Some(GrantType::AuthorizationCode),
            "client_credentials" | "client" => Some(GrantType::ClientCredentials),
            "password" => Some(GrantType::Password),
            _ => None,
        }
    }
}

/// 認可サーバのメタデータから得たエンドポイント。プロファイルに明示した値のほうが優先される
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Endpoints {
    pub token: Option<String>,
    pub authorization: Option<String>,
}

/// `from_profile` が、プロファイルに書かれていないエンドポイントを認可サーバのメタデータから
/// 補う必要があるか。必要な組み合わせは `from_profile` と同じで、ここ 1 か所に持つ
pub fn needs_discovery(data: &ProfileData) -> bool {
    let needs_authorization_endpoint = data.grant_type.as_deref().and_then(GrantType::parse)
        == Some(GrantType::AuthorizationCode)
        && data.auth_server_auth_endpoint.is_none();
    data.auth_server.is_some()
        && (data.auth_server_token_endpoint.is_none() || needs_authorization_endpoint)
}

impl OAuth2Config {
    /// プロファイルの値とエンドポイントから組み立てる。
    /// grant_type ごとに必要な項目が欠けていればエラーにする。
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
        // auth_server がなければ、引く先がない
        assert!(!needs("grant_type = \"client\""));
        // トークンエンドポイントがなければ、どの grant でも必要
        assert!(needs(&format!("{server}grant_type = \"client\"")));
        // トークンエンドポイントを明示すれば、認可コード以外は不要
        let token = "auth_server_token_endpoint = \"https://own/token\"\n";
        assert!(!needs(&format!("{server}{token}grant_type = \"client\"")));
        assert!(!needs(&format!("{server}{token}grant_type = \"password\"")));
        // 認可コードは、認可エンドポイントも明示しない限り必要
        assert!(needs(&format!("{server}{token}grant_type = \"auth\"")));
        let both = format!(
            "{server}{token}auth_server_auth_endpoint = \"https://own/authorize\"\ngrant_type = \"auth\"\n"
        );
        assert!(!needs(&both));
    }
}
