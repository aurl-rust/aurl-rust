use std::fmt::{self, Debug, Formatter};

use crate::output::Type;
use crate::redact::{ByteCount, redact_argument, redact_url_str};
use clap::{Args, Parser, Subcommand, ValueEnum};
use reqwest::Method;

#[derive(Parser)]
#[command(
    arg_required_else_help = true,
    after_help = "To create a profile from an authorization server's metadata, run `aurl init --help`. To sign in, sign out or check a token, run `aurl login --help`, `aurl logout --help` or `aurl status --help`."
)]
pub struct Opts {
    /// Profile name (a file in the profiles directory, ~/.config/aurl/profiles/<name>.toml by default)
    #[arg(short, long, default_value = "default")]
    pub profile: String,
    /// HTTP method
    #[arg(short = 'X', long, default_value = "GET")]
    pub request: Method,
    /// Request header "NAME: VALUE". Can be specified multiple times
    #[arg(short = 'H', long)]
    pub header: Vec<String>,
    /// Print debug logs (to stderr)
    #[arg(short, long)]
    pub verbose: bool,
    /// Custom auth header "NAME=VALUE" with a $token placeholder (overrides default_auth_header_template in the profile)
    #[arg(long)]
    pub auth_header_template: Option<String>,
    /// Output mode (case insensitive). curl: print a curl command instead of sending. none: send the request and print the response body
    #[arg(long, default_value = "none")]
    pub output: Type,
    /// Timeout in seconds for the token request, the API request and each secret command
    #[arg(long, default_value = "30")]
    pub timeout: u64,
    /// Request URL
    pub url: String,
    /// Request body
    #[arg(short = 'd', long)]
    pub data: Option<String>,
    /// Override the port of the redirect URL for authorization_code grant (used for both redirect_uri and the local callback server)
    #[arg(long)]
    pub callback_port: Option<u16>,
    /// Never open a browser or wait for a sign-in. Exit with code 3 when a token needs one
    #[arg(long)]
    pub non_interactive: bool,
    /// With --output curl: hide the token, credential-like headers, query values and the body in the command
    #[arg(long)]
    pub redact: bool,
    /// Print the result (and any error) as one JSON object on stdout
    #[arg(long)]
    pub json: bool,
    /// Which redirects of the API request to follow [default: same-origin]. Credentials are never sent to another origin
    #[arg(long, value_enum, ignore_case = true, value_name = "POLICY")]
    pub follow_redirects: Option<FollowRedirects>,
    /// Also follow redirects to this host (*.example.com for its subdomains). Can be specified multiple times; selects allow-list
    #[arg(long, value_name = "HOST")]
    pub redirect_allow: Vec<String>,
    /// Maximum number of redirects to follow [default: 5]
    #[arg(long, value_name = "N")]
    pub max_redirects: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum PresetService {
    Auth0,
    Entra,
    Okta,
    Keycloak,
    Google,
    Github,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum FollowRedirects {
    SameOrigin,
    SameHost,
    AllowList,
    Any,
    None,
}

impl Debug for Opts {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let Opts {
            profile,
            request,
            header,
            verbose,
            auth_header_template,
            output,
            timeout,
            url,
            data,
            callback_port,
            non_interactive,
            redact,
            json,
            follow_redirects,
            redirect_allow,
            max_redirects,
        } = self;
        let header: Vec<String> = header.iter().map(|h| redact_argument(h, ':')).collect();
        let auth_header_template = auth_header_template
            .as_deref()
            .map(|t| redact_argument(t, '='));
        f.debug_struct("Opts")
            .field("profile", profile)
            .field("request", request)
            .field("header", &header)
            .field("verbose", verbose)
            .field("auth_header_template", &auth_header_template)
            .field("output", output)
            .field("timeout", timeout)
            .field("url", &redact_url_str(url))
            .field("data", &data.as_ref().map(|d| ByteCount(d.len())))
            .field("callback_port", callback_port)
            .field("non_interactive", non_interactive)
            .field("redact", redact)
            .field("json", json)
            .field("follow_redirects", follow_redirects)
            .field("redirect_allow", redirect_allow)
            .field("max_redirects", max_redirects)
            .finish()
    }
}

#[derive(Parser, Debug)]
#[command(
    name = "aurl init",
    arg_required_else_help = true,
    about = "Create a profile from an authorization server's metadata, or update an existing one (only the options you pass are changed)"
)]
pub struct InitOpts {
    /// URL of the authorization server (the `issuer` of OpenID Connect), without `/.well-known/...`
    #[arg(
        long,
        alias = "issuer",
        value_name = "URL",
        required_unless_present = "preset",
        conflicts_with = "preset"
    )]
    pub auth_server: Option<String>,
    /// Build the authorization server URL for a service instead of passing --auth-server
    #[arg(long, value_enum, ignore_case = true, value_name = "SERVICE")]
    pub preset: Option<PresetService>,
    /// Host name (or http(s) URL) of the server, for --preset auth0, okta and keycloak
    #[arg(long, value_name = "HOST")]
    pub domain: Option<String>,
    /// Tenant id, domain or `common`, for --preset entra
    #[arg(long, value_name = "TENANT")]
    pub tenant: Option<String>,
    /// Realm name, for --preset keycloak
    #[arg(long, value_name = "REALM")]
    pub realm: Option<String>,
    /// Profile name to create or update
    #[arg(short, long, default_value = "default")]
    pub profile: String,
    /// OAuth2 client id (required when the profile is new, unless --register is used)
    #[arg(long)]
    pub client_id: Option<String>,
    /// Register a new client at the server (RFC 7591) and write the issued client_id (and client_secret) to the profile
    #[arg(
        long,
        conflicts_with_all = ["client_id", "client_secret_env", "client_secret_stdin"]
    )]
    pub register: bool,
    /// Grant type: authorization_code, client_credentials, password or device_code (for machines that can not open a browser). Default: authorization_code when the server supports it with PKCE
    #[arg(long)]
    pub grant: Option<String>,
    /// Scopes. Default for a new profile: openid, when the server lists it
    #[arg(long)]
    pub scopes: Option<String>,
    /// Redirect URL for authorization_code. Default for a new profile: http://localhost:8080/callback
    #[arg(long)]
    pub redirect: Option<String>,
    /// Read the client secret from this environment variable when it is needed (writes { env = "NAME" } to the profile)
    #[arg(long, value_name = "NAME", conflicts_with = "client_secret_stdin")]
    pub client_secret_env: Option<String>,
    /// Read the client secret from the first line of stdin and write it to the profile in plain text (the file is readable only by you)
    #[arg(long)]
    pub client_secret_stdin: bool,
    /// User name for the password grant
    #[arg(long)]
    pub username: Option<String>,
    /// Environment variable holding the password for the password grant (writes { env = "NAME" } to the profile)
    #[arg(long, value_name = "NAME")]
    pub password_env: Option<String>,
    /// Print debug logs (to stderr)
    #[arg(short, long)]
    pub verbose: bool,
    /// Timeout in seconds for fetching the metadata
    #[arg(long, default_value = "30")]
    pub timeout: u64,
}

