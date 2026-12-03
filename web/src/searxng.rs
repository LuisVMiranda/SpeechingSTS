use super::{search_model::read_json, source_link, Source};
use serde_json::{json, Value};
use url::{Host, Url};

const FETCH_ERROR: &str = "Could not reach the configured SearXNG search endpoint.";
const MAX_RESULTS: usize = 5;

pub(crate) fn searxng_endpoint(input: &str) -> Result<Url, &'static str> {
    let mut url = Url::parse(input.trim()).map_err(|_| "Enter a valid SearXNG URL in settings.")?;
    let loopback = match url.host() {
        Some(Host::Domain(host)) => host == "localhost",
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    };
    if url.scheme() != "https" && !(url.scheme() == "http" && loopback) {
        return Err("Use HTTPS for SearXNG, or HTTP on localhost.");
    }
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("The SearXNG URL cannot contain credentials, a query, or a fragment.");
    }
    let path = url.path().trim_end_matches('/');
    let path = if path.ends_with("/search") {
        path.to_owned()
    } else {
        format!("{path}/search")
    };
    url.set_path(&path);
    Ok(url)
}

pub(super) async fn search(
    client: Option<&reqwest::Client>,
    endpoint: &Url,
    query: &str,
) -> Result<(Value, Vec<Source>), &'static str> {
    let response = client
        .ok_or(FETCH_ERROR)?
        .post(endpoint.clone())
        .form(&[("q", query), ("format", "json")])
        .send()
        .await
        .map_err(|_| FETCH_ERROR)?;
    match response.status().as_u16() {
        200 => {}
        403 => return Err("SearXNG refused the lookup. Check that JSON output is enabled and that this instance allows API requests."),
        429 => return Err("SearXNG is rate limiting requests. Try again later."),
        _ => return Err(FETCH_ERROR),
    }
    let data = read_json(response)
        .await
        .ok_or("SearXNG did not return valid JSON search results.")?;
    search_results(&data)
}

fn search_results(data: &Value) -> Result<(Value, Vec<Source>), &'static str> {
    let mut links: Vec<Source> = Vec::new();
    let mut results = Vec::new();
    if let Some(items) = data["results"].as_array() {
        for item in items {
            let Some(link) = item["url"]
                .as_str()
                .and_then(|url| source_link(url, item["title"].as_str()))
            else {
                continue;
            };
            if links.iter().any(|existing| existing.url == link.url) {
                continue;
            }
            let snippet: String = item["content"]
                .as_str()
                .unwrap_or_default()
                .split_whitespace()
                .flat_map(|word| word.chars().chain(std::iter::once(' ')))
                .take(500)
                .collect();
            results.push(json!({"title":link.title,"url":link.url,"snippet":snippet.trim_end()}));
            links.push(link);
            if links.len() == MAX_RESULTS {
                break;
            }
        }
    }
    if results.is_empty() {
        return Err("SearXNG found no usable sources for that question.");
    }
    Ok((json!({"results":results}), links))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_base_urls_and_rejects_credentials_and_remote_cleartext() {
        for input in [
            "https://example.org/searx/",
            "https://example.org/searx/search",
            "https://example.org/searx/search/",
        ] {
            assert_eq!(
                searxng_endpoint(input).unwrap().as_str(),
                "https://example.org/searx/search"
            );
        }
        assert_eq!(
            searxng_endpoint("http://[::1]:8080").unwrap().path(),
            "/search"
        );
        for invalid in [
            "file:///search",
            "http://example.org",
            "https://a@b.org/search",
            "https://b.org/?q=secret",
            "https://b.org/#fragment",
        ] {
            assert!(searxng_endpoint(invalid).is_err());
        }
    }
}
