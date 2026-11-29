use std::fmt::Display;
use std::io::IsTerminal;

use log::{info, warn};
use reqwest::Client;
use toml_edit::Value;

use crate::auth_server_store::AuthServerStore;
use crate::discovery::{AuthServerMetadata, DiscoveryError, cross_origin_endpoints, discover};
use crate::oauth2::GrantType;
use crate::preset::FixedServer;
use crate::profile::{Change, ProfileData, ProfileError, ProfileKey, ProfileStore};
use crate::registration::{RegistrationError, RegistrationRequest, register};
use crate::secret::SecretRef;
use crate::settings::{InitSettings, SecretInput};

pub const DEFAULT_REDIRECT: &str = "http://localhost:8080/callback";

#[derive(Debug)]
pub enum InitError {
    Discovery(DiscoveryError),
    Profile(ProfileError),
    Registration(RegistrationError),
    Invalid(String),
}

impl Display for InitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            InitError::Discovery(e) => write!(f, "{}", e),
            InitError::Profile(e) => write!(f, "{}", e),
            InitError::Registration(e) => write!(f, "{}", e),
            InitError::Invalid(s) => write!(f, "{}", s),
        }
    }
}

fn invalid(message: impl Into<String>) -> InitError {
    InitError::Invalid(message.into())
}

#[derive(Debug, PartialEq)]
pub struct Plan {
    pub changes: Vec<Change>,
    pub warnings: Vec<String>,
}

fn list(values: &Option<Vec<String>>) -> String {
    match values {
        Some(values) if !values.is_empty() => values.join(", "),
        _ => "none listed".to_string(),
    }
}

enum GrantChoice {
    Write(GrantType),
    Keep(GrantType),
}

impl GrantChoice {
    fn grant(&self) -> GrantType {
        match self {
            GrantChoice::Write(grant) | GrantChoice::Keep(grant) => *grant,
        }
    }
}

fn warn_without_pkce(grant: GrantType, metadata: &AuthServerMetadata, warnings: &mut Vec<String>) {
    if grant == GrantType::AuthorizationCode && !metadata.supports_pkce_s256() {
        warnings.push(
            "the server does not list S256 in code_challenge_methods_supported, but aurl always uses PKCE (S256); the login may fail"
                .to_string(),
        );
    }
}

fn unsupported_grant(grant: GrantType, metadata: &AuthServerMetadata) -> Option<String> {
    (!metadata.supports_grant(grant.metadata_name())).then(|| {
        format!(
            "the server does not list {} in grant_types_supported (supported: {})",
            grant.as_str(),
            list(&metadata.grant_types_supported)
        )
    })
}

fn choose_grant(
    settings: &InitSettings,
    metadata: &AuthServerMetadata,
    existing: Option<&ProfileData>,
    warnings: &mut Vec<String>,
) -> Result<GrantChoice, InitError> {
    let existing_grant = existing.and_then(|e| e.grant_type.as_deref());
    match (settings.grant, existing_grant) {
        (Some(grant), _) => {
            if let Some(message) = unsupported_grant(grant, metadata) {
                return Err(invalid(message));
            }
            warn_without_pkce(grant, metadata, warnings);
            Ok(GrantChoice::Write(grant))
        }
        (None, Some(raw)) => {
            let grant = GrantType::parse(raw).ok_or_else(|| {
                invalid(format!(
                    "the grant_type `{}` in the profile is not one of {}. Replace it with --grant",
                    raw,
                    GrantType::ALL.map(GrantType::as_str).join(", ")
                ))
            })?;
            if let Some(message) = unsupported_grant(grant, metadata) {
                warnings.push(format!("{}; the profile keeps it", message));
            }
            warn_without_pkce(grant, metadata, warnings);
            Ok(GrantChoice::Keep(grant))
        }
        (None, None) => {
            if metadata.supports_grant("authorization_code") && metadata.supports_pkce_s256() {
                Ok(GrantChoice::Write(GrantType::AuthorizationCode))
            } else {
                Err(invalid(format!(
                    "the server does not list authorization_code with PKCE (S256), so aurl can not choose a grant. Supported grant types: {}. Choose one with --grant",
                    list(&metadata.grant_types_supported)
                )))
            }
        }
    }
}

fn with_default_scopes(settings: &InitSettings, existing: Option<&ProfileData>) -> InitSettings {
    let default = settings.fixed.as_ref().map(|server| server.default_scopes);
    let has_scopes = settings.scopes.is_some() || existing.is_some_and(|e| e.scopes.is_some());
    match default {
        Some(scopes) if !has_scopes => InitSettings {
            scopes: Some(scopes.to_string()),
            ..settings.clone()
        },
        _ => settings.clone(),
    }
}

