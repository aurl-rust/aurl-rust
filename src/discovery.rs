//! 認可サーバのメタデータ取得（RFC 8414 と OpenID Connect Discovery 1.0）。
//!
//! 他のモジュールに依存しない。認可サーバの URL（issuer）から、メタデータの置き場所の
//! 候補を作り、取得して検証する。MCP の認可の検証など、別の用途からも使えるようにしてある。
//!
//! 候補の順序（issuer にパスがあるとき、RFC 8414 は `/.well-known/...` をホストとパスの間に挿入する）:
//!
//! | issuer                          | 試す URL                                                                 |
//! |---------------------------------|--------------------------------------------------------------------------|
//! | `https://idp.example.com`       | `/.well-known/oauth-authorization-server`、`/.well-known/openid-configuration` |
//! | `https://idp.example.com/realms/a` | `/.well-known/oauth-authorization-server/realms/a`、`/.well-known/openid-configuration/realms/a`、`/realms/a/.well-known/openid-configuration` |

use std::fmt::Display;
use std::time::Duration;

use reqwest::{Client, Url, header::ACCEPT};
use serde::{Deserialize, Serialize};

/// メタデータとして受け取る本文の上限。悪意のあるサーバに巨大な応答を返されても読み込みきらない
const MAX_BODY_BYTES: usize = 1024 * 1024;

/// RFC 8414 のメタデータのうち、aurl が使う項目
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuthServerMetadata {
    pub issuer: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub authorization_endpoint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_endpoint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registration_endpoint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grant_types_supported: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code_challenge_methods_supported: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scopes_supported: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_endpoint_auth_methods_supported: Option<Vec<String>>,
}

impl AuthServerMetadata {
    /// その grant に対応しているか。項目がなければ、RFC 8414 の既定値（`authorization_code` と `implicit`）とみなす
    pub fn supports_grant(&self, grant: &str) -> bool {
        match &self.grant_types_supported {
            Some(grants) => grants.iter().any(|g| g == grant),
            None => matches!(grant, "authorization_code" | "implicit"),
        }
    }

    /// PKCE の S256 に対応していると明示しているか（項目がなければ対応を示していないので false）
    pub fn supports_pkce_s256(&self) -> bool {
        self.code_challenge_methods_supported
            .as_ref()
            .is_some_and(|methods| methods.iter().any(|m| m == "S256"))
    }

    /// そのクライアント認証方式に対応しているか。項目がなければ、既定値の `client_secret_basic` とみなす
    pub fn supports_token_auth_method(&self, method: &str) -> bool {
        match &self.token_endpoint_auth_methods_supported {
            Some(methods) => methods.iter().any(|m| m == method),
            None => method == "client_secret_basic",
        }
    }

    pub fn supports_scope(&self, scope: &str) -> bool {
        self.scopes_supported
            .as_ref()
            .is_some_and(|scopes| scopes.iter().any(|s| s == scope))
    }
}

/// 候補 1 件を試した結果
#[derive(Debug, Clone, PartialEq)]
pub struct Attempt {
    pub url: String,
    pub reason: String,
}

#[derive(Debug, PartialEq)]
pub enum DiscoveryError {
    /// issuer として使えない値（URL でない、https でない、クエリを含む、など）
    InvalidAuthServer(String),
    /// すべての候補で取得できなかった
    NotFound {
        auth_server: String,
        attempts: Vec<Attempt>,
    },
}

impl Display for DiscoveryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DiscoveryError::InvalidAuthServer(s) => {
                write!(f, "Invalid authorization server: {}", s)
            }
            DiscoveryError::NotFound {
                auth_server,
                attempts,
            } => {
                write!(
                    f,
                    "Could not get the metadata of the authorization server {}",
                    auth_server
                )?;
                for attempt in attempts {
                    write!(f, "\n  - {}: {}", attempt.url, attempt.reason)?;
                }
                Ok(())
            }
        }
    }
}

