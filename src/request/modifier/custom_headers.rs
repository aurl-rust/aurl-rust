use reqwest::header::{CONTENT_TYPE, USER_AGENT};
use reqwest::RequestBuilder;

use super::headers::Headers;
use super::RequestError;
use super::RequestModifier;
use crate::oauth2::OAuth2Config;
use crate::options::Opts;
use crate::version;

pub struct CustomHeaders {}

impl RequestModifier for CustomHeaders {
    fn modify(
        self,
        request: RequestBuilder,
        opts: &Opts,
        oauth2: &OAuth2Config,
    ) -> Result<RequestBuilder, RequestError> {
        let mut headers = Headers::with_capacity(opts.header.len() + 2);
        for h in &opts.header {
            let (name, value) = h.split_once(':').ok_or_else(|| {
                RequestError::InvalidHeader(format!("header must be NAME: VALUE: {}", h))
            })?;
            headers.append(name, value)?;
        }
        // set user agent
        let user_agent = oauth2
            .default_user_agent
            .clone()
            .unwrap_or_else(version::name);
        headers.add_if_absent(USER_AGENT.as_str(), &user_agent)?;

        // set content-type
        headers.add_if_absent_opt(
            CONTENT_TYPE.as_str(),
            oauth2.default_content_type.as_deref(),
        )?;
        headers.modify(request, opts, oauth2)
    }
}
