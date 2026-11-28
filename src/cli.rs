use std::fmt::Display;
use std::path::PathBuf;
use std::time::Duration;

use log::{debug, warn};
use reqwest::{Client, StatusCode};

use crate::auth_server_store::AuthServerStore;
use crate::discovery::{DiscoveryError, discover};
use crate::init::{InitError, Stores, read_secret_from_stdin};
use crate::oauth2::{Endpoints, OAuth2Config, TokenCache, needs_discovery};
use crate::options::{Command, InitOpts, Opts};
use crate::paths::{ConfigPaths, PathsError};
use crate::profile::{ProfileData, ProfileError, ProfileStore};
use crate::request::{Dispatcher, RequestError, Response, same_origin_redirect_policy};
use crate::settings::{InitSettings, Settings, SettingsError};

#[derive(Debug)]
pub enum AppError {
    Paths(PathsError),
    ProfileNotFound { name: String, dir: PathBuf },
    Profile(ProfileError),
    Init(InitError),
    Discovery(DiscoveryError),
    InvalidOption(SettingsError),
    RequestError(RequestError),
}

impl Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AppError::Paths(e) => write!(f, "{}", e),
            AppError::ProfileNotFound { name, dir } => write!(
                f,
                "Profile not found: {} (looked for {}). Create it with `aurl init --auth-server <URL> --client-id <ID> -p {}`",
                name,
                dir.join(format!("{}.toml", name)).display(),
                name
            ),
            AppError::Profile(e) => write!(f, "{}", e),
            AppError::Init(e) => write!(f, "{}", e),
            AppError::Discovery(e) => write!(f, "{}", e),
            AppError::InvalidOption(e) => write!(f, "Invalid option: {}", e),
            AppError::RequestError(e) => write!(f, "{}", e),
        }
    }
}

/// 実行結果。`body` は標準出力に出す内容（レスポンス本文または curl スニペット）
pub struct Outcome {
    pub body: String,
    /// 実際に送信した場合のステータスコード（curl 出力のときは None）
    pub status: Option<StatusCode>,
}

/// 終了コード
pub mod exit_code {
    pub const SUCCESS: i32 = 0;
    /// 設定・オプション・認証・通信のエラー
    pub const ERROR: i32 = 1;
    /// HTTP ステータスが 400 以上（curl の --fail と同じ値）
    pub const HTTP_ERROR: i32 = 22;
}

impl Outcome {
    pub fn exit_code(&self) -> i32 {
        match self.status {
            Some(status) if status.is_client_error() || status.is_server_error() => {
                exit_code::HTTP_ERROR
            }
            _ => exit_code::SUCCESS,
        }
    }
}

pub async fn execute(command: Command) -> Result<Outcome, AppError> {
    match command {
        Command::Request(opts) => execute_request(opts).await,
        Command::Init(opts) => execute_init(opts).await,
    }
}

/// リダイレクトは同一オリジンだけを追う（トークンやシークレットを別のサーバーに渡さないため）
fn http_client() -> Result<Client, AppError> {
    Client::builder()
        .redirect(same_origin_redirect_policy())
        .build()
        .map_err(|e| AppError::RequestError(RequestError::Http(e)))
}

/// `aurl init`: メタデータを取得して、プロファイルを作成・更新する
async fn execute_init(opts: InitOpts) -> Result<Outcome, AppError> {
    debug!("{:?}", opts);
    let settings = InitSettings::resolve(opts).map_err(AppError::InvalidOption)?;
    let paths = ConfigPaths::from_env().map_err(AppError::Paths)?;
    let client = http_client()?;
    let profiles = ProfileStore::new(paths.profiles_dir());
    let auth_servers = AuthServerStore::new(paths.auth_servers_dir());
    let stores = Stores {
        profiles: &profiles,
        auth_servers: &auth_servers,
    };
    let body = crate::init::run(&settings, &client, &stores, read_secret_from_stdin)
        .await
        .map_err(AppError::Init)?;
    Ok(Outcome { body, status: None })
}

/// プロファイルの `auth_server` から、プロファイルに明示されていないエンドポイントを引く。
/// 認可サーバのメタデータは、キャッシュにあればそれを使い、なければ取得して保存する
async fn endpoints_for(
    data: &ProfileData,
    client: &Client,
    store: &AuthServerStore,
    timeout: Duration,
) -> Result<Endpoints, AppError> {
    let Some(auth_server) = data
        .auth_server
        .as_deref()
        .filter(|_| needs_discovery(data))
    else {
        return Ok(Endpoints::default());
    };
    let metadata = match store.load(auth_server) {
        Some(metadata) => metadata,
        None => {
            let metadata = discover(client, auth_server, timeout)
                .await
                .map_err(AppError::Discovery)?;
            if let Err(e) = store.save(auth_server, &metadata) {
                warn!("can not cache the metadata: {}", e);
            }
            metadata
        }
    };
    Ok(Endpoints {
        token: metadata.token_endpoint,
        authorization: metadata.authorization_endpoint,
    })
}

