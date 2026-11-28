use log::{debug, warn};
use reqwest::{Client, StatusCode};

use crate::oauth2::{AccessTokenError, OAuth2Config, TokenCache};
use crate::output::{Curl, Output, Type};
use crate::request::AuthHeaderTemplate;
use crate::request::error::RequestError;
use crate::request::follow::send_following_redirects;
use crate::request::modifier::{RequestModifier, auth_header, body, headers, timeout};
use crate::request::response::{Response, TokenSource};
use crate::settings::Settings;

pub struct Clients {
    pub internal: Client,
    pub api: Client,
}

pub struct Dispatcher {
    pub clients: Clients,
    pub cache: TokenCache,
}

impl Dispatcher {
    pub async fn send(
        &self,
        settings: &Settings,
        oauth2: &OAuth2Config,
    ) -> Result<Response, RequestError> {
        let spec = &settings.request;
        if let Some(allowed) = &settings.allowed_hosts {
            let auth_header_name = settings
                .auth
                .header_template
                .as_ref()
                .map(AuthHeaderTemplate::name);
            allowed
                .check(&spec.url, spec.headers.keys().chain(auth_header_name))
                .map_err(RequestError::HostNotAllowed)?;
        }
        let fingerprint = oauth2.fingerprint();
        let mut attempts = 0u8;
        loop {
            let (mut token, source) = match self.cache.load(&settings.profile, &fingerprint) {
                Some(t) => (t, TokenSource::Cache),
                None if !settings.auth.interactive && oauth2.signs_in_with_browser() => {
                    return Err(RequestError::OAuth(AccessTokenError::InteractionRequired));
                }
                None => {
                    let issued = oauth2
                        .get_access_token(
                            &self.clients.internal,
                            spec.timeout,
                            settings.auth.callback_port,
                        )
                        .await
                        .map_err(RequestError::OAuth)?;
                    (issued, TokenSource::Issued)
                }
            };
            debug!("Get Token: {}", token);

            self.cache
                .save(&settings.profile, &fingerprint, &mut token)
                .unwrap_or_else(|err| warn!("can not save cache. {}", err));

            let mut req = self
                .clients
                .api
                .request(spec.method.clone(), spec.url.clone());
            req = headers(spec.headers.clone()).apply(req)?;
            req = auth_header(token.access_token, settings.auth.header_template.clone())
                .apply(req)?;
            req = timeout(spec.timeout).apply(req)?;
            req = body(spec.body.clone()).apply(req)?;

            match &settings.output {
                Type::Curl => {
                    return Ok(Response::SnippetGenerated {
                        snippet: Curl::output(&req.build()?),
                        token: source,
                    });
                }
                Type::None => {
                    let followed = send_following_redirects(
                        &self.clients.api,
                        req.build()?,
                        &settings.redirect,
                    )
                    .await?;
                    attempts += 1;
                    let status = followed.response.status();
                    if should_refresh_token(status, attempts, followed.credentials_sent) {
                        self.cache.remove(&settings.profile);
                        continue;
                    }
                    return Ok(Response::Dispatched {
                        response: followed.response,
                        token: source,
                    });
                }
            }
        }
    }
}

const MAX_ATTEMPTS: u8 = 2;

