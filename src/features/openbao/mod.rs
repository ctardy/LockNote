// OpenBao sync — pull secrets from an OpenBao (or HashiCorp Vault) KV v2
// engine into the vault (Tools > Sync with OpenBao...).
//
// Scope of v1: read only. Nothing is ever written to the server.
//
//   LIST  GET {url}/v1/{mount}/metadata/{path}?list=true
//         200 -> {path} is a folder: every key not ending in "/" is read
//                (sub-folders are not walked, they are counted)
//         404 -> {path} is a single secret (when {path} is not empty)
//   READ  GET {url}/v1/{mount}/data/{path}/{key}
//         200 -> {"data":{"data":{field: value, ...}, "metadata": ...}}
//
// Each field of each secret becomes one vault entry named `{key}/{field}`
// in the category `VAULT_CATEGORY`. A string value is taken as it is; any
// other JSON value (number, bool, object...) as its compact JSON text.
//
// Rules (docs/SPEC.md "OpenBao sync"):
//   * HTTPS only; plain http only to the loopback host (127.0.0.1, ::1,
//     localhost), where nothing crosses the network. Certificates are checked
//     against the Windows store, like the updater.
//   * The token goes in the `X-Vault-Token` header and nowhere else: never
//     in a URL, a log line or an error message.
//   * Redirects are not followed (the token header must not reach another
//     host): a 3xx is an error.
//   * Every request has a timeout, every body a size cap, a listing a key
//     cap; the caller can cancel between requests (`cancel`).
//   * Nothing is applied here: `plan_import` says what an import would add
//     or update, the window shows it and asks before `apply_plan` runs. A
//     local secret is never overwritten without that confirmation and never
//     deleted (a secret gone from the server stays in the vault).
//
// Logs: `LEVEL openbao: key=value`, with the host, statuses and counts;
// never the token, a secret value, nor a secret name.

use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::Value;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::features::vault::SecretEntry;

/// Vault category the fetched secrets go to (created if missing).
pub const VAULT_CATEGORY: &str = "OpenBao";
/// KV v2 mount proposed when none is configured (OpenBao's dev default).
pub const DEFAULT_MOUNT: &str = "secret";
/// Timeout of one request, connection included.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
/// Largest response body read. A KV secret is small; a listing of
/// `MAX_KEYS` long names stays far below.
pub const MAX_RESPONSE_BYTES: usize = 1024 * 1024;
/// Most keys read from one folder.
pub const MAX_KEYS: usize = 500;
/// Longest token accepted (OpenBao tokens are about 100 characters).
pub const MAX_TOKEN_CHARS: usize = 4096;

/// What the user configures. Stored in the settings (`openbao_url`,
/// `openbao_mount`, `openbao_path`); the token is kept apart.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SyncConfig {
    pub url: String,
    pub mount: String,
    pub path: String,
}

/// A validated `SyncConfig`: where the requests go.
#[derive(Debug, Clone, PartialEq)]
pub struct Endpoint {
    /// `scheme://authority`, no trailing slash.
    base: String,
    /// Host only, for the logs.
    host: String,
    /// The host is the loopback: no proxy is used.
    loopback: bool,
    /// Mount segments, percent-encoded, joined by `/`.
    mount: String,
    /// Path segments as typed (encoded when a URL is built).
    path: Vec<String>,
}

impl Endpoint {
    pub fn host(&self) -> &str {
        &self.host
    }

    /// `{base}/v1/{mount}/metadata/{path}?list=true` (the mount root keeps
    /// its trailing slash, as the API wants for a listing).
    fn list_url(&self) -> String {
        let mut url = format!("{}/v1/{}/metadata/", self.base, self.mount);
        url.push_str(&join_encoded(&self.path));
        url.push_str("?list=true");
        url
    }

    /// `{base}/v1/{mount}/data/{path}/{extra...}`.
    fn data_url(&self, extra: &[String]) -> String {
        let all: Vec<String> = self.path.iter().chain(extra.iter()).cloned().collect();
        format!("{}/v1/{}/data/{}", self.base, self.mount, join_encoded(&all))
    }
}

/// Segments percent-encoded (RFC 3986 unreserved characters kept), joined
/// by `/`.
fn join_encoded(segments: &[String]) -> String {
    let mut out = String::new();
    for (i, seg) in segments.iter().enumerate() {
        if i > 0 {
            out.push('/');
        }
        for b in seg.bytes() {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
                out.push(char::from(b));
            } else {
                out.push_str(&format!("%{:02X}", b));
            }
        }
    }
    out
}

/// The HTTP agent of one fetch: certificates checked against the Windows
/// store (same as `updater::http_agent`), no redirect followed, statuses
/// read by the caller, one timeout per request. No proxy to the loopback
/// (a proxy cannot reach it); otherwise the proxy of the environment, as
/// for the updater.
fn agent(timeout: Duration, loopback: bool) -> ureq::Agent {
    let mut builder = ureq::Agent::config_builder()
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                .build(),
        )
        .max_redirects(0)
        .max_redirects_will_error(false)
        .http_status_as_error(false)
        .timeout_global(Some(timeout))
        .user_agent(format!("LockNote/{}", crate::updater::CURRENT_VERSION));
    if loopback {
        builder = builder.proxy(None);
    }
    builder.build().new_agent()
}