pub fn registration_request(
    settings: &InitSettings,
    metadata: &AuthServerMetadata,
    existing: Option<&ProfileData>,
) -> Result<RegistrationRequest, InitError> {
    if existing.is_some_and(|e| e.client_id.is_some()) {
        return Err(invalid(
            "the profile already has a client_id; --register would leave the registered client unused. Remove client_id from the profile first",
        ));
    }
    let grant = choose_grant(settings, metadata, existing, &mut Vec::new())?.grant();
    let redirect = (grant == GrantType::AuthorizationCode).then(|| {
        settings
            .redirect
            .clone()
            .or_else(|| existing.and_then(|e| e.redirect.clone()))
            .unwrap_or_else(|| DEFAULT_REDIRECT.to_string())
    });
    Ok(RegistrationRequest {
        grant_type: grant.metadata_name(),
        redirect_uri: redirect,
        scope: settings
            .scopes
            .clone()
            .or_else(|| existing.and_then(|e| e.scopes.clone())),
        confidential: matches!(grant, GrantType::ClientCredentials | GrantType::Password),
    })
}

pub fn plan(
    settings: &InitSettings,
    metadata: &AuthServerMetadata,
    existing: Option<&ProfileData>,
    client_secret: Option<SecretRef>,
) -> Result<Plan, InitError> {
    let mut warnings = Vec::new();
    let choice = choose_grant(settings, metadata, existing, &mut warnings)?;
    let grant = choice.grant();

    if metadata.token_endpoint.is_none() {
        return Err(invalid("the metadata has no token_endpoint"));
    }
    if grant == GrantType::AuthorizationCode && metadata.authorization_endpoint.is_none() {
        return Err(invalid("the metadata has no authorization_endpoint"));
    }
    if grant == GrantType::DeviceCode && metadata.device_authorization_endpoint.is_none() {
        return Err(invalid(
            "the metadata has no device_authorization_endpoint, so the device_code grant can not be used",
        ));
    }

    let had = |value: fn(&ProfileData) -> bool| existing.is_some_and(value);
    let mut changes = match &settings.fixed {
        Some(server) => vec![
            Change::set(
                ProfileKey::AuthServerAuthEndpoint,
                server.authorization_endpoint,
            ),
            Change::set(ProfileKey::AuthServerTokenEndpoint, server.token_endpoint),
            Change::set(ProfileKey::AuthServerDeviceEndpoint, server.device_endpoint),
        ],
        None => vec![Change::set(
            ProfileKey::AuthServer,
            settings.auth_server.clone(),
        )],
    };
    if let GrantChoice::Write(grant) = choice {
        changes.push(Change::set(ProfileKey::GrantType, grant.as_str()));
    }

    match (&settings.client_id, had(|e| e.client_id.is_some())) {
        (Some(id), _) => changes.push(Change::set(ProfileKey::ClientId, id.clone())),
        (None, true) => {}
        (None, false) => {
            let how = match &metadata.registration_endpoint {
                Some(url) => format!(
                    "The server supports dynamic client registration ({}): add --register to register a client, or pass the id of a client you registered.",
                    url
                ),
                None => {
                    "Register a client at the authorization server and pass its id.".to_string()
                }
            };
            return Err(invalid(format!(
                "--client-id is required for a new profile. {}",
                how
            )));
        }
    }

    let creating = existing.is_none();
    if let Some(secret) = client_secret {
        if matches!(secret, SecretRef::Literal(_)) {
            warnings.push(
                "the client secret is stored in plain text in the profile (readable only by you). To keep it out of the file, use --client-secret-env NAME"
                    .to_string(),
            );
        }
        changes.push(Change::set_secret(ProfileKey::ClientSecret, secret));
    } else if creating && grant == GrantType::ClientCredentials {
        warnings.push(
            "the client_credentials grant usually needs a client secret (--client-secret-env NAME)"
                .to_string(),
        );
    }

    if grant == GrantType::Password {
        match (&settings.username, had(|e| e.username.is_some())) {
            (Some(name), _) => changes.push(Change::set(ProfileKey::Username, name.clone())),
            (None, true) => {}
            (None, false) => return Err(invalid("--username is required for the password grant")),
        }
        match (&settings.password_env, had(|e| e.password.is_some())) {
            (Some(name), _) => changes.push(Change::set_secret(
                ProfileKey::Password,
                SecretRef::Env(name.clone()),
            )),
            (None, true) => {}
            (None, false) => {
                return Err(invalid(
                    "--password-env is required for the password grant (aurl does not take the password on the command line)",
                ));
            }
        }
    } else if settings.username.is_some() || settings.password_env.is_some() {
        warnings.push(
            "--username and --password-env are only used with the password grant; ignored"
                .to_string(),
        );
    }

    match (&settings.scopes, had(|e| e.scopes.is_some())) {
        (Some(scopes), _) => changes.push(Change::set(ProfileKey::Scopes, scopes.clone())),
        (None, true) => {}
        (None, false) if metadata.supports_scope("openid") => {
            changes.push(Change::set(ProfileKey::Scopes, "openid"))
        }
        (None, false) => {
            return Err(invalid(
                "--scopes is required: the server does not list openid in scopes_supported",
            ));
        }
    }

    if grant == GrantType::AuthorizationCode {
        match (&settings.redirect, had(|e| e.redirect.is_some())) {
            (Some(url), _) => changes.push(Change::set(ProfileKey::Redirect, url.clone())),
            (None, true) => {}
            (None, false) => changes.push(Change::set(ProfileKey::Redirect, DEFAULT_REDIRECT)),
        }
    } else if settings.redirect.is_some() {
        warnings
            .push("--redirect is only used with the authorization_code grant; ignored".to_string());
    }

    if metadata.token_endpoint_auth_methods_supported.is_some()
        && !metadata.supports_token_auth_method("client_secret_basic")
    {
        warnings.push(format!(
            "aurl authenticates the client with HTTP Basic (client_secret_basic), but the server lists: {}",
            list(&metadata.token_endpoint_auth_methods_supported)
        ));
    }
    if let Some(old) = existing
        .and_then(|e| e.auth_server.as_deref())
        .filter(|old| settings.fixed.is_none() && *old != settings.auth_server)
    {
        warnings.push(format!(
            "the profile used the authorization server {}; its client_id and client_secret are kept and will now be sent to {}, and aurl will request a new token for this profile",
            old, settings.auth_server
        ));
    }
    if settings.fixed.is_none()
        && had(|e| e.auth_server_token_endpoint.is_some() || e.auth_server_auth_endpoint.is_some())
    {
        warnings.push(
            "the profile sets auth_server_token_endpoint or auth_server_auth_endpoint explicitly; they take precedence over the server's metadata. Remove them to follow the server"
                .to_string(),
        );
    }
    for endpoint in cross_origin_endpoints(metadata, &settings.auth_server) {
        warnings.push(format!(
            "{} is not on the same origin as the authorization server",
            endpoint
        ));
    }

    Ok(Plan { changes, warnings })
}

