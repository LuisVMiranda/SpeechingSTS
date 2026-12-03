mod callback;
mod storage;

use crate::rewrite::{bounded, http_error, network_error, Provider, OPENAI_API};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use reqwest::Client;
use ring::{
    digest,
    rand::{SecureRandom, SystemRandom},
    signature,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use url::Url;

const ISSUER: &str = "https://auth.openai.com";
const AUTHORIZE: &str = "https://auth.openai.com/api/accounts/authorize";
const TOKEN: &str = "https://auth.openai.com/api/accounts/oauth/token";
const SCOPES: &str =
    "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
const PLAN_SCOPE: &str = "chatgpt.tokens.use.direct";
const MAX_JSON: usize = 1024 * 1024;
const STORAGE_ERROR: &str = "Could not access protected ChatGPT credentials.";
const IDENTITY_ERROR: &str = "Could not verify the ChatGPT account identity.";
pub const RECONNECT: &str = "Reconnect ChatGPT in Settings and check that plan usage is enabled.";
pub const SIGNED_OUT_LOCAL: &str =
    "Signed out here. Open ChatGPT settings to confirm remote disconnection.";
pub const USAGE_LIMIT: &str = "ChatGPT plan usage limit reached.";

#[derive(Default, Serialize, Deserialize)]
struct AuthFile {
    host_id: String,
    active: Option<String>,
    profiles: Vec<Profile>,
    #[serde(default)]
    plan_connected_before: bool,
}

#[derive(Serialize, Deserialize)]
struct Profile {
    client_id: String,
    subject: String,
    email: String,
    tokens: Option<Tokens>,
}

#[derive(Serialize, Deserialize)]
struct Tokens {
    access_token: String,
    refresh_token: String,
    id_token: String,
    scope: String,
    expires_at: u64,
}

#[derive(Deserialize)]
struct TokenReply {
    access_token: String,
    refresh_token: Option<String>,
    id_token: Option<String>,
    scope: String,
    expires_in: u64,
    token_type: String,
}

impl Tokens {
    fn from_reply(reply: TokenReply, checked_id_token: String) -> Result<Self, &'static str> {
        let refresh_token = reply
            .refresh_token
            .filter(|value| !value.is_empty())
            .ok_or(RECONNECT)?;
        if !reply.token_type.eq_ignore_ascii_case("bearer")
            || reply.access_token.is_empty()
            || reply.expires_in == 0
        {
            return Err(RECONNECT);
        }
        Ok(Self {
            access_token: reply.access_token,
            refresh_token,
            id_token: checked_id_token,
            scope: reply.scope,
            expires_at: now().saturating_add(reply.expires_in),
        })
    }

    fn sharing(&self) -> bool {
        self.scope
            .split_ascii_whitespace()
            .any(|scope| scope == PLAN_SCOPE)
    }
}

#[derive(Default)]
pub struct Accounts {
    pub active: Option<String>,
    pub profiles: Vec<Account>,
}

pub struct Account {
    pub id: String,
    pub label: String,
    pub signed_in: bool,
    pub sharing: bool,
}

#[derive(Deserialize)]
pub struct Model {
    pub slug: String,
    pub display_name: String,
    visibility: String,
}

pub fn accounts() -> Result<Accounts, &'static str> {
    let file = storage::load()?;
    Ok(Accounts {
        active: file.active,
        profiles: file
            .profiles
            .iter()
            .enumerate()
            .map(|(index, profile)| Account {
                id: profile.client_id.clone(),
                label: format!("{} · {}", profile.email, index + 1),
                signed_in: profile.tokens.is_some(),
                sharing: profile.tokens.as_ref().is_some_and(Tokens::sharing),
            })
            .collect(),
    })
}

pub fn select(id: String) -> Result<(), &'static str> {
    let _guard = storage::lock()?;
    let mut file = storage::load()?;
    if !file.profiles.iter().any(|p| p.client_id == id) {
        return Err(RECONNECT);
    }
    file.active = Some(id);
    storage::save(&file)
}