#[derive(Debug, Clone, PartialEq)]
pub enum OpenBaoError {
    /// Not an absolute `https://host[:port]` URL (path, query, user info...).
    InvalidUrl,
    /// Plain http to a host other than the loopback.
    InsecureUrl,
    InvalidMount,
    InvalidPath,
    EmptyToken,
    /// Not printable ASCII without spaces, or too long.
    InvalidToken,
    /// 401 / 403: token refused, expired, or without the right policy.
    Forbidden,
    /// Neither a folder nor a secret at that path.
    NotFound,
    /// Any other HTTP status (3xx included: redirects are not followed).
    Status(u16),
    /// Connection, DNS or TLS failure (text of the HTTP library, which never
    /// holds the token).
    Network(String),
    Timeout,
    /// The body is not the JSON of a KV v2 answer.
    InvalidResponse(String),
    /// A body over `MAX_RESPONSE_BYTES`.
    TooLarge,
    /// A folder with more than `MAX_KEYS` keys.
    TooManyKeys(usize),
    Cancelled,
}

impl std::fmt::Display for OpenBaoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidUrl => write!(f, "invalid server URL"),
            Self::InsecureUrl => write!(f, "plain http is refused outside the loopback"),
            Self::InvalidMount => write!(f, "invalid mount"),
            Self::InvalidPath => write!(f, "invalid path"),
            Self::EmptyToken => write!(f, "no token"),
            Self::InvalidToken => write!(f, "invalid token"),
            Self::Forbidden => write!(f, "access denied (403)"),
            Self::NotFound => write!(f, "nothing found at this path (404)"),
            Self::Status(s) => write!(f, "unexpected HTTP status {}", s),
            Self::Network(m) => write!(f, "network error: {}", m),
            Self::Timeout => write!(f, "the server did not answer in time"),
            Self::InvalidResponse(m) => write!(f, "invalid answer: {}", m),
            Self::TooLarge => write!(f, "answer larger than {} bytes", MAX_RESPONSE_BYTES),
            Self::TooManyKeys(n) => write!(f, "{} keys, more than the {} read at once", n, MAX_KEYS),
            Self::Cancelled => write!(f, "cancelled"),
        }
    }
}

impl std::error::Error for OpenBaoError {}

/// One fetched field. The value is wiped on drop.
#[derive(Debug, Clone, PartialEq, Zeroize, ZeroizeOnDrop)]
pub struct RemoteSecret {
    #[zeroize(skip)]
    pub name: String,
    pub value: String,
}

/// What a fetch brought back.
#[derive(Debug, Default)]
pub struct FetchReport {
    pub secrets: Vec<RemoteSecret>,
    /// Sub-folders of the listed folder (not walked).
    pub skipped_folders: usize,
    /// Listed keys whose current version is deleted or destroyed.
    pub skipped_deleted: usize,
    /// Fields whose vault name would be invalid (`[`, `]`, control
    /// character, empty) or a duplicate.
    pub skipped_invalid: usize,
}

/// Limits of one fetch (tests use small ones).
#[derive(Debug, Clone, Copy)]
pub struct FetchLimits {
    pub timeout: Duration,
    pub max_bytes: usize,
    pub max_keys: usize,
}

impl Default for FetchLimits {
    fn default() -> Self {
        FetchLimits { timeout: REQUEST_TIMEOUT, max_bytes: MAX_RESPONSE_BYTES, max_keys: MAX_KEYS }
    }
}

/// Check the configuration; nothing is sent.
pub fn validate(config: &SyncConfig) -> Result<Endpoint, OpenBaoError> {
    let (base, host, loopback) = validate_url(&config.url)?;
    let mount = config.mount.trim().trim_matches('/');
    let mount_segments = split_segments(mount).ok_or(OpenBaoError::InvalidMount)?;
    if mount_segments.is_empty() {
        return Err(OpenBaoError::InvalidMount);
    }
    let path = config.path.trim().trim_matches('/');
    let path = split_segments(path).ok_or(OpenBaoError::InvalidPath)?;
    Ok(Endpoint { base, host, loopback, mount: join_encoded(&mount_segments), path })
}

/// `s` split on `/`: every segment non-empty, not `.` nor `..`, without a
/// control character, `?` or `#`. `None` when one is not; an empty `s`
/// gives no segment.
fn split_segments(s: &str) -> Option<Vec<String>> {
    if s.is_empty() {
        return Some(Vec::new());
    }
    let mut out = Vec::new();
    for seg in s.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." || seg.chars().any(|c| c.is_control() || c == '?' || c == '#') {
            return None;
        }
        out.push(seg.to_string());
    }
    Some(out)
}

