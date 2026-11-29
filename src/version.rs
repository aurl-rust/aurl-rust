use std::fmt::{self, Display};
use std::str::FromStr;

pub fn number() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

pub fn name() -> String {
    format!("aurl-rust {:}", number())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    major: u64,
    minor: u64,
    patch: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VersionParseError;

impl Version {
    pub const ZERO: Version = Version::new(0, 0, 0);

    pub const fn new(major: u64, minor: u64, patch: u64) -> Version {
        Version {
            major,
            minor,
            patch,
        }
    }

    pub fn running() -> Version {
        let release = number().split(['-', '+']).next().unwrap_or_default();
        release.parse().unwrap_or(Version::ZERO)
    }
}

fn decimal(part: &str) -> Result<u64, VersionParseError> {
    let plain = !part.is_empty()
        && part.bytes().all(|b| b.is_ascii_digit())
        && (part == "0" || !part.starts_with('0'));
    if !plain {
        return Err(VersionParseError);
    }
    part.parse().map_err(|_| VersionParseError)
}

impl FromStr for Version {
    type Err = VersionParseError;

    fn from_str(text: &str) -> Result<Version, VersionParseError> {
        let mut parts = text.split('.');
        match (parts.next(), parts.next(), parts.next(), parts.next()) {
            (Some(major), Some(minor), Some(patch), None) => Ok(Version::new(
                decimal(major)?,
                decimal(minor)?,
                decimal(patch)?,
            )),
            _ => Err(VersionParseError),
        }
    }
}

impl Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn the_running_version_is_the_package_version() {
        assert_eq!(number().parse::<Version>(), Ok(Version::running()));
        assert_ne!(Version::running(), Version::ZERO);
    }

    #[test]
    fn three_decimal_numbers_are_accepted() {
        assert_eq!("1.2.3".parse(), Ok(Version::new(1, 2, 3)));
        assert_eq!("0.0.0".parse(), Ok(Version::ZERO));
        assert_eq!(
            "18446744073709551615.0.10".parse(),
            Ok(Version::new(u64::MAX, 0, 10))
        );
    }

    #[test]
    fn anything_else_is_rejected() {
        for text in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "1.2.3-rc.1",
            "1.2.3+build",
            "v1.2.3",
            "1.2.x",
            "1..3",
            "1.2.",
            " 1.2.3",
            "1.2.3 ",
            "+1.2.3",
            "-1.2.3",
            "01.2.3",
            "1.02.3",
            "1.2.03",
            "1.2.18446744073709551616",
            "１.２.３",
        ] {
            assert_eq!(
                text.parse::<Version>(),
                Err(VersionParseError),
                "{:?}",
                text
            );
        }
    }

    #[test]
    fn versions_compare_by_major_then_minor_then_patch() {
        let v = |text: &str| text.parse::<Version>().unwrap();
        assert!(v("1.1.0") < v("1.2.0"));
        assert!(v("1.2.0") == v("1.2.0"));
        assert!(v("1.10.0") > v("1.9.9"));
        assert!(v("2.0.0") > v("1.99.99"));
    }

    proptest! {
        #[test]
        fn parsing_never_panics(text in "\\PC*") {
            let _ = text.parse::<Version>();
        }

        #[test]
        fn an_accepted_text_is_shown_back_unchanged(text in "[0-9.+a-z-]{0,24}") {
            if let Ok(version) = text.parse::<Version>() {
                prop_assert_eq!(version.to_string(), text);
            }
        }

        #[test]
        fn a_shown_version_is_parsed_back(a: u64, b: u64, c: u64) {
            let version = Version::new(a, b, c);
            prop_assert_eq!(version.to_string().parse::<Version>(), Ok(version));
        }

        #[test]
        fn the_order_is_that_of_the_number_triples(
            a: (u64, u64, u64),
            b: (u64, u64, u64),
        ) {
            let va = Version::new(a.0, a.1, a.2);
            let vb = Version::new(b.0, b.1, b.2);
            prop_assert_eq!(va.cmp(&vb), a.cmp(&b));
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(2000))]
        #[test]
        fn digit_triples_are_accepted_when_without_leading_zeros(
            a in "0|[1-9][0-9]{0,5}",
            b in "0|[1-9][0-9]{0,5}",
            c in "0|[1-9][0-9]{0,5}",
        ) {
            let text = format!("{}.{}.{}", a, b, c);
            prop_assert!(text.parse::<Version>().is_ok());
        }
    }
}

#[cfg(kani)]
mod verification {
    use super::*;

    #[kani::proof]
    fn version_order_is_lexicographic() {
        let a = Version::new(kani::any(), kani::any(), kani::any());
        let b = Version::new(kani::any(), kani::any(), kani::any());
        let expected = if a.major != b.major {
            a.major < b.major
        } else if a.minor != b.minor {
            a.minor < b.minor
        } else {
            a.patch < b.patch
        };
        assert_eq!(a < b, expected);
    }
}
