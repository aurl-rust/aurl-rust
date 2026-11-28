use reqwest::RequestBuilder;

use super::RequestModifier;
use crate::request::RequestError;

pub struct Body(pub Option<String>);

impl RequestModifier for Body {
    fn apply(self, request: RequestBuilder) -> Result<RequestBuilder, RequestError> {
        Ok(match self.0 {
            Some(body) => request.body(body),
            None => request,
        })
    }
}
