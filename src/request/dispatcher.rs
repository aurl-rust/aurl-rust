use std::time::Duration;

use log::{debug, info, warn};
use reqwest::{Client, StatusCode};

use crate::oauth2::{AccessToken, AccessTokenError, OAuth2Config, TokenCache};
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

pub struct TokenAccess<'a> {
    pub profile: &'a str,
    pub timeout: Duration,
    pub interactive: bool,
    pub callback_port: Option<u16>,
}

impl Settings {
    fn token_access(&self) -> TokenAccess<'_> {
        TokenAccess {
            profile: &self.profile,
            timeout: self.request.timeout,
            interactive: self.auth.interactive,
            callback_port: self.auth.callback_port,
        }
    }
}

pub struct Dispatcher {
    pub clients: Clients,
    pub cache: TokenCache,
}

impl Dispatcher {
    pub async fn access_token(
        &self,
        access: &TokenAccess<'_>,
        oauth2: &OAuth2Config,
    ) -> Result<(AccessToken, TokenSource), RequestError> {
        let fingerprint = oauth2.fingerprint();
        match self.cache.load(access.profile, &fingerprint) {
            Some(token) => Ok((token, TokenSource::Cache)),
            None => self.renew(access, oauth2, &fingerprint).await,
        }
    }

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
            let (token, source) = match self.cache.load(&settings.profile, &fingerprint) {
                Some(token) => (token, TokenSource::Cache),
                None => {
                    self.renew(&settings.token_access(), oauth2, &fingerprint)
                        .await?
                }
            };
            debug!("Get Token: {}", token);
            let sent_token = token.access_token.clone();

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
                        snippet: if settings.redact {
                            Curl::output_redacted(&req.build()?)
                        } else {
                            Curl::output(&req.build()?)
                        },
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
                        let _lock = self.cache.lock(&settings.profile).await;
                        self.cache
                            .expire(&settings.profile, &fingerprint, &sent_token);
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

    async fn renew(
        &self,
        access: &TokenAccess<'_>,
        oauth2: &OAuth2Config,
        fingerprint: &str,
    ) -> Result<(AccessToken, TokenSource), RequestError> {
        if self
            .cache
            .refresh_token(access.profile, fingerprint)
            .is_some()
            && let Some(renewed) = self.refresh(access, oauth2, fingerprint).await?
        {
            return Ok(renewed);
        }
        if !access.interactive && oauth2.needs_person() {
            return Err(RequestError::OAuth(AccessTokenError::InteractionRequired(
                access.profile.to_string(),
            )));
        }
        let mut issued = oauth2
            .get_access_token(&self.clients.internal, access.timeout, access.callback_port)
            .await
            .map_err(RequestError::OAuth)?;
        self.store(access.profile, fingerprint, &mut issued);
        Ok((issued, TokenSource::Issued))
    }

    async fn refresh(
        &self,
        access: &TokenAccess<'_>,
        oauth2: &OAuth2Config,
        fingerprint: &str,
    ) -> Result<Option<(AccessToken, TokenSource)>, RequestError> {
        let profile = access.profile;
        let _lock = self.cache.lock(profile).await;
        if let Some(token) = self.cache.load(profile, fingerprint) {
            return Ok(Some((token, TokenSource::Cache)));
        }
        let Some(refresh_token) = self.cache.refresh_token(profile, fingerprint) else {
            return Ok(None);
        };
        let refreshed = oauth2
            .refresh_access_token(&self.clients.internal, access.timeout, &refresh_token)
            .await;
        match refreshed {
            Ok(mut token) => {
                self.store(profile, fingerprint, &mut token);
                Ok(Some((token, TokenSource::Issued)))
            }
            Err(e) if e.rejects_refresh_token() => {
                info!("the refresh token was rejected: {}", e);
                self.cache.remove(profile);
                Ok(None)
            }
            Err(e) => Err(RequestError::OAuth(e)),
        }
    }

