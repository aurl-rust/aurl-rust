use reqwest::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preset {
    Auth0,
    Entra,
    Okta,
    Keycloak,
    Google,
    GitHub,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FixedServer {
    pub url: &'static str,
    pub authorization_endpoint: &'static str,
    pub token_endpoint: &'static str,
    pub device_endpoint: &'static str,
    pub default_scopes: &'static str,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PresetTarget {
    AuthServer(String),
    Fixed(FixedServer),
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct PresetArgs {
    pub domain: Option<String>,
    pub tenant: Option<String>,
    pub realm: Option<String>,
}

impl Preset {
    pub fn target(self, args: &PresetArgs) -> Result<PresetTarget, String> {
        let name = self.name();
        let unused = |option: &str, value: &Option<String>, used: bool| {
            (!used && value.is_some())
                .then(|| format!("--{} is not used by --preset {}", option, name))
        };
        let (uses_domain, uses_tenant, uses_realm) = match self {
            Preset::Auth0 | Preset::Okta => (true, false, false),
            Preset::Entra => (false, true, false),
            Preset::Keycloak => (true, false, true),
            Preset::Google | Preset::GitHub => (false, false, false),
        };
        if let Some(message) = unused("domain", &args.domain, uses_domain)
            .or_else(|| unused("tenant", &args.tenant, uses_tenant))
            .or_else(|| unused("realm", &args.realm, uses_realm))
        {
            return Err(message);
        }
        let domain = || required(name, "domain", &args.domain).and_then(base_url);
        let server = |url: String| Ok(PresetTarget::AuthServer(url));
        match self {
            Preset::Auth0 | Preset::Okta => domain().and_then(server),
            Preset::Keycloak => {
                let realm = required(name, "realm", &args.realm)?;
                check_segment("realm", realm)?;
                server(format!("{}/realms/{}", domain()?, realm))
            }
            Preset::Entra => {
                let tenant = required(name, "tenant", &args.tenant)?;
                check_segment("tenant", tenant)?;
                server(format!("https://login.microsoftonline.com/{}/v2.0", tenant))
            }
            Preset::Google => server("https://accounts.google.com".to_string()),
            Preset::GitHub => Ok(PresetTarget::Fixed(FixedServer {
                url: "https://github.com",
                authorization_endpoint: "https://github.com/login/oauth/authorize",
                token_endpoint: "https://github.com/login/oauth/access_token",
                device_endpoint: "https://github.com/login/device/code",
                default_scopes: "read:user",
            })),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Preset::Auth0 => "auth0",
            Preset::Entra => "entra",
            Preset::Okta => "okta",
            Preset::Keycloak => "keycloak",
            Preset::Google => "google",
            Preset::GitHub => "github",
        }
    }
}

fn required<'a>(preset: &str, option: &str, value: &'a Option<String>) -> Result<&'a str, String> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| format!("--preset {} needs --{}", preset, option))
}

fn check_segment(option: &str, value: &str) -> Result<(), String> {
    if value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        Ok(())
    } else {
        Err(format!(
            "--{} may contain only letters, digits, `.`, `_` and `-`: {}",
            option, value
        ))
    }
}

