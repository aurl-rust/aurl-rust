use std::fmt::Display;
use std::time::{Duration, Instant};

use clap::Parser;
use log::{debug, warn};
use reqwest::redirect::Policy;
use reqwest::{Client, ClientBuilder, StatusCode};

use crate::auth_server_store::AuthServerStore;
use crate::discovery::{AuthServerMetadata, DiscoveryError, discover, validate};
use crate::doctor::{self, Check, Status};
use crate::error_chain::HttpError;
use crate::exec::{self, ExecError};
use crate::init::{InitError, Stores, read_secret_from_stdin};
use crate::mcp::{self, McpError, RequestCall};
use crate::oauth2::{
    AccessTokenError, CacheError, ConfigError, Endpoints, GrantType, OAuth2Config, TokenCache,
    needs_discovery,
};
use crate::options::{
    Command, ExecOpts, InitOpts, LoginOpts, LogoutOpts, McpOpts, Opts, ProfileOpts, SkillOpts,
    StatusOpts,
};
use crate::paths::{ConfigPaths, PathsError};
use crate::profile::{ProfileData, ProfileError, ProfileStore};
use crate::profile_view;
use crate::report::{self, Format};
use crate::request::{
    Clients, Dispatcher, RequestError, Response, TokenAccess, same_origin_redirect_policy,
};
use crate::session::Session;
use crate::settings::{
    ExecSettings, InitSettings, LoginSettings, LogoutSettings, McpSettings, ProfileSettings,
    ProfileTask, Settings, SettingsError, SkillSettings, SkillTask, StatusSettings,
};
use crate::skill::{self, Roots, SkillError};
use crate::version;

#[derive(Debug)]
pub enum AppError {
    Paths(PathsError),
    Config(ConfigError),
    Profile(ProfileError),
    Init(InitError),
    Skill(SkillError),
    Exec(ExecError),
    Mcp(McpError),
    Discovery(DiscoveryError),
    InvalidOption(SettingsError),
    TokenCache(CacheError),
    RequestError(RequestError),
}

impl Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AppError::Paths(e) => write!(f, "{}", e),
            AppError::Config(e) => write!(f, "{}", e),
            AppError::Profile(e) => write!(f, "{}", e),
            AppError::Init(e) => write!(f, "{}", e),
            AppError::Skill(e) => write!(f, "{}", e),
            AppError::Exec(e) => write!(f, "{}", e),
            AppError::Mcp(e) => write!(f, "{}", e),
            AppError::Discovery(e) => write!(f, "{}", e),
            AppError::InvalidOption(e) => write!(f, "Invalid option: {}", e),
            AppError::TokenCache(e) => write!(f, "{}", e),
            AppError::RequestError(e) => write!(f, "{}", e),
        }
    }
}

#[derive(Debug)]
pub struct Outcome {
    pub body: String,
    pub status: Option<StatusCode>,
    pub sign_in_needed: bool,
    pub unhealthy: bool,
    pub command_exit: Option<i32>,
}

pub mod exit_code {
    pub const SUCCESS: i32 = 0;
    pub const ERROR: i32 = 1;
    pub const HTTP_ERROR: i32 = 22;
    pub const AUTH_REQUIRED: i32 = 3;
}

impl AppError {
    pub fn exit_code(&self) -> i32 {
        match self {
            AppError::RequestError(RequestError::OAuth(AccessTokenError::InteractionRequired(
                _,
            ))) => exit_code::AUTH_REQUIRED,
            _ => exit_code::ERROR,
        }
    }
}

impl Outcome {
    fn completed(body: String) -> Outcome {
        Outcome {
            body,
            status: None,
            sign_in_needed: false,
            unhealthy: false,
            command_exit: None,
        }
    }

    pub fn exit_code(&self) -> i32 {
        if let Some(code) = self.command_exit {
            return code;
        }
        if self.unhealthy {
            return exit_code::ERROR;
        }
        if self.sign_in_needed {
            return exit_code::AUTH_REQUIRED;
        }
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
        Command::Login(opts) => execute_login(opts).await,
        Command::Logout(opts) => execute_logout(opts).await,
        Command::Status(opts) => execute_status(opts).await,
        Command::Profile(opts) => execute_profile(opts).await,
        Command::Skill(opts) => execute_skill(opts),
        Command::Exec(opts) => execute_exec(opts).await,
        Command::Mcp(opts) => execute_mcp(opts).await,
    }
}

fn internal_client_builder() -> ClientBuilder {
    Client::builder().redirect(same_origin_redirect_policy())
}

fn api_client_builder() -> ClientBuilder {
    Client::builder().redirect(Policy::none())
}

fn build_client(builder: ClientBuilder) -> Result<Client, AppError> {
    builder
        .build()
        .map_err(|e| AppError::RequestError(e.into()))
}

async fn execute_init(opts: InitOpts) -> Result<Outcome, AppError> {
    debug!("{:?}", opts);
    let settings = InitSettings::resolve(opts).map_err(AppError::InvalidOption)?;
    let paths = ConfigPaths::from_env().map_err(AppError::Paths)?;
    let client = build_client(internal_client_builder())?;
    let profiles = ProfileStore::new(paths.profiles_dir());
    let auth_servers = AuthServerStore::new(paths.auth_servers_dir());
    let stores = Stores {
        profiles: &profiles,
        auth_servers: &auth_servers,
    };
    let body = crate::init::run(&settings, &client, &stores, read_secret_from_stdin)
        .await
        .map_err(AppError::Init)?;
    Ok(Outcome::completed(body))
}

async fn execute_login(opts: LoginOpts) -> Result<Outcome, AppError> {
    debug!("{:?}", opts);
    let settings = LoginSettings::resolve(opts).map_err(AppError::InvalidOption)?;
    let paths = ConfigPaths::from_env().map_err(AppError::Paths)?;
    let client = build_client(internal_client_builder())?;
    let auth_servers = AuthServerStore::new(paths.auth_servers_dir());
    let loaded = load_profile(
        &settings.profile,
        &paths,
        &client,
        &auth_servers,
        settings.timeout,
    )
    .await?;
    let refresh = Refresh {
        data: &loaded.data,
        origin: loaded.origin,
        store: &auth_servers,
        timeout: settings.timeout,
    };
    let (mut token, fingerprint) =
        refreshing_stale_endpoint(&client, &loaded.config, &refresh, async |config| {
            let token = config
                .get_access_token(&client, settings.timeout, settings.callback_port)
                .await
                .map_err(RequestError::OAuth)?;
            Ok((token, config.fingerprint()))
        })
        .await
        .map_err(AppError::RequestError)?;
    let cache = TokenCache::new(paths.token_dir());
    {
        let _lock = cache.lock(&settings.profile).await;
        cache
            .save(&settings.profile, &fingerprint, &mut token)
            .map_err(AppError::TokenCache)?;
    }
    let grant = loaded.config.grant.kind();
    let session = Session::read(&cache, &settings.profile, grant, &fingerprint);
    Ok(Outcome::completed(render(&session, settings.format)))
}

