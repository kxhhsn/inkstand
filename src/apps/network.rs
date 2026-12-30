//! What applications ask from the network: only hosts that they have named,
//! which the user could read before the installation.

use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use reqwest::Method;
use serde_json::{Map, Value};

use super::engine::Request;
use crate::http::{self, Http};
use crate::urls::Parts;

const PATIENCE: Duration = Duration::from_secs(20);
const LARGEST: usize = 4 * 1024 * 1024;

fn allowed(hosts: &[String], host: &str) -> bool {
    hosts.iter().any(|wanted| match wanted.strip_prefix("*.") {
        Some(all) => host.strip_suffix(all).is_some_and(|rest| rest.ends_with('.')),
        None => wanted.eq_ignore_ascii_case(host),
    })
}

pub async fn ask(http: Arc<Http>, request: Request) -> Result<(u16, String), String> {
    let Request { hosts, url, method, headers, body } = request;
    let parts =
        Parts::split(&url).filter(|parts| matches!(parts.scheme.as_str(), "http" | "https") && !parts.has_user());
    let host = parts.and_then(|parts| parts.host()).ok_or("fetch: the address is not valid")?;
    if !allowed(&hosts, &host) {
        return Err(format!("fetch: {host} is not in \"network\" of app.json"));
    }
    let method = Method::from_bytes(method.as_bytes()).map_err(|_| "fetch: unknown method")?;
    // A name has to lead to the Internet. Whoever means a device at home
    // writes down its address.
    let client = if host.parse::<IpAddr>().is_ok() { http.lan() } else { http.media() };
    let mut request = client.request(method, &url).timeout(PATIENCE);
    let headers: Map<String, Value> = serde_json::from_str(&headers).unwrap_or_default();
    for (name, value) in &headers {
        let value = value.as_str().map_or_else(|| value.to_string(), str::to_string);
        request = request.header(name, value);
    }
    if let Some(body) = body {
        request = request.body(body);
    }
    let response = request.send().await.map_err(|e| {
        let why = if e.is_timeout() { "no answer in time" } else { "no connection" };
        format!("fetch: {why} ({host})")
    })?;
    if !response.url().host_str().is_some_and(|host| allowed(&hosts, host)) {
        return Err("fetch: the answer comes from a host that is not in \"network\" of app.json".into());
    }
    let status = response.status().as_u16();
    let body = http::body(response, LARGEST).await.map_err(|_| "fetch: the answer is damaged or larger than 4 MB")?;
    Ok((status, String::from_utf8_lossy(&body).into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_named_hosts_are_asked() {
        let hosts = ["api.example.com", "*.example.org", "192.168.1.9"].map(String::from);
        for good in ["api.example.com", "API.example.com", "a.example.org", "a.b.example.org", "192.168.1.9"] {
            assert!(allowed(&hosts, good), "{good}");
        }
        for bad in ["example.com", "x.api.example.com", "example.org", "badexample.org", "192.168.1.1", ""] {
            assert!(!allowed(&hosts, bad), "{bad}");
        }
    }

    #[tokio::test]
    async fn what_is_not_named_is_refused_before_anything_is_sent() {
        let ask = |url: &str| {
            let request = Request {
                hosts: vec!["a.example".into()],
                url: url.into(),
                method: "GET".into(),
                headers: "{}".into(),
                body: None,
            };
            ask(Http::offline().into(), request)
        };
        for url in
            ["https://b.example/", "ftp://a.example/", "a.example", "https://me@a.example/", "file:///etc/passwd"]
        {
            assert!(ask(url).await.unwrap_err().starts_with("fetch: "), "{url}");
        }
    }
}
