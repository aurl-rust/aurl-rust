use reqwest::Response as ReqwestResult;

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

#[derive(Debug)]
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