pub async fn sign_in(http: &Client, existing_id: Option<String>) -> Result<bool, &'static str> {
    let _guard = storage::lock()?;
    let mut file = storage::load()?;
    if file.host_id.is_empty() {
        file.host_id = host_id()?;
        storage::save(&file)?;
    }
    let previous = existing_id
        .as_ref()
        .and_then(|id| file.profiles.iter().find(|p| &p.client_id == id));
    if existing_id.is_some() && previous.is_none() {
        return Err(RECONNECT);
    }
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .map_err(|_| "Could not open the local ChatGPT sign-in callback.")?;
    let port = listener
        .local_addr()
        .map_err(|_| "Could not open the local ChatGPT sign-in callback.")?
        .port();
    let redirect = format!("http://127.0.0.1:{port}{}", callback::PATH);
    let proof = Proof::new()?;
    let url = proof.authorize(&file.host_id, &redirect, previous);
    webbrowser::open(url.as_str())
        .map_err(|_| "Could not open the browser for ChatGPT sign-in.")?;
    let grant = callback::wait(listener, &proof.state, existing_id.as_deref()).await?;
    let reply = token_request(
        http,
        &[
            ("grant_type", "authorization_code"),
            ("client_id", &grant.client_id),
            ("code", &grant.code),
            ("code_verifier", &proof.verifier),
            ("redirect_uri", &redirect),
            ("resource", OPENAI_API),
        ],
    )
    .await
    .map_err(TokenError::message)?;
    let id_token = reply.id_token.clone().ok_or(IDENTITY_ERROR)?;
    let identity = verify_identity(http, &id_token, &grant.client_id, &proof.nonce).await?;
    if previous.is_some_and(|profile| profile.subject != identity.sub) {
        return Err(IDENTITY_ERROR);
    }
    let client_id = grant.client_id;
    let tokens = Tokens::from_reply(reply, id_token)?;
    let first_plan_connection = tokens.sharing() && !file.plan_connected_before;
    file.plan_connected_before |= tokens.sharing();
    let profile = Profile {
        client_id: client_id.clone(),
        subject: identity.sub,
        email: identity.email,
        tokens: Some(tokens),
    };
    if let Some(old) = file.profiles.iter_mut().find(|p| p.client_id == client_id) {
        if old.subject != profile.subject {
            return Err(IDENTITY_ERROR);
        }
        *old = profile;
    } else {
        file.profiles.push(profile);
    }
    file.active = Some(client_id);
    storage::save(&file)?;
    Ok(first_plan_connection)
}

pub async fn sign_out(http: &Client, id: &str) -> Result<(), &'static str> {
    let _guard = storage::lock()?;
    let mut file = storage::load()?;
    let profile = file
        .profiles
        .iter_mut()
        .find(|p| p.client_id == id)
        .ok_or(RECONNECT)?;
    let Some(tokens) = profile.tokens.take() else {
        return Ok(());
    };
    let revoked = revoke(http, id, &tokens.refresh_token).await;
    storage::save(&file)?;
    revoked.ok_or(SIGNED_OUT_LOCAL)
}

async fn revoke(http: &Client, id: &str, refresh_token: &str) -> Option<()> {
    let discovery = http
        .get(format!("{ISSUER}/.well-known/openid-configuration"))
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    let bytes = bounded(discovery, MAX_JSON).await.ok()?;
    let metadata: Value = serde_json::from_slice(&bytes).ok()?;
    let endpoint = Url::parse(metadata["revocation_endpoint"].as_str()?).ok()?;
    if metadata["issuer"] != ISSUER
        || endpoint.origin().ascii_serialization() != ISSUER
        || !endpoint.username().is_empty()
        || endpoint.password().is_some()
    {
        return None;
    }
    for attempt in 0..2 {
        let response = http
            .post(endpoint.clone())
            .timeout(Duration::from_secs(10))
            .form(&[
                ("token", refresh_token),
                ("token_type_hint", "refresh_token"),
                ("client_id", id),
            ])
            .send()
            .await;
        match response {
            Ok(response) if response.status() == 200 => return Some(()),
            Ok(response) if !response.status().is_server_error() => return None,
            _ if attempt == 0 => tokio::time::sleep(Duration::from_millis(500)).await,
            _ => break,
        }
    }
    None
}

