use std::time::Duration;

use reqwest::RequestBuilder;

use super::RequestModifier;
use crate::request::RequestError;

pub struct Timeout(pub Duration);

impl RequestModifier for Timeout {
    fn apply(self, request: RequestBuilder) -> Result<RequestBuilder, RequestError> {
        Ok(request.timeout(self.0))
    }
}