fn should_refresh_token(status: StatusCode, attempts: u8, credentials_sent: bool) -> bool {
    status == StatusCode::UNAUTHORIZED && credentials_sent && attempts < MAX_ATTEMPTS
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::oauth2::Grant;
    use crate::options::Opts;
    use crate::secret::SecretRef;
    use crate::test_support::{TempDir, bind, clients, serve};
    use clap::Parser;
    use std::time::SystemTime;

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
            default_redirect: Default::default(),
            allowed_hosts: None,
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
            clients: clients(),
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

    async fn send_twice(name: &str, token_response: &str) -> (Vec<String>, bool) {
        let (listener, base) = bind();
        let received = serve(
            listener,
            vec![
                ("/token".into(), 200, token_response.into()),
                ("/api".into(), 200, "{}".into()),
            ],
        );
        let dir = TempDir::new(name);
        let dispatcher = Dispatcher {
            clients: clients(),
            cache: TokenCache::new(dir.path().to_path_buf()),
        };
        let config = config(&format!("{}/token", base), "client-a");
        for _ in 0..2 {
            let opts =
                Opts::try_parse_from(["aurl", "-p", "dev", &format!("{}/api", base)]).unwrap();
            let settings = Settings::resolve(opts, &config).unwrap();
            dispatcher.send(&settings, &config).await.unwrap();
        }
        let requests = received.lock().unwrap().clone();
        (requests, dir.path().join("dev.json").exists())
    }

    fn request_lines(requests: &[String]) -> Vec<&str> {
        requests.iter().filter_map(|r| r.lines().next()).collect()
    }

    const FETCH_EVERY_TIME: [&str; 4] = [
        "POST /token HTTP/1.1",
        "GET /api HTTP/1.1",
        "POST /token HTTP/1.1",
        "GET /api HTTP/1.1",
    ];

    #[tokio::test]
    async fn a_token_without_expires_in_is_used_but_never_cached() {
        let (requests, cached) = send_twice(
            "dispatcher-no-expiry",
            r#"{"access_token":"tok","token_type":"bearer"}"#,
        )
        .await;
        assert_eq!(request_lines(&requests), FETCH_EVERY_TIME);
        assert!(requests[1].contains("authorization: Bearer tok"));
        assert!(!cached);
    }

    #[tokio::test]
    async fn a_token_with_a_numeric_string_expires_in_is_cached() {
        let (requests, cached) = send_twice(
            "dispatcher-string-expiry",
            r#"{"access_token":"tok","token_type":"bearer","expires_in":"3600"}"#,
        )
        .await;
        assert_eq!(
            request_lines(&requests),
            [
                "POST /token HTTP/1.1",
                "GET /api HTTP/1.1",
                "GET /api HTTP/1.1"
            ]
        );
        assert!(cached);
    }

    #[tokio::test]
    async fn a_short_lived_token_is_used_once_without_requesting_it_again_first() {
        let (requests, _) = send_twice(
            "dispatcher-short-lived",
            r#"{"access_token":"tok","token_type":"bearer","expires_in":30}"#,
        )
        .await;
        assert_eq!(request_lines(&requests), FETCH_EVERY_TIME);
        assert!(requests[1].contains("authorization: Bearer tok"));
    }

    #[tokio::test]
    async fn a_cached_token_about_to_expire_is_replaced_before_the_request() {
        let (listener, base) = bind();
        let received = serve(
            listener,
            vec![
                ("/token".into(), 200, TOKEN.into()),
                ("/api".into(), 200, "{}".into()),
            ],
        );
        let dir = TempDir::new("dispatcher-leeway");
        let config = config(&format!("{}/token", base), "client-a");
        let expires_soon = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_secs()
            + 20;
        std::fs::create_dir_all(dir.path()).unwrap();
        std::fs::write(
            dir.path().join("dev.json"),
            format!(
                r#"{{"fingerprint":"{}","access_token":"old","token_type":"bearer","expires_in":3600,"ttl":{}}}"#,
                config.fingerprint(),
                expires_soon
            ),
        )
        .unwrap();
        let dispatcher = Dispatcher {
            clients: clients(),
            cache: TokenCache::new(dir.path().to_path_buf()),
        };
        let opts = Opts::try_parse_from(["aurl", "-p", "dev", &format!("{}/api", base)]).unwrap();
        let settings = Settings::resolve(opts, &config).unwrap();

        dispatcher.send(&settings, &config).await.unwrap();

        let requests = received.lock().unwrap();
        assert_eq!(
            request_lines(&requests),
            ["POST /token HTTP/1.1", "GET /api HTTP/1.1"]
        );
        assert!(requests[1].contains("authorization: Bearer tok"));
    }

    #[test]
    fn refresh_on_first_unauthorized() {
        assert!(should_refresh_token(StatusCode::UNAUTHORIZED, 1, true));
    }

    #[test]
    fn give_up_on_second_unauthorized() {
        assert!(!should_refresh_token(StatusCode::UNAUTHORIZED, 2, true));
    }

    #[test]
    fn no_refresh_on_success_or_other_errors() {
        assert!(!should_refresh_token(StatusCode::OK, 1, true));
        assert!(!should_refresh_token(StatusCode::FORBIDDEN, 1, true));
    }

    #[test]
    fn no_refresh_when_the_server_was_not_given_the_token() {
        assert!(!should_refresh_token(StatusCode::UNAUTHORIZED, 1, false));
    }
}

#[cfg(test)]
mod secret_resolution {
    use super::*;
    use crate::oauth2::{AccessTokenError, Grant};
    use crate::options::Opts;
    use crate::secret::SecretRef;
    use crate::test_support::{ReceivedRequests, TempDir, bind, clients, serve};
    use clap::Parser;

    const TOKEN: &str = r#"{"access_token":"tok","token_type":"bearer","expires_in":3600}"#;
    const UNSET_VARIABLE: &str = "AURL_TEST_SECRET_THAT_IS_NOT_SET";

