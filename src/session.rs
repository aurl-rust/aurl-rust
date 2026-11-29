use std::fmt::{self, Display, Formatter};

use crate::oauth2::{GrantType, TokenCache, TokenState};

#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub profile: String,
    pub grant: GrantType,
    pub state: TokenState,
    pub refresh_token: bool,
}

impl Session {
    pub fn read(cache: &TokenCache, profile: &str, grant: GrantType, fingerprint: &str) -> Session {
        let cached = cache.inspect(profile, fingerprint);
        Session {
            profile: profile.to_string(),
            grant,
            state: cached.state,
            refresh_token: cached.refresh_token,
        }
    }

    pub fn sign_in_needed(&self) -> bool {
        self.grant == GrantType::AuthorizationCode
            && !matches!(self.state, TokenState::Valid { .. })
            && !self.refresh_token
    }
}

fn yes_or_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

impl Display for Session {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        writeln!(f, "profile: {}", self.profile)?;
        writeln!(f, "grant: {}", self.grant.as_str())?;
        match self.state {
            TokenState::Valid { expires_in } => {
                writeln!(f, "token: valid (expires in {} seconds)", expires_in)?
            }
            state => writeln!(f, "token: {}", state.as_str())?,
        }
        writeln!(f, "refresh token: {}", yes_or_no(self.refresh_token))?;
        write!(f, "sign-in needed: {}", yes_or_no(self.sign_in_needed()))?;
        if self.sign_in_needed() {
            write!(f, " (run `aurl login {}`)", self.profile)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn a_sign_in_is_needed_only_for_a_browser_grant_with_nothing_to_use() {
        let valid = TokenState::Valid { expires_in: 100 };
        for grant in GrantType::ALL {
            for state in [valid, TokenState::Expired, TokenState::Absent] {
                for refresh_token in [false, true] {
                    let session = Session {
                        profile: "dev".to_string(),
                        grant,
                        state,
                        refresh_token,
                    };
                    let expected =
                        grant == GrantType::AuthorizationCode && state != valid && !refresh_token;
                    assert_eq!(session.sign_in_needed(), expected, "{:?}", session);
                }
            }
        }
    }
}