    fn store(&self, profile: &str, fingerprint: &str, token: &mut AccessToken) {
        self.cache
            .save(profile, fingerprint, token)
            .unwrap_or_else(|err| warn!("can not save cache. {}", err));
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

    async fn send_twice(dir_label: &str, token_response: &str) -> (Vec<String>, bool) {
        let (listener, base) = bind();
        let received = serve(
            listener,
            vec![
                ("/token".into(), 200, token_response.into()),
                ("/api".into(), 200, "{}".into()),
            ],
        );
        let dir = TempDir::new(dir_label);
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
                Err(RequestError::OAuth(AccessTokenError::InteractionRequired(
                    _
                )))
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
mod refresh {
    use super::*;
    use crate::oauth2::{AccessTokenError, Grant};
    use crate::options::Opts;
    use crate::secret::SecretRef;
    use crate::test_support::{ReceivedRequests, Reply, TempDir, bind, clients, serve_with};
    use clap::Parser;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    fn token_json(access: &str, refresh: Option<&str>, expires_in: Option<u64>) -> String {
        let mut token = serde_json::json!({ "access_token": access, "token_type": "bearer" });
        if let Some(refresh) = refresh {
            token["refresh_token"] = refresh.into();
        }
        if let Some(expires_in) = expires_in {
            token["expires_in"] = expires_in.into();
        }
        token.to_string()
    }

    struct Setup {
        base: String,
        received: ReceivedRequests,
        config: OAuth2Config,
        dispatcher: Dispatcher,
        dir: TempDir,
    }

    impl Setup {
        fn new(dir_label: &str, answer: impl Fn(&str) -> Reply + Send + 'static) -> Setup {
            let (listener, base) = bind();
            let received = serve_with(listener, answer);
            let dir = TempDir::new(dir_label);
            let config = OAuth2Config {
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
            };
            let dispatcher = Dispatcher {
                clients: clients(),
                cache: TokenCache::new(dir.path().to_path_buf()),
            };
            Setup {
                base,
                received,
                config,
                dispatcher,
                dir,
            }
        }

        fn with_browser_grant(mut self) -> Setup {
            self.config.grant = Grant::AuthorizationCode {
                auth_endpoint: format!("{}/authorize", self.base),
                redirect: "http://127.0.0.1:0/callback".to_string(),
            };
            self
        }

        fn cache_expired(&self, refresh: &str) {
            let mut token = serde_json::from_str(&format!(
                r#"{{"access_token":"old","token_type":"bearer","refresh_token":"{}","expires_in":3600,"ttl":0}}"#,
                refresh
            ))
            .unwrap();
            self.dispatcher
                .cache
                .save("dev", &self.config.fingerprint(), &mut token)
                .unwrap();
        }

        async fn send(&self) -> Result<Response, RequestError> {
            let url = format!("{}/api", self.base);
            let argv = ["aurl", "-p", "dev", "--non-interactive", &url];
            let opts = Opts::try_parse_from(argv).unwrap();
            let settings = Settings::resolve(opts, &self.config).unwrap();
            tokio::time::timeout(
                Duration::from_secs(5),
                self.dispatcher.send(&settings, &self.config),
            )
            .await
            .expect("must not wait for a sign-in")
        }

        fn token_bodies(&self) -> Vec<String> {
            self.received
                .lock()
                .unwrap()
                .iter()
                .filter(|r| r.starts_with("POST /token "))
                .map(|r| r.split_once("\r\n\r\n").unwrap().1.to_string())
                .collect()
        }

        fn api_tokens(&self) -> Vec<String> {
            self.received
                .lock()
                .unwrap()
                .iter()
                .filter(|r| r.starts_with("GET /api "))
                .map(|r| {
                    r.split_once("authorization: Bearer ")
                        .and_then(|(_, rest)| rest.split_once("\r\n"))
                        .unwrap()
                        .0
                        .to_string()
                })
                .collect()
        }

        fn cache_file(&self) -> Option<String> {
            std::fs::read_to_string(self.dir.path().join("dev.json")).ok()
        }
    }

    const REFRESH_R1: &str = "grant_type=refresh_token&refresh_token=r1";
    const CLIENT_CREDENTIALS: &str = "grant_type=client_credentials&scope=read";

    fn answer_with(token: String) -> impl Fn(&str) -> Reply + Send + 'static {
        move |r| {
            if r.starts_with("POST /token ") {
                Reply::ok(&token)
            } else {
                Reply::ok("{}")
            }
        }
    }

    #[tokio::test]
    async fn an_expired_token_is_renewed_with_the_refresh_token_without_a_sign_in() {
        let setup = Setup::new(
            "refresh-expired",
            answer_with(token_json("new", None, Some(3600))),
        )
        .with_browser_grant();
        setup.cache_expired("r1");

        setup.send().await.unwrap();
        setup.send().await.unwrap();

        assert_eq!(setup.token_bodies(), [REFRESH_R1]);
        assert_eq!(setup.api_tokens(), ["new", "new"]);
        assert!(
            setup
                .cache_file()
                .unwrap()
                .contains(r#""refresh_token":"r1""#)
        );
    }

    #[tokio::test]
    async fn a_rotated_refresh_token_replaces_the_old_one() {
        let count = AtomicUsize::new(2);
        let setup = Setup::new("refresh-rotated", move |r| {
            if r.starts_with("POST /token ") {
                let n = count.fetch_add(1, Ordering::SeqCst);
                Reply::ok(&token_json(
                    &format!("a{}", n),
                    Some(&format!("r{}", n)),
                    Some(1),
                ))
            } else {
                Reply::ok("{}")
            }
        });
        setup.cache_expired("r1");

        setup.send().await.unwrap();
        setup.send().await.unwrap();

        assert_eq!(
            setup.token_bodies(),
            [REFRESH_R1, "grant_type=refresh_token&refresh_token=r2"]
        );
    }

    #[tokio::test]
    async fn a_token_without_expires_in_keeps_its_refresh_token() {
        let setup = Setup::new(
            "refresh-no-expiry",
            answer_with(token_json("new", Some("r1"), None)),
        );

        setup.send().await.unwrap();
        setup.send().await.unwrap();

        assert_eq!(setup.token_bodies(), [CLIENT_CREDENTIALS, REFRESH_R1]);
    }

    #[tokio::test]
    async fn a_rejected_refresh_token_falls_back_to_the_grant() {
        for status in [400, 401, 403] {
            let setup = Setup::new("refresh-rejected", move |r| match r {
                r if r.contains("grant_type=refresh_token") => Reply::status(status),
                r if r.starts_with("POST /token ") => {
                    Reply::ok(&token_json("new", None, Some(3600)))
                }
                _ => Reply::ok("{}"),
            });
            setup.cache_expired("r1");

            setup.send().await.unwrap();

            assert_eq!(
                setup.token_bodies(),
                [REFRESH_R1, CLIENT_CREDENTIALS],
                "{}",
                status
            );
            assert_eq!(setup.api_tokens(), ["new"], "{}", status);
        }
    }

    #[tokio::test]
    async fn a_rejected_refresh_token_is_dropped_and_a_browser_grant_asks_for_a_sign_in() {
        let setup =
            Setup::new("refresh-rejected-browser", |_| Reply::status(400)).with_browser_grant();
        setup.cache_expired("r1");

        let result = setup.send().await;

        assert!(
            matches!(
                result,
                Err(RequestError::OAuth(AccessTokenError::InteractionRequired(
                    _
                )))
            ),
            "{:?}",
            result.err()
        );
        assert_eq!(setup.token_bodies(), [REFRESH_R1]);
        assert_eq!(setup.cache_file(), None);
    }

    #[tokio::test]
    async fn a_failure_that_is_not_a_rejection_keeps_the_refresh_token() {
        for status in [408, 429, 500, 503] {
            let setup = Setup::new("refresh-unavailable", move |_| Reply::status(status));
            setup.cache_expired("r1");

            let result = setup.send().await;

            assert!(
                matches!(
                    result,
                    Err(RequestError::OAuth(AccessTokenError::HttpError(_)))
                ),
                "{}: {:?}",
                status,
                result.err()
            );
            assert_eq!(setup.token_bodies(), [REFRESH_R1], "{}", status);
            assert!(setup.cache_file().unwrap().contains("r1"), "{}", status);
        }
    }

    #[tokio::test]
    async fn a_401_from_the_api_renews_with_the_refresh_token() {
        let setup = Setup::new("refresh-after-401", |r| match r {
            r if r.starts_with("POST /token ") => Reply::ok(&token_json("new", None, Some(3600))),
            r if r.contains("Bearer cached") => Reply::status(401),
            _ => Reply::ok("{}"),
        })
        .with_browser_grant();
        let mut cached = serde_json::from_str(
            r#"{"access_token":"cached","token_type":"bearer","refresh_token":"r1","expires_in":3600}"#,
        )
        .unwrap();
        setup
            .dispatcher
            .cache
            .save("dev", &setup.config.fingerprint(), &mut cached)
            .unwrap();

        setup.send().await.unwrap();

        assert_eq!(setup.token_bodies(), [REFRESH_R1]);
        assert_eq!(setup.api_tokens(), ["cached", "new"]);
    }

    #[tokio::test]
    async fn requests_at_the_same_time_use_a_refresh_token_once() {
        let setup = Setup::new("refresh-concurrent", |r| {
            if r.starts_with("POST /token ") {
                std::thread::sleep(Duration::from_millis(200));
                Reply::ok(&token_json("new", Some("r2"), Some(3600)))
            } else {
                Reply::ok("{}")
            }
        });
        setup.cache_expired("r1");

        let (first, second) = tokio::join!(setup.send(), setup.send());

        first.unwrap();
        second.unwrap();
        assert_eq!(setup.token_bodies(), [REFRESH_R1]);
        assert_eq!(setup.api_tokens(), ["new", "new"]);
    }

    #[tokio::test]
    async fn a_cached_token_does_not_rewrite_the_cache() {
        let setup = Setup::new(
            "refresh-no-rewrite",
            answer_with(token_json("new", None, Some(3600))),
        );
        setup.send().await.unwrap();
        let file = setup.dir.path().join("dev.json");
        let marked = format!("{} ", setup.cache_file().unwrap());
        std::fs::write(&file, &marked).unwrap();

        setup.send().await.unwrap();

        assert_eq!(setup.cache_file(), Some(marked));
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
