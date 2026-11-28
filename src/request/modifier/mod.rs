//! リクエストを組み立てる部品。各部品は自分が使うデータだけを持ち、
//! CLI オプションやプロファイルには依存しない（変換は `crate::settings` が行う）。
mod auth_header;
mod body;
mod headers;
mod timeout;

use std::time::Duration;

use reqwest::header::HeaderMap;
use reqwest::RequestBuilder;

use crate::request::error::RequestError;

use self::auth_header::AuthHeader;
pub use self::auth_header::AuthHeaderTemplate;
use self::body::Body;
use self::headers::Headers;
use self::timeout::Timeout;

pub trait RequestModifier {
    fn apply(self, request: RequestBuilder) -> Result<RequestBuilder, RequestError>;
}

pub fn headers(headers: HeaderMap) -> impl RequestModifier {
    Headers(headers)
}

pub fn auth_header(
    access_token: String,
    template: Option<AuthHeaderTemplate>,
) -> impl RequestModifier {
    AuthHeader {
        access_token,
        template,
    }
}

pub fn timeout(timeout: Duration) -> impl RequestModifier {
    Timeout(timeout)
}

pub fn body(body: Option<String>) -> impl RequestModifier {
    Body(body)
}
