use anyhow::{Result, bail};
use percent_encoding::percent_decode_str;
use reqwest::{Client, StatusCode, header};

/// What the server tells us about a file before downloading it.
#[derive(Debug, Clone, PartialEq)]
pub struct Probe {
    /// URL after redirects.
    pub url: String,
    pub size: Option<u64>,
    /// The server honours `Range` and the size is known.
    pub resumable: bool,
    /// `ETag` or `Last-Modified`, used to detect a changed file on resume.
    pub validator: Option<String>,
    pub file_name: String,
}

pub fn request(client: &Client, url: &str, headers: &[(String, String)]) -> reqwest::RequestBuilder {
    headers
        .iter()
        .fold(client.get(url), |req, (k, v)| req.header(k.as_str(), v.as_str()))
}

/// Asks for the first byte only: a 206 reply proves range support and
/// carries the total size in `Content-Range`.
pub async fn probe(client: &Client, url: &str, headers: &[(String, String)]) -> Result<Probe> {
    let resp = request(client, url, headers)
        .header(header::RANGE, "bytes=0-0")
        .send()
        .await?;
    let status = resp.status();
    if !status.is_success() {
        bail!("server replied {status}");
    }
    let h = resp.headers();
    let text = |name: header::HeaderName| h.get(name).and_then(|v| v.to_str().ok()).map(str::to_owned);

    let (size, resumable) = if status == StatusCode::PARTIAL_CONTENT {
        let total =
            text(header::CONTENT_RANGE).and_then(|v| v.rsplit('/').next().and_then(|t| t.trim().parse::<u64>().ok()));
        (total, total.is_some())
    } else {
        (resp.content_length(), false)
    };
    let validator = text(header::ETAG).or_else(|| text(header::LAST_MODIFIED));
    let final_url = resp.url().to_string();
    let file_name = text(header::CONTENT_DISPOSITION)
        .and_then(|v| disposition_name(&v))
        .unwrap_or_else(|| url_name(&final_url));
    Ok(Probe {
        url: final_url,
        size,
        resumable,
        validator,
        file_name: sanitize(&file_name),
    })
}

fn disposition_name(value: &str) -> Option<String> {
    let mut plain = None;
    for part in value.split(';').map(str::trim) {
        if let Some(v) = part.strip_prefix("filename*=") {
            // RFC 5987: charset'lang'percent-encoded
            let encoded = v.splitn(3, '\'').nth(2)?;
            return Some(percent_decode_str(encoded).decode_utf8_lossy().into_owned());
        }
        if let Some(v) = part.strip_prefix("filename=") {
            plain = Some(v.trim_matches('"').to_owned());
        }
    }
    plain
}

pub fn url_name(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or("");
    let path = path.split_once("://").map_or(path, |(_, rest)| rest);
    let last = path
        .split_once('/')
        .map_or("", |(_, p)| p)
        .rsplit('/')
        .next()
        .unwrap_or("");
    let name = percent_decode_str(last).decode_utf8_lossy();
    if name.is_empty() {
        "download".into()
    } else {
        sanitize(&name)
    }
}

pub fn sanitize(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c == '/' || c == '\\' || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim().trim_start_matches('.').to_owned();
    if cleaned.is_empty() { "download".into() } else { cleaned }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(url_name("https://x.org/a/b/file%20one.iso?x=1"), "file one.iso");
        assert_eq!(url_name("https://x.org/"), "download");
        assert_eq!(
            disposition_name("attachment; filename=\"a.zip\"").as_deref(),
            Some("a.zip")
        );
        assert_eq!(
            disposition_name("attachment; filename=\"a.zip\"; filename*=UTF-8''t%C3%A9st.zip").as_deref(),
            Some("tést.zip")
        );
        assert_eq!(sanitize("../../etc/passwd"), "_.._etc_passwd");
    }
}
