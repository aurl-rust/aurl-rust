use std::fmt::{self, Debug, Formatter};

use reqwest::Response as ReqwestResult;

use crate::redact::{ByteCount, RedactedHeaders, redact_url};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TokenSource {
    Cache,
    Issued,
}

impl TokenSource {
    pub fn as_str(self) -> &'static str {
        match self {
            TokenSource::Cache => "cache",
            TokenSource::Issued => "issued",
        }
    }
}

pub fn describe(res: &ReqwestResult) -> String {
    format!(
        "Response {{ url: {}, status: {}, headers: {:?} }}",
        redact_url(res.url()),
        res.status(),
        RedactedHeaders(res.headers())
    )
}

pub enum Response {
    Dispatched {
        response: ReqwestResult,
        token: TokenSource,
    },
    SnippetGenerated {
        snippet: String,
        token: TokenSource,
    },
}

impl Debug for Response {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Response::Dispatched { response, token } => f
                .debug_struct("Dispatched")
                .field("response", &format_args!("{}", describe(response)))
                .field("token", token)
                .finish(),
            Response::SnippetGenerated { snippet, token } => f
                .debug_struct("SnippetGenerated")
                .field("snippet", &ByteCount(snippet.len()))
                .field("token", token)
                .finish(),
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn debug_does_not_show_the_snippet() {
        let snippet = Response::SnippetGenerated {
            snippet: "curl -H 'authorization: hidden'".to_string(),
            token: TokenSource::Issued,
        };
        assert!(!format!("{:?}", snippet).contains("hidden"));
    }
}
