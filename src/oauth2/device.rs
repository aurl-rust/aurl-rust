use std::fmt;
use std::time::{Duration, Instant};

use log::info;
use reqwest::header::{ACCEPT, USER_AGENT};
use reqwest::{Client, RequestBuilder, Response};
use serde::Deserialize;

use super::AccessTokenError;
use super::config::OAuth2Config;
use super::grant::error_in_success;
use super::token::AccessToken;
use crate::secret::Secret;
use crate::version;

const DEVICE_GRANT_TYPE: &str = "urn:ietf:params:oauth:grant-type:device_code";
const DEFAULT_INTERVAL_SECS: u64 = 5;
const SLOW_DOWN_STEP_SECS: u64 = 5;

#[derive(Deserialize)]
struct DeviceAuthorization {
    device_code: String,
    user_code: String,
    verification_uri: String,
    verification_uri_complete: Option<String>,
    expires_in: u64,
    interval: Option<u64>,
}

impl fmt::Debug for DeviceAuthorization {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeviceAuthorization")
            .field("user_code", &self.user_code)
            .field("verification_uri", &self.verification_uri)
            .field("expires_in", &self.expires_in)
            .field("interval", &self.interval)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, PartialEq)]
enum PollError {
    Pending,
    SlowDown,
    Failed(String),
}

#[derive(Deserialize)]
struct ErrorBody {
    error: Option<String>,
    error_description: Option<String>,
}

fn classify_error(body: &str) -> PollError {
    let Some(ErrorBody {
        error: Some(code),
        error_description,
    }) = serde_json::from_str(body).ok()
    else {
        return PollError::Failed("the token endpoint answered without an error code".to_string());
    };
    match (code.as_str(), error_description) {
        ("authorization_pending", _) => PollError::Pending,
        ("slow_down", _) => PollError::SlowDown,
        (_, Some(description)) => PollError::Failed(format!("{}: {}", code, description)),
        (_, None) => PollError::Failed(code),
    }
}

fn first_interval(requested: Option<u64>) -> Duration {
    Duration::from_secs(requested.unwrap_or(DEFAULT_INTERVAL_SECS).max(1))
}

fn slowed_down(interval: Duration) -> Duration {
    interval + Duration::from_secs(SLOW_DOWN_STEP_SECS)
}

impl OAuth2Config {
    pub(super) async fn device_code_token(
        &self,
        http: &Client,
        client_secret: Option<&Secret>,
        device_endpoint: &str,
        timeout: Duration,
    ) -> Result<AccessToken, AccessTokenError> {
        let authorization: DeviceAuthorization = self
            .device_request(http, device_endpoint, client_secret)
            .form(&self.client_form(client_secret, vec![("scope", self.scopes.as_str())]))
            .timeout(timeout)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        match &authorization.verification_uri_complete {
            Some(complete) => info!(
                "Open {} and confirm the code {}",
                complete, authorization.user_code
            ),
            None => info!(
                "Open {} and enter the code {}",
                authorization.verification_uri, authorization.user_code
            ),
        }

        let deadline = Instant::now() + Duration::from_secs(authorization.expires_in);
        let mut interval = first_interval(authorization.interval);
        loop {
            tokio::time::sleep(interval).await;
            if Instant::now() >= deadline {
                return Err(AccessTokenError::AuthorizationFailed(
                    "the device code expired before the sign-in was completed".to_string(),
                ));
            }
            let response = self
                .device_request(http, &self.token_endpoint, client_secret)
                .form(&self.client_form(
                    client_secret,
                    vec![
                        ("grant_type", DEVICE_GRANT_TYPE),
                        ("device_code", authorization.device_code.as_str()),
                    ],
                ))
                .timeout(timeout)
                .send()
                .await?;
            match read_poll(response).await? {
                Ok(token) => return Ok(token),
                Err(PollError::Pending) => {}
                Err(PollError::SlowDown) => interval = slowed_down(interval),
                Err(PollError::Failed(message)) => {
                    return Err(AccessTokenError::AuthorizationFailed(message));
                }
            }
        }
    }

    fn device_request(
        &self,
        http: &Client,
        url: &str,
        client_secret: Option<&Secret>,
    ) -> RequestBuilder {
        let request = http.post(url).header(ACCEPT, "application/json").header(
            USER_AGENT,
            self.default_user_agent
                .clone()
                .unwrap_or_else(version::name),
        );
        match client_secret {
            Some(secret) => request.basic_auth(&self.client_id, Some(secret.expose())),
            None => request,
        }
    }

    fn client_form<'a>(
        &'a self,
        client_secret: Option<&Secret>,
        mut pairs: Vec<(&'a str, &'a str)>,
    ) -> Vec<(&'a str, &'a str)> {
        if client_secret.is_none() {
            pairs.push(("client_id", self.client_id.as_str()));
        }
        pairs
    }
}