pub async fn models(http: &Client, id: &str) -> Result<Vec<Model>, &'static str> {
    #[derive(Deserialize)]
    struct Catalog {
        models: Vec<Model>,
    }
    let token = access_token(http, id).await?;
    let response = http
        .get(format!("{OPENAI_API}/models"))
        .bearer_auth(token)
        .send()
        .await
        .map_err(network_error)?;
    if !response.status().is_success() {
        return Err(http_error(response.status(), Provider::ChatGpt));
    }
    let catalog: Catalog = serde_json::from_slice(&bounded(response, MAX_JSON).await?)
        .map_err(|_| "Could not read the ChatGPT model list.")?;
    Ok(catalog
        .models
        .into_iter()
        .filter(|model| model.visibility == "list" && !model.slug.is_empty())
        .collect())
}

pub async fn access_token(http: &Client, id: &str) -> Result<String, &'static str> {
    let _guard = storage::lock()?;
    let mut file = storage::load()?;
    let profile = file
        .profiles
        .iter_mut()
        .find(|p| p.client_id == id)
        .ok_or(RECONNECT)?;
    let tokens = profile
        .tokens
        .as_ref()
        .filter(|tokens| tokens.sharing())
        .ok_or(RECONNECT)?;
    if tokens.expires_at > now().saturating_add(60) {
        return Ok(tokens.access_token.clone());
    }
    match token_request(
        http,
        &[
            ("grant_type", "refresh_token"),
            ("client_id", id),
            ("refresh_token", &tokens.refresh_token),
            ("resource", OPENAI_API),
        ],
    )
    .await
    {
        Ok(reply) => {
            let replacement = Tokens::from_reply(reply, tokens.id_token.clone())?;
            let usable = replacement
                .sharing()
                .then(|| replacement.access_token.clone());
            profile.tokens = Some(replacement);
            storage::save(&file)?;
            usable.ok_or(RECONNECT)
        }
        Err(TokenError::Expired) => {
            profile.tokens = None;
            storage::save(&file)?;
            Err(RECONNECT)
        }
        Err(error) => Err(error.message()),
    }
}

enum TokenError {
    Expired,
    Other(&'static str),
}
impl TokenError {
    fn message(self) -> &'static str {
        match self {
            Self::Expired => RECONNECT,
            Self::Other(message) => message,
        }
    }
}

async fn token_request(http: &Client, form: &[(&str, &str)]) -> Result<TokenReply, TokenError> {
    let response = http
        .post(TOKEN)
        .timeout(Duration::from_secs(20))
        .form(form)
        .send()
        .await
        .map_err(|error| TokenError::Other(network_error(error)))?;
    let status = response.status();
    let bytes = bounded(response, MAX_JSON)
        .await
        .map_err(TokenError::Other)?;
    if status.is_success() {
        return serde_json::from_slice(&bytes)
            .map_err(|_| TokenError::Other("OpenAI returned an incomplete authorization."));
    }
    let error: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    if matches!(
        error["error"].as_str(),
        Some(
            "invalid_grant"
                | "invalid_refresh_token"
                | "token_expired"
                | "refresh_token_expired"
                | "refresh_token_invalidated"
                | "refresh_token_reused"
        )
    ) {
        return Err(TokenError::Expired);
    }
    Err(TokenError::Other(if status.is_server_error() {
        "The provider is temporarily unavailable. Try again."
    } else {
        "ChatGPT sign-in was declined or unavailable."
    }))
}

