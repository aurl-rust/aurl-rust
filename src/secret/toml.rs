use toml_edit::{Array, InlineTable, Item, Value};

use super::{CommandLine, SecretRef};
use crate::keychain::KeychainItem;

pub fn parse(item: &Item) -> Result<SecretRef, String> {
    if let Some(value) = item.as_str() {
        return Ok(SecretRef::Literal(value.to_string()));
    }
    let Some(table) = item.as_table_like() else {
        return Err("must be a string or a reference such as { env = \"NAME\" }".to_string());
    };
    let mut entries = table.iter();
    match (entries.next(), entries.next()) {
        (Some(("env", value)), None) => value
            .as_str()
            .map(|name| SecretRef::Env(name.to_string()))
            .ok_or_else(|| "`env` must be a string (the variable name)".to_string()),
        (Some(("cmd", value)), None) => value
            .as_array()
            .and_then(|array| {
                array
                    .iter()
                    .map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .and_then(CommandLine::new)
            .map(SecretRef::Command)
            .ok_or_else(|| {
                "`cmd` must be an array of strings: the program and its arguments".to_string()
            }),
        (Some(("keychain", value)), None) => keychain_item(value)
            .map(SecretRef::Keychain)
            .ok_or_else(|| {
                "`keychain` must be a table with a non-empty `service` (without `/`) and a non-empty `account` (strings), for example { keychain = { service = \"aurl\", account = \"idp\" } }".to_string()
            }),
        (Some((source, _)), None) => Err(format!(
            "has an unsupported source `{}` (supported: env, cmd, keychain)",
            source
        )),
        _ => Err("must have exactly one source such as { env = \"NAME\" }".to_string()),
    }
}

fn keychain_item(value: &Item) -> Option<KeychainItem> {
    let table = value.as_table_like()?;
    if table.len() != 2 {
        return None;
    }
    let text = |name: &str| table.get(name)?.as_str();
    KeychainItem::new(text("service")?, text("account")?)
}

pub fn to_value(secret: &SecretRef) -> Value {
    match secret {
        SecretRef::Literal(s) => Value::from(s.as_str()),
        SecretRef::Env(name) => {
            let mut table = InlineTable::new();
            table.insert("env", Value::from(name.as_str()));
            Value::InlineTable(table)
        }
        SecretRef::Command(line) => {
            let words = std::iter::once(line.program())
                .chain(line.args().iter().map(String::as_str))
                .collect::<Array>();
            let mut table = InlineTable::new();
            table.insert("cmd", Value::Array(words));
            Value::InlineTable(table)
        }
        SecretRef::Keychain(item) => {
            let mut inner = InlineTable::new();
            inner.insert("service", Value::from(item.service()));
            inner.insert("account", Value::from(item.account()));
            let mut table = InlineTable::new();
            table.insert("keychain", Value::InlineTable(inner));
            Value::InlineTable(table)
        }
    }
}

#[derive(Clone, Copy)]
pub enum Arguments {
    Each(&'static str),
    Hidden,
}

#[derive(Clone, Copy)]
pub struct Masking {
    pub literal: &'static str,
    pub arguments: Arguments,
}

fn quote(value: &str) -> String {
    Value::from(value).to_string().trim().to_string()
}

pub fn masked(secret: &SecretRef, masking: Masking) -> String {
    match secret {
        SecretRef::Literal(_) => masking.literal.to_string(),
        SecretRef::Env(name) => format!("{{ env = {} }}", quote(name)),
        SecretRef::Command(line) => match masking.arguments {
            Arguments::Each(mask) => {
                let words: Vec<String> = std::iter::once(quote(line.program()))
                    .chain(line.args().iter().map(|_| mask.to_string()))
                    .collect();
                format!("{{ cmd = [{}] }}", words.join(", "))
            }
            Arguments::Hidden => {
                format!("{{ cmd = {} }} (arguments hidden)", quote(line.program()))
            }
        },
        SecretRef::Keychain(item) => format!(
            "{{ keychain = {{ service = {}, account = {} }} }}",
            quote(item.service()),
            quote(item.account())
        ),
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use proptest::prelude::*;
    use toml_edit::DocumentMut;

    fn command(words: &[&str]) -> SecretRef {
        SecretRef::Command(CommandLine::new(words.iter().map(|w| w.to_string()).collect()).unwrap())
    }

    fn parse_text(text: &str) -> Result<SecretRef, String> {
        let doc: DocumentMut = format!("secret = {}", text).parse().unwrap();
        parse(&doc["secret"])
    }

    fn round_trip(secret: &SecretRef) -> Result<SecretRef, String> {
        parse_text(&to_value(secret).to_string())
    }

    #[test]
    fn parse_reads_a_command_a_table_and_a_literal() {
        assert_eq!(
            parse_text("{ cmd = [\"op\", \"read\", \"op://v/i/f\"] }"),
            Ok(command(&["op", "read", "op://v/i/f"]))
        );
        let doc: DocumentMut = "[secret]\nenv = \"X\"\n".parse().unwrap();
        assert_eq!(parse(&doc["secret"]), Ok(SecretRef::Env("X".into())));
        assert_eq!(
            parse_text("\"plain\""),
            Ok(SecretRef::Literal("plain".into()))
        );
    }

    #[test]
    fn parse_rejects_a_command_that_is_not_a_list_with_a_program() {
        for value in [
            "\"op read s3cret\"",
            "[]",
            "[\"\"]",
            "[\"op\", 1, \"s3cret\"]",
        ] {
            let message = parse_text(&format!("{{ cmd = {} }}", value)).unwrap_err();
            assert!(message.contains("`cmd` must be an array"), "{}", message);
            assert!(!message.contains("s3cret"), "{}", message);
        }
    }

    #[test]
    fn parse_rejects_unknown_sources_and_wrong_shapes() {
        let message = parse_text("{ vault = \"item\" }").unwrap_err();
        assert!(message.contains("`vault`") && message.contains("env, cmd, keychain"));
        for bad in ["{ }", "{ env = \"A\", cmd = \"b\" }", "5", "{ env = 1 }"] {
            assert!(parse_text(bad).is_err(), "{}", bad);
        }
    }

    #[test]
    fn a_written_command_is_read_back() {
        let secret = command(&["op", "read", "a \"quoted\" value"]);
        assert_eq!(round_trip(&secret), Ok(secret));
    }

    #[test]
    fn a_keychain_reference_needs_a_non_empty_service_and_account_and_nothing_else() {
        assert_eq!(
            parse_text("{ keychain = { service = \"aurl\", account = \"idp/client_secret\" } }"),
            Ok(SecretRef::Keychain(
                KeychainItem::new("aurl", "idp/client_secret").unwrap()
            ))
        );
        for bad in [
            "{ keychain = \"item\" }",
            "{ keychain = { service = \"aurl\" } }",
            "{ keychain = { account = \"idp\" } }",
            "{ keychain = { service = \"\", account = \"idp\" } }",
            "{ keychain = { service = \"aurl\", account = \"\" } }",
            "{ keychain = { service = \"aurl\", account = 1 } }",
            "{ keychain = { service = \"a/b\", account = \"c\" } }",
            "{ keychain = { service = \"aurl\", account = \"idp\", extra = \"x\" } }",
        ] {
            let message = parse_text(bad).unwrap_err();
            assert!(message.contains("`keychain`"), "{}: {}", bad, message);
        }
    }

    const STARS: Masking = Masking {
        literal: "\"***\"",
        arguments: Arguments::Each("\"***\""),
    };
    const REDACTED: Masking = Masking {
        literal: "<redacted>",
        arguments: Arguments::Hidden,
    };

    fn every_source() -> Vec<SecretRef> {
        vec![
            SecretRef::Literal("SECRET-literal".into()),
            SecretRef::Env("IDP_SECRET".into()),
            command(&["op", "read", "SECRET-arg"]),
            SecretRef::Keychain(KeychainItem::new("aurl", "idp").unwrap()),
        ]
    }

    #[test]
    fn masking_keeps_the_wording_of_each_caller_and_shows_no_secret_value() {
        let shown = |masking| -> Vec<String> {
            every_source().iter().map(|s| masked(s, masking)).collect()
        };
        assert_eq!(
            shown(STARS),
            [
                "\"***\"",
                "{ env = \"IDP_SECRET\" }",
                "{ cmd = [\"op\", \"***\", \"***\"] }",
                "{ keychain = { service = \"aurl\", account = \"idp\" } }",
            ]
        );
        assert_eq!(
            shown(REDACTED),
            [
                "<redacted>",
                "{ env = \"IDP_SECRET\" }",
                "{ cmd = \"op\" } (arguments hidden)",
                "{ keychain = { service = \"aurl\", account = \"idp\" } }",
            ]
        );
    }

    #[test]
    fn names_with_non_ascii_or_control_characters_are_quoted_as_toml() {
        let name = "名前\t\u{1}x";
        let secret = SecretRef::Env(name.into());
        let text = masked(&secret, REDACTED);
        assert!(!text.contains("\\u{"), "{}", text);
        assert_eq!(parse_text(&text), Ok(secret));
    }

    proptest! {
        #[test]
        fn a_keychain_reference_round_trips_for_any_service_and_account(
            service in "[^/]+",
            account in ".+",
        ) {
            let secret = SecretRef::Keychain(KeychainItem::new(service, account).unwrap());
            prop_assert_eq!(round_trip(&secret), Ok(secret));
        }

        #[test]
        fn the_masked_text_of_a_name_parses_back_to_the_name(name in "\\PC{1,40}") {
            let secret = SecretRef::Env(name);
            prop_assert_eq!(parse_text(&masked(&secret, REDACTED)), Ok(secret));
        }
    }
}
