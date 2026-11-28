use std::time::Instant;

use log::{debug, warn};
use reqwest::header::{
    CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE, HOST, HeaderMap, HeaderName, HeaderValue,
    LOCATION, TRANSFER_ENCODING,
};
use reqwest::{Client, Method, Request, Response, StatusCode, Url};

use crate::redact::{is_sensitive_header, redact_url};
use crate::request::redirect::{RedirectDecision, RedirectPolicy, decide_request};
use crate::request::response::describe;

pub struct Followed {
    pub response: Response,
    pub credentials_sent: bool,
}

pub async fn send_following_redirects(
    client: &Client,
    first: Request,
    policy: &RedirectPolicy,
) -> Result<Followed, reqwest::Error> {
    let started = Instant::now();
    let total_timeout = first.timeout().copied();
    let mut sent: Vec<(Method, Url)> = Vec::new();
    let mut credentials_sent = true;
    let mut request = first;
    loop {
        sent.push((request.method().clone(), comparable(request.url().clone())));
        let spare = request.try_clone();
        let response = client.execute(request).await?;
        debug!("{}", describe(&response));
        let done = |response| {
            Ok(Followed {
                response,
                credentials_sent,
            })
        };

        if !is_redirect(response.status()) {
            return done(response);
        }
        let (Some(target), Some(mut next)) = (target(&response), spare) else {
            warn!("Redirect is not followed: no usable Location");
            return done(response);
        };
        let switch_to = method_without_body(response.status(), next.method());
        let method = switch_to.as_ref().unwrap_or(next.method());
        let keep_credentials = match decide_request(policy, &sent, method, &target) {
            RedirectDecision::Follow { keep_credentials } => keep_credentials,
            RedirectDecision::Stop(reason) => {
                warn!(
                    "Redirect is not followed ({:?}): {}",
                    reason,
                    redact_url(&target)
                );
                return done(response);
            }
        };

        debug!("Follow the redirect to {}", redact_url(&target));
        if let Some(method) = switch_to {
            *next.method_mut() = method;
            *next.body_mut() = None;
            remove_payload_headers(next.headers_mut());
        }
        if !keep_credentials {
            remove_credentials(next.headers_mut());
        }
        *next.url_mut() = target;
        *next.timeout_mut() = total_timeout.map(|t| t.saturating_sub(started.elapsed()));
        credentials_sent = keep_credentials;
        request = next;
    }
}

fn is_redirect(status: StatusCode) -> bool {
    matches!(status.as_u16(), 301 | 302 | 303 | 307 | 308)
}

fn target(response: &Response) -> Option<Url> {
    let location = response.headers().get(LOCATION)?;
    resolve(
        response.url(),
        std::str::from_utf8(location.as_bytes()).ok()?,
    )
}

fn resolve(current: &Url, location: &str) -> Option<Url> {
    let url = current.join(location).ok()?;
    let web = matches!(url.scheme(), "http" | "https") && url.has_host();
    web.then(|| comparable(url))
}

fn comparable(mut url: Url) -> Url {
    url.set_fragment(None);
    if url.has_host() {
        let _ = url.set_username("");
        let _ = url.set_password(None);
    }
    url
}

fn method_without_body(status: StatusCode, method: &Method) -> Option<Method> {
    match status {
        StatusCode::SEE_OTHER if *method != Method::HEAD => Some(Method::GET),
        StatusCode::MOVED_PERMANENTLY | StatusCode::FOUND if *method == Method::POST => {
            Some(Method::GET)
        }
        _ => None,
    }
}

fn remove_payload_headers(headers: &mut HeaderMap) {
    for name in [
        CONTENT_TYPE,
        CONTENT_LENGTH,
        CONTENT_ENCODING,
        TRANSFER_ENCODING,
    ] {
        headers.remove(name);
    }
}

fn remove_credentials(headers: &mut HeaderMap) {
    let names: Vec<HeaderName> = headers
        .keys()
        .filter(|name| {
            **name == HOST
                || is_sensitive_header(name)
                || headers.get_all(*name).iter().any(HeaderValue::is_sensitive)
        })
        .cloned()
        .collect();
    for name in names {
        headers.remove(name);
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use proptest::prelude::*;

    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn a_location_is_resolved_against_the_current_url() {
        let current = url("https://example.com/a/b");
        for (location, expected) in [
            ("c", "https://example.com/a/c"),
            ("/c?x=1#part", "https://example.com/c?x=1"),
            ("//other.test/c", "https://other.test/c"),
            ("https://u:p@other.test/c", "https://other.test/c"),
        ] {
            assert_eq!(
                resolve(&current, location),
                Some(url(expected)),
                "{}",
                location
            );
        }
        for location in ["mailto:a@example.com", "file:///etc/passwd", "http://[bad"] {
            assert_eq!(resolve(&current, location), None, "{}", location);
        }
    }

    #[test]
    fn only_some_redirects_turn_into_a_get_without_a_body() {
        let to_get = |status: u16, method: Method| {
            method_without_body(StatusCode::from_u16(status).unwrap(), &method)
        };
        for method in [Method::GET, Method::POST, Method::PUT, Method::DELETE] {
            assert_eq!(to_get(303, method), Some(Method::GET));
        }
        assert_eq!(to_get(303, Method::HEAD), None);
        for status in [301, 302] {
            assert_eq!(to_get(status, Method::POST), Some(Method::GET));
            assert_eq!(to_get(status, Method::PUT), None);
        }
        for status in [307, 308] {
            assert_eq!(to_get(status, Method::POST), None);
        }
    }

    #[test]
    fn a_header_marked_sensitive_takes_every_value_of_its_name_with_it() {
        let mut headers = HeaderMap::new();
        headers.append("x-custom", HeaderValue::from_static("from-the-user"));
        let mut token = HeaderValue::from_static("token");
        token.set_sensitive(true);
        headers.append("x-custom", token);
        headers.insert(HOST, HeaderValue::from_static("internal.test"));
        headers.insert("accept", HeaderValue::from_static("text/plain"));

        remove_credentials(&mut headers);

        assert_eq!(headers.keys().collect::<Vec<_>>(), ["accept"]);
    }

    proptest! {
        #[test]
        fn resolving_any_location_never_panics(location in any::<String>()) {
            if let Some(next) = resolve(&url("https://example.com/a"), &location) {
                prop_assert!(next.username().is_empty() && next.password().is_none());
            }
        }

        #[test]
        fn no_sensitive_header_survives(
            names in prop::collection::vec(("[a-zA-Z-]{1,24}", any::<bool>()), 0..12),
        ) {
            let mut headers = HeaderMap::new();
            for (name, marked) in &names {
                let mut value = HeaderValue::from_static("v");
                value.set_sensitive(*marked);
                headers.append(name.parse::<HeaderName>().unwrap(), value);
            }

            remove_credentials(&mut headers);

            for (name, value) in &headers {
                prop_assert!(!is_sensitive_header(name) && !value.is_sensitive() && *name != HOST);
            }
        }
    }
}