struct Proof {
    state: String,
    nonce: String,
    verifier: String,
}
impl Proof {
    fn new() -> Result<Self, &'static str> {
        let random = || random_bytes::<32>().map(|bytes| URL_SAFE_NO_PAD.encode(bytes));
        Ok(Self {
            state: random()?,
            nonce: random()?,
            verifier: random()?,
        })
    }

    fn authorize(&self, host: &str, redirect: &str, profile: Option<&Profile>) -> Url {
        let mut url = Url::parse(AUTHORIZE).expect("fixed authorize URL");
        let challenge =
            URL_SAFE_NO_PAD.encode(digest::digest(&digest::SHA256, self.verifier.as_bytes()));
        let mut pairs = url.query_pairs_mut();
        pairs.extend_pairs([
            (
                "client_id",
                profile.map_or("dynamic_agent_client", |p| &p.client_id),
            ),
            ("ext_agent_host_id", host),
            ("response_type", "code"),
            ("redirect_uri", redirect),
            ("scope", SCOPES),
            ("resource", OPENAI_API),
            ("state", &self.state),
            ("nonce", &self.nonce),
            ("code_challenge_method", "S256"),
            ("code_challenge", &challenge),
        ]);
        match profile {
            None => {
                pairs.append_pair("agent_name_hint", "SpeechingSTS");
            }
            Some(p) => {
                pairs.append_pair("login_hint", &p.email);
                if let Some(tokens) = &p.tokens {
                    pairs.append_pair("id_token_hint", &tokens.id_token);
                    if !tokens.sharing() {
                        pairs.append_pair("prompt", "consent");
                    }
                }
            }
        }
        drop(pairs);
        url
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn random_bytes<const N: usize>() -> Result<[u8; N], &'static str> {
    let mut bytes = [0; N];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| "Could not start secure ChatGPT sign-in.")?;
    Ok(bytes)
}

fn host_id() -> Result<String, &'static str> {
    let mut bytes = random_bytes::<16>()?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(format!(
        "urn:uuid:{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    ))
}

#[derive(Deserialize)]
struct Identity {
    iss: String,
    sub: String,
    email: String,
    aud: Audience,
    exp: u64,
    iat: u64,
    nonce: String,
    azp: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Multiple(Vec<String>),
}

async fn verify_identity(
    http: &Client,
    token: &str,
    client: &str,
    nonce: &str,
) -> Result<Identity, &'static str> {
    let response = http
        .get(format!("{ISSUER}/.well-known/jwks.json"))
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .map_err(network_error)?
        .error_for_status()
        .map_err(|_| IDENTITY_ERROR)?;
    let jwks =
        serde_json::from_slice(&bounded(response, MAX_JSON).await?).map_err(|_| IDENTITY_ERROR)?;
    verify_signed_identity(&jwks, token, client, nonce)
}