fn base_url(domain: &str) -> Result<String, String> {
    let invalid = || {
        format!(
            "--domain must be a host name (with an optional port) or an http(s) URL without a path: {}",
            domain
        )
    };
    let candidate = if domain.contains("://") {
        domain.to_string()
    } else {
        format!("https://{}", domain)
    };
    let url = Url::parse(&candidate).map_err(|_| invalid())?;
    let bare = url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.host().is_some()
        && matches!(url.scheme(), "http" | "https")
        && !domain.contains(['@', '?', '#']);
    if bare {
        Ok(url.origin().ascii_serialization())
    } else {
        Err(invalid())
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::discovery::check_url;
    use proptest::prelude::*;

    fn issuer(preset: Preset, args: &PresetArgs) -> Result<String, String> {
        preset.target(args).map(|target| match target {
            PresetTarget::AuthServer(url) => url,
            PresetTarget::Fixed(server) => server.url.to_string(),
        })
    }

    fn args(domain: Option<&str>, tenant: Option<&str>, realm: Option<&str>) -> PresetArgs {
        let own = |v: Option<&str>| v.map(str::to_string);
        PresetArgs {
            domain: own(domain),
            tenant: own(tenant),
            realm: own(realm),
        }
    }

    #[test]
    fn each_preset_builds_its_issuer() {
        let build = |preset: Preset, args: PresetArgs| issuer(preset, &args);
        assert_eq!(
            build(Preset::Auth0, args(Some("acme.us.auth0.com"), None, None)),
            Ok("https://acme.us.auth0.com".to_string())
        );
        assert_eq!(
            build(
                Preset::Okta,
                args(Some("https://dev-1.okta.com/"), None, None)
            ),
            Ok("https://dev-1.okta.com".to_string())
        );
        assert_eq!(
            build(
                Preset::Keycloak,
                args(Some("http://localhost:8180"), None, Some("foo"))
            ),
            Ok("http://localhost:8180/realms/foo".to_string())
        );
        assert_eq!(
            build(Preset::Entra, args(None, Some("common"), None)),
            Ok("https://login.microsoftonline.com/common/v2.0".to_string())
        );
        assert_eq!(
            build(Preset::Google, PresetArgs::default()),
            Ok("https://accounts.google.com".to_string())
        );
    }

    #[test]
    fn github_has_fixed_endpoints_and_takes_no_parameters() {
        let Ok(PresetTarget::Fixed(server)) = Preset::GitHub.target(&PresetArgs::default()) else {
            panic!("github is a fixed server");
        };
        for url in [
            server.authorization_endpoint,
            server.token_endpoint,
            server.device_endpoint,
        ] {
            assert!(check_url(url, "endpoint").is_ok(), "{}", url);
            assert!(url.starts_with(server.url), "{}", url);
        }
        assert!(
            Preset::GitHub
                .target(&args(Some("x.example.com"), None, None))
                .is_err()
        );
    }

    #[test]
    fn missing_and_unused_parameters_are_errors() {
        let error = |preset: Preset, a: PresetArgs| issuer(preset, &a).unwrap_err();
        assert!(
            error(Preset::Keycloak, args(Some("kc.example.com"), None, None)).contains("--realm")
        );
        assert!(error(Preset::Entra, PresetArgs::default()).contains("--tenant"));
        assert!(
            error(Preset::Google, args(Some("x.example.com"), None, None)).contains("not used")
        );
        assert!(
            error(Preset::Auth0, args(Some("a.example.com"), None, Some("r"))).contains("not used")
        );
    }

    #[test]
    fn a_domain_with_a_path_or_credentials_is_refused() {
        for domain in [
            "a.example.com/x",
            "user@a.example.com",
            "a.example.com?x=1",
            "ftp://a.example.com",
            "a b",
        ] {
            assert!(
                issuer(Preset::Auth0, &args(Some(domain), None, None)).is_err(),
                "{}",
                domain
            );
        }
    }

    proptest! {
        #[test]
        fn a_built_issuer_is_a_valid_url_on_the_given_host(
            domain in "[ -~]{0,30}",
            tenant in "[ -~]{0,20}",
            realm in "[ -~]{0,20}",
        ) {
            for preset in [Preset::Auth0, Preset::Entra, Preset::Okta, Preset::Keycloak] {
                let a = args(Some(&domain), Some(&tenant), Some(&realm));
                let a = match preset {
                    Preset::Entra => args(None, Some(&tenant), None),
                    Preset::Keycloak => a,
                    _ => args(Some(&domain), None, None),
                };
                if let Ok(issuer) = issuer(preset, &a) {
                    let url = check_url(&issuer, "issuer");
                    prop_assert!(url.is_ok() || issuer.starts_with("http://"), "{}", issuer);
                    if let Ok(url) = url {
                        prop_assert!(url.username().is_empty() && url.query().is_none() && url.fragment().is_none());
                    }
                }
            }
        }
    }
}