async fn read_poll(response: Response) -> Result<Result<AccessToken, PollError>, AccessTokenError> {
    let success = response.status().is_success();
    let body = response.text().await?;
    if success && error_in_success(&body).is_none() {
        return serde_json::from_str(&body).map(Ok).map_err(|e| {
            AccessTokenError::AuthorizationFailed(format!("the token response is not valid: {}", e))
        });
    }
    Ok(Err(classify_error(&body)))
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::oauth2::config::Grant;
    use crate::test_support::{Reply, bind, client, serve_with};
    use proptest::prelude::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn config(base: &str, secret: bool) -> OAuth2Config {
        OAuth2Config {
            grant: Grant::DeviceCode {
                device_endpoint: format!("{}/device", base),
            },
            token_endpoint: format!("{}/token", base),
            client_id: "abc".to_string(),
            client_secret: secret.then(|| crate::secret::SecretRef::Literal("s3cret".to_string())),
            scopes: "read".to_string(),
            default_content_type: None,
            default_user_agent: None,
            default_auth_header_template: None,
            default_redirect: Default::default(),
            allowed_hosts: None,
        }
    }

    const DEVICE: &str = r#"{"device_code":"SECRET-device","user_code":"ABCD-1234","verification_uri":"https://idp.example.com/activate","expires_in":30,"interval":1}"#;
    const TOKEN: &str = r#"{"access_token":"tok","token_type":"bearer","expires_in":60}"#;

    #[test]
    fn errors_are_told_apart() {
        assert_eq!(
            classify_error(r#"{"error":"authorization_pending"}"#),
            PollError::Pending
        );
        assert_eq!(
            classify_error(r#"{"error":"slow_down"}"#),
            PollError::SlowDown
        );
        assert_eq!(
            classify_error(r#"{"error":"access_denied","error_description":"no"}"#),
            PollError::Failed("access_denied: no".to_string())
        );
        assert!(matches!(classify_error("<html>"), PollError::Failed(_)));
    }

    #[test]
    fn the_interval_defaults_to_five_seconds_is_at_least_one_and_grows_on_slow_down() {
        assert_eq!(first_interval(None), Duration::from_secs(5));
        assert_eq!(first_interval(Some(0)), Duration::from_secs(1));
        assert_eq!(slowed_down(Duration::from_secs(5)), Duration::from_secs(10));
    }

    proptest! {
        #[test]
        fn any_body_is_classified_without_panicking(body in ".{0,200}") {
            let _ = classify_error(&body);
        }
    }

    #[tokio::test]
    async fn the_flow_polls_until_the_user_approves() {
        let (listener, base) = bind();
        let polls = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&polls);
        let received = serve_with(listener, move |request| {
            let path = request.split_whitespace().nth(1).unwrap_or("/");
            if path.starts_with("/device") {
                Reply::ok(DEVICE)
            } else if counter.fetch_add(1, Ordering::SeqCst) == 0 {
                Reply::with_status(400, r#"{"error":"authorization_pending"}"#)
            } else {
                Reply::ok(TOKEN)
            }
        });
        let token = config(&base, false)
            .get_access_token(&client(), Duration::from_secs(5), None)
            .await
            .unwrap();
        assert_eq!(token.access_token, "tok");
        let requests = received.lock().unwrap();
        assert_eq!(requests.len(), 3, "{:?}", requests);
        assert!(requests[0].contains("client_id=abc"), "{}", requests[0]);
        assert!(requests[0].contains("scope=read"), "{}", requests[0]);
        assert!(
            requests[1].contains("device_code=SECRET-device"),
            "{}",
            requests[1]
        );
        assert!(
            requests[1]
                .contains("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code"),
            "{}",
            requests[1]
        );
    }

    #[tokio::test]
    async fn a_pending_answer_with_status_200_keeps_polling() {
        let (listener, base) = bind();
        let polls = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&polls);
        serve_with(listener, move |request| {
            if request.contains("/device") {
                Reply::ok(DEVICE)
            } else if counter.fetch_add(1, Ordering::SeqCst) == 0 {
                Reply::ok(r#"{"error":"authorization_pending"}"#)
            } else {
                Reply::ok(TOKEN)
            }
        });
        let token = config(&base, false)
            .get_access_token(&client(), Duration::from_secs(5), None)
            .await
            .unwrap();
        assert_eq!(token.access_token, "tok");
        assert_eq!(polls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn a_client_with_a_secret_authenticates_with_basic_auth() {
        let (listener, base) = bind();
        let received = serve_with(listener, move |request| {
            if request.contains("/device") {
                Reply::ok(DEVICE)
            } else {
                Reply::ok(TOKEN)
            }
        });
        config(&base, true)
            .get_access_token(&client(), Duration::from_secs(5), None)
            .await
            .unwrap();
        for request in received.lock().unwrap().iter() {
            assert!(request.contains("authorization: Basic"), "{}", request);
            assert!(!request.contains("client_id="), "{}", request);
        }
    }

    #[tokio::test]
    async fn a_denied_sign_in_is_an_error() {
        let (listener, base) = bind();
        serve_with(listener, move |request| {
            if request.contains("/device") {
                Reply::ok(DEVICE)
            } else {
                Reply::with_status(400, r#"{"error":"access_denied"}"#)
            }
        });
        let error = config(&base, false)
            .get_access_token(&client(), Duration::from_secs(5), None)
            .await
            .unwrap_err();
        assert!(
            matches!(&error, AccessTokenError::AuthorizationFailed(m) if m == "access_denied"),
            "{}",
            error
        );
    }

    #[test]
    fn the_device_code_never_appears_in_debug_output() {
        let authorization: DeviceAuthorization = serde_json::from_str(DEVICE).unwrap();
        let text = format!("{:?}", authorization);
        assert!(!text.contains("SECRET-device"), "{}", text);
    }
}
