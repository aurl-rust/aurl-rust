use log::{debug, error};
use reqwest::redirect::Policy;
use reqwest::{Method, Url};
use url::Host;

use crate::host_pattern::{HostPattern, is_subdomain};

pub const DEFAULT_MAX_REDIRECTS: usize = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RedirectScope {
    SameOrigin,
    SameHostOrSubdomain,
    AllowList(Vec<HostPattern>),
    Any,
    None,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RedirectPolicy {
    scope: RedirectScope,
    max_redirects: usize,
}

impl RedirectPolicy {
    pub fn new(scope: RedirectScope, max_redirects: usize) -> RedirectPolicy {
        RedirectPolicy {
            scope,
            max_redirects,
        }
    }
}

impl Default for RedirectPolicy {
    fn default() -> Self {
        RedirectPolicy {
            scope: RedirectScope::SameOrigin,
            max_redirects: DEFAULT_MAX_REDIRECTS,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RedirectDecision {
    Follow { keep_credentials: bool },
    Stop(StopReason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    Disabled,
    TooManyRedirects,
    ForbiddenHost,
    HttpsDowngrade,
    Loop,
}

pub fn decide(policy: &RedirectPolicy, chain: &[Url], next: &Url) -> RedirectDecision {
    use RedirectDecision::{Follow, Stop};

    if policy.scope == RedirectScope::None {
        return Stop(StopReason::Disabled);
    }
    let Some(original) = chain.first() else {
        return Stop(StopReason::ForbiddenHost);
    };
    if chain.len() > policy.max_redirects {
        return Stop(StopReason::TooManyRedirects);
    }
    if next.scheme() != "https" && chain.iter().any(|url| url.scheme() == "https") {
        return Stop(StopReason::HttpsDowngrade);
    }
    let same_origin = original.origin() == next.origin();
    let in_scope = match &policy.scope {
        RedirectScope::SameOrigin => same_origin,
        RedirectScope::SameHostOrSubdomain => same_host_or_subdomain(original, next),
        RedirectScope::AllowList(patterns) => {
            same_origin
                || next
                    .host()
                    .is_some_and(|host| patterns.iter().any(|p| p.matches(&host)))
        }
        RedirectScope::Any => true,
        RedirectScope::None => false,
    };
    if !in_scope {
        return Stop(StopReason::ForbiddenHost);
    }
    if chain.contains(next) {
        return Stop(StopReason::Loop);
    }
    Follow {
        keep_credentials: stays_on_origin(original, chain, next),
    }
}

fn stays_on_origin(original: &Url, chain: &[Url], next: &Url) -> bool {
    chain
        .iter()
        .chain([next])
        .all(|url| url.origin() == original.origin())
}

pub fn decide_request(
    policy: &RedirectPolicy,
    sent: &[(Method, Url)],
    method: &Method,
    next: &Url,
) -> RedirectDecision {
    let chain: Vec<Url> = sent.iter().map(|(_, url)| url.clone()).collect();
    let decision = decide(policy, &chain, next);
    let repeated = sent.iter().any(|(m, url)| m == method && url == next);
    match (decision, chain.first()) {
        (RedirectDecision::Stop(StopReason::Loop), Some(original)) if !repeated => {
            RedirectDecision::Follow {
                keep_credentials: stays_on_origin(original, &chain, next),
            }
        }
        _ => decision,
    }
}

fn same_host_or_subdomain(original: &Url, next: &Url) -> bool {
    match (original.host(), next.host()) {
        (Some(Host::Domain(first)), Some(Host::Domain(host))) => {
            host == first || is_subdomain(host, first)
        }
        (Some(first), Some(host)) => first == host,
        _ => false,
    }
}

pub fn same_origin_redirect_policy() -> Policy {
    let policy = RedirectPolicy::default();
    Policy::custom(move |attempt| {
        debug!(
            "Redirect to {:?}, original request origin {:?}",
            attempt.url().origin(),
            attempt.previous().first().map(Url::origin)
        );
        match decide(&policy, attempt.previous(), attempt.url()) {
            RedirectDecision::Follow { .. } | RedirectDecision::Stop(StopReason::Loop) => {
                attempt.follow()
            }
            RedirectDecision::Stop(reason) => {
                error!("Redirect is not followed: {:?}", reason);
                attempt.stop()
            }
        }
    })
}

#[cfg(test)]
mod test {
    use super::*;
    use proptest::prelude::*;

    fn parse(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    fn policy(scope: RedirectScope) -> RedirectPolicy {
        RedirectPolicy {
            scope,
            max_redirects: DEFAULT_MAX_REDIRECTS,
        }
    }

    const FOLLOW_WITH_CREDENTIALS: RedirectDecision = RedirectDecision::Follow {
        keep_credentials: true,
    };
    const FOLLOW_WITHOUT_CREDENTIALS: RedirectDecision = RedirectDecision::Follow {
        keep_credentials: false,
    };

    fn stop(reason: StopReason) -> RedirectDecision {
        RedirectDecision::Stop(reason)
    }

    fn after_one(scope: RedirectScope, first: &str, next: &str) -> RedirectDecision {
        decide(&policy(scope), &[parse(first)], &parse(next))
    }

    fn allow(patterns: &[&str]) -> RedirectScope {
        RedirectScope::AllowList(patterns.iter().map(|p| p.parse().unwrap()).collect())
    }

    #[test]
    fn the_default_is_the_same_origin_and_five_redirects() {
        assert_eq!(
            RedirectPolicy::default(),
            RedirectPolicy {
                scope: RedirectScope::SameOrigin,
                max_redirects: 5
            }
        );
    }

    #[test]
    fn first_request_is_not_a_redirect() {
        assert_eq!(
            decide(
                &RedirectPolicy::default(),
                &[],
                &parse("https://example.com/")
            ),
            stop(StopReason::ForbiddenHost)
        );
    }

    #[test]
    fn same_origin_compares_scheme_host_and_port() {
        let from = "https://api.example.com/a";
        let to = |next| after_one(RedirectScope::SameOrigin, from, next);
        assert_eq!(to("https://api.example.com:443/b"), FOLLOW_WITH_CREDENTIALS);
        assert_eq!(
            after_one(
                RedirectScope::SameOrigin,
                "http://example.com/",
                "http://example.com:443/"
            ),
            stop(StopReason::ForbiddenHost)
        );
        for next in [
            "https://api.example.com:8443/b",
            "https://eu.api.example.com/b",
            "https://example.com/b",
        ] {
            assert_eq!(to(next), stop(StopReason::ForbiddenHost), "{}", next);
        }
    }

    #[test]
    fn same_host_or_subdomain_goes_down_but_not_up_or_sideways() {
        let from = "https://api.example.com/a";
        let to = |next| after_one(RedirectScope::SameHostOrSubdomain, from, next);
        assert_eq!(to("https://api.example.com/b"), FOLLOW_WITH_CREDENTIALS);
        assert_eq!(
            to("https://api.example.com:8443/b"),
            FOLLOW_WITHOUT_CREDENTIALS
        );
        assert_eq!(
            to("https://eu.api.example.com/b"),
            FOLLOW_WITHOUT_CREDENTIALS
        );
        for next in [
            "https://example.com/b",
            "https://www.example.com/b",
            "https://evilapi.example.com/b",
            "https://api.example.com.evil.test/b",
        ] {
            assert_eq!(to(next), stop(StopReason::ForbiddenHost), "{}", next);
        }
    }

    #[test]
    fn an_ip_address_has_no_subdomains() {
        let to = |next| {
            after_one(
                RedirectScope::SameHostOrSubdomain,
                "http://127.0.0.1/a",
                next,
            )
        };
        assert_eq!(to("http://127.0.0.1:81/b"), FOLLOW_WITHOUT_CREDENTIALS);
        assert_eq!(to("http://127.0.0.2/b"), stop(StopReason::ForbiddenHost));
        assert_eq!(to("http://localhost/b"), stop(StopReason::ForbiddenHost));
    }

    #[test]
    fn an_allow_list_adds_hosts_to_the_same_origin() {
        let to = |next| {
            after_one(
                allow(&["cdn.test", "*.files.test"]),
                "https://api.example.com/a",
                next,
            )
        };
        assert_eq!(to("https://api.example.com/b"), FOLLOW_WITH_CREDENTIALS);
        assert_eq!(to("https://cdn.test/b"), FOLLOW_WITHOUT_CREDENTIALS);
        assert_eq!(to("https://eu.files.test/b"), FOLLOW_WITHOUT_CREDENTIALS);
        for next in [
            "https://files.test/b",
            "https://eu.cdn.test/b",
            "https://example.com/b",
        ] {
            assert_eq!(to(next), stop(StopReason::ForbiddenHost), "{}", next);
        }
    }

    #[test]
    fn any_follows_other_hosts_without_credentials() {
        assert_eq!(
            after_one(
                RedirectScope::Any,
                "http://example.com/",
                "https://evil.test/"
            ),
            FOLLOW_WITHOUT_CREDENTIALS
        );
    }

    #[test]
    fn credentials_do_not_come_back_after_leaving_the_origin() {
        let chain = [parse("https://example.com/a"), parse("https://evil.test/b")];
        assert_eq!(
            decide(
                &policy(RedirectScope::Any),
                &chain,
                &parse("https://example.com/c")
            ),
            FOLLOW_WITHOUT_CREDENTIALS
        );
    }

    #[test]
    fn the_same_url_is_a_loop_only_for_the_same_method() {
        let url = parse("https://example.com/a");
        let sent = [(Method::POST, url.clone())];
        let to = |method| decide_request(&RedirectPolicy::default(), &sent, &method, &url);
        assert_eq!(to(Method::GET), FOLLOW_WITH_CREDENTIALS);
        assert_eq!(to(Method::POST), stop(StopReason::Loop));
    }

    #[test]
    fn none_follows_nothing() {
        assert_eq!(
            after_one(
                RedirectScope::None,
                "https://example.com/a",
                "https://example.com/b"
            ),
            stop(StopReason::Disabled)
        );
    }

    #[test]
    fn once_on_https_no_later_hop_goes_back_to_http() {
        let chain = [
            parse("http://example.com/a"),
            parse("https://example.com/b"),
        ];
        assert_eq!(
            decide(
                &policy(RedirectScope::Any),
                &chain,
                &parse("http://example.com/a")
            ),
            stop(StopReason::HttpsDowngrade)
        );
    }

    #[test]
    fn the_limit_counts_redirects_and_not_the_original_request() {
        let policy = RedirectPolicy {
            scope: RedirectScope::SameOrigin,
            max_redirects: 1,
        };
        let a = parse("https://example.com/a");
        let b = parse("https://example.com/b");
        let c = parse("https://example.com/c");
        assert_eq!(
            decide(&policy, std::slice::from_ref(&a), &b),
            FOLLOW_WITH_CREDENTIALS
        );
        assert_eq!(
            decide(&policy, &[a, b], &c),
            stop(StopReason::TooManyRedirects)
        );
    }

    const HOSTS: &[&str] = &[
        "example.com",
        "api.example.com",
        "eu.api.example.com",
        "evilexample.com",
        "example.com.evil.test",
        "evil.test",
        "localhost",
        "127.0.0.1",
        "[::1]",
    ];

    fn url(scheme: &str, host: &str, port: Option<u16>, path: &str) -> Url {
        let port = port.map(|p| format!(":{}", p)).unwrap_or_default();
        parse(&format!("{}://{}{}/{}", scheme, host, port, path))
    }

    fn url_on(schemes: &'static [&'static str]) -> impl Strategy<Value = Url> {
        (
            prop::sample::select(schemes),
            prop::sample::select(HOSTS),
            prop::option::of(prop::sample::select(vec![80u16, 443, 8080])),
            "[a-z0-9/]{0,12}",
        )
            .prop_map(|(s, h, p, path)| url(s, h, p, &path))
    }

    fn any_url() -> impl Strategy<Value = Url> {
        url_on(&["http", "https"])
    }

    fn any_chain() -> impl Strategy<Value = Vec<Url>> {
        prop::collection::vec(any_url(), 0..8)
    }

    fn any_pattern() -> impl Strategy<Value = HostPattern> {
        (any::<bool>(), prop::sample::select(HOSTS)).prop_filter_map(
            "not a host pattern",
            |(wildcard, host)| {
                let prefix = if wildcard { "*." } else { "" };
                format!("{}{}", prefix, host).parse().ok()
            },
        )
    }

    fn any_scope() -> impl Strategy<Value = RedirectScope> {
        prop_oneof![
            Just(RedirectScope::SameOrigin),
            Just(RedirectScope::SameHostOrSubdomain),
            prop::collection::vec(any_pattern(), 0..4).prop_map(RedirectScope::AllowList),
            Just(RedirectScope::Any),
            Just(RedirectScope::None),
        ]
    }

    fn any_policy() -> impl Strategy<Value = RedirectPolicy> {
        (any_scope(), 0..10usize).prop_map(|(scope, max_redirects)| RedirectPolicy {
            scope,
            max_redirects,
        })
    }

    fn followed(decision: RedirectDecision) -> bool {
        matches!(decision, RedirectDecision::Follow { .. })
    }

    fn is_under(host: &str, parent: &str) -> bool {
        let host: Vec<&str> = host.split('.').collect();
        let parent: Vec<&str> = parent.split('.').collect();
        host.len() > parent.len() && host.ends_with(&parent)
    }

    proptest! {
        #[test]
        fn never_panics_on_any_location(
            policy in any_policy(),
            chain in any_chain(),
            base in any_url(),
            location in prop_oneof![any::<String>(), "(https?:)?//[^ ]{0,20}", "[a-z]{1,6}:.{0,20}"],
        ) {
            if let Ok(next) = base.join(&location) {
                let _ = decide(&policy, &chain, &next);
            }
        }

        #[test]
        fn never_downgrades_https_to_http(
            policy in any_policy(),
            first in url_on(&["https"]),
            rest in any_chain(),
            next in url_on(&["http"]),
        ) {
            let mut chain = vec![first];
            chain.extend(rest);
            prop_assert!(!followed(decide(&policy, &chain, &next)));
        }

        #[test]
        fn never_exceeds_the_limit(
            policy in any_policy(),
            chain in any_chain(),
            next in any_url(),
        ) {
            if chain.len() > policy.max_redirects {
                prop_assert!(!followed(decide(&policy, &chain, &next)));
            }
        }

        #[test]
        fn never_follows_to_another_origin_by_default(
            first in any_url(),
            rest in any_chain(),
            next in any_url(),
        ) {
            let mut chain = vec![first];
            chain.extend(rest);
            let decision = decide(&RedirectPolicy::default(), &chain, &next);
            if chain[0].origin() != next.origin() {
                prop_assert!(!followed(decision));
            }
        }

        #[test]
        fn follows_the_same_origin_within_the_limit_by_default(
            first in any_url(),
            hops in 0..DEFAULT_MAX_REDIRECTS,
            path in "[a-z0-9/]{0,12}",
        ) {
            let chain = vec![first.clone(); hops + 1];
            let mut next = first.clone();
            next.set_path(&format!("next-{}", path));
            prop_assert_eq!(
                decide(&RedirectPolicy::default(), &chain, &next),
                FOLLOW_WITH_CREDENTIALS
            );
        }

        #[test]
        fn same_origin_never_leaves_the_origin(
            first in any_url(),
            next in any_url(),
        ) {
            let decision = decide(&policy(RedirectScope::SameOrigin), std::slice::from_ref(&first), &next);
            if first.origin() != next.origin() {
                prop_assert!(!followed(decision));
            }
        }

        #[test]
        fn same_host_or_subdomain_never_leaves_the_domain(
            first in any_url(),
            next in any_url(),
        ) {
            let decision = decide(
                &policy(RedirectScope::SameHostOrSubdomain),
                std::slice::from_ref(&first),
                &next,
            );
            let (from, to) = (first.host_str().unwrap(), next.host_str().unwrap());
            if from != to && !is_under(to, from) {
                prop_assert!(!followed(decision));
            }
        }

        #[test]
        fn lookalike_hosts_are_outside_the_domain(
            domain in "[a-z]{1,8}\\.(com|test)",
            label in "[a-z]{1,8}",
        ) {
            let first = url("https", &domain, None, "a");
            for scope in [
                RedirectScope::SameOrigin,
                RedirectScope::SameHostOrSubdomain,
                allow(&[&domain, &format!("*.{}", domain)]),
            ] {
                for host in [
                    format!("{}{}", label, domain),
                    format!("{}.{}.invalid", domain, label),
                ] {
                    let next = url("https", &host, None, "b");
                    prop_assert_eq!(
                        decide(&policy(scope.clone()), std::slice::from_ref(&first), &next),
                        stop(StopReason::ForbiddenHost),
                        "{:?} {}", scope, host
                    );
                }
            }
        }

        #[test]
        fn an_allow_list_never_leaves_the_listed_hosts(
            listed in prop::collection::vec((any::<bool>(), prop::sample::select(&HOSTS[..7])), 0..4),
            first in any_url(),
            next in any_url(),
        ) {
            let patterns: Vec<String> = listed
                .iter()
                .map(|(wildcard, host)| format!("{}{}", if *wildcard { "*." } else { "" }, host))
                .collect();
            let scope = allow(&patterns.iter().map(String::as_str).collect::<Vec<_>>());
            let decision = decide(&policy(scope), std::slice::from_ref(&first), &next);
            let to = next.host_str().unwrap();
            let allowed = listed.iter().any(|(wildcard, host)| {
                if *wildcard { is_under(to, host) } else { to == *host }
            });
            if first.origin() != next.origin() && !allowed {
                prop_assert!(!followed(decision));
            }
        }

        #[test]
        fn a_url_already_in_the_chain_is_a_loop(
            scope in any_scope(),
            first in any_url(),
            paths in prop::collection::vec("[a-z0-9/]{0,12}", 0..4),
            seen in any::<prop::sample::Index>(),
        ) {
            prop_assume!(scope != RedirectScope::None);
            let mut chain = vec![first.clone()];
            chain.extend(paths.iter().map(|path| {
                let mut url = first.clone();
                url.set_path(path);
                url
            }));
            let next = chain[seen.index(chain.len())].clone();
            prop_assert_eq!(
                decide(&policy(scope), &chain, &next),
                stop(StopReason::Loop)
            );
        }

        #[test]
        fn a_url_already_in_the_chain_is_never_followed(
            policy in any_policy(),
            first in any_url(),
            rest in any_chain(),
            seen in any::<prop::sample::Index>(),
        ) {
            let mut chain = vec![first];
            chain.extend(rest);
            let next = chain[seen.index(chain.len())].clone();
            prop_assert!(!followed(decide(&policy, &chain, &next)));
        }

        #[test]
        fn credentials_are_kept_only_for_the_original_origin(
            policy in any_policy(),
            first in any_url(),
            rest in any_chain(),
            next in any_url(),
        ) {
            let mut chain = vec![first];
            chain.extend(rest);
            if let RedirectDecision::Follow { keep_credentials } = decide(&policy, &chain, &next) {
                let stayed = chain.iter().chain([&next]).all(|url| url.origin() == chain[0].origin());
                prop_assert_eq!(keep_credentials, stayed);
            }
        }

        #[test]
        fn a_repeated_request_is_never_followed(
            policy in any_policy(),
            first in any_url(),
            rest in any_chain(),
            seen in any::<prop::sample::Index>(),
        ) {
            let sent: Vec<(Method, Url)> = std::iter::once(first)
                .chain(rest)
                .map(|url| (Method::GET, url))
                .collect();
            let (method, next) = sent[seen.index(sent.len())].clone();
            prop_assert!(!followed(decide_request(&policy, &sent, &method, &next)));
        }

        #[test]
        fn a_new_method_does_not_widen_where_a_request_may_go(
            policy in any_policy(),
            first in any_url(),
            rest in any_chain(),
            next in any_url(),
        ) {
            let chain: Vec<Url> = std::iter::once(first).chain(rest).collect();
            let sent: Vec<(Method, Url)> = chain.iter().map(|u| (Method::POST, u.clone())).collect();
            let by_url = decide(&policy, &chain, &next);
            let by_request = decide_request(&policy, &sent, &Method::GET, &next);
            if by_url != stop(StopReason::Loop) {
                prop_assert_eq!(by_url, by_request);
            }
            if let RedirectDecision::Follow { keep_credentials } = by_request {
                let stayed = chain.iter().chain([&next]).all(|u| u.origin() == chain[0].origin());
                prop_assert_eq!(keep_credentials, stayed);
                prop_assert!(chain.len() <= policy.max_redirects);
            }
        }
    }
}
