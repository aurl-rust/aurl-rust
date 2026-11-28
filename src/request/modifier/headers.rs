use reqwest::RequestBuilder;
use reqwest::header::HeaderMap;

use super::RequestModifier;
use crate::request::RequestError;

pub struct Headers(pub HeaderMap);

impl RequestModifier for Headers {
    fn apply(self, request: RequestBuilder) -> Result<RequestBuilder, RequestError> {
        Ok(request.headers(self.0))
    }
}