#[derive(Args, Debug)]
pub struct ProfileArgs {
    /// Profile name [default: default]
    #[arg(value_name = "PROFILE")]
    pub name: Option<String>,
    /// The same as the PROFILE argument
    #[arg(short, long, value_name = "PROFILE", conflicts_with = "name")]
    pub profile: Option<String>,
}

#[derive(Parser, Debug)]
#[command(
    name = "aurl login",
    about = "Sign in and cache a token for a profile, replacing the cached one"
)]
pub struct LoginOpts {
    #[command(flatten)]
    pub target: ProfileArgs,
    /// Override the port of the redirect URL for authorization_code grant (used for both redirect_uri and the local callback server)
    #[arg(long)]
    pub callback_port: Option<u16>,
    /// Timeout in seconds for the token request and each secret command
    #[arg(long, default_value = "30")]
    pub timeout: u64,
    /// Print the result (and any error) as one JSON object on stdout
    #[arg(long)]
    pub json: bool,
    /// Print debug logs (to stderr)
    #[arg(short, long)]
    pub verbose: bool,
}

#[derive(Parser, Debug)]
#[command(
    name = "aurl exec",
    about = "Run a command with the access token of a profile in an environment variable",
    override_usage = "aurl exec [OPTIONS] [PROFILE] -- <COMMAND> [ARGS]..."
)]
pub struct ExecOpts {
    #[command(flatten)]
    pub target: ProfileArgs,
    /// Name of the environment variable that holds the token
    #[arg(long, value_name = "NAME", default_value = crate::exec::DEFAULT_ENV)]
    pub env: String,
    /// Never open a browser or wait for a sign-in. Exit with code 3 when a token needs one
    #[arg(long)]
    pub non_interactive: bool,
    /// Override the port of the redirect URL for authorization_code grant
    #[arg(long)]
    pub callback_port: Option<u16>,
    /// Timeout in seconds for the token request and each secret command (not for the command)
    #[arg(long, default_value = "30")]
    pub timeout: u64,
    /// Print debug logs (to stderr)
    #[arg(short, long)]
    pub verbose: bool,
    /// The command and its arguments
    #[arg(last = true, required = true, value_name = "COMMAND")]
    pub command: Vec<String>,
}