/// URL が使えるか確認する。https か、ループバック宛の http（ローカルでの確認用）だけを許す
fn check_url(value: &str, what: &str) -> Result<Url, String> {
    let url =
        Url::parse(value).map_err(|e| format!("{} is not a valid URL ({}): {}", what, e, value))?;
    let allowed = match url.scheme() {
        "https" => true,
        "http" => is_loopback(&url),
        _ => false,
    };
    if !allowed {
        return Err(format!(
            "{} must be an https URL (http is allowed only for localhost): {}",
            what, value
        ));
    }
    if url.host().is_none() {
        return Err(format!("{} has no host: {}", what, value));
    }
    if url.fragment().is_some() {
        return Err(format!("{} must not have a fragment: {}", what, value));
    }
    Ok(url)
}

fn is_loopback(url: &Url) -> bool {
    match url.host_str() {
        Some("localhost") => true,
        // IPv6 は `[::1]` のように角括弧付きで返る
        Some(host) => host
            .trim_matches(['[', ']'])
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback()),
        None => false,
    }
}

/// メタデータの置き場所の候補（試す順）
pub fn candidate_urls(auth_server: &str) -> Result<Vec<Url>, DiscoveryError> {
    let url = check_url(auth_server, "the authorization server URL")
        .map_err(DiscoveryError::InvalidAuthServer)?;
    if url.query().is_some() {
        return Err(invalid_server(auth_server, "must not have a query"));
    }
    let origin = url.origin().ascii_serialization();
    let path = url.path().trim_end_matches('/');
    let build = |candidate: String| {
        Url::parse(&candidate).map_err(|e| invalid_server(auth_server, &e.to_string()))
    };
    let mut urls = vec![
        build(format!(
            "{origin}/.well-known/oauth-authorization-server{path}"
        ))?,
        build(format!("{origin}/.well-known/openid-configuration{path}"))?,
    ];
    if !path.is_empty() {
        urls.push(build(format!(
            "{origin}{path}/.well-known/openid-configuration"
        ))?);
    }
    Ok(urls)
}

fn invalid_server(auth_server: &str, why: &str) -> DiscoveryError {
    DiscoveryError::InvalidAuthServer(format!("{} ({})", auth_server, why))
}

/// 末尾の `/` の有無だけを無視して issuer を比べる（Auth0 などは末尾に `/` を付けた issuer を返す）
fn same_issuer(a: &str, b: &str) -> bool {
    a.trim_end_matches('/') == b.trim_end_matches('/')
}

/// 取得したメタデータを確認する。issuer が要求したものと一致しないメタデータは、
/// 別の認可サーバのものを差し込まれた可能性があるので使わない（RFC 8414 §3.3）
pub fn validate(metadata: &AuthServerMetadata, auth_server: &str) -> Result<(), String> {
    if !same_issuer(&metadata.issuer, auth_server) {
        return Err(format!(
            "the issuer in the metadata ({}) does not match {}",
            metadata.issuer, auth_server
        ));
    }
    for (what, value) in [
        ("token_endpoint", &metadata.token_endpoint),
        ("authorization_endpoint", &metadata.authorization_endpoint),
    ] {
        if let Some(value) = value {
            check_url(value, what)?;
        }
    }
    Ok(())
}

/// issuer と別のオリジンにあるエンドポイント。正当な構成（Google など）もあるので、拒否せず警告に使う
pub fn cross_origin_endpoints(metadata: &AuthServerMetadata, auth_server: &str) -> Vec<String> {
    let Ok(base) = Url::parse(auth_server) else {
        return Vec::new();
    };
    [
        ("token_endpoint", &metadata.token_endpoint),
        ("authorization_endpoint", &metadata.authorization_endpoint),
    ]
    .into_iter()
    .filter_map(|(what, value)| {
        let value = value.as_ref()?;
        let url = Url::parse(value).ok()?;
        (url.origin() != base.origin()).then(|| format!("{}: {}", what, value))
    })
    .collect()
}

