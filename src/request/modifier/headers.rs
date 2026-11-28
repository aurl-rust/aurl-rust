use super::RequestError;
use super::RequestModifier;
use crate::oauth2::OAuth2Config;
use crate::options::Opts;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::RequestBuilder;
use std::str::FromStr;

// ヘッダー名は大文字小文字を区別しない（HeaderName は小文字に正規化される）
pub struct Headers {
    map: HeaderMap,
}

impl Headers {
    pub fn with_capacity(cap: usize) -> Headers {
        Headers {
            map: HeaderMap::with_capacity(cap),
        }
    }

    // 同名ヘッダーは上書きせず追加する（curl の -H と同じ）
    pub fn append(&mut self, name: &str, value: &str) -> Result<(), RequestError> {
        let (name, value) = parse(name, value)?;
        self.map.append(name, value);
        Ok(())
    }

    // 同名ヘッダーがまだ無いときだけ設定する
    pub fn add_if_absent(&mut self, name: &str, value: &str) -> Result<(), RequestError> {
        let (name, value) = parse(name, value)?;
        self.map.entry(name).or_insert(value);
        Ok(())
    }

    pub fn add_if_absent_opt(
        &mut self,
        name: &str,
        value: Option<&str>,
    ) -> Result<(), RequestError> {
        match value {
            Some(value) => self.add_if_absent(name, value),
            None => Ok(()),
        }
    }

    #[cfg(test)]
    pub fn get_all(&self, name: &str) -> Vec<&str> {
        self.map
            .get_all(name)
            .iter()
            .map(|v| v.to_str().unwrap())
            .collect()
    }
}

fn parse(name: &str, value: &str) -> Result<(HeaderName, HeaderValue), RequestError> {
    let header_name = HeaderName::from_str(name.trim())
        .map_err(|e| RequestError::InvalidHeader(format!("{}: {}", name, e)))?;
    let header_value = HeaderValue::from_str(value.trim())
        .map_err(|e| RequestError::InvalidHeader(format!("{}: {}", name, e)))?;
    Ok((header_name, header_value))
}

impl RequestModifier for Headers {
    fn modify(
        self,
        request: RequestBuilder,
        _: &Opts,
        _: &OAuth2Config,
    ) -> Result<RequestBuilder, RequestError> {
        Ok(request.headers(self.map))
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn name_is_case_insensitive() {
        let mut headers = Headers::with_capacity(2);
        headers.append("User-Agent", "mine").unwrap();
        headers.add_if_absent("user-agent", "default").unwrap();
        assert_eq!(headers.get_all("user-agent"), vec!["mine"]);
    }

    #[test]
    fn value_is_trimmed() {
        let mut headers = Headers::with_capacity(1);
        headers.append("X-A", " 1 ").unwrap();
        assert_eq!(headers.get_all("x-a"), vec!["1"]);
    }

    #[test]
    fn same_name_is_appended() {
        let mut headers = Headers::with_capacity(2);
        headers.append("Accept", "text/plain").unwrap();
        headers.append("accept", "application/json").unwrap();
        assert_eq!(
            headers.get_all("accept"),
            vec!["text/plain", "application/json"]
        );
    }

    #[test]
    fn invalid_name_is_error() {
        let mut headers = Headers::with_capacity(1);
        assert!(headers.append("bad name", "1").is_err());
    }
}
