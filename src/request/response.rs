use std::fmt::{self, Debug, Formatter};

use reqwest::Response as ReqwestResult;

use crate::redact::{ByteCount, RedactedHeaders, redact_url};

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

impl Debug for Response {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Response::Dispatched(res) => f.write_str(&describe(res)),
            Response::SnippetGenerated(snippet) => f
                .debug_tuple("SnippetGenerated")
                .field(&ByteCount(snippet.len()))
                .finish(),
        }
    }
}

impl From<ReqwestResult> for Response {
    fn from(r: ReqwestResult) -> Self {
        Response::Dispatched(r)
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn debug_does_not_show_the_snippet() {
        let snippet = Response::SnippetGenerated("curl -H 'authorization: hidden'".to_string());
        assert!(!format!("{:?}", snippet).contains("hidden"));
    }
}
