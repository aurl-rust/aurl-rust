use std::time::Duration;

use log::{info, warn};
use reqwest::header::{ACCEPT, USER_AGENT};
use reqwest::{Client, RequestBuilder, Url};

use super::AccessTokenError;
use super::config::{Grant, OAuth2Config};
use super::pkce::{CHALLENGE_METHOD, Pkce, random_state};
use super::token::{AccessToken, RefreshToken};
use crate::authserver::{AuthCodeServer, Callback};
use crate::secret::Secret;
use crate::version;

impl OAuth2Config {
    pub async fn get_access_token(
        &self,
        http: &Client,
        timeout: Duration,
        callback_port: Option<u16>,
    ) -> Result<AccessToken, AccessTokenError> {
        let client_secret = self.resolve_client_secret(timeout).await?;
        let client_secret = client_secret.as_ref();
        let req = match &self.grant {
            Grant::Password { username, password } => {
                let password = password.resolve_from_system(timeout).await?;
                self.token_request(http, client_secret).form(&[
                    ("grant_type", "password"),
                    ("scope", self.scopes.as_str()),
                    ("username", username.as_str()),
                    ("password", password.expose()),
                ])
            }
            Grant::ClientCredentials => self.token_request(http, client_secret).form(&[
                ("grant_type", "client_credentials"),
                ("scope", self.scopes.as_str()),
            ]),
            Grant::AuthorizationCode {
                auth_endpoint,
                redirect,
            } => self.authorization_code_request(
                http,
                client_secret,
                auth_endpoint,
                redirect,
                callback_port,
            )?,
            Grant::DeviceCode { device_endpoint } => {
                return self
                    .device_code_token(http, client_secret, device_endpoint, timeout)
                    .await;
            }
        };

        receive_token(req, timeout).await
    }

    pub async fn refresh_access_token(
        &self,
        http: &Client,
        timeout: Duration,
        refresh_token: &RefreshToken,
    ) -> Result<AccessToken, AccessTokenError> {
        let client_secret = self.resolve_client_secret(timeout).await?;
        let req = self.token_request(http, client_secret.as_ref()).form(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token.expose()),
        ]);
        let mut token = receive_token(req, timeout).await?;
        token.keep_refresh_token(refresh_token);
        Ok(token)
    }

    async fn resolve_client_secret(
        &self,
        timeout: Duration,
    ) -> Result<Option<Secret>, AccessTokenError> {
        match &self.client_secret {
            Some(reference) => Ok(Some(reference.resolve_from_system(timeout).await?)),
            None => Ok(None),
        }
    }

    fn token_request(&self, http: &Client, client_secret: Option<&Secret>) -> RequestBuilder {
        http.post(&self.token_endpoint)
            .header(ACCEPT, "application/json")
            .basic_auth(&self.client_id, client_secret.map(Secret::expose))
            .header(
                USER_AGENT,
                self.default_user_agent
                    .clone()
                    .unwrap_or_else(version::name),
            )
    }

    fn authorization_code_request(
        &self,
        http: &Client,
        client_secret: Option<&Secret>,
        auth_endpoint: &str,
        redirect: &str,
        callback_port: Option<u16>,
    ) -> Result<RequestBuilder, AccessTokenError> {
        let redirect = callback_redirect(redirect, callback_port)?;
        let (port, path) = callback_addr(&redirect)?;
        let pkce = Pkce::generate();
        let state = random_state();

        let url = authorization_url(
            auth_endpoint,
            &self.client_id,
            &self.scopes,
            &state,
            &redirect,
            &pkce,
        )?;
        info!("{}", url);
        if let Err(e) = webbrowser::open(url.as_str()) {
            warn!("can not open browser ({}). open the URL above manually.", e);
        }

        let callback = AuthCodeServer::new(port, path)
            .receive()
            .map_err(AccessTokenError::AuthorizationFailed)?;
        let code = verify_callback(callback, &state)?;

        Ok(self
            .token_request(http, client_secret)
            .header("content-type", "application/x-www-form-urlencoded")
            .form(&[
                ("code", code.as_str()),
                ("grant_type", "authorization_code"),
                ("redirect_uri", redirect.as_str()),
                ("code_verifier", pkce.verifier.as_str()),
            ]))
    }
}

async fn receive_token(
    req: RequestBuilder,
    timeout: Duration,
) -> Result<AccessToken, AccessTokenError> {
    let res = req.timeout(timeout).send().await?.error_for_status()?;
    let body = res.text().await?;
    if let Some(message) = error_in_success(&body) {
        return Err(AccessTokenError::AuthorizationFailed(message));
    }
    serde_json::from_str(&body).map_err(|e| {
        AccessTokenError::AuthorizationFailed(format!("the token response is not valid: {}", e))
    })
}