async fn execute_logout(opts: LogoutOpts) -> Result<Outcome, AppError> {
    debug!("{:?}", opts);
    let settings = LogoutSettings::resolve(opts).map_err(AppError::InvalidOption)?;
    let paths = ConfigPaths::from_env().map_err(AppError::Paths)?;
    let profiles = ProfileStore::new(paths.profiles_dir());
    let cache = TokenCache::new(paths.token_dir());
    let name = settings.profile.as_str();
    if !profiles.contains(name).map_err(AppError::Profile)? && !cache.contains(name) {
        return Err(AppError::Profile(profiles.not_found(name)));
    }
    let removed = {
        let _lock = cache.lock(name).await;
        cache.delete(name).map_err(AppError::TokenCache)?
    };
    Ok(Outcome::completed(match settings.format {
        Format::Plain if removed => format!("Logged out of {}: the cached token is removed", name),
        Format::Plain => format!("No cached token for {}", name),
        Format::Json => report::logout(name, removed),
    }))
}

async fn execute_status(opts: StatusOpts) -> Result<Outcome, AppError> {
    debug!("{:?}", opts);
    let settings = StatusSettings::resolve(opts).map_err(AppError::InvalidOption)?;
    let paths = ConfigPaths::from_env().map_err(AppError::Paths)?;
    let client = build_client(internal_client_builder())?;
    let auth_servers = AuthServerStore::new(paths.auth_servers_dir());
    let loaded = load_profile(
        &settings.profile,
        &paths,
        &client,
        &auth_servers,
        settings.timeout,
    )
    .await?;
    let session = Session::read(
        &TokenCache::new(paths.token_dir()),
        &settings.profile,
        loaded.config.grant.kind(),
        &loaded.config.fingerprint(),
    );
    Ok(Outcome {
        sign_in_needed: session.sign_in_needed(),
        ..Outcome::completed(render(&session, settings.format))
    })
}

struct CliBackend {
    paths: ConfigPaths,
    clients: Clients,
    timeout_secs: u64,
}

impl mcp::Backend for CliBackend {
    async fn request(&self, call: RequestCall) -> Result<mcp::Reply, String> {
        let opts = Opts::try_parse_from(call.argv(self.timeout_secs))
            .map_err(|_| "the request arguments are not valid".to_string())?;
        let (_, sent) = dispatch(opts, &self.paths, self.clients.clone(), true)
            .await
            .map_err(|e| report::error(&e))?;
        let Response::Dispatched {
            response: mut res,
            token,
        } = sent
        else {
            return Err("no response".to_string());
        };
        let status = res.status().as_u16();
        let headers = mcp::redacted_headers(res.headers());
        let mut body = Vec::new();
        let mut truncated = false;
        while let Some(chunk) = res
            .chunk()
            .await
            .map_err(|e| report::error(&AppError::RequestError(e.into())))?
        {
            let room = mcp::MAX_BODY_BYTES - body.len();
            if chunk.len() > room {
                body.extend_from_slice(&chunk[..room]);
                truncated = true;
                break;
            }
            body.extend_from_slice(&chunk);
        }
        Ok(mcp::Reply {
            status,
            headers,
            body: String::from_utf8_lossy(&body).into_owned(),
            truncated,
            token: token.as_str(),
        })
    }
}

async fn execute_mcp(opts: McpOpts) -> Result<Outcome, AppError> {
    debug!("{:?}", opts);
    let settings = McpSettings::resolve(opts).map_err(AppError::InvalidOption)?;
    let paths = ConfigPaths::from_env().map_err(AppError::Paths)?;
    let profiles = ProfileStore::new(paths.profiles_dir());
    for name in &settings.profiles {
        let data = profiles.require(name).map_err(AppError::Profile)?;
        if data.allowed_hosts.is_none() {
            return Err(AppError::Mcp(McpError::UnrestrictedProfile(name.clone())));
        }
    }
    let backend = CliBackend {
        paths,
        clients: Clients {
            internal: build_client(internal_client_builder())?,
            api: build_client(api_client_builder())?,
        },
        timeout_secs: settings.timeout_secs,
    };
    let server = mcp::Server {
        profiles: settings.profiles,
        read_only: settings.read_only,
    };
    server
        .serve(
            tokio::io::BufReader::new(tokio::io::stdin()),
            tokio::io::stdout(),
            &backend,
        )
        .await
        .map_err(AppError::Mcp)?;
    Ok(Outcome::completed(String::new()))
}

async fn execute_exec(opts: ExecOpts) -> Result<Outcome, AppError> {
    debug!("{:?}", opts);
    let settings = ExecSettings::resolve(opts).map_err(AppError::InvalidOption)?;
    let paths = ConfigPaths::from_env().map_err(AppError::Paths)?;
    let clients = Clients {
        internal: build_client(internal_client_builder())?,
        api: build_client(api_client_builder())?,
    };
    let auth_servers = AuthServerStore::new(paths.auth_servers_dir());
    let loaded = load_profile(
        &settings.profile,
        &paths,
        &clients.internal,
        &auth_servers,
        settings.timeout,
    )
    .await?;
    if loaded.data.allowed_hosts.is_some() {
        return Err(AppError::Exec(ExecError::RestrictedProfile(
            settings.profile.clone(),
        )));
    }
    let dispatcher = Dispatcher {
        clients,
        cache: TokenCache::new(paths.token_dir()),
    };
    let access = TokenAccess {
        profile: &settings.profile,
        timeout: settings.timeout,
        interactive: settings.interactive,
        callback_port: settings.callback_port,
    };
    let refresh = Refresh {
        data: &loaded.data,
        origin: loaded.origin,
        store: &auth_servers,
        timeout: settings.timeout,
    };
    let (token, _) = refreshing_stale_endpoint(
        &dispatcher.clients.internal,
        &loaded.config,
        &refresh,
        async |config| dispatcher.access_token(&access, config).await,
    )
    .await
    .map_err(AppError::RequestError)?;
    let status = tokio::process::Command::new(&settings.program)
        .args(&settings.args)
        .env(&settings.env_name, token.access_token)
        .status()
        .await
        .map_err(|e| {
            AppError::Exec(ExecError::Spawn {
                program: settings.program.clone(),
                message: e.to_string(),
            })
        })?;
    Ok(Outcome {
        command_exit: Some(exec::exit_code(status)),
        ..Outcome::completed(String::new())
    })
}

fn execute_skill(opts: SkillOpts) -> Result<Outcome, AppError> {
    debug!("{:?}", opts);
    let settings = SkillSettings::resolve(opts).map_err(AppError::InvalidOption)?;
    let roots = || {
        let project = std::env::current_dir()
            .map_err(|e| AppError::Skill(SkillError::Io(format!("current directory: {}", e))))?;
        Roots::resolve(|key| std::env::var(key).ok(), dirs::home_dir(), project)
            .map_err(AppError::Skill)
    };
    let body = match settings.task {
        SkillTask::Print => skill::SKILL.to_string(),
        SkillTask::Path { targets } => skill::render_paths(&targets, &roots()?, settings.format),
        SkillTask::Install { targets, force } => {
            let version = version::number();
            let installed =
                skill::install(&targets, &roots()?, version, force).map_err(AppError::Skill)?;
            skill::render_installed(&installed, version, settings.format)
        }
    };
    Ok(Outcome::completed(body))
}

