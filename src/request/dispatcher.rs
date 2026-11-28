use log::{debug, warn};
use reqwest::{Client, StatusCode};

use crate::oauth2::{AccessToken, OAuth2Config};
use crate::options::Opts;
use crate::output::{Curl, Output, Type};
use crate::request::error::RequestError;
use crate::request::modifier::{auth_header, body, custom_headers, timeout, RequestModifier};
use crate::request::response::Response;
pub struct Dispatcher {
    pub client: Client,
}

impl Dispatcher {
    pub async fn send(&self, opts: &Opts, oauth2: &OAuth2Config) -> Result<Response, RequestError> {
        let mut attempts = 0u8;
        loop {
            let mut token = match AccessToken::load_cache(&opts.profile) {
                Some(t) => t,
                None => oauth2
                    .grant_type
                    .get_access_token(oauth2, opts.timeout, &self.client, opts.callback_port)
                    .await
                    .map_err(RequestError::OAuth)?,
            };
            debug!("Get Token: {}", token);

            // save token in the cache
            token
                .save_cache(&opts.profile)
                .unwrap_or_else(|err| warn!("can not save cache. {:?}", err));

            let mut req = self.client.request(opts.request.clone(), opts.url.clone());
            req = custom_headers().modify(req, opts, oauth2)?;
            req = auth_header(token).modify(req, opts, oauth2)?;
            req = timeout().modify(req, opts, oauth2)?;
            req = body().modify(req, opts, oauth2)?;

            // output 指定があったら send 実行せずに return
            match &opts.output {
                Type::Curl => {
                    return Ok(Response::SnippetGenerated(Curl::output(
                        &req.build().unwrap(),
                    )))
                }
                Type::None => {
                    // output 指定が未指定 or 無効な場合
                    let res = req.send().await.map_err(RequestError::Http)?;
                    debug!("{:?}", res);
                    attempts += 1;
                    if should_refresh_token(res.status(), attempts) {
                        // キャッシュのトークンが失効していた可能性があるため、捨てて取り直す
                        AccessToken::remove_cache(&opts.profile);
                        continue;
                    }
                    return Ok(Response::Dispatched(res));
                }
            }
        }
    }
}

// 1 回目の送信で 401 が返ったときだけ、トークンを取り直して再送する。
// 2 回目も 401 ならそのレスポンスを返す（無限ループ防止）
const MAX_ATTEMPTS: u8 = 2;

fn should_refresh_token(status: StatusCode, attempts: u8) -> bool {
    status == StatusCode::UNAUTHORIZED && attempts < MAX_ATTEMPTS
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn refresh_on_first_unauthorized() {
        assert!(should_refresh_token(StatusCode::UNAUTHORIZED, 1));
    }

    #[test]
    fn give_up_on_second_unauthorized() {
        assert!(!should_refresh_token(StatusCode::UNAUTHORIZED, 2));
    }

    #[test]
    fn no_refresh_on_success_or_other_errors() {
        assert!(!should_refresh_token(StatusCode::OK, 1));
        assert!(!should_refresh_token(StatusCode::FORBIDDEN, 1));
    }
}
