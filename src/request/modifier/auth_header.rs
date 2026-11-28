use std::fmt::{self, Debug, Formatter};
use std::str::FromStr;

use log::debug;
use reqwest::RequestBuilder;
use reqwest::header::{HeaderName, HeaderValue};

use super::RequestModifier;
use crate::redact::{Redacted, redact_argument};
use crate::request::RequestError;

#[derive(Clone)]
pub struct AuthHeaderTemplate {
    name: HeaderName,
    value: String,
}

impl Debug for AuthHeaderTemplate {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthHeaderTemplate")
            .field("name", &self.name)
            .field("value", &Redacted)
            .finish()
    }
}

impl AuthHeaderTemplate {
    pub fn parse(template: &str) -> Result<AuthHeaderTemplate, String> {
        let (name, value) = template
            .split_once('=')
            .ok_or_else(|| "must be NAME=VALUE".to_string())?;
        if !value.contains("$token") {
            return Err(format!(
                "no '$token' placeholder: {}",
                redact_argument(template, '=')
            ));
        }
        let name =
            HeaderName::from_str(name.trim()).map_err(|e| format!("the header name: {}", e))?;
        Ok(AuthHeaderTemplate {
            name,
            value: value.trim().to_string(),
        })
    }

    #[cfg(test)]
    pub fn name(&self) -> &HeaderName {
        &self.name
    }

    fn render(&self, access_token: &str) -> Result<HeaderValue, RequestError> {
        let mut value = HeaderValue::from_str(&self.value.replace("$token", access_token))
            .map_err(|e| RequestError::InvalidHeader(format!("auth header value: {}", e)))?;
        value.set_sensitive(true);
        Ok(value)
    }
}

pub struct AuthHeader {
    pub access_token: String,
    pub template: Option<AuthHeaderTemplate>,
}

impl RequestModifier for AuthHeader {
    fn apply(self, request: RequestBuilder) -> Result<RequestBuilder, RequestError> {
        match self.template {
            Some(template) => {
                debug!("use custom auth header ({})", template.name);
                let value = template.render(&self.access_token)?;
                Ok(request.header(template.name, value))
            }
            None => Ok(request.bearer_auth(self.access_token)),
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use reqwest::Client;

    fn apply(modifier: AuthHeader) -> reqwest::Request {
        let req = Client::new().get("https://example.com");
        modifier.apply(req).unwrap().build().unwrap()
    }

    #[test]
    fn bearer_without_template() {
        let req = apply(AuthHeader {
            access_token: "abc".to_string(),
            template: None,
        });
        assert_eq!(req.headers()["authorization"], "Bearer abc");
    }

    #[test]
    fn template_replaces_token_placeholder() {
        let req = apply(AuthHeader {
            access_token: "abc".to_string(),
            template: Some(AuthHeaderTemplate::parse("X-Custom-Auth=Token $token").unwrap()),
        });
        assert_eq!(req.headers()["x-custom-auth"], "Token abc");
        assert!(req.headers().get("authorization").is_none());
    }

    #[test]
    fn rejects_template_without_separator() {
        assert!(AuthHeaderTemplate::parse("X-Custom-Auth").is_err());
    }

    #[test]
    fn rejects_template_without_placeholder() {
        assert!(AuthHeaderTemplate::parse("X-Custom-Auth=abc").is_err());
    }

    #[test]
    fn rejects_invalid_header_name() {
        assert!(AuthHeaderTemplate::parse("bad name=$token").is_err());
    }
}
