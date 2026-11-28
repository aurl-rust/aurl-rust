use crate::profile::InvalidConfig;

/// プロファイル 1 件分の OAuth2 設定。グラントごとに必要な項目は `Grant` が持つ。
#[derive(Debug, Clone)]
pub struct OAuth2Config {
    pub grant: Grant,
    pub token_endpoint: String,
    pub client_id: String,
    pub client_secret: Option<String>,
    pub scopes: String,
    pub default_content_type: Option<String>,
    pub default_user_agent: Option<String>,
    pub default_auth_header_template: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Grant {
    Password {
        username: String,
        password: String,
    },
    ClientCredentials,
    AuthorizationCode {
        auth_endpoint: String,
        redirect: String,
    },
}

impl OAuth2Config {
    /// INI のセクションから読み込む。`get` はキーに対応する値を返す。
    /// grant_type ごとに必要な項目が欠けていればエラーにする。
    pub fn from_section<F>(get: F) -> Result<OAuth2Config, InvalidConfig>
    where
        F: Fn(&str) -> Option<String>,
    {
        let required =
            |key: &str| get(key).ok_or_else(|| InvalidConfig::MissingFields(key.to_string()));

        let grant_type = required("grant_type")?;
        let grant = match grant_type.as_str() {
            "password" => Grant::Password {
                username: required("username")?,
                password: required("password")?,
            },
            "client_credentials" | "client" => Grant::ClientCredentials,
            "authorization_code" | "auth" => Grant::AuthorizationCode {
                auth_endpoint: required("auth_server_auth_endpoint")?,
                redirect: required("redirect")?,
            },
            other => return Err(InvalidConfig::InvalidGrantType(other.to_string())),
        };

        Ok(OAuth2Config {
            grant,
            token_endpoint: required("auth_server_token_endpoint")?,
            client_id: required("client_id")?,
            client_secret: get("client_secret"),
            scopes: required("scopes")?,
            default_content_type: get("default_content_type"),
            default_user_agent: get("default_user_agent"),
            default_auth_header_template: get("default_auth_header_template"),
        })
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use std::collections::HashMap;

    fn load(pairs: &[(&str, &str)]) -> Result<OAuth2Config, InvalidConfig> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        OAuth2Config::from_section(|k| map.get(k).cloned())
    }

    const COMMON: [(&str, &str); 3] = [
        (
            "auth_server_token_endpoint",
            "https://auth.example.com/token",
        ),
        ("client_id", "cid"),
        ("scopes", "read"),
    ];

    fn with(extra: &[(&'static str, &'static str)]) -> Vec<(&'static str, &'static str)> {
        let mut v = COMMON.to_vec();
        v.extend_from_slice(extra);
        v
    }

    #[test]
    fn client_credentials() {
        let c = load(&with(&[("grant_type", "client")])).unwrap();
        assert_eq!(c.grant, Grant::ClientCredentials);
        assert_eq!(c.client_id, "cid");
        assert_eq!(c.client_secret, None);
    }

    #[test]
    fn password_requires_username_and_password() {
        let c = load(&with(&[
            ("grant_type", "password"),
            ("username", "u"),
            ("password", "p"),
        ]))
        .unwrap();
        assert_eq!(
            c.grant,
            Grant::Password {
                username: "u".to_string(),
                password: "p".to_string()
            }
        );
        assert!(matches!(
            load(&with(&[("grant_type", "password"), ("username", "u")])),
            Err(InvalidConfig::MissingFields(f)) if f == "password"
        ));
    }

    #[test]
    fn authorization_code_requires_endpoint_and_redirect() {
        let c = load(&with(&[
            ("grant_type", "auth"),
            (
                "auth_server_auth_endpoint",
                "https://auth.example.com/authorize",
            ),
            ("redirect", "http://localhost:8080/callback"),
        ]))
        .unwrap();
        assert!(matches!(c.grant, Grant::AuthorizationCode { .. }));
        assert!(matches!(
            load(&with(&[("grant_type", "auth"), ("redirect", "http://localhost/cb")])),
            Err(InvalidConfig::MissingFields(f)) if f == "auth_server_auth_endpoint"
        ));
    }

    #[test]
    fn common_fields_are_required() {
        assert!(matches!(
            load(&[("grant_type", "client"), ("client_id", "cid"), ("scopes", "read")]),
            Err(InvalidConfig::MissingFields(f)) if f == "auth_server_token_endpoint"
        ));
    }

    #[test]
    fn unknown_grant_type_is_error() {
        assert!(matches!(
            load(&with(&[("grant_type", "implicit")])),
            Err(InvalidConfig::InvalidGrantType(_))
        ));
        assert!(matches!(load(&COMMON), Err(InvalidConfig::MissingFields(f)) if f == "grant_type"));
    }
}