async fn execute_profile(opts: ProfileOpts) -> Result<Outcome, AppError> {
    debug!("{:?}", opts);
    let settings = ProfileSettings::resolve(opts).map_err(AppError::InvalidOption)?;
    let paths = ConfigPaths::from_env().map_err(AppError::Paths)?;
    let profiles = ProfileStore::new(paths.profiles_dir());
    let body = match settings.task {
        ProfileTask::List => profile_view::list(
            &profiles.names().map_err(AppError::Profile)?,
            settings.format,
        ),
        ProfileTask::Show(name) => {
            let data = profiles.require(&name).map_err(AppError::Profile)?;
            profile_view::show(&name, &data, settings.format)
        }
        ProfileTask::Doctor { profile, timeout } => {
            let client = build_client(internal_client_builder())?;
            let checks = doctor_checks(&profile, &paths, &client, timeout).await;
            return Ok(Outcome {
                unhealthy: !doctor::healthy(&checks),
                ..Outcome::completed(doctor::render(&profile, &checks, settings.format))
            });
        }
        ProfileTask::Validate { profile, timeout } => {
            let client = build_client(internal_client_builder())?;
            let auth_servers = AuthServerStore::new(paths.auth_servers_dir());
            let loaded = load_profile(&profile, &paths, &client, &auth_servers, timeout).await?;
            profile_view::validated(&profile, &loaded.config, settings.format)
        }
    };
    Ok(Outcome::completed(body))
}

async fn doctor_checks(
    name: &str,
    paths: &ConfigPaths,
    client: &Client,
    timeout: Duration,
) -> Vec<Check> {
    let mut checks = Vec::new();
    let profiles = ProfileStore::new(paths.profiles_dir());
    let data = match profiles.require(name) {
        Ok(data) => {
            checks.push(Check::new("profile", Status::Ok, "read"));
            data
        }
        Err(e) => {
            checks.push(Check::new("profile", Status::Fail, e.to_string()));
            return checks;
        }
    };
    let auth_servers = AuthServerStore::new(paths.auth_servers_dir());
    let endpoints = match endpoints_for(&data, client, &auth_servers, timeout).await {
        Ok((endpoints, origin)) => {
            let detail = match origin {
                EndpointOrigin::NotNeeded => "given in the profile",
                EndpointOrigin::Cache => "from the cached metadata",
                EndpointOrigin::Discovered => "discovered from the metadata",
            };
            checks.push(Check::new("endpoints", Status::Ok, detail));
            endpoints
        }
        Err(e) => {
            checks.push(Check::new("endpoints", Status::Fail, e.to_string()));
            return checks;
        }
    };
    let config = match OAuth2Config::from_profile(&data, &endpoints) {
        Ok(config) => {
            checks.push(Check::new("configuration", Status::Ok, "complete"));
            config
        }
        Err(e) => {
            checks.push(Check::new("configuration", Status::Fail, e.to_string()));
            return checks;
        }
    };
    let grant = config.grant.kind();
    if let Some(metadata) = data
        .auth_server
        .as_deref()
        .and_then(|server| auth_servers.load(server))
    {
        checks.extend(doctor::server_support(grant, &metadata));
    }
    let env_is_set = |var: &str| std::env::var_os(var).is_some();
    checks.push(doctor::secret_available(
        "client_secret",
        data.client_secret.as_ref(),
        env_is_set,
    ));
    if grant == GrantType::Password {
        checks.push(doctor::secret_available(
            "password",
            data.password.as_ref(),
            env_is_set,
        ));
    }
    checks.push(
        match client
            .get(&config.token_endpoint)
            .timeout(timeout)
            .send()
            .await
        {
            Ok(response) => Check::new(
                "token endpoint",
                Status::Ok,
                format!("reachable (HTTP {})", response.status().as_u16()),
            ),
            Err(e) => Check::new(
                "token endpoint",
                Status::Fail,
                HttpError::from(e).to_string(),
            ),
        },
    );
    let session = Session::read(
        &TokenCache::new(paths.token_dir()),
        name,
        grant,
        &config.fingerprint(),
    );
    checks.push(doctor::token_cache(&session));
    checks
}

fn render(session: &Session, format: Format) -> String {
    match format {
        Format::Plain => session.to_string(),
        Format::Json => report::session(session),
    }
}

struct LoadedProfile {
    data: ProfileData,
    config: OAuth2Config,
    origin: EndpointOrigin,
}

