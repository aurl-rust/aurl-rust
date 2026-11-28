use log::{debug, warn};
use reqwest::{Client, StatusCode};

use crate::oauth2::{OAuth2Config, TokenCache};
use crate::output::{Curl, Output, Type};
use crate::request::error::RequestError;
use crate::request::modifier::{RequestModifier, auth_header, body, headers, timeout};
use crate::request::response::Response;
use crate::settings::Settings;

pub struct Dispatcher {
    pub client: Client,
    pub cache: TokenCache,
}

impl Dispatcher {
    pub async fn send(
        &self,
        settings: &Settings,
        oauth2: &OAuth2Config,
    ) -> Result<Response, RequestError> {
        let spec = &settings.request;
        let mut attempts = 0u8;
        loop {
            let mut token = match self.cache.load(&settings.profile) {
                Some(t) => t,
                None => oauth2
                    .get_access_token(&self.client, spec.timeout, settings.auth.callback_port)
                    .await
                    .map_err(RequestError::OAuth)?,
            };
            debug!("Get Token: {}", token);

            self.cache
                .save(&settings.profile, &mut token)
                .unwrap_or_else(|err| warn!("can not save cache. {}", err));

            let mut req = self.client.request(spec.method.clone(), spec.url.clone());
            req = headers(spec.headers.clone()).apply(req)?;
            req = auth_header(token.access_token, settings.auth.header_template.clone())
                .apply(req)?;
            req = timeout(spec.timeout).apply(req)?;
            req = body(spec.body.clone()).apply(req)?;

            match &settings.output {
                Type::Curl => {
                    return Ok(Response::SnippetGenerated(Curl::output(
                        &req.build().map_err(RequestError::Http)?,
                    )));
                }
                Type::None => {
                    let res = req.send().await.map_err(RequestError::Http)?;
                    debug!("{:?}", res);
                    attempts += 1;
                    if should_refresh_token(res.status(), attempts) {
                        self.cache.remove(&settings.profile);
                        continue;
                    }
                    return Ok(Response::Dispatched(res));
                }
            }
        }
    }
}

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

#[cfg(kani)]
mod verification {
    use super::*;

    #[kani::proof]
    #[kani::unwind(4)]
    fn retry_loop_is_bounded() {
        let mut attempts = 0u8;
        let mut first_status = None;
        loop {
            // http クレートの StatusCode::from_u16 は 100..=999 だけを受け付ける
            let code: u16 = kani::any_where(|c: &u16| (100..1000).contains(c));
            let Ok(status) = StatusCode::from_u16(code) else {
                return;
            };
            first_status.get_or_insert(status);
            attempts += 1;
            if !should_refresh_token(status, attempts) {
                break;
            }
        }
        assert!(attempts <= MAX_ATTEMPTS);
        if first_status == Some(StatusCode::UNAUTHORIZED) {
            assert_eq!(attempts, MAX_ATTEMPTS);
        }
    }
}