pub(super) fn error_in_success(body: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    if value.get("access_token").is_some() {
        return None;
    }
    let code = value.get("error")?.as_str()?;
    Some(
        match value.get("error_description").and_then(|d| d.as_str()) {
            Some(description) => format!("{}: {}", code, description),
            None => code.to_string(),
        },
    )
}

fn authorization_url(
    auth_endpoint: &str,
    client_id: &str,
    scopes: &str,
    state: &str,
    redirect: &Url,
    pkce: &Pkce,
) -> Result<Url, AccessTokenError> {
    let mut url = Url::parse(auth_endpoint).map_err(|e| {
        AccessTokenError::InvalidConfig(format!("auth_server_auth_endpoint: {}", e))
    })?;
    url.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", client_id)
        .append_pair("scope", scopes)
        .append_pair("state", state)
        .append_pair("redirect_uri", redirect.as_str())
        .append_pair("code_challenge", &pkce.challenge)
        .append_pair("code_challenge_method", CHALLENGE_METHOD);
    Ok(url)
}

// RFC 6749 §10.12: state を照合して CSRF を防ぐ
fn verify_callback(callback: Callback, expected_state: &str) -> Result<String, AccessTokenError> {
    match callback {
        Callback::Error(e) => Err(AccessTokenError::AuthorizationFailed(e)),
        Callback::Code { code, state } => {
            if state.as_deref() == Some(expected_state) {
                Ok(code)
            } else {
                Err(AccessTokenError::AuthorizationFailed(
                    "state mismatch in callback".to_string(),
                ))
            }
        }
    }
}

fn callback_redirect(redirect: &str, port: Option<u16>) -> Result<Url, AccessTokenError> {
    let mut url = Url::parse(redirect)
        .map_err(|e| AccessTokenError::InvalidConfig(format!("redirect: {}", e)))?;
    if let Some(port) = port {
        url.set_port(Some(port)).map_err(|_| {
            AccessTokenError::InvalidConfig("redirect: can not set port".to_string())
        })?;
    }
    Ok(url)
}