#[derive(Parser, Debug)]
#[command(
    name = "aurl mcp",
    about = "Serve aurl as a Model Context Protocol server",
    arg_required_else_help = true
)]
pub struct McpOpts {
    #[command(subcommand)]
    pub action: McpAction,
    /// Print debug logs (to stderr)
    #[arg(short, long, global = true)]
    pub verbose: bool,
}

#[derive(Subcommand, Debug)]
pub enum McpAction {
    /// Serve the `request` tool on stdin and stdout. The agent never sees the token. Only profiles with allowed_hosts are served
    Serve {
        /// Profile to serve. Can be repeated
        #[arg(short, long, required = true, value_name = "PROFILE")]
        profile: Vec<String>,
        /// Allow only GET, HEAD and OPTIONS
        #[arg(long)]
        read_only: bool,
        /// Timeout in seconds for the token request and each API request
        #[arg(long, default_value = "30")]
        timeout: u64,
    },
}

#[derive(Parser, Debug)]
#[command(
    name = "aurl logout",
    about = "Remove the cached tokens of a profile (they are not revoked at the authorization server)"
)]
pub struct LogoutOpts {
    #[command(flatten)]
    pub target: ProfileArgs,
    /// Print the result (and any error) as one JSON object on stdout
    #[arg(long)]
    pub json: bool,
    /// Print debug logs (to stderr)
    #[arg(short, long)]
    pub verbose: bool,
}

#[derive(Parser, Debug)]
#[command(
    name = "aurl status",
    about = "Show the cached token of a profile. Exit with code 3 when a person must sign in"
)]
pub struct StatusOpts {
    #[command(flatten)]
    pub target: ProfileArgs,
    /// Timeout in seconds for fetching the metadata, when it is not cached
    #[arg(long, default_value = "30")]
    pub timeout: u64,
    /// Print the result (and any error) as one JSON object on stdout
    #[arg(long)]
    pub json: bool,
    /// Print debug logs (to stderr)
    #[arg(short, long)]
    pub verbose: bool,
}

#[derive(Parser, Debug)]
#[command(
    name = "aurl profile",
    about = "List, show and validate profiles",
    arg_required_else_help = true
)]
pub struct ProfileOpts {
    #[command(subcommand)]
    pub action: ProfileAction,
    /// Print the result (and any error) as one JSON object on stdout
    #[arg(long, global = true)]
    pub json: bool,
    /// Print debug logs (to stderr)
    #[arg(short, long, global = true)]
    pub verbose: bool,
}

#[derive(Subcommand, Debug)]
pub enum ProfileAction {
    /// List the profile names
    List,
    /// Show a profile (secrets are hidden)
    Show(ProfileArgs),
    /// Check a profile, the server's support for its grant, secrets, reachability of the token endpoint and the cached token
    Doctor {
        #[command(flatten)]
        target: ProfileArgs,
        /// Timeout in seconds for fetching the metadata and reaching the token endpoint
        #[arg(long, default_value = "30")]
        timeout: u64,
    },
    /// Check that a profile is complete and its endpoints are known
    Validate {
        #[command(flatten)]
        target: ProfileArgs,
        /// Timeout in seconds for fetching the metadata, when it is not cached
        #[arg(long, default_value = "30")]
        timeout: u64,
    },
}