fn verify_signed_identity(
    jwks: &Value,
    token: &str,
    client: &str,
    nonce: &str,
) -> Result<Identity, &'static str> {
    let (signed, sig) = token.rsplit_once('.').ok_or(IDENTITY_ERROR)?;
    let (header, claims) = signed.split_once('.').ok_or(IDENTITY_ERROR)?;
    let decode = |part| URL_SAFE_NO_PAD.decode(part).map_err(|_| IDENTITY_ERROR);
    let header: Value = serde_json::from_slice(&decode(header)?).map_err(|_| IDENTITY_ERROR)?;
    let kid = header["kid"]
        .as_str()
        .filter(|kid| !kid.is_empty())
        .ok_or(IDENTITY_ERROR)?;
    if header["alg"] != "RS256" {
        return Err(IDENTITY_ERROR);
    }
    let mut keys = jwks["keys"]
        .as_array()
        .ok_or(IDENTITY_ERROR)?
        .iter()
        .filter(|key| key["kid"] == kid);
    let key = keys.next().ok_or(IDENTITY_ERROR)?;
    if keys.next().is_some()
        || key["kty"] != "RSA"
        || key["alg"].as_str().is_some_and(|alg| alg != "RS256")
        || key["use"].as_str().is_some_and(|usage| usage != "sig")
    {
        return Err(IDENTITY_ERROR);
    }
    let n = decode(key["n"].as_str().ok_or(IDENTITY_ERROR)?)?;
    let e = decode(key["e"].as_str().ok_or(IDENTITY_ERROR)?)?;
    signature::RsaPublicKeyComponents { n: &n, e: &e }
        .verify(
            &signature::RSA_PKCS1_2048_8192_SHA256,
            signed.as_bytes(),
            &decode(sig)?,
        )
        .map_err(|_| IDENTITY_ERROR)?;
    let identity: Identity =
        serde_json::from_slice(&decode(claims)?).map_err(|_| IDENTITY_ERROR)?;
    let audience_ok = match &identity.aud {
        Audience::One(aud) => aud == client,
        Audience::Multiple(ids) => {
            ids.iter().any(|id| id == client)
                && (ids.len() == 1 || identity.azp.as_deref() == Some(client))
        }
    };
    if identity.iss != ISSUER
        || !audience_ok
        || identity.azp.as_deref().is_some_and(|azp| azp != client)
        || identity.exp <= now()
        || identity.iat > now().saturating_add(5)
        || identity.nonce != nonce
        || identity.sub.trim().is_empty()
        || identity.email.trim().is_empty()
    {
        return Err(IDENTITY_ERROR);
    }
    Ok(identity)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_in_uses_s256_and_reuses_issued_registration() {
        let proof = Proof::new().unwrap();
        assert_ne!(proof.state, proof.nonce);
        assert_ne!(proof.nonce, proof.verifier);
        let redirect = "http://127.0.0.1:52345/auth/callback";
        let host = host_id().unwrap();
        let new = proof.authorize(&host, redirect, None);
        let fields: std::collections::HashMap<_, _> = new.query_pairs().into_owned().collect();
        assert_eq!(fields["client_id"], "dynamic_agent_client");
        assert_eq!(fields["agent_name_hint"], "SpeechingSTS");
        assert_eq!(fields["resource"], OPENAI_API);
        assert_eq!(fields["redirect_uri"], redirect);
        assert!(fields["scope"].contains(PLAN_SCOPE));
        assert_eq!(fields["code_challenge_method"], "S256");
        assert_eq!(
            fields["code_challenge"],
            URL_SAFE_NO_PAD.encode(digest::digest(&digest::SHA256, proof.verifier.as_bytes()))
        );
        assert!(!new.as_str().contains(&proof.verifier));
        let profile = Profile {
            client_id: "oaiapp_test".into(),
            subject: "synthetic".into(),
            email: "test@example.org".into(),
            tokens: None,
        };
        let returning = proof.authorize(&host, redirect, Some(&profile));
        let fields: std::collections::HashMap<_, _> =
            returning.query_pairs().into_owned().collect();
        assert_eq!(fields["client_id"], "oaiapp_test");
        assert_eq!(fields["ext_agent_host_id"], host);
        assert!(!fields.contains_key("agent_name_hint"));
    }

    #[test]
    fn callback_rejects_wrong_state_path_and_registration() {
        let expected = "test-state";
        assert!(callback::parse(
            "/auth/callback?code=sample&client_id=oaiapp_test&state=wrong",
            expected,
            None
        )
        .is_none());
        assert!(callback::parse("/not-a-callback?state=test-state", expected, None).is_none());
        assert!(callback::parse(
            "/auth/callback?state=test-state&state=duplicate",
            expected,
            None
        )
        .is_none());
        assert!(callback::parse(
            "/auth/callback?code=sample&client_id=oaiapp_other&state=test-state",
            expected,
            Some("oaiapp_test")
        )
        .unwrap()
        .is_err());
        assert!(callback::parse(
            "/auth/callback?error=access_denied&state=test-state",
            expected,
            None
        )
        .unwrap()
        .is_err());
        let grant = callback::parse(
            "/auth/callback?code=sample&client_id=oaiapp_test&state=test-state",
            expected,
            None,
        )
        .unwrap()
        .unwrap();
        assert_eq!(grant.client_id, "oaiapp_test");
        let grant = callback::parse(
            "/auth/callback?code=sample&state=test-state",
            expected,
            Some("oaiapp_test"),
        )
        .unwrap()
        .unwrap();
        assert_eq!(grant.client_id, "oaiapp_test");
    }

    #[test]
    fn signed_in_identity_does_not_imply_plan_permission() {
        let mut tokens = Tokens {
            access_token: "synthetic".into(),
            refresh_token: "synthetic".into(),
            id_token: "synthetic".into(),
            scope: "openid email resource.invoke".into(),
            expires_at: now() + 60,
        };
        assert!(!tokens.sharing());
        tokens.scope.push_str(" chatgpt.tokens.use.direct");
        assert!(tokens.sharing());
    }
}