fn callback_addr(redirect: &Url) -> Result<(u16, String), AccessTokenError> {
    let port = redirect
        .port_or_known_default()
        .ok_or_else(|| AccessTokenError::InvalidConfig("redirect: unknown port".to_string()))?;
    Ok((port, redirect.path().to_string()))
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::secret::SecretRef;
    use crate::test_support::{bind, client, serve};
    use base64::Engine;
    use std::time::Duration;

    const TIMEOUT: Duration = Duration::from_secs(5);

    fn client_credentials(token_endpoint: &str, secret: Option<SecretRef>) -> OAuth2Config {
        OAuth2Config {
            grant: Grant::ClientCredentials,
            token_endpoint: token_endpoint.to_string(),
            client_id: "abc".to_string(),
            client_secret: secret,
            scopes: "read".to_string(),
            default_content_type: None,
            default_user_agent: None,
            default_auth_header_template: None,
            default_redirect: Default::default(),
            allowed_hosts: None,
        }
    }

    const TOKEN: &str = r#"{"access_token":"tok","token_type":"bearer","expires_in":60}"#;

    #[tokio::test]
    async fn the_resolved_client_secret_is_sent_as_basic_auth() {
        let (listener, base) = bind();
        let received = serve(listener, vec![("/token".into(), 200, TOKEN.into())]);
        let config = client_credentials(
            &format!("{}/token", base),
            Some(SecretRef::Literal("s3cret".to_string())),
        );
        let token = config
            .get_access_token(&client(), TIMEOUT, None)
            .await
            .unwrap();
        assert_eq!(token.access_token, "tok");
        let requests = received.lock().unwrap();
        // hyper は HTTP/1 のヘッダー名を小文字で書く（hyper src/proto/h1/role.rs `write_headers`）
        assert!(
            requests[0].contains(&format!(
                "authorization: Basic {}",
                base64::engine::general_purpose::STANDARD.encode("abc:s3cret")
            )),
            "{}",
            requests[0]
        );
    }

    #[tokio::test]
    async fn an_unresolvable_secret_fails_before_any_request_is_sent() {
        let (listener, base) = bind();
        let received = serve(listener, vec![("/token".into(), 200, TOKEN.into())]);
        let config = client_credentials(
            &format!("{}/token", base),
            Some(SecretRef::Env(
                "AURL_TEST_SECRET_THAT_IS_NOT_SET".to_string(),
            )),
        );
        let err = config
            .get_access_token(&client(), TIMEOUT, None)
            .await
            .unwrap_err();
        assert!(matches!(err, AccessTokenError::Secret(_)), "{}", err);
        assert!(err.to_string().contains("AURL_TEST_SECRET_THAT_IS_NOT_SET"));
        assert!(received.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_missing_secret_is_not_an_error_for_a_public_client() {
        let (listener, base) = bind();
        serve(listener, vec![("/token".into(), 200, TOKEN.into())]);
        let config = client_credentials(&format!("{}/token", base), None);
        assert!(
            config
                .get_access_token(&client(), TIMEOUT, None)
                .await
                .is_ok()
        );
    }

    #[test]
    fn an_error_in_a_successful_response_is_found_only_without_a_token() {
        assert_eq!(
            error_in_success(r#"{"error":"bad_verification_code","error_description":"expired"}"#),
            Some("bad_verification_code: expired".to_string())
        );
        assert_eq!(
            error_in_success(r#"{"error":"access_denied"}"#),
            Some("access_denied".to_string())
        );
        assert_eq!(error_in_success(TOKEN), None);
        assert_eq!(error_in_success("not json"), None);
    }

    #[tokio::test]
    async fn the_token_request_asks_for_json() {
        let (listener, base) = bind();
        let received = serve(listener, vec![("/token".into(), 200, TOKEN.into())]);
        client_credentials(&format!("{}/token", base), None)
            .get_access_token(&client(), TIMEOUT, None)
            .await
            .unwrap();
        assert!(
            received.lock().unwrap()[0].contains("accept: application/json"),
            "{}",
            received.lock().unwrap()[0]
        );
    }

    #[tokio::test]
    async fn a_200_response_that_carries_an_error_is_an_authorization_failure() {
        let (listener, base) = bind();
        serve(
            listener,
            vec![(
                "/token".into(),
                200,
                r#"{"error":"bad_credentials"}"#.into(),
            )],
        );
        let error = client_credentials(&format!("{}/token", base), None)
            .get_access_token(&client(), TIMEOUT, None)
            .await
            .unwrap_err();
        assert!(
            matches!(&error, AccessTokenError::AuthorizationFailed(m) if m == "bad_credentials"),
            "{}",
            error
        );
    }

    #[test]
    fn callback_addr_from_redirect() {
        let url = callback_redirect("http://localhost:8080/callback", None).unwrap();
        assert_eq!(
            callback_addr(&url).unwrap(),
            (8080, "/callback".to_string())
        );
    }

    #[test]
    fn callback_addr_default_port_and_root_path() {
        let url = callback_redirect("http://localhost", None).unwrap();
        assert_eq!(callback_addr(&url).unwrap(), (80, "/".to_string()));
    }

    #[test]
    fn callback_port_overrides_redirect_uri() {
        let url = callback_redirect("http://localhost:8080/callback?x=1", Some(9000)).unwrap();
        assert_eq!(url.as_str(), "http://localhost:9000/callback?x=1");
        assert_eq!(
            callback_addr(&url).unwrap(),
            (9000, "/callback".to_string())
        );
    }

    #[test]
    fn invalid_redirect_is_config_error() {
        assert!(callback_redirect("not a url", None).is_err());
    }

    #[test]
    fn authorization_url_has_all_parameters() {
        let pkce = Pkce::generate();
        let redirect = Url::parse("http://localhost:8080/cb").unwrap();
        let url = authorization_url(
            "https://auth.example.com/authorize?audience=api",
            "cid",
            "openid profile",
            "st",
            &redirect,
            &pkce,
        )
        .unwrap();
        let q: Vec<(String, String)> = url.query_pairs().into_owned().collect();
        let get = |k: &str| q.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("audience"), Some("api"));
        assert_eq!(get("response_type"), Some("code"));
        assert_eq!(get("scope"), Some("openid profile"));
        assert_eq!(get("state"), Some("st"));
        assert_eq!(get("redirect_uri"), Some("http://localhost:8080/cb"));
        assert_eq!(get("code_challenge"), Some(pkce.challenge.as_str()));
        assert_eq!(get("code_challenge_method"), Some("S256"));
    }

    #[test]
    fn matching_state_returns_code() {
        let cb = Callback::Code {
            code: "c".to_string(),
            state: Some("s".to_string()),
        };
        assert_eq!(verify_callback(cb, "s").unwrap(), "c");
    }

    #[test]
    fn mismatched_or_missing_state_is_rejected() {
        let wrong = Callback::Code {
            code: "c".to_string(),
            state: Some("other".to_string()),
        };
        assert!(verify_callback(wrong, "s").is_err());
        let missing = Callback::Code {
            code: "c".to_string(),
            state: None,
        };
        assert!(verify_callback(missing, "s").is_err());
    }

    #[test]
    fn error_callback_is_rejected() {
        assert!(verify_callback(Callback::Error("access_denied".to_string()), "s").is_err());
    }
}