async fn execute_request(opts: Opts) -> Result<Outcome, AppError> {
    debug!("{:?}", opts);
    let paths = ConfigPaths::from_env().map_err(AppError::Paths)?;
    let data = ProfileStore::new(paths.profiles_dir())
        .read(&opts.profile)
        .map_err(AppError::Profile)?
        .ok_or_else(|| AppError::ProfileNotFound {
            name: opts.profile.clone(),
            dir: paths.profiles_dir(),
        })?;
    let client = http_client()?;
    let auth_servers = AuthServerStore::new(paths.auth_servers_dir());
    let endpoints = endpoints_for(
        &data,
        &client,
        &auth_servers,
        Duration::from_secs(opts.timeout),
    )
    .await?;
    let config = OAuth2Config::from_profile(&data, &endpoints).map_err(AppError::Profile)?;
    let settings = Settings::resolve(opts, &config).map_err(AppError::InvalidOption)?;
    let cache = TokenCache::new(paths.token_dir());
    let dispatcher = Dispatcher { client, cache };

    match dispatcher
        .send(&settings, &config)
        .await
        .map_err(AppError::RequestError)?
    {
        Response::Dispatched(res) => {
            let status = res.status();
            debug!("status: {}", status);
            let body = res
                .text()
                .await
                .map_err(|e| AppError::RequestError(RequestError::Http(e)))?;
            Ok(Outcome {
                body,
                status: Some(status),
            })
        }
        Response::SnippetGenerated(snippet) => Ok(Outcome {
            body: snippet,
            status: None,
        }),
    }
}

#[cfg(test)]
mod test {
    use super::*;

    fn outcome(status: Option<u16>) -> Outcome {
        Outcome {
            body: String::new(),
            status: status.map(|s| StatusCode::from_u16(s).unwrap()),
        }
    }

    #[test]
    fn exit_code_reflects_http_status() {
        assert_eq!(outcome(Some(200)).exit_code(), exit_code::SUCCESS);
        assert_eq!(outcome(Some(302)).exit_code(), exit_code::SUCCESS);
        assert_eq!(outcome(Some(404)).exit_code(), exit_code::HTTP_ERROR);
        assert_eq!(outcome(Some(503)).exit_code(), exit_code::HTTP_ERROR);
        assert_eq!(outcome(None).exit_code(), exit_code::SUCCESS);
    }

    // --- endpoints_for: プロファイルの auth_server からエンドポイントを引く ---

    use crate::discovery::AuthServerMetadata;
    use crate::test_support::{bind, client, serve};

    fn temp_store(name: &str) -> (AuthServerStore, std::path::PathBuf) {
        let mut dir = std::env::temp_dir();
        dir.push(format!("aurl-cli-test-{}-{}", std::process::id(), name));
        let _ = std::fs::remove_dir_all(&dir);
        (AuthServerStore::new(dir.clone()), dir)
    }

    fn metadata(base: &str) -> AuthServerMetadata {
        serde_json::from_str(&format!(
            r#"{{"issuer":"{b}","token_endpoint":"{b}/token","authorization_endpoint":"{b}/authorize"}}"#,
            b = base
        ))
        .unwrap()
    }

    fn profile(toml: &str) -> ProfileData {
        ProfileData::parse(toml).unwrap()
    }

    const TIMEOUT: Duration = Duration::from_secs(5);

    #[tokio::test]
    async fn endpoints_come_from_the_cache_without_any_request() {
        let (store, dir) = temp_store("cache-hit");
        // 待ち受けのないアドレス。キャッシュを使えば通信しないので成功する
        let server = "http://127.0.0.1:9";
        store.save(server, &metadata(server)).unwrap();
        let data = profile(&format!(
            "auth_server = \"{}\"\ngrant_type = \"authorization_code\"",
            server
        ));
        let endpoints = endpoints_for(&data, &client(), &store, TIMEOUT)
            .await
            .unwrap();
        assert_eq!(endpoints.token.as_deref(), Some("http://127.0.0.1:9/token"));
        assert_eq!(
            endpoints.authorization.as_deref(),
            Some("http://127.0.0.1:9/authorize")
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_cache_miss_discovers_the_metadata_and_saves_it() {
        let (store, dir) = temp_store("cache-miss");
        let (listener, base) = bind();
        serve(
            listener,
            vec![(
                "/.well-known/oauth-authorization-server".into(),
                200,
                serde_json::to_string(&metadata(&base)).unwrap(),
            )],
        );
        let data = profile(&format!(
            "auth_server = \"{}\"\ngrant_type = \"client_credentials\"",
            base
        ));
        let endpoints = endpoints_for(&data, &client(), &store, TIMEOUT)
            .await
            .unwrap();
        assert_eq!(endpoints.token, Some(format!("{}/token", base)));
        assert!(store.load(&base).is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn no_lookup_when_the_profile_has_everything_or_no_auth_server() {
        let (store, dir) = temp_store("no-lookup");
        let unreachable = "http://127.0.0.1:9";
        let explicit = profile(&format!(
            "auth_server = \"{}\"\ngrant_type = \"client_credentials\"\nauth_server_token_endpoint = \"https://own/token\"",
            unreachable
        ));
        assert_eq!(
            endpoints_for(&explicit, &client(), &store, TIMEOUT)
                .await
                .unwrap(),
            Endpoints::default()
        );
        let none = profile("grant_type = \"client_credentials\"");
        assert_eq!(
            endpoints_for(&none, &client(), &store, TIMEOUT)
                .await
                .unwrap(),
            Endpoints::default()
        );
        // 認可コードで認可エンドポイントだけが足りないときは、メタデータを引きに行く（ここでは到達できず失敗する）
        let partial = profile(&format!(
            "auth_server = \"{}\"\ngrant_type = \"authorization_code\"\nauth_server_token_endpoint = \"https://own/token\"",
            unreachable
        ));
        assert!(matches!(
            endpoints_for(&partial, &client(), &store, TIMEOUT).await,
            Err(AppError::Discovery(_))
        ));
        let _ = std::fs::remove_dir_all(dir);
    }
}
