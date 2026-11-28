use crate::oauth2::AccessToken;
use log::debug;
use reqwest::header::{HeaderName, HeaderValue};
use reqwest::RequestBuilder;

use super::RequestModifier;
use crate::oauth2::OAuth2Config;
use crate::options::Opts;
use crate::request::RequestError;
use std::str::FromStr;

pub struct CustomAuthHeader {
    token: AccessToken,
}

impl CustomAuthHeader {
    pub fn from(token: AccessToken) -> CustomAuthHeader {
        CustomAuthHeader { token }
    }
}

impl RequestModifier for CustomAuthHeader {
    fn modify(
        self,
        request: RequestBuilder,
        opts: &Opts,
        oauth2: &OAuth2Config,
    ) -> Result<reqwest::RequestBuilder, RequestError> {
        // CLI の --auth-header-template がプロファイルの default_auth_header_template より優先
        let template = opts
            .auth_header_template
            .as_deref()
            .or(oauth2.default_auth_header_template.as_deref());
        match template {
            Some(template) => {
                debug!("use custom auth header template({})", template);
                let (name, value) = custom_header(template, &self.token.access_token)?;
                Ok(request.header(name, value))
            }
            None => Ok(request.bearer_auth(self.token.access_token)),
        }
    }
}

// "NAME=VALUE" 形式のテンプレートの $token をアクセストークンに置き換えてヘッダーを作る
fn custom_header(
    template: &str,
    access_token: &str,
) -> Result<(HeaderName, HeaderValue), RequestError> {
    let (name, value) = template.split_once('=').ok_or_else(|| {
        RequestError::InvalidHeader(format!(
            "auth header template must be NAME=VALUE: {}",
            template
        ))
    })?;
    if !value.contains("$token") {
        return Err(RequestError::InvalidHeader(format!(
            "auth header template has no '$token' placeholder: {}",
            template
        )));
    }
    let name = HeaderName::from_str(name.trim())
        .map_err(|e| RequestError::InvalidHeader(format!("{}: {}", name, e)))?;
    let mut value = HeaderValue::from_str(&value.trim().replace("$token", access_token))
        .map_err(|e| RequestError::InvalidHeader(format!("auth header value: {}", e)))?;
    value.set_sensitive(true);
    Ok((name, value))
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn replaces_token_placeholder() {
        let (name, value) = custom_header("X-Custom-Auth=Token $token", "abc").unwrap();
        assert_eq!(name.as_str(), "x-custom-auth");
        assert_eq!(value.to_str().unwrap(), "Token abc");
    }

    #[test]
    fn rejects_template_without_separator() {
        assert!(custom_header("X-Custom-Auth", "abc").is_err());
    }

    #[test]
    fn rejects_template_without_placeholder() {
        assert!(custom_header("X-Custom-Auth=abc", "abc").is_err());
    }

    #[test]
    fn rejects_invalid_header_name() {
        assert!(custom_header("bad name=$token", "abc").is_err());
    }
}
