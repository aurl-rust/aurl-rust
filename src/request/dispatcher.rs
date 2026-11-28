use log::{debug, warn};
use reqwest::{Client, StatusCode};

use crate::oauth2::{OAuth2Config, TokenCache};
use crate::output::{Curl, Output, Type};
use crate::request::error::RequestError;
use crate::request::modifier::{RequestModifier, auth_header, body, headers, timeout};
use crate::request::response::Response;
use crate::settings::Settings;

pub struct Dispatcher {
    pub client: Client,
    pub cache: TokenCache,
}

impl Dispatcher {
    pub async fn send(
        &self,
        settings: &Settings,
        oauth2: &OAuth2Config,
    ) -> Result<Response, RequestError> {
        let spec = &settings.request;
        let fingerprint = oauth2.fingerprint();
        let mut attempts = 0u8;
        loop {
            let mut token = match self.cache.load(&settings.profile, &fingerprint) {
                Some(t) => t,
                None => oauth2
                    .get_access_token(&self.client, spec.timeout, settings.auth.callback_port)
                    .await
                    .map_err(RequestError::OAuth)?,
            };
            debug!("Get Token: {}", token);

            self.cache
                .save(&settings.profile, &fingerprint, &mut token)
                .unwrap_or_else(|err| warn!("can not save cache. {}", err));

            let mut req = self.client.request(spec.method.clone(), spec.url.clone());
            req = headers(spec.headers.clone()).apply(req)?;
            req = auth_header(token.access_token, settings.auth.header_template.clone())
                .apply(req)?;
            req = timeout(spec.timeout).apply(req)?;
            req = body(spec.body.clone()).apply(req)?;

            match &settings.output {
                Type::Curl => {
                    return Ok(Response::SnippetGenerated(Curl::output(
                        &req.build().map_err(RequestError::Http)?,
                    )));
                }
                Type::None => {
                    let res = req.send().await.map_err(RequestError::Http)?;
                    debug!("{:?}", res);
                    attempts += 1;
                    if should_refresh_token(res.status(), attempts) {
                        self.cache.remove(&settings.profile);
                        continue;
                    }
                    return Ok(Response::Dispatched(res));
                }
            }
        }
    }
}

const MAX_ATTEMPTS: u8 = 2;

fn should_refresh_token(status: StatusCode, attempts: u8) -> bool {
    status == StatusCode::UNAUTHORIZED && attempts < MAX_ATTEMPTS
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::oauth2::Grant;
    use crate::options::Opts;
    use crate::secret::SecretRef;
    use crate::test_support::{TempDir, bind, client, serve};
    use clap::Parser;

    const TOKEN: &str = r#"{"access_token":"tok","token_type":"bearer","expires_in":3600}"#;

    fn config(token_endpoint: &str, client_id: &str) -> OAuth2Config {
        OAuth2Config {
            grant: Grant::ClientCredentials,
            token_endpoint: token_endpoint.to_string(),
            client_id: client_id.to_string(),
            client_secret: Some(SecretRef::Literal("s3cret".to_string())),
            scopes: "read".to_string(),
            default_content_type: None,
            default_user_agent: None,
            default_auth_header_template: None,
        }
    }

    #[tokio::test]
    async fn a_cached_token_is_reused_only_for_the_same_client() {
        let (listener, base) = bind();
        let received = serve(
            listener,
            vec![
                ("/token".into(), 200, TOKEN.into()),
                ("/api".into(), 200, "{}".into()),
            ],
        );
        let dir = TempDir::new("dispatcher-fingerprint");
        let dispatcher = Dispatcher {
            client: client(),
            cache: TokenCache::new(dir.path().to_path_buf()),
        };
        let token_requests = || {
            received
                .lock()
                .unwrap()
                .iter()
                .filter(|r| r.starts_with("POST /token"))
                .count()
        };
        let send = |client_id: &str| {
            let config = config(&format!("{}/token", base), client_id);
            let opts =
                Opts::try_parse_from(["aurl", "-p", "dev", &format!("{}/api", base)]).unwrap();
            let settings = Settings::resolve(opts, &config).unwrap();
            let dispatcher = &dispatcher;
            async move { dispatcher.send(&settings, &config).await.unwrap() }
        };

        send("client-a").await;
        assert_eq!(token_requests(), 1);
        send("client-a").await;
        assert_eq!(token_requests(), 1);
        send("client-b").await;
        assert_eq!(token_requests(), 2);
        send("client-b").await;
        assert_eq!(token_requests(), 2);
    }

    #[test]
    fn refresh_on_first_unauthorized() {
        assert!(should_refresh_token(StatusCode::UNAUTHORIZED, 1));
    }

    #[test]
    fn give_up_on_second_unauthorized() {
        assert!(!should_refresh_token(StatusCode::UNAUTHORIZED, 2));
    }

    #[test]
    fn no_refresh_on_success_or_other_errors() {
        assert!(!should_refresh_token(StatusCode::OK, 1));
        assert!(!should_refresh_token(StatusCode::FORBIDDEN, 1));
    }
}

#[cfg(kani)]
mod verification {
    use super::*;

    #[kani::proof]
    #[kani::unwind(4)]
    fn retry_loop_is_bounded() {
        let mut attempts = 0u8;
        let mut first_status = None;
        loop {
            // http クレートの StatusCode::from_u16 は 100..=999 だけを受け付ける
            let code: u16 = kani::any_where(|c: &u16| (100..1000).contains(c));
            let Ok(status) = StatusCode::from_u16(code) else {
                return;
            };
            first_status.get_or_insert(status);
            attempts += 1;
            if !should_refresh_token(status, attempts) {
                break;
            }
        }
        assert!(attempts <= MAX_ATTEMPTS);
        if first_status == Some(StatusCode::UNAUTHORIZED) {
            assert_eq!(attempts, MAX_ATTEMPTS);
        }
    }
}
