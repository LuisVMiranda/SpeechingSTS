//! Google Live grounding data shared by the desktop app and web relay.
use serde::Serialize;
use serde_json::Value;
use url::Url;

#[path = "search_model.rs"]
mod search_model;
#[path = "searxng.rs"]
mod searxng;
pub(crate) use search_model::{SearchModel, SearchReply, SearchSession};
pub(crate) use searxng::searxng_endpoint;

pub(crate) const MAX_SOURCES: usize = 12;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct Source {
    pub title: String,
    pub url: String,
}

pub(crate) fn sources(content: &Value) -> Vec<Source> {
    let mut sources = Vec::new();
    if let Some(chunks) = content
        .pointer("/groundingMetadata/groundingChunks")
        .and_then(Value::as_array)
    {
        for chunk in chunks {
            if let Some(source) = web_source(&chunk["web"]) {
                merge(&mut sources, std::iter::once(source));
                if sources.len() == MAX_SOURCES {
                    break;
                }
            }
        }
    }
    sources
}

fn web_source(web: &Value) -> Option<Source> {
    source_link(web["uri"].as_str()?, web["title"].as_str())
}

fn source_link(raw: &str, title: Option<&str>) -> Option<Source> {
    if raw.len() > 4096 {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    if !matches!(url.scheme(), "https" | "http")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let title = title
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .unwrap_or(url.host_str()?);
    Some(Source {
        title: title
            .chars()
            .filter(|c| !c.is_control())
            .take(180)
            .collect(),
        url: url.into(),
    })
}

pub(crate) fn merge(target: &mut Vec<Source>, sources: impl IntoIterator<Item = Source>) {
    for source in sources {
        if target.len() >= MAX_SOURCES {
            break;
        }
        if !target.iter().any(|existing| existing.url == source.url) {
            target.push(source);
        }
    }
}