/// 候補を順に試し、最初に取得・検証できたメタデータを返す
pub async fn discover(
    client: &Client,
    auth_server: &str,
    timeout: Duration,
) -> Result<AuthServerMetadata, DiscoveryError> {
    let mut attempts = Vec::new();
    for url in candidate_urls(auth_server)? {
        match fetch(client, &url, timeout)
            .await
            .and_then(|metadata| validate(&metadata, auth_server).map(|_| metadata))
        {
            Ok(metadata) => return Ok(metadata),
            Err(reason) => attempts.push(Attempt {
                url: url.to_string(),
                reason,
            }),
        }
    }
    Err(DiscoveryError::NotFound {
        auth_server: auth_server.to_string(),
        attempts,
    })
}

async fn fetch(
    client: &Client,
    url: &Url,
    timeout: Duration,
) -> Result<AuthServerMetadata, String> {
    let mut res = client
        .get(url.clone())
        .header(ACCEPT, "application/json")
        .timeout(timeout)
        .send()
        .await
        .map_err(|e| error_chain(&e))?;
    if !res.status().is_success() {
        return Err(format!("HTTP {}", res.status()));
    }
    let mut body = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(|e| error_chain(&e))? {
        if body.len() + chunk.len() > MAX_BODY_BYTES {
            return Err(format!(
                "the response is larger than {} bytes",
                MAX_BODY_BYTES
            ));
        }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&body).map_err(|e| format!("not a valid metadata document: {}", e))
}

