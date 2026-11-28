use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand::RngExt;
use rand::distr::Alphanumeric;
use sha2::{Digest, Sha256};

/// PKCE（RFC 7636）の code_verifier と code_challenge（S256）
pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
}

pub const CHALLENGE_METHOD: &str = "S256";

impl Pkce {
    pub fn generate() -> Pkce {
        let verifier: String = rand::rng()
            .sample_iter(Alphanumeric)
            .take(64)
            .map(char::from)
            .collect();
        let challenge = challenge(&verifier);
        Pkce {
            verifier,
            challenge,
        }
    }
}

// https://datatracker.ietf.org/doc/html/rfc7636#section-4.2
fn challenge(verifier: &str) -> String {
    assert!(verifier.len() >= 43 && verifier.len() <= 128);
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// 認可リクエストの state（128bit の乱数）
pub fn random_state() -> String {
    let val: [u8; 16] = rand::random();
    URL_SAFE_NO_PAD.encode(val)
}

#[cfg(test)]
mod test {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        // RFC 7636 4.1 の文字・長さの verifier なら、challenge は常に 43 文字の base64url（パディングなし）
        #[test]
        fn challenge_is_43_url_safe_chars(verifier in "[A-Za-z0-9._~-]{43,128}") {
            let c = challenge(&verifier);
            prop_assert_eq!(c.len(), 43);
            prop_assert!(c.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
            prop_assert_eq!(c, challenge(&verifier));
        }
    }

    #[test]
    fn rfc7636_appendix_b() {
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn generated_verifier_matches_challenge() {
        let p = Pkce::generate();
        assert_eq!(p.verifier.len(), 64);
        assert_eq!(p.challenge, challenge(&p.verifier));
    }

    #[test]
    #[should_panic]
    fn short_verifier_ng() {
        challenge("a".repeat(42).as_str());
    }

    #[test]
    #[should_panic]
    fn long_verifier_ng() {
        challenge("a".repeat(129).as_str());
    }

    #[test]
    fn state_is_url_safe_and_random() {
        let a = random_state();
        assert_ne!(a, random_state());
        assert!(
            a.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        );
    }
}