#[derive(Parser, Debug)]
#[command(
    name = "aurl skill",
    about = "Install the aurl skill for AI agents (Claude Code, Cursor)",
    arg_required_else_help = true
)]
pub struct SkillOpts {
    #[command(subcommand)]
    pub action: SkillAction,
    /// Print the result (and any error) as one JSON object on stdout
    #[arg(long, global = true)]
    pub json: bool,
    /// Print debug logs (to stderr)
    #[arg(short, long, global = true)]
    pub verbose: bool,
}

#[derive(Subcommand, Debug)]
pub enum SkillAction {
    /// Write the skill to the place where each agent looks for it. Nothing is written without --agent
    Install {
        #[command(flatten)]
        target: SkillTargetArgs,
        /// Replace a file that was not written by this version of aurl or was edited
        #[arg(long)]
        force: bool,
    },
    /// Print the skill (SKILL.md) to stdout, to copy it by hand
    Print,
    /// Show where `install` writes
    Path {
        #[command(flatten)]
        target: SkillTargetArgs,
    },
}

#[derive(Args, Debug)]
pub struct SkillTargetArgs {
    /// Agent to write for. Can be repeated or comma separated
    #[arg(
        long,
        value_enum,
        value_delimiter = ',',
        ignore_case = true,
        value_name = "AGENT"
    )]
    pub agent: Vec<SkillAgent>,
    /// user: your home directory. project: the current directory
    #[arg(long, value_enum, default_value = "user", ignore_case = true)]
    pub scope: SkillScope,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SkillAgent {
    Claude,
    Cursor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SkillScope {
    User,
    Project,
}

#[derive(Debug)]
pub enum Command {
    Request(Opts),
    Init(InitOpts),
    Login(LoginOpts),
    Logout(LogoutOpts),
    Status(StatusOpts),
    Exec(ExecOpts),
    Mcp(McpOpts),
    Profile(ProfileOpts),
    Skill(SkillOpts),
}

impl Command {
    pub fn verbose(&self) -> bool {
        match self {
            Command::Request(opts) => opts.verbose,
            Command::Init(opts) => opts.verbose,
            Command::Login(opts) => opts.verbose,
            Command::Logout(opts) => opts.verbose,
            Command::Status(opts) => opts.verbose,
            Command::Exec(opts) => opts.verbose,
            Command::Mcp(opts) => opts.verbose,
            Command::Profile(opts) => opts.verbose,
            Command::Skill(opts) => opts.verbose,
        }
    }

    pub fn json(&self) -> bool {
        match self {
            Command::Request(opts) => opts.json,
            Command::Init(_) => false,
            Command::Login(opts) => opts.json,
            Command::Logout(opts) => opts.json,
            Command::Status(opts) => opts.json,
            Command::Exec(_) | Command::Mcp(_) => false,
            Command::Profile(opts) => opts.json,
            Command::Skill(opts) => opts.json,
        }
    }
}

pub fn parse_command() -> Command {
    match try_parse_command(std::env::args().collect()) {
        Ok(command) => command,
        Err(e) => e.exit(),
    }
}

fn try_parse_command(args: Vec<String>) -> Result<Command, clap::Error> {
    match args.get(1).map(String::as_str) {
        Some("init") => subcommand(args).map(Command::Init),
        Some("login") => subcommand(args).map(Command::Login),
        Some("logout") => subcommand(args).map(Command::Logout),
        Some("status") => subcommand(args).map(Command::Status),
        Some("exec") => subcommand(args).map(Command::Exec),
        Some("mcp") => subcommand(args).map(Command::Mcp),
        Some("profile") => subcommand(args).map(Command::Profile),
        Some("skill") => subcommand(args).map(Command::Skill),
        _ => Opts::try_parse_from(args).map(Command::Request),
    }
}

fn subcommand<T: Parser>(args: Vec<String>) -> Result<T, clap::Error> {
    let mut rest = args.into_iter().skip(1);
    let name = format!("aurl {}", rest.next().unwrap_or_default());
    T::try_parse_from(std::iter::once(name).chain(rest))
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn header_does_not_consume_url() {
        let opts = Opts::try_parse_from(["aurl", "-H", "X-A: 1", "https://example.com"]).unwrap();
        assert_eq!(opts.header, vec!["X-A: 1".to_string()]);
        assert_eq!(opts.url, "https://example.com");
    }

    #[test]
    fn header_can_be_repeated() {
        let opts = Opts::try_parse_from([
            "aurl",
            "-H",
            "X-A: 1",
            "-H",
            "X-B: 2",
            "https://example.com",
        ])
        .unwrap();
        assert_eq!(
            opts.header,
            vec!["X-A: 1".to_string(), "X-B: 2".to_string()]
        );
    }

    #[test]
    fn debug_shows_no_header_value_body_or_query_value() {
        let opts = Opts::try_parse_from([
            "aurl",
            "-H",
            "Authorization: Bearer hidden-1",
            "-H",
            "Accept: hidden-2",
            "-H",
            "Authorization hidden-3",
            "--auth-header-template",
            "x-auth=hidden-4 $token",
            "-d",
            "password=hidden-5",
            "https://u:hidden-6@example.com/p?access_token=hidden-7",
        ])
        .unwrap();

        let text = format!("{:?}", Command::Request(opts));

        assert!(!text.contains("hidden"), "{}", text);
        for expected in [
            "authorization:<redacted>",
            "x-auth=<redacted>",
            "<17 bytes>",
            "access_token=<redacted>",
        ] {
            assert!(text.contains(expected), "{}: {}", expected, text);
        }
    }

    #[test]
    fn auth_header_template_is_optional() {
        let opts = Opts::try_parse_from(["aurl", "https://example.com"]).unwrap();
        assert_eq!(opts.auth_header_template, None);
        let opts = Opts::try_parse_from([
            "aurl",
            "--auth-header-template",
            "x-token=$token",
            "https://example.com",
        ])
        .unwrap();
        assert_eq!(opts.auth_header_template.as_deref(), Some("x-token=$token"));
    }

    #[test]
    fn json_and_non_interactive_are_off_by_default_and_not_part_of_init() {
        let opts = Opts::try_parse_from(["aurl", "https://example.com"]).unwrap();
        assert!(!opts.json && !opts.non_interactive);
        let opts =
            Opts::try_parse_from(["aurl", "--json", "--non-interactive", "https://example.com"])
                .unwrap();
        assert!(opts.json && opts.non_interactive);
        assert!(Command::Request(opts).json());
        let init = InitOpts::try_parse_from(["aurl init", "--auth-server", "https://i"]).unwrap();
        assert!(!Command::Init(init).json());
    }

    fn command(args: &[&str]) -> Result<Command, clap::Error> {
        try_parse_command(args.iter().map(|a| a.to_string()).collect())
    }

    #[test]
    fn profile_actions_are_parsed_with_global_flags() {
        let Ok(Command::Profile(opts)) = command(&["aurl", "profile", "show", "dev", "--json"])
        else {
            panic!("expected a profile command");
        };
        assert!(opts.json);
        assert!(matches!(opts.action, ProfileAction::Show(t) if t.name.as_deref() == Some("dev")));
        assert!(matches!(
            command(&["aurl", "profile", "list", "-v"]),
            Ok(Command::Profile(ProfileOpts { verbose: true, .. }))
        ));
        assert!(command(&["aurl", "profile"]).is_err());
    }

    #[test]
    fn init_is_a_subcommand_and_everything_else_is_a_request() {
        assert!(matches!(
            command(&["aurl", "https://example.com"]),
            Ok(Command::Request(_))
        ));
        let Ok(Command::Init(init)) = command(&[
            "aurl",
            "init",
            "--issuer",
            "https://idp.example.com",
            "-p",
            "dev",
            "--client-id",
            "abc",
        ]) else {
            panic!("expected init");
        };
        assert_eq!(init.auth_server.as_deref(), Some("https://idp.example.com"));
        assert_eq!(init.profile, "dev");
        assert_eq!(init.client_id.as_deref(), Some("abc"));
        assert_eq!(init.timeout, 30);
    }

    #[test]
    fn init_is_recognised_only_as_the_first_argument() {
        let Ok(Command::Request(opts)) = command(&["aurl", "-v", "init"]) else {
            panic!("expected a request");
        };
        assert_eq!(opts.url, "init");
    }

    #[test]
    fn init_requires_the_auth_server_and_rejects_two_secret_sources() {
        assert!(command(&["aurl", "init", "--client-id", "abc"]).is_err());
        assert!(
            command(&[
                "aurl",
                "init",
                "--auth-server",
                "https://i",
                "--client-secret-env",
                "X",
                "--client-secret-stdin",
            ])
            .is_err()
        );
    }
}
