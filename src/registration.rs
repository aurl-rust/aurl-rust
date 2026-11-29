use std::fmt::{self, Display};
use std::time::Duration;

use reqwest::header::ACCEPT;
use reqwest::{Client, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::discovery::check_url;
use crate::error_chain::{HttpError, with_causes};
use crate::redact::redact_url_str;

const MAX_BODY_BYTES: usize = 1024 * 1024;
const CLIENT_NAME: &str = "aurl";

#[derive(Debug, Clone, PartialEq)]
pub struct RegistrationRequest {
    pub grant_type: &'static str,
    pub redirect_uri: Option<String>,
    pub scope: Option<String>,
    pub confidential: bool,
}

impl RegistrationRequest {
    pub fn body(&self) -> Value {
        let mut body = json!({
            "client_name": CLIENT_NAME,
            "grant_types": [self.grant_type],
            "token_endpoint_auth_method": if self.confidential { "client_secret_basic" } else { "none" },
        });
        if let Some(redirect) = &self.redirect_uri {
            body["redirect_uris"] = json!([redirect]);
            body["response_types"] = json!(["code"]);
        }
        if let Some(scope) = &self.scope {
            body["scope"] = json!(scope);
        }
        body
    }
}

#[derive(Deserialize)]
pub struct ClientRegistration {
    pub client_id: String,
    pub client_secret: Option<String>,
}

impl fmt::Debug for ClientRegistration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClientRegistration")
            .field("client_id", &self.client_id)
            .field("has_client_secret", &self.client_secret.is_some())
            .finish()
    }
}

#[derive(Debug, PartialEq)]
pub enum RegistrationError {
    InvalidEndpoint(String),
    Failed { endpoint: String, reason: String },
}

impl Display for RegistrationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RegistrationError::InvalidEndpoint(s) => {
                write!(f, "Invalid registration endpoint: {}", s)
            }
            RegistrationError::Failed { endpoint, reason } => write!(
                f,
                "Could not register a client at {}: {}",
                redact_url_str(endpoint),
                reason
            ),
        }
    }
}

#[derive(Deserialize)]
struct ErrorBody {
    error: Option<String>,
    error_description: Option<String>,
}

fn describe_failure(status: StatusCode, body: &[u8]) -> String {
    match serde_json::from_slice::<ErrorBody>(body) {
        Ok(ErrorBody {
            error: Some(code),
            error_description: Some(description),
        }) => format!("HTTP {}: {} ({})", status, code, description),
        Ok(ErrorBody {
            error: Some(code), ..
        }) => format!("HTTP {}: {}", status, code),
        _ => format!("HTTP {}", status),
    }
}

pub async fn register(
    client: &Client,
    endpoint: &str,
    request: &RegistrationRequest,
    timeout: Duration,
) -> Result<ClientRegistration, RegistrationError> {
    check_url(endpoint, "the registration endpoint").map_err(RegistrationError::InvalidEndpoint)?;
    let failed = |reason: String| RegistrationError::Failed {
        endpoint: endpoint.to_string(),
        reason,
    };
    let mut response = client
        .post(endpoint)
        .header(ACCEPT, "application/json")
        .json(&request.body())
        .timeout(timeout)
        .send()
        .await
        .map_err(|e| failed(with_causes(&HttpError::from(e))))?;
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| failed(with_causes(&HttpError::from(e))))?
    {
        if body.len() + chunk.len() > MAX_BODY_BYTES {
            return Err(failed(format!(
                "the response is larger than {} bytes",
                MAX_BODY_BYTES
            )));
        }
        body.extend_from_slice(&chunk);
    }
    if !response.status().is_success() {
        return Err(failed(describe_failure(response.status(), &body)));
    }
    serde_json::from_slice(&body)
        .map_err(|e| failed(format!("the response has no usable client_id: {}", e)))
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::test_support::{Reply, bind, client, serve_with};

    const TIMEOUT: Duration = Duration::from_secs(5);

    fn request(confidential: bool) -> RegistrationRequest {
        RegistrationRequest {
            grant_type: "authorization_code",
            redirect_uri: Some("http://localhost:8080/callback".to_string()),
            scope: Some("openid".to_string()),
            confidential,
        }
    }

    #[test]
    fn a_public_client_registers_without_authentication() {
        let body = request(false).body();
        assert_eq!(body["token_endpoint_auth_method"], "none");
        assert_eq!(body["grant_types"], json!(["authorization_code"]));
        assert_eq!(
            body["redirect_uris"],
            json!(["http://localhost:8080/callback"])
        );
        assert_eq!(body["response_types"], json!(["code"]));
        assert_eq!(body["scope"], "openid");
    }

    #[test]
    fn a_client_without_a_redirect_asks_for_none() {
        let body = RegistrationRequest {
            grant_type: "client_credentials",
            redirect_uri: None,
            scope: None,
            confidential: true,
        }
        .body();
        assert_eq!(body["token_endpoint_auth_method"], "client_secret_basic");
        assert!(body.get("redirect_uris").is_none() && body.get("scope").is_none());
    }

    #[tokio::test]
    async fn the_issued_client_is_returned_and_its_secret_is_not_in_debug_output() {
        let (listener, base) = bind();
        let received = serve_with(listener, |_| {
            Reply::with_status(
                201,
                r#"{"client_id":"new-id","client_secret":"SECRET-issued","registration_access_token":"SECRET-rat"}"#,
            )
        });
        let registered = register(
            &client(),
            &format!("{}/register", base),
            &request(true),
            TIMEOUT,
        )
        .await
        .unwrap();
        assert_eq!(registered.client_id, "new-id");
        assert_eq!(registered.client_secret.as_deref(), Some("SECRET-issued"));
        assert!(!format!("{:?}", registered).contains("SECRET-"));
        let requests = received.lock().unwrap();
        assert!(requests[0].starts_with("POST /register"), "{}", requests[0]);
        assert!(
            requests[0].contains(r#""client_name":"aurl""#),
            "{}",
            requests[0]
        );
    }

    #[tokio::test]
    async fn a_refusal_names_the_error_and_a_response_without_client_id_fails() {
        let (listener, base) = bind();
        serve_with(listener, |r| {
            if r.contains("/denied") {
                Reply::with_status(
                    400,
                    r#"{"error":"invalid_redirect_uri","error_description":"not allowed"}"#,
                )
            } else {
                Reply::with_status(201, "{}")
            }
        });
        let error = register(
            &client(),
            &format!("{}/denied", base),
            &request(false),
            TIMEOUT,
        )
        .await
        .unwrap_err()
        .to_string();
        assert!(
            error.contains("invalid_redirect_uri") && error.contains("not allowed"),
            "{}",
            error
        );
        let error = register(
            &client(),
            &format!("{}/empty", base),
            &request(false),
            TIMEOUT,
        )
        .await
        .unwrap_err()
        .to_string();
        assert!(error.contains("client_id"), "{}", error);
    }

    #[tokio::test]
    async fn an_insecure_endpoint_is_refused_before_any_request() {
        let error = register(
            &client(),
            "http://idp.example.com/register",
            &request(false),
            TIMEOUT,
        )
        .await
        .unwrap_err();
        assert!(
            matches!(error, RegistrationError::InvalidEndpoint(_)),
            "{}",
            error
        );
    }
}