pub struct Stores<'a> {
    pub profiles: &'a ProfileStore,
    pub auth_servers: &'a AuthServerStore,
}

pub fn read_secret_from_stdin() -> Result<String, String> {
    if std::io::stdin().is_terminal() {
        info!("Type the client secret and press Enter (what you type is shown on the screen).");
    }
    let mut line = String::new();
    std::io::stdin()
        .read_line(&mut line)
        .map_err(|e| format!("can not read the secret from stdin: {}", e))?;
    let secret = line.trim_end_matches(['\r', '\n']);
    if secret.is_empty() {
        return Err("the secret read from stdin is empty".to_string());
    }
    Ok(secret.to_string())
}

fn fixed_metadata(server: &FixedServer) -> AuthServerMetadata {
    let own = |values: &[&str]| Some(values.iter().map(|v| v.to_string()).collect());
    AuthServerMetadata {
        issuer: server.url.to_string(),
        authorization_endpoint: Some(server.authorization_endpoint.to_string()),
        device_authorization_endpoint: Some(server.device_endpoint.to_string()),
        token_endpoint: Some(server.token_endpoint.to_string()),
        registration_endpoint: None,
        grant_types_supported: own(&[
            GrantType::AuthorizationCode.metadata_name(),
            GrantType::DeviceCode.metadata_name(),
        ]),
        code_challenge_methods_supported: own(&["S256"]),
        scopes_supported: None,
        token_endpoint_auth_methods_supported: None,
    }
}

pub async fn run(
    settings: &InitSettings,
    client: &Client,
    stores: &Stores<'_>,
    read_stdin: impl FnOnce() -> Result<String, String>,
) -> Result<String, InitError> {
    let metadata = match &settings.fixed {
        Some(server) => fixed_metadata(server),
        None => discover(client, &settings.auth_server, settings.timeout)
            .await
            .map_err(InitError::Discovery)?,
    };
    let existing = stores
        .profiles
        .read(&settings.profile)
        .map_err(InitError::Profile)?;
    let settings = &with_default_scopes(settings, existing.as_ref());
    let client_secret = match &settings.client_secret {
        Some(SecretInput::Env(name)) => Some(SecretRef::Env(name.clone())),
        Some(SecretInput::Stdin) => Some(SecretRef::Literal(
            read_stdin().map_err(InitError::Invalid)?,
        )),
        None => None,
    };
    let (settings, client_secret) = if settings.register {
        let endpoint = metadata.registration_endpoint.as_deref().ok_or_else(|| {
            invalid("--register needs a server that publishes a registration_endpoint, and this one does not")
        })?;
        let request = registration_request(settings, &metadata, existing.as_ref())?;
        let with_id = |client_id: &str| InitSettings {
            client_id: Some(client_id.to_string()),
            ..settings.clone()
        };
        plan(&with_id("unregistered"), &metadata, existing.as_ref(), None)?;
        let registered = register(client, endpoint, &request, settings.timeout)
            .await
            .map_err(InitError::Registration)?;
        info!("Registered the client {}", registered.client_id);
        (
            with_id(&registered.client_id),
            registered.client_secret.map(SecretRef::Literal),
        )
    } else {
        (settings.clone(), client_secret)
    };
    let settings = &settings;
    let plan = plan(settings, &metadata, existing.as_ref(), client_secret)?;
    for warning in &plan.warnings {
        warn!("{}", warning);
    }

    if settings.fixed.is_none()
        && let Err(e) = stores.auth_servers.save(&settings.auth_server, &metadata)
    {
        warn!(
            "can not cache the metadata (it will be fetched again when needed): {}",
            e
        );
    }
    let created = existing.is_none();
    if created {
        let header = match &settings.fixed {
            Some(server) => format!("Created by `aurl init` for {}.", server.url),
            None => format!(
                "Created by `aurl init --auth-server {}`.",
                settings.auth_server
            ),
        };
        stores
            .profiles
            .create(&settings.profile, &header, &plan.changes)
    } else {
        stores.profiles.update(&settings.profile, &plan.changes)
    }
    .map_err(InitError::Profile)?;

    let data = stores
        .profiles
        .require(&settings.profile)
        .map_err(InitError::Profile)?;
    info!("Try it: aurl -p {} <URL>", settings.profile);
    Ok(describe(&settings.profile, created, &data))
}

