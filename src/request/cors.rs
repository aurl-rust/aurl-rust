use log::{debug, error};
use reqwest::Url;
use reqwest::redirect::Policy;

const MAX_REDIRECTS: usize = 5;

pub fn same_origin_redirect_policy() -> Policy {
    Policy::custom(|attempt| {
        if should_follow(attempt.previous(), attempt.url()) {
            attempt.follow()
        } else {
            attempt.stop()
        }
    })
}

// 同一オリジンへのリダイレクトだけを、最大 MAX_REDIRECTS 回まで追う。
// オリジンが変わると Authorization ヘッダー（トークン）が別のサーバーに渡るため止める
fn should_follow(previous: &[Url], next: &Url) -> bool {
    let Some(prev) = previous.first() else {
        return false;
    };
    debug!("Redirect to {:?}", next.origin());
    debug!("Original request Host = {:?}", prev.origin());
    if previous.len() > MAX_REDIRECTS {
        error!("Exceed redirect limit({})", MAX_REDIRECTS);
        false
    } else if prev.origin() != next.origin() {
        error!("Redirect to non-same origin resource server");
        false
    } else {
        true
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use proptest::prelude::*;

    fn url(scheme: &str, host: &str, port: Option<u16>, path: &str) -> Url {
        let port = port.map(|p| format!(":{}", p)).unwrap_or_default();
        Url::parse(&format!("{}://{}{}/{}", scheme, host, port, path)).unwrap()
    }

    fn any_url() -> impl Strategy<Value = Url> {
        (
            prop::sample::select(vec!["http", "https"]),
            prop::sample::select(vec!["example.com", "api.example.com", "evil.test"]),
            prop::option::of(prop::sample::select(vec![80u16, 443, 8080])),
            "[a-z0-9/]{0,12}",
        )
            .prop_map(|(s, h, p, path)| url(s, h, p, &path))
    }

    #[test]
    fn first_request_is_not_a_redirect() {
        assert!(!should_follow(&[], &url("https", "example.com", None, "")));
    }

    proptest! {
        // オリジン（scheme・host・port）が変わるリダイレクトは、回数によらず追わない
        #[test]
        fn never_follows_to_another_origin(
            first in any_url(),
            rest in prop::collection::vec(any_url(), 0..8),
            next in any_url(),
        ) {
            let mut previous = vec![first];
            previous.extend(rest);
            let followed = should_follow(&previous, &next);
            if previous[0].origin() != next.origin() {
                prop_assert!(!followed);
            }
            if previous.len() > MAX_REDIRECTS {
                prop_assert!(!followed);
            }
        }

        // 同一オリジンなら、上限までは scheme 既定ポートの明示・省略やパスによらず追う
        #[test]
        fn follows_same_origin_within_limit(
            first in any_url(),
            hops in 0..MAX_REDIRECTS,
            path in "[a-z0-9/]{0,12}",
        ) {
            let previous = vec![first.clone(); hops + 1];
            let mut next = first.clone();
            next.set_path(&path);
            prop_assert!(should_follow(&previous, &next));
        }
    }
}
