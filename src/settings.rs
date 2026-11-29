//! | オプション                | 設定                         | 使う場所                         |
//! |---------------------------|------------------------------|----------------------------------|
//! | `-p, --profile`           | `profile`                    | トークンキャッシュ               |
//! | `-X, --request`           | `request.method`             | リクエスト                       |
//! | `<URL>`                   | `request.url`                | リクエスト                       |
//! | `-H, --header`            | `request.headers`            | `modifier::headers`              |
//! | `-d, --data`              | `request.body`               | `modifier::body`                 |
//! | `--timeout`               | `request.timeout`            | `modifier::timeout`・トークン取得 |
//! | `--auth-header-template`  | `auth.header_template`       | `modifier::auth_header`          |
//! | `--callback-port`         | `auth.callback_port`         | 認可コードフロー                 |
//! | `--output`                | `output`                     | `Dispatcher`（送信 or curl 出力） |
//! | `--non-interactive`       | `auth.interactive`（反転）   | `Dispatcher`（ブラウザ認可を止める） |
//! | `--redact`                | `redact`                     | `Dispatcher`（`--output curl` の秘匿値を伏せる） |
//! | `--json`                  | `format`                     | `cli`・`main`（`report`）        |
//! | `--follow-redirects`      | `redirect`（範囲）           | `follow`                         |
//! | `--redirect-allow`        | `redirect`（範囲）           | `follow`                         |
//! | `--max-redirects`         | `redirect`（上限）           | `follow`                         |
//! | `-v, --verbose`           | （`main` でロガーに渡す）    | ロガー                           |
//!
//! `aurl init` のオプションは [`InitSettings::resolve`] で変換する。
//!
//! | オプション                 | 設定                      | 使う場所                               |
//! |----------------------------|---------------------------|----------------------------------------|
//! | `--auth-server`（`--issuer`）| `auth_server`           | ディスカバリ・プロファイルの `auth_server` |
//! | `--preset` / `--domain` / `--tenant` / `--realm` | `auth_server`（`preset::Preset` が組み立てる） | 同上 |
//! | `-p, --profile`            | `profile`                 | 作成・更新するプロファイル             |
//! | `--client-id`              | `client_id`               | プロファイルの `client_id`             |
//! | `--register`               | `register`                | `init::run`（登録エンドポイントへの登録、RFC 7591） |
//! | `--grant`                  | `grant`                   | プロファイルの `grant_type`            |
//! | `--scopes`                 | `scopes`                  | プロファイルの `scopes`                |
//! | `--redirect`               | `redirect`                | プロファイルの `redirect`              |
//! | `--client-secret-env` / `--client-secret-stdin` | `client_secret` | プロファイルの `client_secret` |
//! | `--username` / `--password-env` | `username` / `password_env` | password grant の `username` / `password` |
//!
//! `aurl profile` のオプションは [`ProfileSettings::resolve`] で変換する。
//!
//! | オプション                 | 設定                      | 使う場所                               |
//! |----------------------------|---------------------------|----------------------------------------|
//! | `list` / `show` / `validate` / `doctor` | `task`                  | `cli::execute_profile`                 |
//! | `validate --timeout` / `doctor --timeout` | `task.timeout` | メタデータの取得・トークンエンドポイントへの接続 |
//! | `--json`                   | `format`                  | `cli`・`main`（`report`）              |
//! | `--timeout`                | `timeout`                 | メタデータの取得                       |
//! | `-v, --verbose`            | （`main` でロガーに渡す） | ロガー                                 |
//!
//! `aurl login` / `logout` / `status` のオプションは、各 `*Settings::resolve` で変換する。
//!
//! | オプション              | 設定            | 使う場所                         |
//! |-------------------------|-----------------|----------------------------------|
//! | `<PROFILE>` / `-p`      | `profile`       | プロファイル・トークンキャッシュ |
//! | `--callback-port`       | `callback_port` | 認可コードフロー（`login`）      |
//! | `--timeout`             | `timeout`       | トークン取得・メタデータの取得   |
//! | `--json`                | `format`        | `cli`・`main`（`report`）        |
//! | `-v, --verbose`         | （`main` でロガーに渡す） | ロガー                 |
//!
//! `aurl exec` のオプションは [`ExecSettings::resolve`] で変換する。
//!
//! | オプション                 | 設定                      | 使う場所                               |
//! |----------------------------|---------------------------|----------------------------------------|
//! | `<PROFILE>` / `-p`         | `profile`                 | プロファイル・トークンキャッシュ       |
//! | `--env`                    | `env_name`                | 子プロセスの環境変数名                 |
//! | `--non-interactive`        | `interactive`（反転）     | `Dispatcher`（ブラウザ認可を止める）   |
//! | `--callback-port` / `--timeout` | `callback_port` / `timeout` | トークン取得                  |
//! | `-- <COMMAND>...`          | `program` / `args`        | `cli::execute_exec`                    |
//!
//! `aurl mcp serve` のオプションは [`McpSettings::resolve`] で変換する。
//!
//! | オプション                 | 設定                      | 使う場所                               |
//! |----------------------------|---------------------------|----------------------------------------|
//! | `-p, --profile`            | `profiles`                | 公開するプロファイル（`allowed_hosts` 必須） |
//! | `--read-only`              | `read_only`               | `mcp::RequestCall::parse`（メソッドの制限） |
//! | `--timeout`                | `timeout_secs`            | 各リクエストのタイムアウト             |
//!
//! `aurl skill` のオプションは [`SkillSettings::resolve`] で変換する。
//!
//! | オプション                 | 設定                      | 使う場所                               |
//! |----------------------------|---------------------------|----------------------------------------|
//! | `install` / `print` / `path` | `task`                  | `cli::execute_skill`                   |
//! | `--agent` / `--scope`      | `task.targets`            | `skill::skill_file`                    |
//! | `--force`                  | `task.force`              | `skill::install`                       |
//! | `--json`                   | `format`                  | `cli`・`main`（`report`）              |
//!
//! プロファイルから取り込む既定値: `default_user_agent`（→ User-Agent）、
//! `default_content_type`（→ Content-Type）、`default_auth_header_template`（→ 認証ヘッダー）、
//! `redirect_policy`・`redirect_allow`・`max_redirects`（→ `redirect`）。
//!
//! プロファイルだけで決まる設定（CLI では変えられない）: `allowed_hosts`（→ `allowed_hosts`、`Dispatcher`）。