    fn config(base: &str, secret: SecretRef) -> OAuth2Config {
        OAuth2Config {
            grant: Grant::ClientCredentials,
            token_endpoint: format!("{}/token", base),
            client_id: "abc".to_string(),
            client_secret: Some(secret),
            scopes: "read".to_string(),
            default_content_type: None,
            default_user_agent: None,
            default_auth_header_template: None,
            default_redirect: Default::default(),
            allowed_hosts: None,
        }
    }

    fn count(received: &ReceivedRequests, prefix: &str) -> usize {
        received
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.starts_with(prefix))
            .count()
    }

    async fn send(
        dispatcher: &Dispatcher,
        base: &str,
        config: &OAuth2Config,
    ) -> Result<Response, RequestError> {
        let opts = Opts::try_parse_from(["aurl", "-p", "dev", &format!("{}/api", base)]).unwrap();
        let settings = Settings::resolve(opts, config).unwrap();
        dispatcher.send(&settings, config).await
    }

    #[tokio::test]
    async fn a_valid_cached_token_needs_no_secret_and_an_empty_cache_fails_before_any_request() {
        let (listener, base) = bind();
        let received = serve(
            listener,
            vec![
                ("/token".into(), 200, TOKEN.into()),
                ("/api".into(), 200, "{}".into()),
            ],
        );
        let dir = TempDir::new("secret-resolution");
        let dispatcher = Dispatcher {
            clients: clients(),
            cache: TokenCache::new(dir.path().to_path_buf()),
        };

        let usable = config(&base, SecretRef::Literal("s3cret".to_string()));
        send(&dispatcher, &base, &usable).await.unwrap();
        assert_eq!(count(&received, "POST /token"), 1);

        let unresolvable = config(&base, SecretRef::Env(UNSET_VARIABLE.to_string()));
        send(&dispatcher, &base, &unresolvable).await.unwrap();
        assert_eq!(count(&received, "POST /token"), 1);
        assert_eq!(count(&received, "GET /api"), 2);

        dispatcher.cache.remove("dev");
        let failure = send(&dispatcher, &base, &unresolvable).await;
        assert!(
            matches!(
                failure,
                Err(RequestError::OAuth(AccessTokenError::Secret(_)))
            ),
            "{:?}",
            failure.err()
        );
        assert_eq!(count(&received, "POST /token"), 1);
        assert_eq!(count(&received, "GET /api"), 2);
    }
}

#[cfg(test)]
mod non_interactive {
    use super::*;
    use crate::oauth2::{AccessTokenError, Grant};
    use crate::options::Opts;
    use crate::secret::SecretRef;
    use crate::test_support::{TempDir, bind, clients, serve};
    use clap::Parser;
    use std::time::Duration;

    const TOKEN: &str = r#"{"access_token":"tok","token_type":"bearer","expires_in":3600}"#;

    fn config(grant: Grant, base: &str) -> OAuth2Config {
        OAuth2Config {
            grant,
            token_endpoint: format!("{}/token", base),
            client_id: "abc".to_string(),
            client_secret: Some(SecretRef::Literal("s3cret".to_string())),
            scopes: "read".to_string(),
            default_content_type: None,
            default_user_agent: None,
            default_auth_header_template: None,
            default_redirect: Default::default(),
            allowed_hosts: None,
        }
    }

    fn browser_grant(base: &str) -> Grant {
        Grant::AuthorizationCode {
            auth_endpoint: format!("{}/authorize", base),
            redirect: "http://127.0.0.1:0/callback".to_string(),
        }
    }

    async fn send(
        dispatcher: &Dispatcher,
        base: &str,
        config: &OAuth2Config,
        flags: &[&str],
    ) -> Result<Response, RequestError> {
        let url = format!("{}/api", base);
        let mut argv = vec!["aurl", "-p", "dev"];
        argv.extend_from_slice(flags);
        argv.push(&url);
        let settings = Settings::resolve(Opts::try_parse_from(argv).unwrap(), config).unwrap();
        tokio::time::timeout(Duration::from_secs(5), dispatcher.send(&settings, config))
            .await
            .expect("must not wait for a sign-in")
    }