/// `(scheme://authority, host, loopback)` of an absolute https URL, or of
/// an http URL to the loopback. Nothing after the authority but one `/`.
fn validate_url(url: &str) -> Result<(String, String, bool), OpenBaoError> {
    let url = url.trim();
    if url.is_empty() || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(OpenBaoError::InvalidUrl);
    }
    let uri: ureq::http::Uri = url.parse().map_err(|_| OpenBaoError::InvalidUrl)?;
    let scheme = uri.scheme_str().ok_or(OpenBaoError::InvalidUrl)?.to_ascii_lowercase();
    let authority = uri.authority().ok_or(OpenBaoError::InvalidUrl)?;
    if authority.as_str().contains('@') || uri.query().is_some() || url.contains('#') {
        return Err(OpenBaoError::InvalidUrl);
    }
    if !matches!(uri.path(), "" | "/") {
        return Err(OpenBaoError::InvalidUrl);
    }
    let host = authority.host().to_ascii_lowercase();
    if host.is_empty() {
        return Err(OpenBaoError::InvalidUrl);
    }
    let loopback = matches!(host.as_str(), "127.0.0.1" | "localhost" | "[::1]" | "::1");
    match scheme.as_str() {
        "https" => {}
        "http" if loopback => {}
        "http" => return Err(OpenBaoError::InsecureUrl),
        _ => return Err(OpenBaoError::InvalidUrl),
    }
    Ok((format!("{}://{}", scheme, authority.as_str().to_ascii_lowercase()), host, loopback))
}

/// Check a token before it is sent (it goes in a header line).
pub fn validate_token(token: &str) -> Result<(), OpenBaoError> {
    if token.is_empty() {
        return Err(OpenBaoError::EmptyToken);
    }
    if token.len() > MAX_TOKEN_CHARS || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(OpenBaoError::InvalidToken);
    }
    Ok(())
}

/// Read the secrets at the endpoint (blocking: run it off the UI thread).
pub fn fetch(endpoint: &Endpoint, token: &str, limits: FetchLimits, cancel: &AtomicBool) -> Result<FetchReport, OpenBaoError> {
    validate_token(token)?;
    let agent = agent(limits.timeout, endpoint.loopback);
    let get = |url: &str| -> Result<(u16, Option<WipedJson>), OpenBaoError> {
        if cancel.load(Ordering::SeqCst) {
            return Err(OpenBaoError::Cancelled);
        }
        get_json(&agent, url, token, limits.max_bytes)
    };
    let mut report = FetchReport::default();
    let started = std::time::Instant::now();

    let (status, listing) = get(&endpoint.list_url())?;
    eprintln!("INFO openbao: list host={} status={}", endpoint.host, status);
    match status {
        200 => {
            let listing = listing.ok_or_else(|| OpenBaoError::InvalidResponse("empty listing".into()))?;
            let keys = listed_keys(&listing.0)?;
            drop(listing);
            if keys.len() > limits.max_keys {
                return Err(OpenBaoError::TooManyKeys(keys.len()));
            }
            for key in keys {
                if key.ends_with('/') {
                    report.skipped_folders += 1;
                    continue;
                }
                let (status, body) = get(&endpoint.data_url(std::slice::from_ref(&key)))?;
                match status {
                    200 => add_fields(&mut report, &key, body)?,
                    // Current version deleted: KV v2 answers 404 for it.
                    404 => report.skipped_deleted += 1,
                    other => return Err(status_error(other)),
                }
            }
        }
        404 => {
            // Not a folder: the path names one secret.
            let Some(name) = endpoint.path.last().cloned() else {
                return Err(OpenBaoError::NotFound);
            };
            let (status, body) = get(&endpoint.data_url(&[]))?;
            match status {
                200 => add_fields(&mut report, &name, body)?,
                404 => return Err(OpenBaoError::NotFound),
                other => return Err(status_error(other)),
            }
        }
        other => return Err(status_error(other)),
    }
    eprintln!(
        "INFO openbao: fetched host={} fields={} skipped_folders={} skipped_deleted={} skipped_invalid={} ms={}",
        endpoint.host,
        report.secrets.len(),
        report.skipped_folders,
        report.skipped_deleted,
        report.skipped_invalid,
        started.elapsed().as_millis()
    );
    Ok(report)
}

/// A status that is not the one expected.
fn status_error(status: u16) -> OpenBaoError {
    match status {
        401 | 403 => OpenBaoError::Forbidden,
        404 => OpenBaoError::NotFound,
        other => OpenBaoError::Status(other),
    }
}

/// A parsed body whose strings are wiped when it is dropped.
struct WipedJson(Value);

impl Drop for WipedJson {
    fn drop(&mut self) {
        wipe_value(&mut self.0);
    }
}

fn wipe_value(v: &mut Value) {
    match v {
        Value::String(s) => s.zeroize(),
        Value::Array(a) => a.iter_mut().for_each(wipe_value),
        Value::Object(m) => m.values_mut().for_each(wipe_value),
        _ => {}
    }
}