use std::fmt::{self, Debug, Display, Formatter};
use std::str::FromStr;
use std::time::Duration;

use clap::ValueEnum;
use reqwest::Method;
use reqwest::header::{CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue, USER_AGENT};

use crate::exec::is_valid_env_name;
use crate::host_pattern::HostPatternError;
use crate::oauth2::{GrantType, OAuth2Config, RedirectDefaults};
use crate::options::{
    ExecOpts, FollowRedirects, InitOpts, LoginOpts, LogoutOpts, McpAction, McpOpts, Opts,
    PresetService, ProfileAction, ProfileArgs, ProfileOpts, SkillAction, SkillAgent, SkillOpts,
    SkillScope, SkillTargetArgs, StatusOpts,
};
use crate::output::Type as OutputMode;
use crate::preset::{FixedServer, Preset, PresetArgs, PresetTarget};
use crate::profile::{ProfileError, is_valid_name};
use crate::redact::{ByteCount, RedactedHeaders, redact_argument, redact_url_str};
use crate::report::Format;
use crate::request::{
    AllowedHosts, AuthHeaderTemplate, DEFAULT_MAX_REDIRECTS, RedirectPolicy, RedirectScope,
};
use crate::skill::{Agent, Scope, Target};
use crate::version;

#[derive(Debug)]
pub struct Settings {
    pub profile: String,
    pub request: RequestSpec,
    pub auth: AuthSettings,
    pub output: OutputMode,
    pub redact: bool,
    pub format: Format,
    pub redirect: RedirectPolicy,
    pub allowed_hosts: Option<AllowedHosts>,
}

#[derive(Clone)]
pub struct RequestSpec {
    pub method: Method,
    pub url: String,
    pub headers: HeaderMap,
    pub body: Option<String>,
    pub timeout: Duration,
}

impl Debug for RequestSpec {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let RequestSpec {
            method,
            url,
            headers,
            body,
            timeout,
        } = self;
        f.debug_struct("RequestSpec")
            .field("method", method)
            .field("url", &redact_url_str(url))
            .field("headers", &RedactedHeaders(headers))
            .field("body", &body.as_ref().map(|b| ByteCount(b.len())))
            .field("timeout", timeout)
            .finish()
    }
}

#[derive(Debug, Clone)]
pub struct AuthSettings {
    pub header_template: Option<AuthHeaderTemplate>,
    pub callback_port: Option<u16>,
    pub interactive: bool,
}

#[derive(Debug, PartialEq)]
pub enum SettingsError {
    InvalidHeader(String),
    InvalidAuthHeaderTemplate(String),
    InvalidRedirect(String),
    InvalidAllowedHosts(String),
    Profile(ProfileError),
    Init(String),
    Skill(String),
    Exec(String),
}

impl Display for SettingsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SettingsError::InvalidHeader(s) => write!(f, "Invalid header. {}", s),
            SettingsError::InvalidAuthHeaderTemplate(s) => {
                write!(f, "Invalid auth header template. {}", s)
            }
            SettingsError::InvalidRedirect(s) => write!(f, "Invalid redirect setting. {}", s),
            SettingsError::InvalidAllowedHosts(s) => write!(f, "Invalid `allowed_hosts`. {}", s),
            SettingsError::Profile(e) => write!(f, "{}", e),
            SettingsError::Init(s) => write!(f, "{}", s),
            SettingsError::Skill(s) => write!(f, "{}", s),
            SettingsError::Exec(s) => write!(f, "{}", s),
        }
    }
}

