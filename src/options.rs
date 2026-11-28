use crate::output::Type;
use clap::Parser;
use reqwest::Method;

#[derive(Parser, Debug)]
#[clap(arg_required_else_help = true)]
pub struct Opts {
    /// Profile name in ~/.aurl/profiles
    #[clap(short, long, default_value = "default")]
    pub profile: String,
    /// HTTP method
    #[clap(short = 'X', long, default_value = "GET")]
    pub request: Method,
    /// Request header "NAME: VALUE". Can be specified multiple times
    #[clap(short = 'H', long)]
    pub header: Vec<String>,
    /// Print debug logs (to stderr)
    #[clap(short, long)]
    pub verbose: bool,
    /// Custom auth header "NAME=VALUE" with a $token placeholder (overrides default_auth_header_template in the profile)
    #[clap(long)]
    pub auth_header_template: Option<String>,
    /// Output mode (case insensitive). curl: print a curl command instead of sending. none: send the request and print the response body
    #[clap(long, default_value = "none")]
    pub output: Type,
    /// Timeout in seconds for the token request and the API request
    #[clap(long, default_value = "30")]
    pub timeout: u64,
    /// Request URL
    pub url: String,
    /// Request body
    #[clap(short = 'd', long)]
    pub data: Option<String>,
    /// Override the port of the redirect URL for authorization_code grant (used for both redirect_uri and the local callback server)
    #[clap(long)]
    pub callback_port: Option<u16>,
}

pub fn parse_opts() -> Opts {
    Opts::parse()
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
}