/// One GET: the status and, for a 2xx or a 404, the JSON body (`None` when
/// empty or, for a 404, not JSON). The body is read up to `max_bytes` into
/// a buffer allocated once and wiped on drop.
fn get_json(agent: &ureq::Agent, url: &str, token: &str, max_bytes: usize) -> Result<(u16, Option<WipedJson>), OpenBaoError> {
    let response = agent.get(url).header("X-Vault-Token", token).call().map_err(map_ureq_error)?;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) && status != 404 {
        return Ok((status, None));
    }
    let mut buf: Zeroizing<Vec<u8>> = Zeroizing::new(Vec::with_capacity(max_bytes.saturating_add(1)));
    let mut reader = response.into_body().into_reader().take(max_bytes as u64 + 1);
    reader.read_to_end(&mut buf).map_err(map_io_error)?;
    if buf.len() > max_bytes {
        return Err(OpenBaoError::TooLarge);
    }
    if buf.iter().all(|b| b.is_ascii_whitespace()) {
        return Ok((status, None));
    }
    match serde_json::from_slice::<Value>(&buf) {
        Ok(v) => Ok((status, Some(WipedJson(v)))),
        // A 404 may come from a proxy with an HTML page: still a 404.
        Err(_) if status == 404 => Ok((status, None)),
        // The category only: serde's message may quote the body.
        Err(e) => Err(OpenBaoError::InvalidResponse(format!("not JSON ({:?})", e.classify()))),
    }
}

fn map_ureq_error(e: ureq::Error) -> OpenBaoError {
    match e {
        ureq::Error::Timeout(_) => OpenBaoError::Timeout,
        ureq::Error::Io(io) => map_io_error(io),
        other => OpenBaoError::Network(other.to_string()),
    }
}

fn map_io_error(e: std::io::Error) -> OpenBaoError {
    if matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) {
        return OpenBaoError::Timeout;
    }
    // A ureq error wrapped by the body reader (timeout while reading).
    match ureq::Error::from(e) {
        ureq::Error::Timeout(_) => OpenBaoError::Timeout,
        ureq::Error::BodyExceedsLimit(_) => OpenBaoError::TooLarge,
        other => OpenBaoError::Network(other.to_string()),
    }
}

/// `data.keys` of a listing: an array of strings.
fn listed_keys(v: &Value) -> Result<Vec<String>, OpenBaoError> {
    let keys = v
        .get("data")
        .and_then(|d| d.get("keys"))
        .and_then(Value::as_array)
        .ok_or_else(|| OpenBaoError::InvalidResponse("listing without data.keys".into()))?;
    keys.iter()
        .map(|k| k.as_str().map(str::to_string).ok_or_else(|| OpenBaoError::InvalidResponse("a key is not a string".into())))
        .collect()
}