impl Settings {
    pub fn resolve(opts: Opts, profile: &OAuth2Config) -> Result<Settings, SettingsError> {
        let headers = resolve_headers(&opts.header, profile)?;

        let header_template = opts
            .auth_header_template
            .as_deref()
            .or(profile.default_auth_header_template.as_deref())
            .map(AuthHeaderTemplate::parse)
            .transpose()
            .map_err(SettingsError::InvalidAuthHeaderTemplate)?;

        let redirect = resolve_redirect(
            opts.follow_redirects,
            &opts.redirect_allow,
            opts.max_redirects,
            &profile.default_redirect,
        )?;

        let allowed_hosts = profile
            .allowed_hosts
            .as_deref()
            .map(resolve_allowed_hosts)
            .transpose()?;

        Ok(Settings {
            redirect,
            allowed_hosts,
            profile: opts.profile,
            request: RequestSpec {
                method: opts.request,
                url: opts.url,
                headers,
                body: opts.data,
                timeout: Duration::from_secs(opts.timeout),
            },
            auth: AuthSettings {
                header_template,
                callback_port: opts.callback_port,
                interactive: !opts.non_interactive,
            },
            output: opts.output,
            redact: opts.redact,
            format: format_of(opts.json),
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum SecretInput {
    Env(String),
    Stdin,
}

#[derive(Debug, Clone)]
pub struct InitSettings {
    pub profile: String,
    pub auth_server: String,
    pub fixed: Option<FixedServer>,
    pub client_id: Option<String>,
    pub register: bool,
    pub grant: Option<GrantType>,
    pub scopes: Option<String>,
    pub redirect: Option<String>,
    pub client_secret: Option<SecretInput>,
    pub username: Option<String>,
    pub password_env: Option<String>,
    pub timeout: Duration,
}

impl InitSettings {
    pub fn resolve(opts: InitOpts) -> Result<InitSettings, SettingsError> {
        if !is_valid_name(&opts.profile) {
            return Err(SettingsError::Profile(ProfileError::InvalidName(
                opts.profile,
            )));
        }
        let grant = opts
            .grant
            .as_deref()
            .map(|value| {
                GrantType::parse(value).ok_or_else(|| {
                    invalid_init(&format!(
                        "--grant must be authorization_code, client_credentials, password or device_code: {}",
                        value
                    ))
                })
            })
            .transpose()?;
        let client_secret = match (opts.client_secret_env, opts.client_secret_stdin) {
            (Some(name), _) => Some(SecretInput::Env(required("--client-secret-env", name)?)),
            (None, true) => Some(SecretInput::Stdin),
            (None, false) => None,
        };
        let (auth_server, fixed) = match (opts.auth_server, opts.preset) {
            (Some(url), None) => {
                reject_preset_options(&opts.domain, &opts.tenant, &opts.realm)?;
                (required("--auth-server", url)?, None)
            }
            (None, Some(service)) => match preset_of(service)
                .target(&PresetArgs {
                    domain: opts.domain,
                    tenant: opts.tenant,
                    realm: opts.realm,
                })
                .map_err(SettingsError::Init)?
            {
                PresetTarget::AuthServer(url) => (url, None),
                PresetTarget::Fixed(server) => (server.url.to_string(), Some(server)),
            },
            _ => return Err(invalid_init("pass --auth-server or --preset")),
        };
        Ok(InitSettings {
            profile: opts.profile,
            auth_server,
            fixed,
            client_id: non_empty("--client-id", opts.client_id)?,
            register: opts.register,
            grant,
            scopes: non_empty("--scopes", opts.scopes)?,
            redirect: non_empty("--redirect", opts.redirect)?,
            client_secret,
            username: non_empty("--username", opts.username)?,
            password_env: non_empty("--password-env", opts.password_env)?,
            timeout: Duration::from_secs(opts.timeout),
        })
    }
}

#[derive(Debug)]
pub struct LoginSettings {
    pub profile: String,
    pub callback_port: Option<u16>,
    pub timeout: Duration,
    pub format: Format,
}

#[derive(Debug)]
pub struct ExecSettings {
    pub profile: String,
    pub env_name: String,
    pub interactive: bool,
    pub callback_port: Option<u16>,
    pub timeout: Duration,
    pub program: String,
    pub args: Vec<String>,
}

#[derive(Debug)]
pub struct McpSettings {
    pub profiles: Vec<String>,
    pub read_only: bool,
    pub timeout_secs: u64,
}

impl McpSettings {
    pub fn resolve(opts: McpOpts) -> Result<McpSettings, SettingsError> {
        let McpAction::Serve {
            profile,
            read_only,
            timeout,
        } = opts.action;
        let mut profiles: Vec<String> = Vec::new();
        for name in profile {
            if !is_valid_name(&name) {
                return Err(SettingsError::Profile(ProfileError::InvalidName(name)));
            }
            if !profiles.contains(&name) {
                profiles.push(name);
            }
        }
        Ok(McpSettings {
            profiles,
            read_only,
            timeout_secs: timeout,
        })
    }
}

#[derive(Debug)]
pub struct LogoutSettings {
    pub profile: String,
    pub format: Format,
}

#[derive(Debug)]
pub struct StatusSettings {
    pub profile: String,
    pub timeout: Duration,
    pub format: Format,
}

impl LoginSettings {
    pub fn resolve(opts: LoginOpts) -> Result<LoginSettings, SettingsError> {
        Ok(LoginSettings {
            profile: profile_name(opts.target)?,
            callback_port: opts.callback_port,
            timeout: Duration::from_secs(opts.timeout),
            format: format_of(opts.json),
        })
    }
}

impl ExecSettings {
    pub fn resolve(opts: ExecOpts) -> Result<ExecSettings, SettingsError> {
        if !is_valid_env_name(&opts.env) {
            return Err(SettingsError::Exec(format!(
                "--env must be a variable name (letters, digits and `_`, not starting with a digit): {}",
                opts.env
            )));
        }
        let mut command = opts.command.into_iter();
        let program = command
            .next()
            .filter(|program| !program.is_empty())
            .ok_or_else(|| SettingsError::Exec("pass the command after `--`".to_string()))?;
        Ok(ExecSettings {
            profile: profile_name(opts.target)?,
            env_name: opts.env,
            interactive: !opts.non_interactive,
            callback_port: opts.callback_port,
            timeout: Duration::from_secs(opts.timeout),
            program,
            args: command.collect(),
        })
    }
}

impl LogoutSettings {
    pub fn resolve(opts: LogoutOpts) -> Result<LogoutSettings, SettingsError> {
        Ok(LogoutSettings {
            profile: profile_name(opts.target)?,
            format: format_of(opts.json),
        })
    }
}

impl StatusSettings {
    pub fn resolve(opts: StatusOpts) -> Result<StatusSettings, SettingsError> {
        Ok(StatusSettings {
            profile: profile_name(opts.target)?,
            timeout: Duration::from_secs(opts.timeout),
            format: format_of(opts.json),
        })
    }
}

#[derive(Debug)]
pub enum ProfileTask {
    List,
    Show(String),
    Validate { profile: String, timeout: Duration },
    Doctor { profile: String, timeout: Duration },
}

#[derive(Debug)]
pub struct ProfileSettings {
    pub task: ProfileTask,
    pub format: Format,
}

impl ProfileSettings {
    pub fn resolve(opts: ProfileOpts) -> Result<ProfileSettings, SettingsError> {
        let task = match opts.action {
            ProfileAction::List => ProfileTask::List,
            ProfileAction::Show(target) => ProfileTask::Show(profile_name(target)?),
            ProfileAction::Doctor { target, timeout } => ProfileTask::Doctor {
                profile: profile_name(target)?,
                timeout: Duration::from_secs(timeout),
            },
            ProfileAction::Validate { target, timeout } => ProfileTask::Validate {
                profile: profile_name(target)?,
                timeout: Duration::from_secs(timeout),
            },
        };
        Ok(ProfileSettings {
            task,
            format: format_of(opts.json),
        })
    }
}

fn profile_name(target: ProfileArgs) -> Result<String, SettingsError> {
    let name = target
        .name
        .or(target.profile)
        .unwrap_or_else(|| "default".to_string());
    if !is_valid_name(&name) {
        return Err(SettingsError::Profile(ProfileError::InvalidName(name)));
    }
    Ok(name)
}

fn format_of(json: bool) -> Format {
    if json { Format::Json } else { Format::Plain }
}

#[derive(Debug)]
pub enum SkillTask {
    Install { targets: Vec<Target>, force: bool },
    Print,
    Path { targets: Vec<Target> },
}

#[derive(Debug)]
pub struct SkillSettings {
    pub task: SkillTask,
    pub format: Format,
}

impl SkillSettings {
    pub fn resolve(opts: SkillOpts) -> Result<SkillSettings, SettingsError> {
        let task = match opts.action {
            SkillAction::Install { target, force } => SkillTask::Install {
                targets: skill_targets(target)?,
                force,
            },
            SkillAction::Print => SkillTask::Print,
            SkillAction::Path { target } => SkillTask::Path {
                targets: skill_targets(target)?,
            },
        };
        Ok(SkillSettings {
            task,
            format: format_of(opts.json),
        })
    }
}

fn skill_targets(args: SkillTargetArgs) -> Result<Vec<Target>, SettingsError> {
    if args.agent.is_empty() {
        return Err(SettingsError::Skill(
            "pass --agent claude and/or --agent cursor (aurl writes no files in your home directory unless you choose an agent)".to_string(),
        ));
    }
    let scope = match args.scope {
        SkillScope::User => Scope::User,
        SkillScope::Project => Scope::Project,
    };
    let mut targets: Vec<Target> = Vec::new();
    for agent in args.agent {
        let agent = match agent {
            SkillAgent::Claude => Agent::Claude,
            SkillAgent::Cursor => Agent::Cursor,
        };
        let target = Target { agent, scope };
        if !targets.contains(&target) {
            targets.push(target);
        }
    }
    Ok(targets)
}

fn preset_of(service: PresetService) -> Preset {
    match service {
        PresetService::Auth0 => Preset::Auth0,
        PresetService::Entra => Preset::Entra,
        PresetService::Okta => Preset::Okta,
        PresetService::Keycloak => Preset::Keycloak,
        PresetService::Google => Preset::Google,
        PresetService::Github => Preset::GitHub,
    }
}

fn reject_preset_options(
    domain: &Option<String>,
    tenant: &Option<String>,
    realm: &Option<String>,
) -> Result<(), SettingsError> {
    for (option, value) in [
        ("--domain", domain),
        ("--tenant", tenant),
        ("--realm", realm),
    ] {
        if value.is_some() {
            return Err(invalid_init(&format!("{} needs --preset", option)));
        }
    }
    Ok(())
}

fn invalid_init(message: &str) -> SettingsError {
    SettingsError::Init(message.to_string())
}

fn required(option: &str, value: String) -> Result<String, SettingsError> {
    if value.trim().is_empty() {
        return Err(invalid_init(&format!("{} must not be empty", option)));
    }
    Ok(value)
}

fn non_empty(option: &str, value: Option<String>) -> Result<Option<String>, SettingsError> {
    value.map(|v| required(option, v)).transpose()
}

fn resolve_redirect(
    mode: Option<FollowRedirects>,
    allow: &[String],
    max_redirects: Option<usize>,
    profile: &RedirectDefaults,
) -> Result<RedirectPolicy, SettingsError> {
    let invalid = |message: String| SettingsError::InvalidRedirect(message);
    let profile_allow = profile.allow.as_deref().unwrap_or_default();
    let (mode, hosts) = if !allow.is_empty() {
        if mode.is_some_and(|m| m != FollowRedirects::AllowList) {
            return Err(invalid(
                "--redirect-allow can be used only with --follow-redirects allow-list".into(),
            ));
        }
        (FollowRedirects::AllowList, allow)
    } else if let Some(mode) = mode {
        (mode, profile_allow)
    } else {
        let mode = match &profile.policy {
            Some(value) => FollowRedirects::from_str(value, true).map_err(|_| {
                invalid(format!(
                    "`redirect_policy` must be same-origin, same-host, allow-list, any or none: {}",
                    value
                ))
            })?,
            None if profile.allow.is_some() => FollowRedirects::AllowList,
            None => FollowRedirects::SameOrigin,
        };
        if mode != FollowRedirects::AllowList && profile.allow.is_some() {
            return Err(invalid(
                "`redirect_allow` can be used only with `redirect_policy = \"allow-list\"`".into(),
            ));
        }
        (mode, profile_allow)
    };
    let scope = match mode {
        FollowRedirects::SameOrigin => RedirectScope::SameOrigin,
        FollowRedirects::SameHost => RedirectScope::SameHostOrSubdomain,
        FollowRedirects::AllowList if hosts.is_empty() => {
            return Err(invalid(
                "allow-list needs hosts: pass --redirect-allow or set `redirect_allow`".into(),
            ));
        }
        FollowRedirects::AllowList => RedirectScope::AllowList(
            hosts
                .iter()
                .map(|host| host.parse())
                .collect::<Result<_, _>>()
                .map_err(|e: HostPatternError| invalid(e.to_string()))?,
        ),
        FollowRedirects::Any => RedirectScope::Any,
        FollowRedirects::None => RedirectScope::None,
    };
    let max_redirects = max_redirects
        .or(profile.max_redirects)
        .unwrap_or(DEFAULT_MAX_REDIRECTS);
    Ok(RedirectPolicy::new(scope, max_redirects))
}

fn resolve_allowed_hosts(hosts: &[String]) -> Result<AllowedHosts, SettingsError> {
    let invalid = SettingsError::InvalidAllowedHosts;
    if hosts.is_empty() {
        return Err(invalid(
            "the list is empty: add a host, or remove the key to allow every host".into(),
        ));
    }
    hosts
        .iter()
        .map(|host| host.parse())
        .collect::<Result<_, _>>()
        .map(AllowedHosts::new)
        .map_err(|e: HostPatternError| invalid(e.to_string()))
}

fn resolve_headers(args: &[String], profile: &OAuth2Config) -> Result<HeaderMap, SettingsError> {
    let mut headers = HeaderMap::with_capacity(args.len() + 2);
    for arg in args {
        let (name, value) = arg.split_once(':').ok_or_else(|| {
            SettingsError::InvalidHeader(format!(
                "header must be NAME: VALUE: {}",
                redact_argument(arg, ':')
            ))
        })?;
        let (name, value) = parse_header(name, value)?;
        headers.append(name, value);
    }

    let user_agent = profile
        .default_user_agent
        .clone()
        .unwrap_or_else(version::name);
    insert_if_absent(&mut headers, USER_AGENT, &user_agent)?;
    if let Some(content_type) = &profile.default_content_type {
        insert_if_absent(&mut headers, CONTENT_TYPE, content_type)?;
    }
    Ok(headers)
}

fn insert_if_absent(
    headers: &mut HeaderMap,
    name: HeaderName,
    value: &str,
) -> Result<(), SettingsError> {
    if !headers.contains_key(&name) {
        let value = HeaderValue::from_str(value.trim())
            .map_err(|e| SettingsError::InvalidHeader(format!("{}: {}", name, e)))?;
        headers.insert(name, value);
    }
    Ok(())
}

fn parse_header(name: &str, value: &str) -> Result<(HeaderName, HeaderValue), SettingsError> {
    let header_name = HeaderName::from_str(name.trim())
        .map_err(|e| SettingsError::InvalidHeader(format!("the header name: {}", e)))?;
    let header_value = HeaderValue::from_str(value.trim())
        .map_err(|e| SettingsError::InvalidHeader(format!("{}: {}", name, e)))?;
    Ok((header_name, header_value))
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::oauth2::Grant;
    use clap::Parser;
    use proptest::prelude::*;

    fn profile() -> OAuth2Config {
        OAuth2Config {
            grant: Grant::ClientCredentials,
            token_endpoint: "https://auth.example.com/token".to_string(),
            client_id: "cid".to_string(),
            client_secret: None,
            scopes: "read".to_string(),
            default_content_type: None,
            default_user_agent: None,
            default_auth_header_template: None,
            default_redirect: Default::default(),
            allowed_hosts: None,
        }
    }

    #[test]
    fn json_and_non_interactive_map_to_format_and_interactive() {
        let defaults = resolve(&[], &profile()).unwrap();
        assert_eq!(defaults.format, Format::Plain);
        assert!(defaults.auth.interactive);
        let flagged = resolve(&["--json", "--non-interactive"], &profile()).unwrap();
        assert_eq!(flagged.format, Format::Json);
        assert!(!flagged.auth.interactive);
    }

    fn resolve(args: &[&str], profile: &OAuth2Config) -> Result<Settings, SettingsError> {
        let mut argv = vec!["aurl"];
        argv.extend_from_slice(args);
        argv.push("https://example.com/api");
        Settings::resolve(Opts::try_parse_from(argv).unwrap(), profile)
    }

    fn values<'a>(headers: &'a HeaderMap, name: &str) -> Vec<&'a str> {
        headers
            .get_all(name)
            .iter()
            .map(|v| v.to_str().unwrap())
            .collect()
    }

    #[test]
    fn maps_every_request_option() {
        let s = resolve(
            &[
                "-p",
                "dev",
                "-X",
                "POST",
                "-d",
                "{}",
                "--timeout",
                "5",
                "--callback-port",
                "9000",
                "--output",
                "curl",
            ],
            &profile(),
        )
        .unwrap();
        assert_eq!(s.profile, "dev");
        assert_eq!(s.request.method, Method::POST);
        assert_eq!(s.request.url, "https://example.com/api");
        assert_eq!(s.request.body.as_deref(), Some("{}"));
        assert_eq!(s.request.timeout, Duration::from_secs(5));
        assert_eq!(s.auth.callback_port, Some(9000));
        assert!(matches!(s.output, OutputMode::Curl));
    }

    #[test]
    fn default_user_agent_is_version_name() {
        let s = resolve(&[], &profile()).unwrap();
        assert_eq!(
            values(&s.request.headers, "user-agent"),
            vec![version::name()]
        );
    }

    #[test]
    fn cli_header_wins_over_profile_defaults() {
        let mut p = profile();
        p.default_user_agent = Some("profile-agent".to_string());
        p.default_content_type = Some("application/json".to_string());
        let s = resolve(
            &["-H", "User-Agent: mine", "-H", "content-type: text/plain"],
            &p,
        )
        .unwrap();
        assert_eq!(values(&s.request.headers, "user-agent"), vec!["mine"]);
        assert_eq!(
            values(&s.request.headers, "content-type"),
            vec!["text/plain"]
        );
    }

    #[test]
    fn profile_defaults_fill_missing_headers() {
        let mut p = profile();
        p.default_user_agent = Some("profile-agent".to_string());
        p.default_content_type = Some("application/json".to_string());
        let s = resolve(&[], &p).unwrap();
        assert_eq!(
            values(&s.request.headers, "user-agent"),
            vec!["profile-agent"]
        );
        assert_eq!(
            values(&s.request.headers, "content-type"),
            vec!["application/json"]
        );
    }

    #[test]
    fn same_header_is_appended_and_trimmed() {
        let s = resolve(
            &[
                "-H",
                "Accept: text/plain ",
                "-H",
                "accept: application/json",
            ],
            &profile(),
        )
        .unwrap();
        assert_eq!(
            values(&s.request.headers, "accept"),
            vec!["text/plain", "application/json"]
        );
    }

    #[test]
    fn malformed_header_is_error() {
        assert!(matches!(
            resolve(&["-H", "no-colon"], &profile()),
            Err(SettingsError::InvalidHeader(_))
        ));
        assert!(matches!(
            resolve(&["-H", "bad name: 1"], &profile()),
            Err(SettingsError::InvalidHeader(_))
        ));
    }

    #[test]
    fn cli_auth_header_template_wins_over_profile() {
        let mut p = profile();
        p.default_auth_header_template = Some("x-profile=$token".to_string());
        let s = resolve(&["--auth-header-template", "x-cli=$token"], &p).unwrap();
        assert_eq!(s.auth.header_template.unwrap().name().as_str(), "x-cli");

        let s = resolve(&[], &p).unwrap();
        assert_eq!(s.auth.header_template.unwrap().name().as_str(), "x-profile");
    }

    #[test]
    fn debug_shows_no_sensitive_header_value_body_or_query_value() {
        let opts = Opts::try_parse_from([
            "aurl",
            "-H",
            "Authorization: Bearer hidden-1",
            "-H",
            "X-Api-Key: hidden-2",
            "-H",
            "Accept: text/plain",
            "--auth-header-template",
            "x-custom=hidden-3 $token",
            "-d",
            "password=hidden-4",
            "https://u:hidden-5@example.com/p?access_token=hidden-6",
        ])
        .unwrap();
        let s = Settings::resolve(opts, &profile()).unwrap();

        for text in [format!("{:?}", s), format!("{:?}", s.request)] {
            assert!(!text.contains("hidden"), "{}", text);
            assert!(text.contains("text/plain"), "{}", text);
            assert!(text.contains("<17 bytes>"), "{}", text);
        }
    }

    #[test]
    fn no_auth_header_template_means_bearer() {
        let s = resolve(&[], &profile()).unwrap();
        assert!(s.auth.header_template.is_none());
    }

    #[test]
    fn invalid_auth_header_template_is_error() {
        assert!(matches!(
            resolve(
                &["--auth-header-template", "x-cli=no-placeholder"],
                &profile()
            ),
            Err(SettingsError::InvalidAuthHeaderTemplate(_))
        ));
    }

    fn any_case(name: &'static str) -> impl Strategy<Value = String> {
        prop::collection::vec(any::<bool>(), name.len()).prop_map(move |upper| {
            name.chars()
                .zip(upper)
                .map(|(c, u)| if u { c.to_ascii_uppercase() } else { c })
                .collect()
        })
    }

    proptest! {
        #[test]
        fn cli_header_wins_over_profile_default(
            name in any_case("content-type"),
            value in "[a-z]{1,10}/[a-z]{1,10}",
            n in 1usize..4,
        ) {
            let mut p = profile();
            p.default_content_type = Some("application/x-default".to_string());
            let header = format!("{}: {}", name, value);
            let args: Vec<&str> = (0..n).flat_map(|_| ["-H", header.as_str()]).collect();
            let s = resolve(&args, &p).unwrap();
            prop_assert_eq!(values(&s.request.headers, "content-type"), vec![value.as_str(); n]);
        }
    }

    fn redirect_of(args: &[&str], profile: &OAuth2Config) -> RedirectPolicy {
        resolve(args, profile).unwrap().redirect
    }

    fn redirect_error(args: &[&str], profile: &OAuth2Config) -> String {
        match resolve(args, profile) {
            Err(SettingsError::InvalidRedirect(message)) => message,
            other => panic!("expected InvalidRedirect, got {:?}", other),
        }
    }

    fn with_redirect(
        policy: Option<&str>,
        allow: Option<&[&str]>,
        max: Option<usize>,
    ) -> OAuth2Config {
        let mut p = profile();
        p.default_redirect = RedirectDefaults {
            policy: policy.map(str::to_string),
            allow: allow.map(|a| a.iter().map(|h| h.to_string()).collect()),
            max_redirects: max,
        };
        p
    }

    fn allow_list(hosts: &[&str]) -> RedirectScope {
        RedirectScope::AllowList(hosts.iter().map(|h| h.parse().unwrap()).collect())
    }

    #[test]
    fn redirects_default_to_the_same_origin() {
        assert_eq!(redirect_of(&[], &profile()), RedirectPolicy::default());
    }

    #[test]
    fn every_redirect_mode_maps_to_its_scope_ignoring_case() {
        for (value, scope) in [
            ("same-origin", RedirectScope::SameOrigin),
            ("Same-Host", RedirectScope::SameHostOrSubdomain),
            ("ANY", RedirectScope::Any),
            ("none", RedirectScope::None),
        ] {
            let expected = RedirectPolicy::new(scope, 5);
            let cli = redirect_of(&["--follow-redirects", value], &profile());
            assert_eq!(cli, expected, "{}", value);
            let file = redirect_of(&[], &with_redirect(Some(value), None, None));
            assert_eq!(file, expected, "{}", value);
        }
    }

    #[test]
    fn redirect_options_win_over_the_profile() {
        let p = with_redirect(Some("allow-list"), Some(&["profile.test"]), Some(2));
        assert_eq!(
            redirect_of(&[], &p),
            RedirectPolicy::new(allow_list(&["profile.test"]), 2)
        );
        assert_eq!(
            redirect_of(&["--follow-redirects", "none", "--max-redirects", "9"], &p),
            RedirectPolicy::new(RedirectScope::None, 9)
        );
        assert_eq!(
            redirect_of(
                &["--redirect-allow", "a.test", "--redirect-allow", "*.b.test"],
                &with_redirect(Some("any"), None, None)
            ),
            RedirectPolicy::new(allow_list(&["a.test", "*.b.test"]), 5)
        );
    }

    #[test]
    fn a_host_list_alone_selects_the_allow_list() {
        let expected = RedirectPolicy::new(allow_list(&["a.test"]), 5);
        assert_eq!(
            redirect_of(&["--redirect-allow", "a.test"], &profile()),
            expected
        );
        assert_eq!(
            redirect_of(&[], &with_redirect(None, Some(&["a.test"]), None)),
            expected
        );
        assert_eq!(
            redirect_of(
                &["--follow-redirects", "allow-list"],
                &with_redirect(None, Some(&["a.test"]), None)
            ),
            expected
        );
    }

    #[test]
    fn contradicting_or_incomplete_redirect_settings_are_errors() {
        let plain = profile();
        let args = ["--follow-redirects", "any", "--redirect-allow", "a.test"];
        assert!(redirect_error(&args, &plain).contains("--redirect-allow"));
        assert!(
            redirect_error(&["--follow-redirects", "allow-list"], &plain).contains("needs hosts")
        );
        assert!(
            redirect_error(&[], &with_redirect(Some("allow-list"), Some(&[]), None))
                .contains("needs hosts")
        );
        assert!(
            redirect_error(&[], &with_redirect(Some("any"), Some(&["a.test"]), None))
                .contains("redirect_allow")
        );
        assert!(
            redirect_error(&[], &with_redirect(Some("all"), None, None))
                .contains("redirect_policy")
        );
        assert!(
            redirect_error(&["--redirect-allow", "https://a.test"], &plain)
                .contains("invalid host pattern")
        );
    }

    fn init(args: &[&str]) -> Result<InitSettings, SettingsError> {
        let mut argv = vec!["aurl init", "--auth-server", "https://idp.example.com"];
        argv.extend_from_slice(args);
        InitSettings::resolve(InitOpts::try_parse_from(argv).unwrap())
    }

    fn init_with(args: &[&str]) -> Result<InitSettings, SettingsError> {
        let mut argv = vec!["aurl init"];
        argv.extend_from_slice(args);
        InitSettings::resolve(InitOpts::try_parse_from(argv).unwrap())
    }

    #[test]
    fn a_preset_builds_the_auth_server() {
        let s = init_with(&[
            "--preset",
            "keycloak",
            "--domain",
            "kc.example.com",
            "--realm",
            "foo",
        ])
        .unwrap();
        assert_eq!(s.auth_server, "https://kc.example.com/realms/foo");
        let s = init_with(&["--preset", "google"]).unwrap();
        assert_eq!(s.auth_server, "https://accounts.google.com");
    }

    #[test]
    fn a_preset_and_an_auth_server_exclude_each_other_and_one_is_required() {
        assert!(
            InitOpts::try_parse_from([
                "aurl init",
                "--preset",
                "google",
                "--auth-server",
                "https://x"
            ])
            .is_err()
        );
        assert!(InitOpts::try_parse_from(["aurl init", "-p", "dev"]).is_err());
        let error = init(&["--realm", "foo"]).unwrap_err().to_string();
        assert!(error.contains("--realm needs --preset"), "{}", error);
        let error = init_with(&["--preset", "entra"]).unwrap_err().to_string();
        assert!(error.contains("--tenant"), "{}", error);
    }

    fn skill(args: &[&str]) -> Result<SkillSettings, SettingsError> {
        let mut argv = vec!["aurl skill"];
        argv.extend_from_slice(args);
        SkillSettings::resolve(SkillOpts::try_parse_from(argv).unwrap())
    }

    fn exec(args: &[&str]) -> Result<ExecSettings, SettingsError> {
        let mut argv = vec!["aurl exec"];
        argv.extend_from_slice(args);
        ExecSettings::resolve(ExecOpts::try_parse_from(argv).unwrap())
    }

    #[test]
    fn exec_takes_the_profile_before_the_command_and_names_the_variable() {
        let s = exec(&["dev", "--non-interactive", "--", "curl", "-s", "https://x"]).unwrap();
        assert_eq!(s.profile, "dev");
        assert_eq!(s.env_name, "AURL_ACCESS_TOKEN");
        assert!(!s.interactive);
        assert_eq!(s.program, "curl");
        assert_eq!(s.args, vec!["-s".to_string(), "https://x".to_string()]);
        let s = exec(&["--env", "MY_TOKEN", "--", "env"]).unwrap();
        assert_eq!(
            (s.profile.as_str(), s.env_name.as_str()),
            ("default", "MY_TOKEN")
        );
        assert!(exec(&["--env", "1BAD", "--", "env"]).is_err());
        assert!(ExecOpts::try_parse_from(["aurl exec", "dev"]).is_err());
    }

    #[test]
    fn skill_install_writes_nothing_without_an_agent() {
        let error = skill(&["install"]).unwrap_err().to_string();
        assert!(error.contains("--agent"), "{}", error);
        assert!(skill(&["path", "--scope", "project"]).is_err());
        assert!(matches!(skill(&["print"]).unwrap().task, SkillTask::Print));
    }

    #[test]
    fn skill_agents_can_be_repeated_or_comma_separated_without_duplicates() {
        let SkillTask::Install { targets, force } = skill(&[
            "install",
            "--agent",
            "claude,cursor",
            "--agent",
            "claude",
            "--scope",
            "project",
            "--force",
        ])
        .unwrap()
        .task
        else {
            panic!("expected install");
        };
        assert!(force);
        assert_eq!(
            targets,
            vec![
                Target {
                    agent: Agent::Claude,
                    scope: Scope::Project
                },
                Target {
                    agent: Agent::Cursor,
                    scope: Scope::Project
                },
            ]
        );
    }

    #[test]
    fn init_maps_every_option() {
        let s = init(&[
            "-p",
            "dev",
            "--client-id",
            "abc",
            "--grant",
            "auth",
            "--scopes",
            "openid email",
            "--redirect",
            "http://localhost:9/cb",
            "--client-secret-env",
            "IDP_SECRET",
            "--timeout",
            "5",
        ])
        .unwrap();
        assert_eq!(s.profile, "dev");
        assert_eq!(s.auth_server, "https://idp.example.com");
        assert_eq!(s.client_id.as_deref(), Some("abc"));
        assert_eq!(s.grant, Some(GrantType::AuthorizationCode));
        assert_eq!(s.scopes.as_deref(), Some("openid email"));
        assert_eq!(s.redirect.as_deref(), Some("http://localhost:9/cb"));
        assert_eq!(s.client_secret, Some(SecretInput::Env("IDP_SECRET".into())));
        assert_eq!(s.timeout, Duration::from_secs(5));
    }

    #[test]
    fn init_defaults_leave_everything_unset() {
        let s = init(&[]).unwrap();
        assert_eq!(s.profile, "default");
        assert_eq!(s.grant, None);
        assert_eq!(s.client_secret, None);
        assert_eq!(
            init(&["--client-secret-stdin"]).unwrap().client_secret,
            Some(SecretInput::Stdin)
        );
    }

    #[test]
    fn init_rejects_bad_values() {
        let message = |args: &[&str]| match init(args) {
            Err(SettingsError::Init(m)) => m,
            other => panic!("expected Init, got {:?}", other),
        };
        assert_eq!(
            init(&["-p", "../x"]).unwrap_err(),
            SettingsError::Profile(ProfileError::InvalidName("../x".to_string()))
        );
        assert!(message(&["--grant", "implicit"]).contains("--grant"));
        assert!(message(&["--client-id", " "]).contains("--client-id"));
        assert!(message(&["--client-secret-env", ""]).contains("--client-secret-env"));
    }
}
