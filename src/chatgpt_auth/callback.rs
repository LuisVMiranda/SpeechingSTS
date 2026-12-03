use std::time::Duration;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};
use url::Url;

pub(super) const PATH: &str = "/auth/callback";

pub(super) struct Grant {
    pub code: String,
    pub client_id: String,
}

pub(super) async fn wait(
    listener: TcpListener,
    state: &str,
    existing_id: Option<&str>,
) -> Result<Grant, &'static str> {
    tokio::time::timeout(Duration::from_secs(180), async {
        loop {
            let (mut stream, _) = listener.accept().await.map_err(|_| "Could not receive the ChatGPT browser callback.")?;
            let Ok(Ok(target)) = tokio::time::timeout(Duration::from_secs(2), read_target(&mut stream)).await else {
                continue;
            };
            let result = parse(&target, state, existing_id);
            let (status, body) = match &result {
                Some(Ok(_)) => ("200 OK", "Authorization received. Return to Speeching to finish connecting."),
                Some(Err(_)) => ("400 Bad Request", "Authorization could not finish. Return to Speeching."),
                None => ("404 Not Found", "No matching sign-in request."),
            };
            let response = format!("HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n{body}", body.len());
            let _ = tokio::time::timeout(Duration::from_secs(1), stream.write_all(response.as_bytes())).await;
            if let Some(result) = result {
                return result;
            }
        }
    })
    .await
    .map_err(|_| "ChatGPT sign-in timed out. Try again.")?
}

async fn read_target(stream: &mut TcpStream) -> Result<String, ()> {
    let mut request = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        let len = stream.read(&mut chunk).await.map_err(|_| ())?;
        if len == 0 || request.len() + len > 16 * 1024 {
            return Err(());
        }
        request.extend_from_slice(&chunk[..len]);
        if request.windows(4).any(|window| window == b"\r\n\r\n") {
            break;
        }
    }
    let line = std::str::from_utf8(request.split(|&byte| byte == b'\r').next().ok_or(())?)
        .map_err(|_| ())?;
    let mut fields = line.split_ascii_whitespace();
    if fields.next() != Some("GET") {
        return Err(());
    }
    Ok(fields.next().ok_or(())?.to_owned())
}

pub(super) fn parse(
    target: &str,
    expected_state: &str,
    existing_id: Option<&str>,
) -> Option<Result<Grant, &'static str>> {
    let (path, query) = target.split_once('?')?;
    if path != PATH {
        return None;
    }
    let url = Url::parse(&format!("http://127.0.0.1{PATH}?{query}")).ok()?;
    let mut fields = std::collections::HashMap::new();
    for (key, val) in url.query_pairs() {
        if fields.insert(key, val).is_some() {
            return None;
        }
    }
    if fields.get("state")?.as_ref() != expected_state {
        return None;
    }
    if fields.contains_key("error") {
        return Some(Err("ChatGPT sign-in was declined or unavailable."));
    }
    let client_id = fields
        .get("client_id")
        .map(|id| id.as_ref())
        .or(existing_id);
    let code = fields.get("code").filter(|code| !code.is_empty());
    let Some((client_id, code)) = client_id.zip(code) else {
        return Some(Err("OpenAI returned an incomplete authorization."));
    };
    if client_id.is_empty()
        || client_id.len() > 256
        || client_id == "dynamic_agent_client"
        || !client_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        || existing_id.is_some_and(|id| id != client_id)
    {
        return Some(Err("OpenAI returned a different sign-in registration."));
    }
    Some(Ok(Grant {
        code: code.to_string(),
        client_id: client_id.to_owned(),
    }))
}