/// The fields of one KV v2 read, as `{secret}/{field}` entries. `data.data`
/// null: version deleted or destroyed, skipped and counted.
fn add_fields(report: &mut FetchReport, secret: &str, body: Option<WipedJson>) -> Result<(), OpenBaoError> {
    let body = body.ok_or_else(|| OpenBaoError::InvalidResponse("empty secret".into()))?;
    let data = body
        .0
        .get("data")
        .and_then(|d| d.get("data"))
        .ok_or_else(|| OpenBaoError::InvalidResponse("secret without data.data".into()))?;
    let fields = match data {
        Value::Null => {
            report.skipped_deleted += 1;
            return Ok(());
        }
        Value::Object(m) => m,
        _ => return Err(OpenBaoError::InvalidResponse("data.data is not an object".into())),
    };
    for (field, value) in fields {
        let name = format!("{}/{}", secret, field);
        let valid = !field.is_empty() && !name.chars().any(|c| c == '[' || c == ']' || c.is_control());
        if !valid || report.secrets.iter().any(|s| s.name == name) {
            report.skipped_invalid += 1;
            continue;
        }
        let value = match value {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        report.secrets.push(RemoteSecret { name, value });
    }
    Ok(())
}

/// What an import would change in the category, decided before anything is
/// changed.
#[derive(Debug, Default)]
pub struct ImportPlan {
    /// Names absent from the category.
    pub adds: Vec<RemoteSecret>,
    /// Names present once in the category with another value.
    pub updates: Vec<RemoteSecret>,
    /// Names present with the same value.
    pub unchanged: usize,
    /// Names present several times in the category: left alone (which one
    /// would be replaced cannot be told).
    pub ambiguous: Vec<String>,
}

impl ImportPlan {
    /// Nothing to add nor update.
    pub fn is_empty(&self) -> bool {
        self.adds.is_empty() && self.updates.is_empty()
    }
}

/// Compare the fetched secrets with the vault's `category`.
pub fn plan_import(existing: &[SecretEntry], category: &str, fetched: Vec<RemoteSecret>) -> ImportPlan {
    let mut plan = ImportPlan::default();
    for remote in fetched {
        let mut same = existing.iter().filter(|e| e.category == category && e.name == remote.name);
        match (same.next(), same.next()) {
            (None, _) => plan.adds.push(remote),
            (Some(e), None) if e.value == remote.value => plan.unchanged += 1,
            (Some(_), None) => plan.updates.push(remote),
            (Some(_), Some(_)) => plan.ambiguous.push(remote.name.clone()),
        }
    }
    plan
}

/// Apply a confirmed plan to `secrets`: adds appended to `category`,
/// updates replace the value of the one entry of that name in `category`.
/// Returns (added, updated).
///
/// The plan was made before a confirmation box, so the vault is checked
/// again here: an update whose entry is gone or now ambiguous is dropped,
/// an add whose name appeared meanwhile too (never a duplicate, never a
/// blind overwrite). The replaced value is wiped.
pub fn apply_plan(secrets: &mut Vec<SecretEntry>, category: &str, plan: &ImportPlan) -> (usize, usize) {
    let mut updated = 0;
    for remote in &plan.updates {
        let mut idx = secrets.iter().enumerate().filter(|(_, e)| e.category == category && e.name == remote.name).map(|(i, _)| i);
        if let (Some(i), None) = (idx.next(), idx.next()) {
            let mut value = Zeroizing::new(remote.value.clone());
            std::mem::swap(&mut secrets[i].value, &mut *value);
            updated += 1;
        }
    }
    let mut added = 0;
    for remote in &plan.adds {
        if secrets.iter().any(|e| e.category == category && e.name == remote.name) {
            continue;
        }
        secrets.push(SecretEntry::in_category(&remote.name, &remote.value, category));
        added += 1;
    }
    (added, updated)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    const TOKEN: &str = "hvs.TESTTOKEN-not-a-real-one";

    fn cfg(url: &str, mount: &str, path: &str) -> SyncConfig {
        SyncConfig { url: url.into(), mount: mount.into(), path: path.into() }
    }

    // ── configuration ──

    #[test]
    fn https_urls_are_accepted() {
        for url in ["https://vault.example.com", "https://vault.example.com:8200", "https://vault.example.com:8200/", "  https://10.0.0.5:8200  "] {
            let e = validate(&cfg(url, "secret", "team")).unwrap_or_else(|e| panic!("{url}: {e}"));
            assert!(e.base.starts_with("https://") && !e.base.ends_with('/'), "{url} -> {}", e.base);
        }
    }

    #[test]
    fn plain_http_is_refused_outside_the_loopback() {
        for url in ["http://vault.example.com", "http://10.0.0.5:8200", "http://127.0.0.2:8200"] {
            assert_eq!(validate(&cfg(url, "secret", "")).unwrap_err(), OpenBaoError::InsecureUrl, "{url}");
        }
        for url in ["http://127.0.0.1:8200", "http://localhost:8200", "http://[::1]:8200"] {
            let e = validate(&cfg(url, "secret", "")).unwrap_or_else(|e| panic!("{url}: {e}"));
            assert!(e.loopback, "{url}");
        }
    }

    #[test]
    fn malformed_urls_are_refused() {
        for url in [
            "",
            "vault.example.com",
            "ftp://vault.example.com",
            "https://",
            "https://user:pw@vault.example.com",
            "https://vault.example.com/v1",
            "https://vault.example.com/?x=1",
            "https://vault.example.com/#frag",
            "https://vault example.com",
            "https://vault.example.com\r\nX: y",
        ] {
            assert_eq!(validate(&cfg(url, "secret", "")).unwrap_err(), OpenBaoError::InvalidUrl, "{url:?}");
        }
    }

    #[test]
    fn mount_and_path_are_checked_segment_by_segment() {
        let ok = validate(&cfg("https://h", "kv/team", "app/prod/")).unwrap();
        assert_eq!(ok.mount, "kv/team");
        assert_eq!(ok.path, ["app", "prod"]);
        assert_eq!(validate(&cfg("https://h", "secret", "")).unwrap().path, Vec::<String>::new());
        for mount in ["", "  ", "a//b", "..", "a/../b", "a?b", "a#b", "a\nb"] {
            assert_eq!(validate(&cfg("https://h", mount, "")).unwrap_err(), OpenBaoError::InvalidMount, "{mount:?}");
        }
        for path in ["a//b", "..", "a/./b", "a?b", "a#b", "a\u{0}b"] {
            assert_eq!(validate(&cfg("https://h", "secret", path)).unwrap_err(), OpenBaoError::InvalidPath, "{path:?}");
        }
    }

    #[test]
    fn tokens_are_printable_ascii_without_spaces() {
        assert_eq!(validate_token(TOKEN), Ok(()));
        assert_eq!(validate_token(""), Err(OpenBaoError::EmptyToken));
        for bad in ["a b", "a\r\nX-Evil: 1", "tok\u{e9}n", "a\tb"] {
            assert_eq!(validate_token(bad), Err(OpenBaoError::InvalidToken), "{bad:?}");
        }
        assert_eq!(validate_token(&"a".repeat(MAX_TOKEN_CHARS + 1)), Err(OpenBaoError::InvalidToken));
    }

    #[test]
    fn segments_are_percent_encoded_in_the_url() {
        let e = validate(&cfg("https://h:8200", "secret", "my app/é")).unwrap();
        assert_eq!(e.data_url(&["k y".to_string()]), "https://h:8200/v1/secret/data/my%20app/%C3%A9/k%20y");
        assert_eq!(e.list_url(), "https://h:8200/v1/secret/metadata/my%20app/%C3%A9?list=true");
        let root = validate(&cfg("https://h", "secret", "")).unwrap();
        assert_eq!(root.list_url(), "https://h/v1/secret/metadata/?list=true");
    }

    // ── fake server (plain http on 127.0.0.1, never a real request) ──

    #[derive(Clone)]
    enum Reply {
        Json(u16, String),
        /// Accept, then answer nothing for this long.
        Hang(Duration),
        /// A 200 whose body is `n` bytes.
        Huge(usize),
    }

    struct Seen {
        line: String,
        token: Option<String>,
    }

    /// Serve `route(request line)` on 127.0.0.1; returns the base URL and the
    /// requests seen. The listener thread lives until the test process ends.
    fn serve(route: impl Fn(&str) -> Reply + Send + Sync + 'static) -> (String, Arc<Mutex<Vec<Seen>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind 127.0.0.1");
        let addr = listener.local_addr().unwrap();
        let seen: Arc<Mutex<Vec<Seen>>> = Arc::new(Mutex::new(Vec::new()));
        let route = Arc::new(route);
        let seen_c = seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let (route, seen) = (route.clone(), seen_c.clone());
                std::thread::spawn(move || {
                    let mut head = Vec::new();
                    let mut byte = [0u8; 1];
                    while !head.ends_with(b"\r\n\r\n") {
                        match stream.read(&mut byte) {
                            Ok(1) => head.push(byte[0]),
                            _ => return,
                        }
                    }
                    let head = String::from_utf8_lossy(&head).to_string();
                    let line = head.lines().next().unwrap_or("").to_string();
                    let token = head
                        .lines()
                        .find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("x-vault-token")).map(|(_, v)| v.trim().to_string()));
                    let reply = route(&line);
                    seen.lock().unwrap().push(Seen { line, token });
                    match reply {
                        Reply::Json(status, body) => {
                            let _ = write!(
                                stream,
                                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                                body.len()
                            );
                        }
                        Reply::Hang(d) => std::thread::sleep(d),
                        Reply::Huge(n) => {
                            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {n}\r\nConnection: close\r\n\r\n");
                            let chunk = vec![b' '; 64 * 1024];
                            let mut left = n;
                            while left > 0 {
                                let k = left.min(chunk.len());
                                if stream.write_all(&chunk[..k]).is_err() {
                                    return;
                                }
                                left -= k;
                            }
                        }
                    }
                });
            }
        });
        (format!("http://127.0.0.1:{}", addr.port()), seen)
    }

    fn quick() -> FetchLimits {
        FetchLimits { timeout: Duration::from_secs(5), ..FetchLimits::default() }
    }

    fn kv(fields: &str) -> String {
        format!(r#"{{"request_id":"r","data":{{"data":{fields},"metadata":{{"version":3}}}}}}"#)
    }

    fn run(base: &str, path: &str, limits: FetchLimits) -> Result<FetchReport, OpenBaoError> {
        let e = validate(&cfg(base, "secret", path)).expect("valid config");
        fetch(&e, TOKEN, limits, &AtomicBool::new(false))
    }

    fn names(r: &FetchReport) -> Vec<(&str, &str)> {
        r.secrets.iter().map(|s| (s.name.as_str(), s.value.as_str())).collect()
    }

    #[test]
    fn a_folder_is_listed_and_each_secret_read_with_the_token() {
        let (base, seen) = serve(|line| match line {
            l if l.starts_with("GET /v1/secret/metadata/team?list=true ") => {
                Reply::Json(200, r#"{"data":{"keys":["db","api","sub/"]}}"#.into())
            }
            l if l.starts_with("GET /v1/secret/data/team/db ") => Reply::Json(200, kv(r#"{"password":"s3cr3t","port":5432}"#)),
            l if l.starts_with("GET /v1/secret/data/team/api ") => Reply::Json(200, kv(r#"{"key":"AKIA[x]\nline2"}"#)),
            _ => Reply::Json(500, "{}".into()),
        });
        let r = run(&base, "team", quick()).expect("fetch");
        assert_eq!(names(&r), [("db/password", "s3cr3t"), ("db/port", "5432"), ("api/key", "AKIA[x]\nline2")]);
        assert_eq!((r.skipped_folders, r.skipped_deleted, r.skipped_invalid), (1, 0, 0));
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 3);
        assert!(seen.iter().all(|s| s.token.as_deref() == Some(TOKEN)), "every request carries the token header");
        assert!(seen.iter().all(|s| !s.line.contains(TOKEN)), "the token never goes in a URL");
    }

    #[test]
    fn a_path_that_is_not_a_folder_is_read_as_one_secret() {
        let (base, _seen) = serve(|line| match line {
            l if l.starts_with("GET /v1/secret/metadata/team/db?list=true ") => Reply::Json(404, r#"{"errors":[]}"#.into()),
            l if l.starts_with("GET /v1/secret/data/team/db ") => Reply::Json(200, kv(r#"{"password":"pw"}"#)),
            _ => Reply::Json(500, "{}".into()),
        });
        let r = run(&base, "team/db", quick()).expect("fetch");
        assert_eq!(names(&r), [("db/password", "pw")]);
    }

    #[test]
    fn nothing_at_the_path_is_not_found() {
        let (base, _seen) = serve(|_| Reply::Json(404, r#"{"errors":[]}"#.into()));
        assert_eq!(run(&base, "nowhere", quick()).unwrap_err(), OpenBaoError::NotFound);
        assert_eq!(run(&base, "", quick()).unwrap_err(), OpenBaoError::NotFound);
    }

    #[test]
    fn a_refused_token_is_forbidden() {
        let (base, _seen) = serve(|_| Reply::Json(403, r#"{"errors":["permission denied"]}"#.into()));
        let err = run(&base, "team", quick()).unwrap_err();
        assert_eq!(err, OpenBaoError::Forbidden);
        assert!(!err.to_string().contains(TOKEN));
        let (base401, _s) = serve(|_| Reply::Json(401, "{}".into()));
        assert_eq!(run(&base401, "team", quick()).unwrap_err(), OpenBaoError::Forbidden);
    }

    #[test]
    fn other_statuses_and_redirects_are_errors() {
        let (base, _seen) = serve(|_| Reply::Json(503, r#"{"errors":["sealed"]}"#.into()));
        assert_eq!(run(&base, "team", quick()).unwrap_err(), OpenBaoError::Status(503));
        let (redir, seen) = serve(|line| {
            if line.contains("/elsewhere") {
                Reply::Json(200, r#"{"data":{"keys":[]}}"#.into())
            } else {
                Reply::Json(307, String::new())
            }
        });
        assert_eq!(run(&redir, "team", quick()).unwrap_err(), OpenBaoError::Status(307));
        assert_eq!(seen.lock().unwrap().len(), 1, "a redirect is not followed");
    }

    #[test]
    fn invalid_json_is_an_invalid_response() {
        for body in ["not json", r#"{"data":{"keys":"db"}}"#, r#"{"data":{"keys":[1]}}"#, r#"[]"#] {
            let b = body.to_string();
            let (base, _seen) = serve(move |_| Reply::Json(200, b.clone()));
            assert!(matches!(run(&base, "team", quick()), Err(OpenBaoError::InvalidResponse(_))), "{body}");
        }
        let (base, _seen) = serve(|line| {
            if line.contains("metadata") {
                Reply::Json(200, r#"{"data":{"keys":["db"]}}"#.into())
            } else {
                Reply::Json(200, r#"{"data":{"data":"flat"}}"#.into())
            }
        });
        assert!(matches!(run(&base, "team", quick()), Err(OpenBaoError::InvalidResponse(_))));
    }

    #[test]
    fn a_silent_server_times_out() {
        let (base, _seen) = serve(|_| Reply::Hang(Duration::from_secs(5)));
        let limits = FetchLimits { timeout: Duration::from_millis(300), ..FetchLimits::default() };
        let started = std::time::Instant::now();
        assert_eq!(run(&base, "team", limits).unwrap_err(), OpenBaoError::Timeout);
        assert!(started.elapsed() < Duration::from_secs(4), "{:?}", started.elapsed());
    }

    #[test]
    fn a_huge_answer_is_cut_at_the_cap() {
        let (base, _seen) = serve(|_| Reply::Huge(3 * 1024 * 1024));
        let limits = FetchLimits { max_bytes: 64 * 1024, ..quick() };
        assert_eq!(run(&base, "team", limits).unwrap_err(), OpenBaoError::TooLarge);
    }

    #[test]
    fn too_many_keys_are_refused() {
        let (base, _seen) = serve(|_| Reply::Json(200, r#"{"data":{"keys":["a","b","c"]}}"#.into()));
        let limits = FetchLimits { max_keys: 2, ..quick() };
        assert_eq!(run(&base, "team", limits).unwrap_err(), OpenBaoError::TooManyKeys(3));
    }

    #[test]
    fn deleted_versions_and_invalid_names_are_skipped_and_counted() {
        let (base, _seen) = serve(|line| match line {
            l if l.contains("metadata") => Reply::Json(200, r#"{"data":{"keys":["gone","destroyed","odd"]}}"#.into()),
            l if l.contains("/data/team/gone ") => Reply::Json(404, r#"{"data":{"data":null,"metadata":{"deletion_time":"x"}}}"#.into()),
            l if l.contains("/data/team/destroyed ") => Reply::Json(200, r#"{"data":{"data":null,"metadata":{"destroyed":true}}}"#.into()),
            _ => Reply::Json(200, kv(r#"{"ok":"1","bad]":"2","":"3","ctl\u0007":"4"}"#)),
        });
        let r = run(&base, "team", quick()).expect("fetch");
        assert_eq!(names(&r), [("odd/ok", "1")]);
        assert_eq!((r.skipped_deleted, r.skipped_invalid), (2, 3));
    }

    #[test]
    fn a_cancelled_fetch_sends_nothing_more() {
        let (base, seen) = serve(|_| Reply::Json(200, r#"{"data":{"keys":["a"]}}"#.into()));
        let e = validate(&cfg(&base, "secret", "team")).unwrap();
        let cancel = AtomicBool::new(true);
        assert_eq!(fetch(&e, TOKEN, quick(), &cancel).unwrap_err(), OpenBaoError::Cancelled);
        assert!(seen.lock().unwrap().is_empty());
    }

    #[test]
    fn an_unreachable_server_is_a_network_error() {
        // A port nobody listens on: bind, read the port, close.
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let err = run(&format!("http://127.0.0.1:{port}"), "team", quick()).unwrap_err();
        assert!(matches!(err, OpenBaoError::Network(_)), "{err:?}");
        assert!(!err.to_string().contains(TOKEN));
    }

    #[test]
    fn the_agent_trusts_the_os_store_and_follows_no_redirect() {
        let a = agent(Duration::from_secs(1), false);
        assert!(matches!(a.config().tls_config().root_certs(), ureq::tls::RootCerts::PlatformVerifier));
        assert_eq!(a.config().max_redirects(), 0);
        assert!(!a.config().http_status_as_error());
        assert!(agent(Duration::from_secs(1), true).config().proxy().is_none(), "no proxy to the loopback");
    }

    // ── import plan ──

    fn remote(name: &str, value: &str) -> RemoteSecret {
        RemoteSecret { name: name.into(), value: value.into() }
    }

    #[test]
    fn the_plan_adds_updates_and_never_touches_other_categories() {
        let existing = vec![
            SecretEntry::in_category("db/password", "old", VAULT_CATEGORY),
            SecretEntry::in_category("db/port", "5432", VAULT_CATEGORY),
            SecretEntry::in_category("api/key", "mine", "General"),
            SecretEntry::in_category("twice", "1", VAULT_CATEGORY),
            SecretEntry::in_category("twice", "2", VAULT_CATEGORY),
            SecretEntry::in_category("local only", "keep", VAULT_CATEGORY),
        ];
        let plan = plan_import(
            &existing,
            VAULT_CATEGORY,
            vec![remote("db/password", "new"), remote("db/port", "5432"), remote("api/key", "theirs"), remote("twice", "3")],
        );
        assert_eq!(plan.adds.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["api/key"]);
        assert_eq!(plan.updates.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["db/password"]);
        assert_eq!(plan.unchanged, 1);
        assert_eq!(plan.ambiguous, ["twice"]);

        let mut secrets = existing.clone();
        assert_eq!(apply_plan(&mut secrets, VAULT_CATEGORY, &plan), (1, 1));
        assert_eq!(secrets.len(), existing.len() + 1);
        assert_eq!(secrets[0].value, "new");
        assert_eq!(secrets[2], existing[2], "same name in another category untouched");
        assert_eq!(secrets[3].value, "1");
        assert_eq!(secrets[4].value, "2");
        assert_eq!(secrets[5], existing[5], "a secret gone from the server is kept");
        assert_eq!(secrets[6], SecretEntry::in_category("api/key", "theirs", VAULT_CATEGORY));
    }

    #[test]
    fn an_empty_plan_changes_nothing() {
        let existing = vec![SecretEntry::in_category("a", "1", VAULT_CATEGORY)];
        let plan = plan_import(&existing, VAULT_CATEGORY, vec![remote("a", "1")]);
        assert!(plan.is_empty());
        let mut secrets = existing.clone();
        assert_eq!(apply_plan(&mut secrets, VAULT_CATEGORY, &plan), (0, 0));
        assert_eq!(secrets, existing);
    }

    #[test]
    fn a_plan_applied_after_the_vault_changed_only_updates_what_is_still_there() {
        let existing = vec![SecretEntry::in_category("a", "1", VAULT_CATEGORY)];
        let plan = plan_import(&existing, VAULT_CATEGORY, vec![remote("a", "2")]);
        let mut secrets = Vec::new(); // emptied meanwhile
        assert_eq!(apply_plan(&mut secrets, VAULT_CATEGORY, &plan), (0, 0));
        assert!(secrets.is_empty());
    }

    #[test]
    fn fetched_values_wipe_themselves() {
        fn wiped_on_drop<T: ZeroizeOnDrop>() {}
        wiped_on_drop::<RemoteSecret>();
        let shown = format!("{:?}", OpenBaoError::Network("x".into()));
        assert!(!shown.contains(TOKEN));
    }
}