fn quote(value: &str) -> String {
    Value::from(value).to_string().trim().to_string()
}

fn describe_secret(secret: &SecretRef) -> String {
    match secret {
        SecretRef::Literal(_) => quote("***"),
        SecretRef::Env(name) => format!("{{ env = {} }}", quote(name)),
        SecretRef::Command(line) => {
            let args = line.args().iter().map(|_| quote("***"));
            let words: Vec<String> = std::iter::once(quote(line.program())).chain(args).collect();
            format!("{{ cmd = [{}] }}", words.join(", "))
        }
    }
}

fn describe(name: &str, created: bool, data: &ProfileData) -> String {
    let mut lines = vec![format!(
        "# profile: {} ({})",
        name,
        if created { "created" } else { "updated" }
    )];
    let mut add = |key: &str, value: Option<String>| {
        if let Some(value) = value {
            lines.push(format!("{} = {}", key, value));
        }
    };
    let text = |v: &Option<String>| v.as_deref().map(quote);
    add(ProfileKey::AuthServer.as_str(), text(&data.auth_server));
    add(ProfileKey::GrantType.as_str(), text(&data.grant_type));
    add(ProfileKey::ClientId.as_str(), text(&data.client_id));
    add(
        ProfileKey::ClientSecret.as_str(),
        data.client_secret.as_ref().map(describe_secret),
    );
    add(ProfileKey::Username.as_str(), text(&data.username));
    add(
        ProfileKey::Password.as_str(),
        data.password.as_ref().map(describe_secret),
    );
    add(ProfileKey::Scopes.as_str(), text(&data.scopes));
    add(ProfileKey::Redirect.as_str(), text(&data.redirect));
    add(
        ProfileKey::AuthServerAuthEndpoint.as_str(),
        text(&data.auth_server_auth_endpoint),
    );
    add(
        ProfileKey::AuthServerTokenEndpoint.as_str(),
        text(&data.auth_server_token_endpoint),
    );
    add(
        ProfileKey::AuthServerDeviceEndpoint.as_str(),
        text(&data.auth_server_device_endpoint),
    );
    lines.join("\n")
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::test_support::{TempDir, bind, client, serve};
    use std::time::Duration;

    fn settings() -> InitSettings {
        InitSettings {
            profile: "dev".to_string(),
            auth_server: "https://idp.example.com".to_string(),
            fixed: None,
            client_id: Some("abc".to_string()),
            register: false,
            grant: None,
            scopes: None,
            redirect: None,
            client_secret: None,
            username: None,
            password_env: None,
            timeout: Duration::from_secs(5),
        }
    }

    fn metadata() -> AuthServerMetadata {
        AuthServerMetadata {
            issuer: "https://idp.example.com".to_string(),
            authorization_endpoint: Some("https://idp.example.com/authorize".to_string()),
            device_authorization_endpoint: None,
            token_endpoint: Some("https://idp.example.com/token".to_string()),
            registration_endpoint: None,
            grant_types_supported: Some(vec![
                "authorization_code".to_string(),
                "client_credentials".to_string(),
                "password".to_string(),
            ]),
            code_challenge_methods_supported: Some(vec!["S256".to_string()]),
            scopes_supported: Some(vec!["openid".to_string()]),
            token_endpoint_auth_methods_supported: None,
        }
    }

    fn plan_ok(s: &InitSettings, m: &AuthServerMetadata, e: Option<&ProfileData>) -> Plan {
        plan(s, m, e, None).unwrap()
    }

    fn plan_err(s: &InitSettings, m: &AuthServerMetadata, e: Option<&ProfileData>) -> String {
        plan(s, m, e, None).unwrap_err().to_string()
    }

    #[test]
    fn a_new_profile_gets_authorization_code_with_defaults_and_no_endpoints() {
        let p = plan_ok(&settings(), &metadata(), None);
        assert_eq!(
            p.changes,
            vec![
                Change::set(ProfileKey::AuthServer, "https://idp.example.com"),
                Change::set(ProfileKey::GrantType, "authorization_code"),
                Change::set(ProfileKey::ClientId, "abc"),
                Change::set(ProfileKey::Scopes, "openid"),
                Change::set(ProfileKey::Redirect, DEFAULT_REDIRECT),
            ]
        );
        assert!(p.warnings.is_empty(), "{:?}", p.warnings);
    }

    #[test]
    fn a_new_profile_requires_a_client_id_and_mentions_dynamic_registration() {
        let mut s = settings();
        s.client_id = None;
        assert!(plan_err(&s, &metadata(), None).contains("--client-id is required"));
        let mut m = metadata();
        m.registration_endpoint = Some("https://idp.example.com/register".to_string());
        assert!(plan_err(&s, &m, None).contains("dynamic client registration"));
    }

    #[test]
    fn automatic_grant_selection_needs_authorization_code_with_pkce() {
        let mut m = metadata();
        m.code_challenge_methods_supported = None;
        let message = plan_err(&settings(), &m, None);
        assert!(message.contains("PKCE") && message.contains("--grant"));

        let mut s = settings();
        s.grant = Some(GrantType::AuthorizationCode);
        let p = plan_ok(&s, &m, None);
        assert!(p.warnings.iter().any(|w| w.contains("S256")));
    }

    #[test]
    fn an_explicit_grant_must_be_supported_by_the_server() {
        let mut m = metadata();
        m.grant_types_supported = Some(vec!["authorization_code".to_string()]);
        let mut s = settings();
        s.grant = Some(GrantType::ClientCredentials);
        let message = plan_err(&s, &m, None);
        assert!(message.contains("client_credentials") && message.contains("authorization_code"));
    }

    #[test]
    fn client_credentials_needs_no_redirect_and_warns_without_a_secret() {
        let mut s = settings();
        s.grant = Some(GrantType::ClientCredentials);
        s.redirect = Some("http://localhost/cb".to_string());
        let p = plan_ok(&s, &metadata(), None);
        assert!(!p.changes.iter().any(|c| c.key == ProfileKey::Redirect));
        assert!(p.warnings.iter().any(|w| w.contains("client secret")));
        assert!(p.warnings.iter().any(|w| w.contains("--redirect")));
    }

    #[test]
    fn the_password_grant_requires_a_username_and_a_password_reference() {
        let mut s = settings();
        s.grant = Some(GrantType::Password);
        assert!(plan_err(&s, &metadata(), None).contains("--username"));
        s.username = Some("u".to_string());
        assert!(plan_err(&s, &metadata(), None).contains("--password-env"));
        s.password_env = Some("PW".to_string());
        let p = plan_ok(&s, &metadata(), None);
        assert!(p.changes.contains(&Change::set_secret(
            ProfileKey::Password,
            SecretRef::Env("PW".to_string())
        )));
    }

    #[test]
    fn a_literal_secret_is_written_with_a_plain_text_warning_and_a_reference_is_not() {
        let literal = plan(
            &settings(),
            &metadata(),
            None,
            Some(SecretRef::Literal("s".into())),
        )
        .unwrap();
        assert!(literal.warnings.iter().any(|w| w.contains("plain text")));
        assert!(literal.changes.contains(&Change::set_secret(
            ProfileKey::ClientSecret,
            SecretRef::Literal("s".into())
        )));

        let reference = plan(
            &settings(),
            &metadata(),
            None,
            Some(SecretRef::Env("X".into())),
        )
        .unwrap();
        assert!(reference.warnings.is_empty());
        assert!(reference.changes.contains(&Change::set_secret(
            ProfileKey::ClientSecret,
            SecretRef::Env("X".into())
        )));
    }

    fn existing_with_grant(grant: &str) -> ProfileData {
        ProfileData::parse(&format!(
            "grant_type = \"{}\"\nclient_id = \"keep\"\nscopes = \"s\"\nredirect = \"r\"\n",
            grant
        ))
        .unwrap()
    }

    fn rerun_settings() -> InitSettings {
        let mut s = settings();
        s.client_id = None;
        s
    }

    #[test]
    fn an_inherited_grant_the_server_does_not_list_is_a_warning_and_is_kept() {
        let mut m = metadata();
        m.grant_types_supported = Some(vec!["authorization_code".to_string()]);
        let p = plan_ok(
            &rerun_settings(),
            &m,
            Some(&existing_with_grant("client_credentials")),
        );
        assert!(
            p.warnings
                .iter()
                .any(|w| w.contains("client_credentials") && w.contains("keeps it"))
        );
        assert!(!p.changes.iter().any(|c| c.key == ProfileKey::GrantType));
    }

    #[test]
    fn an_inherited_authorization_code_grant_without_pkce_is_a_warning() {
        let mut m = metadata();
        m.code_challenge_methods_supported = None;
        let p = plan_ok(
            &rerun_settings(),
            &m,
            Some(&existing_with_grant("authorization_code")),
        );
        assert!(p.warnings.iter().any(|w| w.contains("S256")));
    }

    #[test]
    fn an_inherited_grant_written_as_an_alias_is_accepted_without_warnings() {
        let p = plan_ok(
            &rerun_settings(),
            &metadata(),
            Some(&existing_with_grant("auth")),
        );
        assert!(p.warnings.is_empty(), "{:?}", p.warnings);
        assert!(!p.changes.iter().any(|c| c.key == ProfileKey::GrantType));
    }

    #[test]
    fn an_unreadable_grant_type_in_the_profile_is_an_error_unless_replaced() {
        let existing = existing_with_grant("implicit");
        let message = plan_err(&rerun_settings(), &metadata(), Some(&existing));
        assert!(message.contains("`implicit`") && message.contains("--grant"));

        let mut replace = rerun_settings();
        replace.grant = Some(GrantType::AuthorizationCode);
        let p = plan_ok(&replace, &metadata(), Some(&existing));
        assert!(
            p.changes
                .contains(&Change::set(ProfileKey::GrantType, "authorization_code"))
        );
    }

    #[test]
    fn plan_takes_the_client_secret_only_from_its_argument() {
        let mut s = settings();
        s.client_secret = Some(SecretInput::Env("FROM_SETTINGS".to_string()));
        let p = plan_ok(&s, &metadata(), None);
        assert!(!p.changes.iter().any(|c| c.key == ProfileKey::ClientSecret));
    }

    #[test]
    fn pointing_an_existing_profile_at_another_server_warns_that_credentials_are_kept() {
        let existing = ProfileData::parse(
            "auth_server = \"https://old.example.com\"\ngrant_type = \"client_credentials\"\nclient_id = \"a\"\nscopes = \"s\"\n",
        )
        .unwrap();
        let mut s = settings();
        s.client_id = None;
        let p = plan_ok(&s, &metadata(), Some(&existing));
        assert!(
            p.warnings
                .iter()
                .any(|w| w.contains("old.example.com") && w.contains("kept"))
        );
        s.auth_server = "https://old.example.com".to_string();
        let mut m = metadata();
        m.issuer = "https://old.example.com".to_string();
        assert!(
            !plan_ok(&s, &m, Some(&existing))
                .warnings
                .iter()
                .any(|w| w.contains("kept"))
        );
    }

    #[test]
    fn rerunning_on_an_existing_profile_changes_only_what_is_given() {
        let existing = ProfileData::parse(
            "grant_type = \"client_credentials\"\nclient_id = \"keep\"\nscopes = \"read\"\n",
        )
        .unwrap();
        let mut s = settings();
        s.client_id = None;
        let p = plan_ok(&s, &metadata(), Some(&existing));
        assert_eq!(
            p.changes,
            vec![Change::set(
                ProfileKey::AuthServer,
                "https://idp.example.com"
            )]
        );

        s.scopes = Some("write".to_string());
        let p = plan_ok(&s, &metadata(), Some(&existing));
        assert_eq!(
            p.changes,
            vec![
                Change::set(ProfileKey::AuthServer, "https://idp.example.com"),
                Change::set(ProfileKey::Scopes, "write"),
            ]
        );
    }

    #[test]
    fn explicit_endpoints_in_the_profile_and_cross_origin_endpoints_produce_warnings() {
        let existing = ProfileData::parse(
            "grant_type = \"authorization_code\"\nclient_id = \"a\"\nscopes = \"s\"\nredirect = \"r\"\nauth_server_token_endpoint = \"https://own/token\"\n",
        )
        .unwrap();
        let mut m = metadata();
        m.token_endpoint = Some("https://oauth2.other.example.net/token".to_string());
        let mut s = settings();
        s.client_id = None;
        let p = plan_ok(&s, &m, Some(&existing));
        assert!(p.warnings.iter().any(|w| w.contains("take precedence")));
        assert!(p.warnings.iter().any(|w| w.contains("same origin")));
    }

    #[test]
    fn scopes_are_required_when_the_server_does_not_list_openid() {
        let mut m = metadata();
        m.scopes_supported = None;
        assert!(plan_err(&settings(), &m, None).contains("--scopes"));
    }

    #[test]
    fn missing_endpoints_in_the_metadata_are_errors() {
        let mut m = metadata();
        m.token_endpoint = None;
        assert!(plan_err(&settings(), &m, None).contains("token_endpoint"));
        let mut m = metadata();
        m.authorization_endpoint = None;
        assert!(plan_err(&settings(), &m, None).contains("authorization_endpoint"));
    }

    #[test]
    fn the_basic_auth_mismatch_is_reported_only_when_the_server_lists_methods() {
        let mut m = metadata();
        assert!(plan_ok(&settings(), &m, None).warnings.is_empty());
        m.token_endpoint_auth_methods_supported = Some(vec!["private_key_jwt".to_string()]);
        let p = plan_ok(&settings(), &m, None);
        assert!(p.warnings.iter().any(|w| w.contains("private_key_jwt")));
    }

    #[test]
    fn describe_never_prints_a_literal_secret() {
        let data = ProfileData::parse(
            "client_id = \"abc\"\nclient_secret = \"s3cret\"\npassword = { env = \"PW\" }\n",
        )
        .unwrap();
        let text = describe("dev", true, &data);
        assert!(!text.contains("s3cret"));
        assert!(text.contains("client_secret = \"***\""));
        assert!(text.contains("password = { env = \"PW\" }"));
        assert!(text.starts_with("# profile: dev (created)"));
    }

    fn mock_metadata(base: &str) -> String {
        let mut m = metadata();
        m.issuer = base.to_string();
        m.authorization_endpoint = Some(format!("{}/authorize", base));
        m.token_endpoint = Some(format!("{}/token", base));
        serde_json::to_string(&m).unwrap()
    }

    fn registering_server(register_status: u16) -> (String, crate::test_support::ReceivedRequests) {
        let (listener, base) = bind();
        let mut m = metadata();
        m.issuer = base.clone();
        m.authorization_endpoint = Some(format!("{}/authorize", base));
        m.token_endpoint = Some(format!("{}/token", base));
        m.registration_endpoint = Some(format!("{}/register", base));
        let document = serde_json::to_string(&m).unwrap();
        let received = crate::test_support::serve_with(listener, move |request| {
            if request.starts_with("POST /register") {
                crate::test_support::Reply::with_status(
                    register_status,
                    r#"{"client_id":"issued-id","client_secret":"SECRET-issued"}"#,
                )
            } else {
                crate::test_support::Reply::ok(&document)
            }
        });
        (base, received)
    }

    #[tokio::test]
    async fn register_writes_the_issued_client_and_hides_its_secret() {
        let dirs = TempDir::new("register");
        let profiles = ProfileStore::new(dirs.path().join("profiles"));
        let auth_servers = AuthServerStore::new(dirs.path().join("auth_servers"));
        let stores = Stores {
            profiles: &profiles,
            auth_servers: &auth_servers,
        };
        let (base, received) = registering_server(201);
        let mut s = settings();
        s.auth_server = base;
        s.client_id = None;
        s.register = true;
        let out = run(&s, &client(), &stores, || Err("unused".to_string()))
            .await
            .unwrap();
        assert!(!out.contains("SECRET-issued"), "{}", out);
        let data = profiles.read("dev").unwrap().unwrap();
        assert_eq!(data.client_id.as_deref(), Some("issued-id"));
        assert_eq!(
            data.client_secret,
            Some(SecretRef::Literal("SECRET-issued".to_string()))
        );
        let registrations = received
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.starts_with("POST /register"))
            .count();
        assert_eq!(registrations, 1);

        let again = run(&s, &client(), &stores, || Err("unused".to_string()))
            .await
            .unwrap_err()
            .to_string();
        assert!(again.contains("already has a client_id"), "{}", again);
        let registrations = received
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.starts_with("POST /register"))
            .count();
        assert_eq!(registrations, 1, "no second client is registered");
    }

    #[tokio::test]
    async fn a_refused_registration_writes_no_profile() {
        let dirs = TempDir::new("register-refused");
        let profiles = ProfileStore::new(dirs.path().join("profiles"));
        let auth_servers = AuthServerStore::new(dirs.path().join("auth_servers"));
        let stores = Stores {
            profiles: &profiles,
            auth_servers: &auth_servers,
        };
        let (base, _) = registering_server(400);
        let mut s = settings();
        s.auth_server = base;
        s.client_id = None;
        s.register = true;
        let error = run(&s, &client(), &stores, || Err("unused".to_string()))
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains("Could not register"), "{}", error);
        assert_eq!(profiles.read("dev").unwrap(), None);
    }

    fn github_settings() -> InitSettings {
        let Ok(crate::preset::PresetTarget::Fixed(server)) =
            crate::preset::Preset::GitHub.target(&crate::preset::PresetArgs::default())
        else {
            panic!("github is a fixed server");
        };
        InitSettings {
            auth_server: server.url.to_string(),
            fixed: Some(server),
            ..settings()
        }
    }

    #[tokio::test]
    async fn a_fixed_server_writes_its_endpoints_without_any_request_or_cache() {
        let dirs = TempDir::new("fixed");
        let profiles = ProfileStore::new(dirs.path().join("profiles"));
        let auth_servers = AuthServerStore::new(dirs.path().join("auth_servers"));
        let stores = Stores {
            profiles: &profiles,
            auth_servers: &auth_servers,
        };
        let mut s = github_settings();
        s.grant = Some(GrantType::DeviceCode);
        let unreachable = reqwest::Client::builder()
            .proxy(reqwest::Proxy::all("http://127.0.0.1:9").unwrap())
            .build()
            .unwrap();
        run(&s, &unreachable, &stores, || Err("unused".to_string()))
            .await
            .unwrap();
        let data = profiles.read("dev").unwrap().unwrap();
        assert_eq!(data.auth_server, None);
        assert_eq!(data.grant_type.as_deref(), Some("device_code"));
        assert_eq!(data.scopes.as_deref(), Some("read:user"));
        assert_eq!(
            data.auth_server_device_endpoint.as_deref(),
            Some("https://github.com/login/device/code")
        );
        assert_eq!(
            data.auth_server_token_endpoint.as_deref(),
            Some("https://github.com/login/oauth/access_token")
        );
        assert!(auth_servers.load("https://github.com").is_none());
    }

    #[test]
    fn a_fixed_server_refuses_a_grant_it_does_not_have() {
        let mut s = github_settings();
        s.grant = Some(GrantType::ClientCredentials);
        let error = plan_err(&s, &fixed_metadata(s.fixed.as_ref().unwrap()), None);
        assert!(error.contains("client_credentials"), "{}", error);
    }

    #[test]
    fn the_registration_request_follows_the_grant() {
        let mut s = settings();
        s.client_id = None;
        s.register = true;
        let request = registration_request(&s, &metadata(), None).unwrap();
        assert_eq!(request.grant_type, "authorization_code");
        assert_eq!(request.redirect_uri.as_deref(), Some(DEFAULT_REDIRECT));
        assert!(!request.confidential);
        s.grant = Some(GrantType::ClientCredentials);
        let request = registration_request(&s, &metadata(), None).unwrap();
        assert_eq!(request.grant_type, "client_credentials");
        assert_eq!(request.redirect_uri, None);
        assert!(request.confidential);
    }

    #[tokio::test]
    async fn init_creates_a_profile_and_the_cache_then_a_rerun_updates_only_the_given_keys() {
        let dirs = TempDir::new("flow");
        let profiles = ProfileStore::new(dirs.path().join("profiles"));
        let auth_servers = AuthServerStore::new(dirs.path().join("auth_servers"));
        let stores = Stores {
            profiles: &profiles,
            auth_servers: &auth_servers,
        };
        let (listener, base) = bind();
        serve(
            listener,
            vec![(
                "/.well-known/oauth-authorization-server".into(),
                200,
                mock_metadata(&base),
            )],
        );

        let mut s = settings();
        s.auth_server = base.clone();
        s.client_secret = Some(SecretInput::Env("IDP_SECRET".to_string()));
        let out = run(&s, &client(), &stores, || Err("unused".to_string()))
            .await
            .unwrap();
        assert!(out.starts_with("# profile: dev (created)"));
        assert!(out.contains("client_secret = { env = \"IDP_SECRET\" }"));
        assert!(!out.contains("token_endpoint"));

        let data = profiles.read("dev").unwrap().unwrap();
        assert_eq!(data.auth_server.as_deref(), Some(base.as_str()));
        assert_eq!(data.client_id.as_deref(), Some("abc"));
        assert_eq!(data.auth_server_token_endpoint, None);
        let cached = auth_servers.load(&base).unwrap();
        assert_eq!(cached.token_endpoint, Some(format!("{}/token", base)));

        let mut again = settings();
        again.auth_server = base.clone();
        again.client_id = None;
        again.scopes = Some("openid email".to_string());
        let out = run(&again, &client(), &stores, || Err("unused".to_string()))
            .await
            .unwrap();
        assert!(out.starts_with("# profile: dev (updated)"));
        let data = profiles.read("dev").unwrap().unwrap();
        assert_eq!(data.client_id.as_deref(), Some("abc"));
        assert_eq!(data.scopes.as_deref(), Some("openid email"));
        assert_eq!(
            data.client_secret,
            Some(SecretRef::Env("IDP_SECRET".to_string()))
        );
        let text = std::fs::read_to_string(dirs.path().join("profiles/dev.toml")).unwrap();
        assert!(text.starts_with("# Created by `aurl init --auth-server"));
    }

    #[tokio::test]
    async fn init_reads_the_secret_from_stdin_only_when_asked_and_writes_nothing_on_failure() {
        let dirs = TempDir::new("stdin");
        let profiles = ProfileStore::new(dirs.path().join("profiles"));
        let auth_servers = AuthServerStore::new(dirs.path().join("auth_servers"));
        let stores = Stores {
            profiles: &profiles,
            auth_servers: &auth_servers,
        };
        let (listener, base) = bind();
        serve(
            listener,
            vec![(
                "/.well-known/oauth-authorization-server".into(),
                200,
                mock_metadata(&base),
            )],
        );
        let mut s = settings();
        s.auth_server = base.clone();
        s.client_secret = Some(SecretInput::Stdin);

        let failed = run(&s, &client(), &stores, || Err("stdin is empty".to_string())).await;
        assert!(failed.is_err());
        assert_eq!(profiles.read("dev").unwrap(), None);

        let out = run(&s, &client(), &stores, || Ok("s3cret".to_string()))
            .await
            .unwrap();
        assert!(!out.contains("s3cret"));
        assert_eq!(
            profiles.read("dev").unwrap().unwrap().client_secret,
            Some(SecretRef::Literal("s3cret".to_string()))
        );
    }

    #[tokio::test]
    async fn init_fails_without_touching_the_disk_when_the_server_has_no_metadata() {
        let dirs = TempDir::new("nometadata");
        let profiles = ProfileStore::new(dirs.path().join("profiles"));
        let auth_servers = AuthServerStore::new(dirs.path().join("auth_servers"));
        let stores = Stores {
            profiles: &profiles,
            auth_servers: &auth_servers,
        };
        let (listener, base) = bind();
        serve(listener, vec![]);
        let mut s = settings();
        s.auth_server = base;
        let err = run(&s, &client(), &stores, || Err("unused".to_string()))
            .await
            .unwrap_err();
        assert!(matches!(err, InitError::Discovery(_)));
        assert!(!dirs.path().exists());
    }
}