/// `source()` をたどって、原因まで含めた 1 行にする（接続拒否などの理由を見せるため）
fn error_chain(e: &dyn std::error::Error) -> String {
    let mut message = e.to_string();
    let mut source = e.source();
    while let Some(cause) = source {
        message.push_str(&format!(": {}", cause));
        source = cause.source();
    }
    message
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::test_support::{bind, client, serve};
    use proptest::prelude::*;
    use std::net::TcpListener;

    fn urls(auth_server: &str) -> Vec<String> {
        candidate_urls(auth_server)
            .unwrap()
            .iter()
            .map(|u| u.to_string())
            .collect()
    }

    #[test]
    fn candidates_without_a_path() {
        let expected = vec![
            "https://idp.example.com/.well-known/oauth-authorization-server",
            "https://idp.example.com/.well-known/openid-configuration",
        ];
        assert_eq!(urls("https://idp.example.com"), expected);
        assert_eq!(urls("https://idp.example.com/"), expected);
    }

    #[test]
    fn candidates_with_a_path_follow_rfc8414_then_oidc() {
        let expected = vec![
            "https://idp.example.com/.well-known/oauth-authorization-server/realms/foo",
            "https://idp.example.com/.well-known/openid-configuration/realms/foo",
            "https://idp.example.com/realms/foo/.well-known/openid-configuration",
        ];
        assert_eq!(urls("https://idp.example.com/realms/foo"), expected);
        assert_eq!(urls("https://idp.example.com/realms/foo/"), expected);
    }

    #[test]
    fn candidates_keep_the_port() {
        assert_eq!(
            urls("http://127.0.0.1:8080")[0],
            "http://127.0.0.1:8080/.well-known/oauth-authorization-server"
        );
    }

    #[test]
    fn unusable_auth_server_urls_are_rejected() {
        for bad in [
            "",
            "idp.example.com",
            "http://idp.example.com",
            "ftp://idp.example.com",
            "https://idp.example.com/?a=b",
            "https://idp.example.com/#frag",
            "https://idp.example.com/.well-known/openid-configuration?x=1",
        ] {
            assert!(
                matches!(
                    candidate_urls(bad),
                    Err(DiscoveryError::InvalidAuthServer(_))
                ),
                "{}",
                bad
            );
        }
        for ok in ["http://localhost:9", "http://127.0.0.1:9", "http://[::1]:9"] {
            assert!(candidate_urls(ok).is_ok(), "{}", ok);
        }
    }

    fn metadata(issuer: &str) -> AuthServerMetadata {
        AuthServerMetadata {
            issuer: issuer.to_string(),
            authorization_endpoint: Some(format!("{}/authorize", issuer.trim_end_matches('/'))),
            token_endpoint: Some(format!("{}/token", issuer.trim_end_matches('/'))),
            registration_endpoint: None,
            grant_types_supported: None,
            code_challenge_methods_supported: None,
            scopes_supported: None,
            token_endpoint_auth_methods_supported: None,
        }
    }

    #[test]
    fn validate_requires_the_same_issuer_ignoring_a_trailing_slash() {
        let m = metadata("https://tenant.example.com/");
        assert!(validate(&m, "https://tenant.example.com").is_ok());
        assert!(validate(&m, "https://tenant.example.com/").is_ok());
        assert!(validate(&m, "https://evil.example.com").is_err());
        assert!(
            validate(
                &metadata("https://idp.example.com/a"),
                "https://idp.example.com/b"
            )
            .is_err()
        );
    }

    #[test]
    fn validate_rejects_insecure_endpoints() {
        let mut m = metadata("https://idp.example.com");
        m.token_endpoint = Some("http://idp.example.com/token".into());
        assert!(
            validate(&m, "https://idp.example.com")
                .unwrap_err()
                .contains("token_endpoint")
        );
        m.token_endpoint = Some("https://idp.example.com/token".into());
        m.authorization_endpoint = Some("javascript:alert(1)".into());
        assert!(validate(&m, "https://idp.example.com").is_err());
    }

    #[test]
    fn cross_origin_endpoints_are_reported_not_rejected() {
        let mut m = metadata("https://accounts.example.com");
        m.token_endpoint = Some("https://oauth2.example.net/token".into());
        assert!(validate(&m, "https://accounts.example.com").is_ok());
        assert_eq!(
            cross_origin_endpoints(&m, "https://accounts.example.com"),
            vec!["token_endpoint: https://oauth2.example.net/token".to_string()]
        );
        assert!(
            cross_origin_endpoints(&metadata("https://a.example.com"), "https://a.example.com")
                .is_empty()
        );
    }

    #[test]
    fn capabilities_use_rfc8414_defaults_when_omitted() {
        let mut m = metadata("https://idp.example.com");
        assert!(m.supports_grant("authorization_code"));
        assert!(!m.supports_grant("client_credentials"));
        assert!(!m.supports_pkce_s256());
        assert!(m.supports_token_auth_method("client_secret_basic"));
        assert!(!m.supports_token_auth_method("none"));
        assert!(!m.supports_scope("openid"));

        m.grant_types_supported = Some(vec!["client_credentials".into()]);
        m.code_challenge_methods_supported = Some(vec!["plain".into(), "S256".into()]);
        m.token_endpoint_auth_methods_supported = Some(vec!["none".into()]);
        m.scopes_supported = Some(vec!["openid".into()]);
        assert!(m.supports_grant("client_credentials"));
        assert!(!m.supports_grant("authorization_code"));
        assert!(m.supports_pkce_s256());
        assert!(m.supports_token_auth_method("none"));
        assert!(!m.supports_token_auth_method("client_secret_basic"));
        assert!(m.supports_scope("openid"));
    }

    #[test]
    fn metadata_ignores_unknown_fields_and_omits_empty_ones() {
        let m: AuthServerMetadata = serde_json::from_str(
            r#"{"issuer":"https://i","token_endpoint":"https://i/t","jwks_uri":"https://i/jwks","x":1}"#,
        )
        .unwrap();
        assert_eq!(m.token_endpoint.as_deref(), Some("https://i/t"));
        let json = serde_json::to_string(&m).unwrap();
        assert!(!json.contains("null") && !json.contains("jwks_uri"));
    }

    // --- ローカルのモックサーバで、取得の流れを確かめる ---

    const TIMEOUT: Duration = Duration::from_secs(5);

    #[tokio::test]
    async fn discover_uses_the_rfc8414_document_first() {
        let (listener, base) = bind();
        let body = serde_json::to_string(&metadata(&base)).unwrap();
        serve(
            listener,
            vec![("/.well-known/oauth-authorization-server".into(), 200, body)],
        );
        let m = discover(&client(), &base, TIMEOUT).await.unwrap();
        assert_eq!(m.token_endpoint, Some(format!("{}/token", base)));
    }

    #[tokio::test]
    async fn discover_falls_back_to_openid_configuration_under_a_path() {
        let (listener, base) = bind();
        let issuer = format!("{}/realms/foo", base);
        let body = serde_json::to_string(&metadata(&issuer)).unwrap();
        serve(
            listener,
            vec![(
                "/realms/foo/.well-known/openid-configuration".into(),
                200,
                body,
            )],
        );
        assert!(discover(&client(), &issuer, TIMEOUT).await.is_ok());
    }

    #[tokio::test]
    async fn discover_skips_a_document_with_the_wrong_issuer() {
        let (listener, base) = bind();
        let wrong = serde_json::to_string(&metadata("https://evil.example.com")).unwrap();
        let right = serde_json::to_string(&metadata(&base)).unwrap();
        serve(
            listener,
            vec![
                ("/.well-known/oauth-authorization-server".into(), 200, wrong),
                ("/.well-known/openid-configuration".into(), 200, right),
            ],
        );
        let m = discover(&client(), &base, TIMEOUT).await.unwrap();
        assert_eq!(m.issuer, base);
    }

    #[tokio::test]
    async fn discover_reports_every_attempt_when_nothing_works() {
        let (listener, base) = bind();
        serve(
            listener,
            vec![(
                "/.well-known/oauth-authorization-server".into(),
                200,
                "not json".into(),
            )],
        );
        let Err(DiscoveryError::NotFound { attempts, .. }) =
            discover(&client(), &base, TIMEOUT).await
        else {
            panic!("expected NotFound");
        };
        assert_eq!(attempts.len(), 2);
        assert!(attempts[0].reason.contains("not a valid metadata document"));
        assert_eq!(attempts[1].reason, "HTTP 404 Not Found");
    }

    #[tokio::test]
    async fn discover_reports_a_connection_failure_with_its_cause() {
        // 待ち受けていないポート
        let port = {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let Err(DiscoveryError::NotFound { attempts, .. }) =
            discover(&client(), &format!("http://127.0.0.1:{}", port), TIMEOUT).await
        else {
            panic!("expected NotFound");
        };
        assert!(!attempts.is_empty() && !attempts[0].reason.is_empty());
    }

    #[tokio::test]
    async fn an_oversized_response_is_rejected() {
        let (listener, base) = bind();
        let huge = format!(
            "{{\"issuer\":\"{}\",\"pad\":\"{}\"}}",
            base,
            "a".repeat(MAX_BODY_BYTES)
        );
        serve(
            listener,
            vec![("/.well-known/oauth-authorization-server".into(), 200, huge)],
        );
        let Err(DiscoveryError::NotFound { attempts, .. }) =
            discover(&client(), &base, TIMEOUT).await
        else {
            panic!("expected NotFound");
        };
        assert!(attempts[0].reason.contains("larger than"));
    }

    proptest! {
        // どんな文字列を渡しても panic しない
        #[test]
        fn candidate_urls_never_panics(s in "\\PC{0,120}") {
            let _ = candidate_urls(&s);
        }

        // https の issuer なら、候補はすべて同じオリジンの `.well-known` を指し、パスの有無で 2 件か 3 件になる
        #[test]
        fn candidates_stay_on_the_issuer_origin(
            host in "[a-z][a-z0-9]{0,10}(\\.[a-z][a-z0-9]{0,10}){0,2}",
            segments in proptest::collection::vec("[A-Za-z0-9_-]{1,8}", 0..4),
        ) {
            let issuer = format!("https://{}/{}", host, segments.join("/"));
            let candidates = candidate_urls(&issuer).unwrap();
            prop_assert_eq!(candidates.len(), if segments.is_empty() { 2 } else { 3 });
            for url in &candidates {
                prop_assert_eq!(url.host_str(), Some(host.as_str()));
                prop_assert!(url.path().contains("/.well-known/"));
                prop_assert!(url.query().is_none());
            }
        }
    }
}