    #[tokio::test]
    async fn a_sign_in_that_needs_a_browser_stops_before_any_request() {
        let (listener, base) = bind();
        let received = serve(listener, vec![("/api".into(), 200, "{}".into())]);
        let dir = TempDir::new("non-interactive-browser");
        let dispatcher = Dispatcher {
            clients: clients(),
            cache: TokenCache::new(dir.path().to_path_buf()),
        };
        let config = config(browser_grant(&base), &base);

        let failure = send(&dispatcher, &base, &config, &["--non-interactive"]).await;

        assert!(
            matches!(
                failure,
                Err(RequestError::OAuth(AccessTokenError::InteractionRequired))
            ),
            "{:?}",
            failure.err()
        );
        assert!(received.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn grants_without_a_browser_are_not_affected() {
        let (listener, base) = bind();
        serve(
            listener,
            vec![
                ("/token".into(), 200, TOKEN.into()),
                ("/api".into(), 200, "{}".into()),
            ],
        );
        let dir = TempDir::new("non-interactive-machine");
        let dispatcher = Dispatcher {
            clients: clients(),
            cache: TokenCache::new(dir.path().to_path_buf()),
        };
        let config = config(Grant::ClientCredentials, &base);

        let sent = send(&dispatcher, &base, &config, &["--non-interactive"]).await;

        assert!(
            matches!(sent, Ok(Response::Dispatched { .. })),
            "{:?}",
            sent
        );
    }
}

#[cfg(test)]
mod token_source {
    use super::*;
    use crate::oauth2::Grant;
    use crate::options::Opts;
    use crate::request::response::TokenSource;
    use crate::secret::SecretRef;
    use crate::test_support::{TempDir, bind, clients, serve};
    use clap::Parser;

    const TOKEN: &str = r#"{"access_token":"tok","token_type":"bearer","expires_in":3600}"#;

    fn config(base: &str) -> OAuth2Config {
        OAuth2Config {
            grant: Grant::ClientCredentials,
            token_endpoint: format!("{}/token", base),
            client_id: "abc".to_string(),
            client_secret: Some(SecretRef::Literal("s3cret".to_string())),
            scopes: "read".to_string(),
            default_content_type: None,
            default_user_agent: None,
            default_auth_header_template: None,
            default_redirect: Default::default(),
            allowed_hosts: None,
        }
    }

    async fn token_used(
        dispatcher: &Dispatcher,
        base: &str,
        config: &OAuth2Config,
        path: &str,
        flags: &[&str],
    ) -> TokenSource {
        let url = format!("{}{}", base, path);
        let mut argv = vec!["aurl", "-p", "dev"];
        argv.extend_from_slice(flags);
        argv.push(&url);
        let settings = Settings::resolve(Opts::try_parse_from(argv).unwrap(), config).unwrap();
        match dispatcher.send(&settings, config).await.unwrap() {
            Response::Dispatched { token, .. } | Response::SnippetGenerated { token, .. } => token,
        }
    }

    #[tokio::test]
    async fn the_response_says_whether_the_token_came_from_the_cache() {
        let (listener, base) = bind();
        serve(
            listener,
            vec![
                ("/token".into(), 200, TOKEN.into()),
                ("/ok".into(), 200, "{}".into()),
                ("/unauthorized".into(), 401, "{}".into()),
            ],
        );
        let dir = TempDir::new("token-source");
        let dispatcher = Dispatcher {
            clients: clients(),
            cache: TokenCache::new(dir.path().to_path_buf()),
        };
        let config = config(&base);

        let first = token_used(&dispatcher, &base, &config, "/ok", &[]).await;
        let second = token_used(&dispatcher, &base, &config, "/ok", &[]).await;
        let snippet = token_used(&dispatcher, &base, &config, "/ok", &["--output", "curl"]).await;
        let after_a_401 = token_used(&dispatcher, &base, &config, "/unauthorized", &[]).await;

        assert_eq!(first, TokenSource::Issued);
        assert_eq!(second, TokenSource::Cache);
        assert_eq!(snippet, TokenSource::Cache);
        assert_eq!(after_a_401, TokenSource::Issued);
    }
}

#[cfg(kani)]
mod verification {
    use super::*;

    #[kani::proof]
    #[kani::unwind(4)]
    fn retry_loop_is_bounded() {
        let mut attempts = 0u8;
        let mut first_answer = None;
        loop {
            // http クレートの StatusCode::from_u16 は 100..=999 だけを受け付ける
            let code: u16 = kani::any_where(|c: &u16| (100..1000).contains(c));
            let Ok(status) = StatusCode::from_u16(code) else {
                return;
            };
            let credentials_sent: bool = kani::any();
            first_answer.get_or_insert((status, credentials_sent));
            attempts += 1;
            if !should_refresh_token(status, attempts, credentials_sent) {
                break;
            }
        }
        assert!(attempts <= MAX_ATTEMPTS);
        if first_answer == Some((StatusCode::UNAUTHORIZED, true)) {
            assert_eq!(attempts, MAX_ATTEMPTS);
        }
    }
}