async fn load_profile(
    name: &str,
    paths: &ConfigPaths,
    client: &Client,
    auth_servers: &AuthServerStore,
    timeout: Duration,
) -> Result<LoadedProfile, AppError> {
    let data = ProfileStore::new(paths.profiles_dir())
        .require(name)
        .map_err(AppError::Profile)?;
    let (endpoints, origin) = endpoints_for(&data, client, auth_servers, timeout).await?;
    let config = OAuth2Config::from_profile(&data, &endpoints).map_err(AppError::Config)?;
    Ok(LoadedProfile {
        data,
        config,
        origin,
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum EndpointOrigin {
    NotNeeded,
    Cache,
    Discovered,
}

fn endpoints_of(metadata: AuthServerMetadata) -> Endpoints {
    Endpoints {
        token: metadata.token_endpoint,
        authorization: metadata.authorization_endpoint,
        device: metadata.device_authorization_endpoint,
    }
}

async fn discover_and_cache(
    auth_server: &str,
    client: &Client,
    store: &AuthServerStore,
    timeout: Duration,
) -> Result<Endpoints, AppError> {
    let metadata = discover(client, auth_server, timeout)
        .await
        .map_err(AppError::Discovery)?;
    if let Err(e) = store.save(auth_server, &metadata) {
        warn!("can not cache the metadata: {}", e);
    }
    Ok(endpoints_of(metadata))
}

async fn endpoints_for(
    data: &ProfileData,
    client: &Client,
    store: &AuthServerStore,
    timeout: Duration,
) -> Result<(Endpoints, EndpointOrigin), AppError> {
    let Some(auth_server) = data
        .auth_server
        .as_deref()
        .filter(|_| needs_discovery(data))
    else {
        return Ok((Endpoints::default(), EndpointOrigin::NotNeeded));
    };
    if let Some(metadata) = store.load(auth_server) {
        match validate(&metadata, auth_server) {
            Ok(()) => return Ok((endpoints_of(metadata), EndpointOrigin::Cache)),
            Err(reason) => warn!(
                "the cached metadata of {} is not valid ({}); fetching it again",
                auth_server, reason
            ),
        }
    }
    let endpoints = discover_and_cache(auth_server, client, store, timeout).await?;
    Ok((endpoints, EndpointOrigin::Discovered))
}

fn cached_token_endpoint_of(data: &ProfileData, origin: EndpointOrigin) -> Option<&str> {
    data.auth_server
        .as_deref()
        .filter(|_| origin == EndpointOrigin::Cache && data.auth_server_token_endpoint.is_none())
}

struct Refresh<'a> {
    data: &'a ProfileData,
    origin: EndpointOrigin,
    store: &'a AuthServerStore,
    timeout: Duration,
}

async fn refreshing_stale_endpoint<T>(
    client: &Client,
    config: &OAuth2Config,
    refresh: &Refresh<'_>,
    attempt: impl AsyncFn(&OAuth2Config) -> Result<T, RequestError>,
) -> Result<T, RequestError> {
    let first = attempt(config).await;
    let (Err(RequestError::OAuth(e)), Some(auth_server)) = (
        &first,
        cached_token_endpoint_of(refresh.data, refresh.origin),
    ) else {
        return first;
    };
    if !e.suggests_stale_endpoint() {
        return first;
    }
    warn!(
        "the token endpoint did not answer ({}); fetching the metadata of {} again",
        e, auth_server
    );
    let endpoints =
        match discover_and_cache(auth_server, client, refresh.store, refresh.timeout).await {
            Ok(endpoints) => endpoints,
            Err(discovery) => {
                warn!("can not fetch the metadata again: {}", discovery);
                return first;
            }
        };
    match OAuth2Config::from_profile(refresh.data, &endpoints) {
        Ok(refreshed) if worth_retrying(config, &refreshed) => attempt(&refreshed).await,
        Ok(_) => {
            warn!("the metadata is updated; run the command again");
            first
        }
        Err(e) => {
            warn!("the fetched metadata can not be used: {}", e);
            first
        }
    }
}

fn worth_retrying(failed: &OAuth2Config, refreshed: &OAuth2Config) -> bool {
    !failed.needs_person() && refreshed.token_endpoint != failed.token_endpoint
}

async fn execute_request(opts: Opts) -> Result<Outcome, AppError> {
    let paths = ConfigPaths::from_env().map_err(AppError::Paths)?;
    let clients = Clients {
        internal: build_client(internal_client_builder())?,
        api: build_client(api_client_builder())?,
    };
    run_request(opts, &paths, clients).await
}

async fn dispatch(
    opts: Opts,
    paths: &ConfigPaths,
    clients: Clients,
    require_allowed_hosts: bool,
) -> Result<(Settings, Response), AppError> {
    debug!("{:?}", opts);
    let auth_servers = AuthServerStore::new(paths.auth_servers_dir());
    let timeout = Duration::from_secs(opts.timeout);
    let LoadedProfile {
        data,
        config,
        origin,
    } = load_profile(
        &opts.profile,
        paths,
        &clients.internal,
        &auth_servers,
        timeout,
    )
    .await?;
    if require_allowed_hosts && data.allowed_hosts.is_none() {
        return Err(AppError::Mcp(McpError::UnrestrictedProfile(
            opts.profile.clone(),
        )));
    }
    let settings = Settings::resolve(opts, &config).map_err(AppError::InvalidOption)?;
    let cache = TokenCache::new(paths.token_dir());
    let dispatcher = Dispatcher { clients, cache };
    let refresh = Refresh {
        data: &data,
        origin,
        store: &auth_servers,
        timeout,
    };

    let sent = refreshing_stale_endpoint(
        &dispatcher.clients.internal,
        &config,
        &refresh,
        async |config| dispatcher.send(&settings, config).await,
    )
    .await
    .map_err(AppError::RequestError)?;
    Ok((settings, sent))
}

async fn run_request(
    opts: Opts,
    paths: &ConfigPaths,
    clients: Clients,
) -> Result<Outcome, AppError> {
    let started = Instant::now();
    let (settings, sent) = dispatch(opts, paths, clients, false).await?;
    match sent {
        Response::Dispatched {
            response: res,
            token,
        } => {
            let status = res.status();
            debug!("status: {}", status);
            let headers = res.headers().clone();
            let body = res
                .text()
                .await
                .map_err(|e| AppError::RequestError(e.into()))?;
            let body = match settings.format {
                Format::Plain => body,
                Format::Json => report::response(status, &headers, &body, started.elapsed(), token),
            };
            Ok(Outcome {
                status: Some(status),
                ..Outcome::completed(body)
            })
        }
        Response::SnippetGenerated { snippet, token } => {
            Ok(Outcome::completed(match settings.format {
                Format::Plain => snippet,
                Format::Json => report::snippet(&snippet, token),
            }))
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    fn outcome(status: Option<u16>) -> Outcome {
        Outcome {
            status: status.map(|s| StatusCode::from_u16(s).unwrap()),
            ..Outcome::completed(String::new())
        }
    }

    #[test]
    fn a_missing_sign_in_has_its_own_exit_code() {
        let needs_sign_in = AppError::RequestError(RequestError::OAuth(
            AccessTokenError::InteractionRequired("dev".to_string()),
        ));
        assert_eq!(needs_sign_in.exit_code(), exit_code::AUTH_REQUIRED);
        let other = AppError::RequestError(RequestError::InvalidHeader("x".into()));
        assert_eq!(other.exit_code(), exit_code::ERROR);
    }

    #[test]
    fn exit_code_reflects_http_status() {
        assert_eq!(outcome(Some(200)).exit_code(), exit_code::SUCCESS);
        assert_eq!(outcome(Some(302)).exit_code(), exit_code::SUCCESS);
        assert_eq!(outcome(Some(404)).exit_code(), exit_code::HTTP_ERROR);
        assert_eq!(outcome(Some(503)).exit_code(), exit_code::HTTP_ERROR);
        assert_eq!(outcome(None).exit_code(), exit_code::SUCCESS);
    }

    use crate::discovery::AuthServerMetadata;
    use crate::test_support::{TempDir, bind, client, serve};

    fn temp_store(name: &str) -> (AuthServerStore, TempDir) {
        let dir = TempDir::new(name);
        (AuthServerStore::new(dir.path().to_path_buf()), dir)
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

    fn clients() -> Clients {
        Clients {
            internal: build_client(internal_client_builder().no_proxy()).unwrap(),
            api: build_client(api_client_builder().no_proxy()).unwrap(),
        }
    }

    #[tokio::test]
    async fn endpoints_come_from_the_cache_without_any_request() {
        let (store, _dir) = temp_store("cache-hit");
        let server = "http://127.0.0.1:9";
        store.save(server, &metadata(server)).unwrap();
        let data = profile(&format!(
            "auth_server = \"{}\"\ngrant_type = \"authorization_code\"",
            server
        ));
        let (endpoints, origin) = endpoints_for(&data, &client(), &store, TIMEOUT)
            .await
            .unwrap();
        assert_eq!(origin, EndpointOrigin::Cache);
        assert_eq!(endpoints.token.as_deref(), Some("http://127.0.0.1:9/token"));
        assert_eq!(
            endpoints.authorization.as_deref(),
            Some("http://127.0.0.1:9/authorize")
        );
    }

    #[tokio::test]
    async fn a_cache_miss_discovers_the_metadata_and_saves_it() {
        let (store, _dir) = temp_store("cache-miss");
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
        let (endpoints, origin) = endpoints_for(&data, &client(), &store, TIMEOUT)
            .await
            .unwrap();
        assert_eq!(origin, EndpointOrigin::Discovered);
        assert_eq!(endpoints.token, Some(format!("{}/token", base)));
        assert!(store.load(&base).is_some());
    }

    #[tokio::test]
    async fn no_lookup_when_the_profile_has_everything_or_no_auth_server() {
        let (store, _dir) = temp_store("no-lookup");
        let unreachable = "http://127.0.0.1:9";
        let explicit = profile(&format!(
            "auth_server = \"{}\"\ngrant_type = \"client_credentials\"\nauth_server_token_endpoint = \"https://own/token\"",
            unreachable
        ));
        assert_eq!(
            endpoints_for(&explicit, &client(), &store, TIMEOUT)
                .await
                .unwrap(),
            (Endpoints::default(), EndpointOrigin::NotNeeded)
        );
        let none = profile("grant_type = \"client_credentials\"");
        assert_eq!(
            endpoints_for(&none, &client(), &store, TIMEOUT)
                .await
                .unwrap(),
            (Endpoints::default(), EndpointOrigin::NotNeeded)
        );
        let partial = profile(&format!(
            "auth_server = \"{}\"\ngrant_type = \"authorization_code\"\nauth_server_token_endpoint = \"https://own/token\"",
            unreachable
        ));
        assert!(matches!(
            endpoints_for(&partial, &client(), &store, TIMEOUT).await,
            Err(AppError::Discovery(_))
        ));
    }

    #[tokio::test]
    async fn a_cached_document_that_no_longer_validates_is_fetched_again() {
        let (store, _dir) = temp_store("invalid-cache");
        let (listener, base) = bind();
        serve(
            listener,
            vec![(
                "/.well-known/oauth-authorization-server".into(),
                200,
                serde_json::to_string(&metadata(&base)).unwrap(),
            )],
        );
        let mut tampered = metadata(&base);
        tampered.issuer = "https://evil.example.com".to_string();
        store.save(&base, &tampered).unwrap();
        let data = profile(&format!(
            "auth_server = \"{}\"\ngrant_type = \"client_credentials\"",
            base
        ));
        let (_, origin) = endpoints_for(&data, &client(), &store, TIMEOUT)
            .await
            .unwrap();
        assert_eq!(origin, EndpointOrigin::Discovered);
        assert_eq!(store.load(&base).unwrap().issuer, base);
    }

    use crate::options::Opts;
    use crate::profile::{Change, ProfileKey};
    use crate::secret::SecretRef;
    use crate::test_support::ReceivedRequests;
    use crate::test_support::{Reply, serve_with};
    use clap::Parser;

    const TOKEN: &str = r#"{"access_token":"tok","token_type":"bearer","expires_in":60}"#;

    fn routes(base: &str, token_status: u16, with_discovery: bool) -> Vec<(String, u16, String)> {
        let mut routes = vec![
            ("/token".into(), token_status, TOKEN.into()),
            ("/api".into(), 200, r#"{"ok":true}"#.into()),
        ];
        if with_discovery {
            routes.push((
                "/.well-known/oauth-authorization-server".into(),
                200,
                serde_json::to_string(&metadata(base)).unwrap(),
            ));
        }
        routes
    }

    fn profile_in(name: &str, base: &str, extra: Vec<Change>) -> (ConfigPaths, TempDir) {
        let dir = TempDir::new(name);
        let paths = ConfigPaths::new(dir.path().join("config"), dir.path().join("state"));
        let mut changes = vec![
            Change::set(ProfileKey::AuthServer, base),
            Change::set(ProfileKey::GrantType, "client_credentials"),
            Change::set(ProfileKey::ClientId, "abc"),
            Change::set_secret(
                ProfileKey::ClientSecret,
                SecretRef::Literal("s3cret".to_string()),
            ),
            Change::set(ProfileKey::Scopes, "read"),
        ];
        changes.extend(extra);
        ProfileStore::new(paths.profiles_dir())
            .create("dev", "", &changes)
            .unwrap();
        (paths, dir)
    }

    fn cache_token_endpoint(paths: &ConfigPaths, base: &str, token_endpoint: &str) {
        let mut stale = metadata(base);
        stale.token_endpoint = Some(token_endpoint.to_string());
        AuthServerStore::new(paths.auth_servers_dir())
            .save(base, &stale)
            .unwrap();
    }

    fn request(base: &str) -> Opts {
        Opts::try_parse_from([
            "aurl",
            "-p",
            "dev",
            "--timeout",
            "5",
            &format!("{}/api", base),
        ])
        .unwrap()
    }

    fn discovery_requests(received: &ReceivedRequests) -> usize {
        received
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.starts_with("GET /.well-known"))
            .count()
    }

    #[tokio::test]
    async fn a_token_endpoint_that_refuses_connections_triggers_one_refresh() {
        let (listener, base) = bind();
        let received = serve(listener, routes(&base, 200, true));
        let (paths, _dir) = profile_in("refresh-connect", &base, vec![]);
        cache_token_endpoint(&paths, &base, "http://127.0.0.1:9/token");

        let outcome = run_request(request(&base), &paths, clients())
            .await
            .unwrap();

        assert_eq!(outcome.body, r#"{"ok":true}"#);
        assert_eq!(discovery_requests(&received), 1);
        let cached = AuthServerStore::new(paths.auth_servers_dir())
            .load(&base)
            .unwrap();
        assert_eq!(cached.token_endpoint, Some(format!("{}/token", base)));
    }

    #[tokio::test]
    async fn a_token_endpoint_that_answers_404_triggers_one_refresh() {
        let (listener, base) = bind();
        let received = serve(listener, routes(&base, 200, true));
        let (paths, _dir) = profile_in("refresh-404", &base, vec![]);
        cache_token_endpoint(&paths, &base, &format!("{}/moved-away", base));

        let outcome = run_request(request(&base), &paths, clients())
            .await
            .unwrap();

        assert_eq!(outcome.status, Some(StatusCode::OK));
        assert_eq!(discovery_requests(&received), 1);
    }

    #[tokio::test]
    async fn rejected_credentials_do_not_trigger_a_refresh() {
        let (listener, base) = bind();
        let received = serve(listener, routes(&base, 401, true));
        let (paths, _dir) = profile_in("no-refresh-401", &base, vec![]);
        cache_token_endpoint(&paths, &base, &format!("{}/token", base));

        let result = run_request(request(&base), &paths, clients()).await;

        assert!(
            matches!(result, Err(AppError::RequestError(_))),
            "{:?}",
            result
        );
        assert_eq!(discovery_requests(&received), 0);
    }

    #[tokio::test]
    async fn an_explicit_token_endpoint_is_never_refreshed() {
        let (listener, base) = bind();
        let received = serve(listener, routes(&base, 200, true));
        let (paths, _dir) = profile_in(
            "no-refresh-explicit",
            &base,
            vec![Change::set(
                ProfileKey::AuthServerTokenEndpoint,
                "http://127.0.0.1:9/token",
            )],
        );

        let result = run_request(request(&base), &paths, clients()).await;

        assert!(
            matches!(result, Err(AppError::RequestError(_))),
            "{:?}",
            result
        );
        assert_eq!(discovery_requests(&received), 0);
    }

    #[tokio::test]
    async fn freshly_discovered_endpoints_are_not_fetched_again_when_they_fail() {
        let (listener, base) = bind();
        let received = serve(listener, routes(&base, 404, true));
        let (paths, _dir) = profile_in("no-refresh-fresh", &base, vec![]);

        let result = run_request(request(&base), &paths, clients()).await;

        assert!(
            matches!(result, Err(AppError::RequestError(_))),
            "{:?}",
            result
        );
        assert_eq!(discovery_requests(&received), 1);
    }

    fn config(grant: &str, token_endpoint: &str) -> OAuth2Config {
        OAuth2Config::from_profile(
            &profile(&format!(
                "grant_type = \"{}\"\nclient_id = \"c\"\nscopes = \"s\"\nredirect = \"http://localhost/cb\"\nauth_server_auth_endpoint = \"https://as.example/authorize\"\nauth_server_token_endpoint = \"{}\"",
                grant, token_endpoint
            )),
            &Endpoints::default(),
        )
        .unwrap()
    }

    #[test]
    fn a_retry_needs_a_new_token_endpoint_and_a_grant_that_needs_no_browser() {
        let old = config("client_credentials", "https://as.example/old");
        let new = config("client_credentials", "https://as.example/new");
        assert!(worth_retrying(&old, &new));
        assert!(!worth_retrying(&old, &old));
        let old = config("authorization_code", "https://as.example/old");
        let new = config("authorization_code", "https://as.example/new");
        assert!(!worth_retrying(&old, &new));
    }

    #[test]
    fn only_a_token_endpoint_taken_from_the_cache_can_be_stale() {
        let cached = profile("auth_server = \"https://as.example\"");
        let explicit = profile(
            "auth_server = \"https://as.example\"\nauth_server_token_endpoint = \"https://own/token\"",
        );
        assert_eq!(
            cached_token_endpoint_of(&cached, EndpointOrigin::Cache),
            Some("https://as.example")
        );
        assert_eq!(
            cached_token_endpoint_of(&explicit, EndpointOrigin::Cache),
            None
        );
        assert_eq!(
            cached_token_endpoint_of(&cached, EndpointOrigin::Discovered),
            None
        );
        assert_eq!(
            cached_token_endpoint_of(&cached, EndpointOrigin::NotNeeded),
            None
        );
    }

    #[tokio::test]
    async fn a_refresh_that_cannot_fetch_the_metadata_reports_the_token_endpoint_error() {
        let (listener, base) = bind();
        serve(listener, routes(&base, 200, false));
        let (paths, _dir) = profile_in("refresh-fails", &base, vec![]);
        cache_token_endpoint(&paths, &base, "http://127.0.0.1:9/token");

        let result = run_request(request(&base), &paths, clients()).await;

        assert!(
            matches!(result, Err(AppError::RequestError(RequestError::OAuth(_)))),
            "{:?}",
            result
        );
    }

    fn count(received: &ReceivedRequests, prefix: &str) -> usize {
        received
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.starts_with(prefix))
            .count()
    }

    fn other_origin() -> (ReceivedRequests, String) {
        let (listener, base) = bind();
        let received = serve(listener, vec![("/token".into(), 200, TOKEN.into())]);
        (received, base.replace("127.0.0.1", "localhost"))
    }

    #[tokio::test]
    async fn the_token_endpoint_is_not_followed_to_another_origin() {
        for status in [301, 302, 303, 307, 308] {
            let (elsewhere, other) = other_origin();
            let (listener, base) = bind();
            let location = format!("{}/token", other);
            let received = serve_with(listener, move |_| Reply::redirect(status, &location));
            let (paths, _dir) = profile_in("token-redirect-away", &base, vec![]);
            cache_token_endpoint(&paths, &base, &format!("{}/token", base));
            let clients = Clients {
                api: client(),
                ..clients()
            };

            let result = run_request(request(&base), &paths, clients).await;

            assert!(
                matches!(result, Err(AppError::RequestError(RequestError::OAuth(_)))),
                "{}: {:?}",
                status,
                result
            );
            assert_eq!(count(&received, "POST /token"), 1, "{}", status);
            assert!(received.lock().unwrap()[0].contains("authorization: Basic "));
            assert!(elsewhere.lock().unwrap().is_empty(), "{}", status);
            client()
                .get(format!("{}/token", other))
                .send()
                .await
                .unwrap();
            assert_eq!(elsewhere.lock().unwrap().len(), 1, "{}", status);
        }
    }

    #[tokio::test]
    async fn the_token_endpoint_is_followed_within_its_origin() {
        let (listener, base) = bind();
        let received = serve_with(listener, |request| match request {
            r if r.starts_with("POST /token ") => Reply::redirect(307, "/moved"),
            r if r.starts_with("POST /moved ") => Reply::ok(TOKEN),
            _ => Reply::ok("{}"),
        });
        let (paths, _dir) = profile_in("token-redirect-within", &base, vec![]);
        cache_token_endpoint(&paths, &base, &format!("{}/token", base));

        let outcome = run_request(request(&base), &paths, clients())
            .await
            .unwrap();

        assert_eq!(outcome.status, Some(StatusCode::OK));
        assert_eq!(count(&received, "POST /moved"), 1);
    }

    async fn call_api(
        name: &str,
        args: &[&str],
        answer: impl Fn(&str) -> Reply + Send + 'static,
    ) -> (Outcome, ReceivedRequests) {
        let (listener, base) = bind();
        let received = serve_with(listener, move |r| match r {
            r if r.starts_with("POST /token ") => Reply::ok(TOKEN),
            r => answer(r),
        });
        let (paths, _dir) = profile_in(name, &base, vec![]);
        cache_token_endpoint(&paths, &base, &format!("{}/token", base));
        let url = format!("{}/api", base);
        let command = ["aurl", "-p", "dev", "--timeout", "5"];
        let opts = Opts::try_parse_from(command.iter().chain(args).copied().chain([url.as_str()]))
            .unwrap();
        let outcome = run_request(opts, &paths, clients()).await.unwrap();
        (outcome, received)
    }

    #[tokio::test]
    async fn an_api_redirect_to_another_origin_is_returned_to_the_user() {
        let (elsewhere, other) = other_origin();
        let location = format!("{}/token", other);

        let (outcome, _) = call_api("api-redirect-away", &[], move |_| {
            Reply::redirect(302, &location)
        })
        .await;

        assert_eq!(outcome.status, Some(StatusCode::FOUND));
        assert!(elsewhere.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn an_api_redirect_back_to_the_requested_url_is_followed() {
        let (outcome, received) = call_api("api-redirect-back", &["-X", "POST"], |r| {
            if r.starts_with("POST /api ") {
                Reply::redirect(303, "/api")
            } else {
                Reply::ok("done")
            }
        })
        .await;

        assert_eq!(outcome.body, "done");
        assert_eq!(count(&received, "GET /api "), 1);
    }

    fn next_in_sequence(request: &str) -> Reply {
        let n: u32 = request
            .split_whitespace()
            .nth(1)
            .and_then(|path| path.rsplit('/').next())
            .and_then(|n| n.parse().ok())
            .unwrap_or(0);
        Reply::redirect(302, &format!("/hop/{}", n + 1))
    }

    #[tokio::test]
    async fn api_redirects_stop_after_five_by_default() {
        let (outcome, received) = call_api("api-redirect-limit", &[], next_in_sequence).await;

        assert_eq!(outcome.status, Some(StatusCode::FOUND));
        assert_eq!(count(&received, "GET /api "), 1);
        assert_eq!(count(&received, "GET /hop/"), 5);
    }

    #[tokio::test]
    async fn the_redirect_limit_can_be_changed() {
        for (limit, followed) in [("0", 0), ("2", 2), ("8", 8)] {
            let (outcome, received) = call_api(
                "api-redirect-custom-limit",
                &["--max-redirects", limit],
                next_in_sequence,
            )
            .await;

            assert_eq!(outcome.status, Some(StatusCode::FOUND));
            assert_eq!(count(&received, "GET /hop/"), followed, "{}", limit);
        }
    }

    #[tokio::test]
    async fn a_redirect_loop_stops_at_the_first_repeat() {
        let (outcome, received) = call_api("api-redirect-loop", &[], |r| {
            if r.starts_with("GET /api ") {
                Reply::redirect(302, "/b")
            } else {
                Reply::redirect(302, "/api#again")
            }
        })
        .await;

        assert_eq!(outcome.status, Some(StatusCode::FOUND));
        assert_eq!(count(&received, "GET /api "), 1);
        assert_eq!(count(&received, "GET /b "), 1);
    }

    #[tokio::test]
    async fn following_can_be_turned_off() {
        let (outcome, received) = call_api(
            "api-redirect-none",
            &["--follow-redirects", "none"],
            next_in_sequence,
        )
        .await;

        assert_eq!(outcome.status, Some(StatusCode::FOUND));
        assert_eq!(count(&received, "GET /hop/"), 0);
    }

    const WITH_CREDENTIALS: [&str; 8] = [
        "-H",
        "X-Api-Key: SECRET-KEY",
        "-H",
        "Cookie: sid=SECRET-COOKIE",
        "-H",
        "X-Trace: visible",
        "--auth-header-template",
        "x-custom-auth=Token $token",
    ];

    fn assert_no_credentials(request: &str) {
        let request = request.to_ascii_lowercase();
        for hidden in [
            "authorization",
            "x-custom-auth",
            "x-api-key",
            "cookie",
            "secret-",
            "tok",
        ] {
            assert!(!request.contains(hidden), "{}: {}", hidden, request);
        }
    }

    #[tokio::test]
    async fn another_origin_receives_no_credentials() {
        for mode in [
            vec!["--follow-redirects", "any"],
            vec!["--redirect-allow", "localhost"],
        ] {
            for template in [true, false] {
                let (listener, base) = bind();
                let elsewhere = serve_with(listener, |_| Reply::ok("elsewhere"));
                let location = format!("{}/landing", base.replace("127.0.0.1", "localhost"));
                let mut args = mode.clone();
                let used = if template { 8 } else { 6 };
                args.extend_from_slice(&WITH_CREDENTIALS[..used]);

                let (outcome, received) = call_api("api-redirect-credentials", &args, move |_| {
                    Reply::redirect(307, &location)
                })
                .await;

                assert_eq!(outcome.body, "elsewhere");
                assert!(
                    received
                        .lock()
                        .unwrap()
                        .iter()
                        .any(|r| r.contains("SECRET-KEY"))
                );
                let landed = elsewhere.lock().unwrap();
                assert_eq!(landed.len(), 1);
                assert_no_credentials(&landed[0]);
                assert!(landed[0].contains("x-trace: visible"), "{}", landed[0]);
            }
        }
    }

    #[tokio::test]
    async fn credentials_stay_away_after_coming_back_from_another_origin() {
        let (listener, other) = bind();
        let (api_listener, base) = bind();
        let back = format!("{}/back", base);
        let elsewhere = serve_with(listener, move |_| Reply::redirect(302, &back));
        let out = format!("{}/out", other.replace("127.0.0.1", "localhost"));
        let received = serve_with(api_listener, move |r| match r {
            r if r.starts_with("POST /token ") => Reply::ok(TOKEN),
            r if r.starts_with("GET /api ") => Reply::redirect(302, &out),
            _ => Reply::ok("done"),
        });
        let (paths, _dir) = profile_in("api-redirect-return", &base, vec![]);
        cache_token_endpoint(&paths, &base, &format!("{}/token", base));
        let url = format!("{}/api", base);
        let opts =
            Opts::try_parse_from(["aurl", "-p", "dev", "--follow-redirects", "any", &url]).unwrap();

        let outcome = run_request(opts, &paths, clients()).await.unwrap();

        assert_eq!(outcome.body, "done");
        assert_eq!(elsewhere.lock().unwrap().len(), 1);
        let received = received.lock().unwrap();
        let returned = received
            .iter()
            .find(|r| r.starts_with("GET /back "))
            .unwrap();
        assert_no_credentials(returned);
    }

    #[tokio::test]
    async fn a_redirect_within_the_origin_keeps_credentials() {
        let (outcome, received) = call_api("api-redirect-keep", &WITH_CREDENTIALS, |r| {
            if r.starts_with("GET /api ") {
                Reply::redirect(302, "/next")
            } else {
                Reply::ok("done")
            }
        })
        .await;

        assert_eq!(outcome.body, "done");
        let received = received.lock().unwrap();
        let next = received
            .iter()
            .find(|r| r.starts_with("GET /next "))
            .unwrap();
        for kept in [
            "x-custom-auth: Token tok",
            "x-api-key: SECRET-KEY",
            "SECRET-COOKIE",
        ] {
            assert!(next.contains(kept), "{}: {}", kept, next);
        }
    }

    #[tokio::test]
    async fn the_method_and_body_follow_the_status() {
        for (status, method, expected, keeps_body) in [
            (301, "POST", "GET", false),
            (302, "POST", "GET", false),
            (303, "PUT", "GET", false),
            (302, "PUT", "PUT", true),
            (307, "POST", "POST", true),
            (308, "PATCH", "PATCH", true),
        ] {
            let args = [
                "-X",
                method,
                "-d",
                "payload-body",
                "-H",
                "Content-Type: text/plain",
            ];

            let (outcome, received) = call_api("api-redirect-method", &args, move |r| {
                if r.contains(" /next ") {
                    Reply::ok("done")
                } else {
                    Reply::redirect(status, "/next")
                }
            })
            .await;

            assert_eq!(outcome.body, "done", "{} {}", status, method);
            let received = received.lock().unwrap();
            let next = received.iter().find(|r| r.contains(" /next ")).unwrap();
            assert!(
                next.starts_with(expected),
                "{} {}: {}",
                status,
                method,
                next
            );
            assert_eq!(
                next.contains("payload-body"),
                keeps_body,
                "{}: {}",
                status,
                next
            );
            assert_eq!(
                next.contains("content-type"),
                keeps_body,
                "{}: {}",
                status,
                next
            );
        }
    }

    #[tokio::test]
    async fn a_401_after_a_redirect_within_the_origin_gets_a_new_token() {
        let (outcome, received) = call_api("api-redirect-401", &[], |r| {
            if r.starts_with("GET /api ") {
                Reply::redirect(302, "/denied")
            } else {
                Reply::status(401)
            }
        })
        .await;

        assert_eq!(outcome.status, Some(StatusCode::UNAUTHORIZED));
        assert_eq!(count(&received, "POST /token"), 2);
        assert_eq!(count(&received, "GET /denied "), 2);
    }

    #[tokio::test]
    async fn a_401_from_another_origin_neither_repeats_the_request_nor_drops_the_token() {
        let (listener, other) = bind();
        let elsewhere = serve_with(listener, |_| Reply::status(401));
        let location = format!("{}/denied", other.replace("127.0.0.1", "localhost"));

        let (outcome, received) = call_api(
            "api-redirect-401-away",
            &["--follow-redirects", "any"],
            move |_| Reply::redirect(302, &location),
        )
        .await;

        assert_eq!(outcome.status, Some(StatusCode::UNAUTHORIZED));
        assert_eq!(elsewhere.lock().unwrap().len(), 1);
        assert_eq!(count(&received, "GET /api "), 1);
        assert_eq!(count(&received, "POST /token"), 1);
    }

    #[tokio::test]
    async fn the_token_request_ignores_the_redirect_options() {
        let (elsewhere, other) = other_origin();
        let (listener, base) = bind();
        let location = format!("{}/token", other);
        serve_with(listener, move |_| Reply::redirect(307, &location));
        let (paths, _dir) = profile_in("token-redirect-any", &base, vec![]);
        cache_token_endpoint(&paths, &base, &format!("{}/token", base));
        let url = format!("{}/api", base);
        let opts =
            Opts::try_parse_from(["aurl", "-p", "dev", "--follow-redirects", "any", &url]).unwrap();

        let result = run_request(opts, &paths, clients()).await;

        assert!(
            matches!(result, Err(AppError::RequestError(RequestError::OAuth(_)))),
            "{:?}",
            result
        );
        assert!(elsewhere.lock().unwrap().is_empty());
    }

    async fn run_with_allowed_hosts(
        name: &str,
        allowed: &str,
        args: &[&str],
    ) -> (Result<Outcome, AppError>, ReceivedRequests) {
        let (listener, base) = bind();
        let received = serve_with(listener, |r| match r {
            r if r.starts_with("POST /token ") => Reply::ok(TOKEN),
            _ => Reply::ok("done"),
        });
        let (paths, _dir) = profile_in(name, &base, vec![]);
        cache_token_endpoint(&paths, &base, &format!("{}/token", base));
        let file = paths.profiles_dir().join("dev.toml");
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, format!("{}allowed_hosts = {}\n", text, allowed)).unwrap();
        let url = format!("{}/api", base);
        let command = ["aurl", "-p", "dev", "--timeout", "5"];
        let opts = Opts::try_parse_from(command.iter().chain(args).copied().chain([url.as_str()]))
            .unwrap();
        let result = run_request(opts, &paths, clients()).await;
        (result, received)
    }

    #[tokio::test]
    async fn a_host_that_is_not_allowed_gets_no_request_and_no_token_is_requested() {
        for args in [&[][..], &["--output", "curl"][..]] {
            let (result, received) =
                run_with_allowed_hosts("allowed-hosts-refused", "[\"localhost\"]", args).await;

            assert!(
                matches!(
                    result,
                    Err(AppError::RequestError(RequestError::HostNotAllowed(_)))
                ),
                "{:?}: {:?}",
                args,
                result
            );
            assert!(received.lock().unwrap().is_empty(), "{:?}", args);
        }
    }

    #[tokio::test]
    async fn an_allowed_host_gets_the_request_with_the_token() {
        let (result, received) =
            run_with_allowed_hosts("allowed-hosts-listed", "[\"127.0.0.1\"]", &[]).await;

        assert_eq!(result.unwrap().body, "done");
        assert_eq!(count(&received, "GET /api "), 1);
        assert!(received.lock().unwrap()[1].contains("authorization: Bearer "));
    }

    #[tokio::test]
    async fn a_host_header_is_refused_when_hosts_are_limited() {
        for args in [
            &["-H", "Host: other.test"][..],
            &["--auth-header-template", "host=$token"][..],
        ] {
            let (result, received) =
                run_with_allowed_hosts("allowed-hosts-host", "[\"127.0.0.1\"]", args).await;

            assert!(
                matches!(
                    result,
                    Err(AppError::RequestError(RequestError::HostNotAllowed(_)))
                ),
                "{:?}: {:?}",
                args,
                result
            );
            assert!(received.lock().unwrap().is_empty(), "{:?}", args);
        }
    }

    #[tokio::test]
    async fn an_empty_list_of_allowed_hosts_is_an_error() {
        let (result, received) = run_with_allowed_hosts("allowed-hosts-empty", "[]", &[]).await;

        assert!(
            matches!(result, Err(AppError::InvalidOption(_))),
            "{:?}",
            result
        );
        assert!(received.lock().unwrap().is_empty());
    }

    #[cfg(unix)]
    async fn run_with_secret_command(
        name: &str,
        script: &str,
        extra: &str,
        runs: usize,
    ) -> (Vec<Result<Outcome, AppError>>, ReceivedRequests, usize) {
        let (listener, base) = bind();
        let received = serve_with(listener, |r| match r {
            r if r.starts_with("POST /token ") => Reply::ok(TOKEN),
            _ => Reply::ok("done"),
        });
        let (paths, dir) = profile_in(name, &base, vec![]);
        cache_token_endpoint(&paths, &base, &format!("{}/token", base));
        let marker = dir.path().join("ran");
        let command = format!("echo x >> '{}'; {}", marker.display(), script);
        let file = paths.profiles_dir().join("dev.toml");
        let text = std::fs::read_to_string(&file).unwrap().replace(
            "client_secret = \"s3cret\"",
            &format!(
                "client_secret = {{ cmd = [\"sh\", \"-c\", {}] }}",
                toml_edit::Value::from(command)
            ),
        );
        std::fs::write(&file, format!("{}{}\n", text, extra)).unwrap();
        let mut results = Vec::new();
        for _ in 0..runs {
            let url = format!("{}/api", base);
            let opts = Opts::try_parse_from(["aurl", "-p", "dev", "--timeout", "1", &url]).unwrap();
            results.push(run_request(opts, &paths, clients()).await);
        }
        let times = std::fs::read_to_string(&marker).map_or(0, |t| t.lines().count());
        (results, received, times)
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_secret_command_runs_only_when_a_token_is_requested() {
        let (results, received, times) =
            run_with_secret_command("secret-cmd", "echo from-cmd", "", 2).await;

        for result in results {
            assert_eq!(result.unwrap().body, "done");
        }
        assert_eq!(times, 1);
        assert_eq!(count(&received, "POST /token"), 1);
        assert!(received.lock().unwrap()[0].contains("authorization: Basic YWJjOmZyb20tY21k\r\n"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_unusable_secret_command_requests_no_token() {
        for script in [
            "echo from-cmd; exit 3",
            "true",
            "echo",
            "printf 'from-cmd\\nmore\\n'",
            "printf '\\377'",
            "head -c 70000 /dev/zero | tr '\\0' a",
            "sleep 30",
        ] {
            let started = std::time::Instant::now();
            let (mut results, received, times) =
                run_with_secret_command("secret-cmd-bad", script, "", 1).await;

            let result = results.remove(0);
            assert!(
                matches!(
                    result,
                    Err(AppError::RequestError(RequestError::OAuth(
                        AccessTokenError::Secret(_)
                    )))
                ),
                "{}: {:?}",
                script,
                result
            );
            assert_eq!(times, 1, "{}", script);
            assert!(received.lock().unwrap().is_empty(), "{}", script);
            assert!(started.elapsed() < Duration::from_secs(20), "{}", script);
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_refused_host_runs_no_secret_command() {
        let (mut results, received, times) = run_with_secret_command(
            "secret-cmd-refused",
            "echo from-cmd",
            "allowed_hosts = [\"api.example.com\"]",
            1,
        )
        .await;

        assert!(results.remove(0).is_err());
        assert_eq!(times, 0);
        assert!(received.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn redirect_settings_come_from_the_profile() {
        let (listener, base) = bind();
        let received = serve_with(listener, |r| match r {
            r if r.starts_with("POST /token ") => Reply::ok(TOKEN),
            r => next_in_sequence(r),
        });
        let (paths, _dir) = profile_in("redirect-profile", &base, vec![]);
        cache_token_endpoint(&paths, &base, &format!("{}/token", base));
        let file = paths.profiles_dir().join("dev.toml");
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, format!("{}max_redirects = 1\n", text)).unwrap();

        run_request(request(&base), &paths, clients())
            .await
            .unwrap();

        assert_eq!(count(&received, "GET /hop/"), 1);
    }
}
