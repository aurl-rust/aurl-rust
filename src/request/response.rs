use reqwest::Response as ReqwestResult;

use crate::redact::{RedactedHeaders, redact_url};

pub fn describe(res: &ReqwestResult) -> String {
    format!(
        "Response {{ url: {}, status: {}, headers: {:?} }}",
        redact_url(res.url()),
        res.status(),
        RedactedHeaders(res.headers())
    )
}

pub enum Response {
    Dispatched(ReqwestResult),
    SnippetGenerated(String),
}

impl From<ReqwestResult> for Response {
    fn from(r: ReqwestResult) -> Self {
        Response::Dispatched(r)
    }
}
