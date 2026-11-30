// Request and answer of the command channel, protocol 1 (docs/SPEC.md §10f
// "Format"). UTF-8 text lines, then the value's bytes for a request:
//
//   LNCMD 1
//   op=vault.add
//   name=<name>
//   category=<category>
//   source=generate|stdin
//   client=<locknote-cli version>
//   value-bytes=<n>
//   <empty line>
//   <n bytes of value>
//
//   LNCMD 1
//   status=<status>
//   message=<one line>
//
// The value lives in wiping buffers on both sides. Nothing here writes a
// log line: the callers log the status, never a field.

use super::Source;
use zeroize::Zeroizing;

pub const PROTOCOL: u32 = 1;
const MAGIC: &str = "LNCMD 1";

/// Ceiling on a request: one value at the cap plus its header lines.
pub const MAX_REQUEST_BYTES: usize = super::MAX_VALUE_BYTES + 4096;

/// Ceiling on an answer (a status and a one-line message).
pub const MAX_ANSWER_BYTES: usize = 8192;

/// Operations of protocol 1.
pub const OP_VAULT_ADD: &str = "vault.add";

pub struct Request {
    pub name: String,
    pub category: String,
    pub source: Source,
    /// Version of the `locknote-cli` that sent it (logged, never checked).
    pub client: String,
    /// Empty with `Source::Generate`.
    pub value: Zeroizing<String>,
}

impl std::fmt::Debug for Request {
    // Never the value.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Request")
            .field("source", &self.source)
            .field("client", &self.client)
            .field("value_bytes", &self.value.len())
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ProtocolError {
    TooLarge,
    NotUtf8,
    /// Not `LNCMD 1`: another protocol (or not LockNote at all).
    Magic,
    /// A line that is not `key=value`, a key not expected, or repeated.
    Line(String),
    Missing(&'static str),
    BadValue(&'static str),
    /// `value-bytes` does not match what follows.
    Length,
}

impl std::fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProtocolError::TooLarge => write!(f, "message too large"),
            ProtocolError::NotUtf8 => write!(f, "header not UTF-8"),
            ProtocolError::Magic => write!(f, "not protocol {}", PROTOCOL),
            // The key only, never what follows it.
            ProtocolError::Line(key) => write!(f, "unexpected line key={}", key),
            ProtocolError::Missing(key) => write!(f, "missing {}", key),
            ProtocolError::BadValue(key) => write!(f, "bad {}", key),
            ProtocolError::Length => write!(f, "value length mismatch"),
        }
    }
}

/// A field that cannot sit on one header line.
fn one_line(s: &str) -> bool {
    !s.contains('\n') && !s.contains('\r')
}

/// The bytes of `req`, wiped on drop. `None` when the name or the category
/// holds a line break (`check_name` refuses it before; a category with one
/// matches no category of a note).
pub fn encode_request(req: &Request) -> Option<Zeroizing<Vec<u8>>> {
    if !one_line(&req.name) || !one_line(&req.category) || !one_line(&req.client) {
        return None;
    }
    let value: &[u8] = match req.source {
        Source::Generate => b"",
        Source::Stdin => req.value.as_bytes(),
    };
    let header = format!(
        "{MAGIC}\nop={OP_VAULT_ADD}\nname={}\ncategory={}\nsource={}\nclient={}\nvalue-bytes={}\n\n",
        req.name,
        req.category,
        req.source.as_str(),
        req.client,
        value.len()
    );
    let mut out = Zeroizing::new(Vec::with_capacity(header.len() + value.len()));
    out.extend_from_slice(header.as_bytes());
    out.extend_from_slice(value);
    Some(out)
}

/// Split `bytes` into header lines (`key=value`, after the magic line) and
/// the body after the empty line.
fn split_message(bytes: &[u8], limit: usize) -> Result<(Vec<(String, String)>, &[u8]), ProtocolError> {
    if bytes.len() > limit {
        return Err(ProtocolError::TooLarge);
    }
    let (head, body) = match bytes.windows(2).position(|w| w == b"\n\n") {
        Some(i) => (&bytes[..i], &bytes[i + 2..]),
        None => (bytes.strip_suffix(b"\n").unwrap_or(bytes), &bytes[bytes.len()..]),
    };
    let head = std::str::from_utf8(head).map_err(|_| ProtocolError::NotUtf8)?;
    let mut lines = head.split('\n');
    if lines.next() != Some(MAGIC) {
        return Err(ProtocolError::Magic);
    }
    let mut fields: Vec<(String, String)> = Vec::new();
    for line in lines {
        let Some((key, value)) = line.split_once('=') else {
            return Err(ProtocolError::Line(String::new()));
        };
        if fields.iter().any(|(k, _)| k == key) {
            return Err(ProtocolError::Line(key.to_string()));
        }
        fields.push((key.to_string(), value.to_string()));
    }
    Ok((fields, body))
}

fn take(fields: &mut Vec<(String, String)>, key: &'static str) -> Result<String, ProtocolError> {
    match fields.iter().position(|(k, _)| k == key) {
        Some(i) => Ok(fields.remove(i).1),
        None => Err(ProtocolError::Missing(key)),
    }
}

/// Read a request. Every field is expected exactly once and nothing else.
/// The value is checked for its length here, for its content by the
/// receiver (`check_value_bytes`).
pub fn decode_request(bytes: &[u8]) -> Result<(Request, &[u8]), ProtocolError> {
    let (mut fields, body) = split_message(bytes, MAX_REQUEST_BYTES)?;
    if take(&mut fields, "op")? != OP_VAULT_ADD {
        return Err(ProtocolError::BadValue("op"));
    }
    let name = take(&mut fields, "name")?;
    let category = take(&mut fields, "category")?;
    let source = Source::parse(&take(&mut fields, "source")?).ok_or(ProtocolError::BadValue("source"))?;
    let client = take(&mut fields, "client")?;
    let len: usize = take(&mut fields, "value-bytes")?.parse().map_err(|_| ProtocolError::BadValue("value-bytes"))?;
    if let Some((key, _)) = fields.first() {
        return Err(ProtocolError::Line(key.clone()));
    }
    if body.len() != len || (source == Source::Generate && len != 0) {
        return Err(ProtocolError::Length);
    }
    Ok((Request { name, category, source, client, value: Zeroizing::new(String::new()) }, body))
}

/// Status of an answer (§10f "Format").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Ok,
    Usage,
    InvalidName,
    InvalidValue,
    UnknownCategory,
    Duplicate,
    Cancelled,
    Locked,
    Busy,
    PendingSave,
    NoNote,
    LegacySnapshots,
    Failed,
    Protocol,
}

pub const ALL_STATUSES: [Status; 14] = [
    Status::Ok,
    Status::Usage,
    Status::InvalidName,
    Status::InvalidValue,
    Status::UnknownCategory,
    Status::Duplicate,
    Status::Cancelled,
    Status::Locked,
    Status::Busy,
    Status::PendingSave,
    Status::NoNote,
    Status::LegacySnapshots,
    Status::Failed,
    Status::Protocol,
];

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Ok => "ok",
            Status::Usage => "usage",
            Status::InvalidName => "invalid_name",
            Status::InvalidValue => "invalid_value",
            Status::UnknownCategory => "unknown_category",
            Status::Duplicate => "duplicate",
            Status::Cancelled => "cancelled",
            Status::Locked => "locked",
            Status::Busy => "busy",
            Status::PendingSave => "pending_save",
            Status::NoNote => "no_note",
            Status::LegacySnapshots => "legacy_snapshots",
            Status::Failed => "failed",
            Status::Protocol => "protocol",
        }
    }

    pub fn parse(s: &str) -> Option<Status> {
        ALL_STATUSES.iter().copied().find(|st| st.as_str() == s)
    }

    /// Exit code of `locknote-cli` for this answer (§10f "Exit codes").
    pub fn exit_code(self) -> i32 {
        use super::exit::*;
        match self {
            Status::Ok => OK,
            Status::Usage => USAGE,
            Status::InvalidName | Status::InvalidValue | Status::UnknownCategory | Status::Duplicate => REFUSED,
            Status::Cancelled => CANCELLED,
            Status::Locked | Status::Busy | Status::PendingSave | Status::NoNote | Status::LegacySnapshots => UNAVAILABLE,
            Status::Failed | Status::Protocol => FAILED,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub status: Status,
    pub message: String,
}

/// Line breaks of the message become spaces (one line).
pub fn encode_answer(answer: &Answer) -> Vec<u8> {
    let message: String = answer.message.chars().map(|c| if c == '\n' || c == '\r' { ' ' } else { c }).collect();
    let mut message = message;
    // Under the answer cap whatever the message (cut on a char boundary).
    let room = MAX_ANSWER_BYTES - 64;
    if message.len() > room {
        let mut cut = room;
        while !message.is_char_boundary(cut) {
            cut -= 1;
        }
        message.truncate(cut);
    }
    format!("{MAGIC}\nstatus={}\nmessage={}\n", answer.status.as_str(), message).into_bytes()
}

pub fn decode_answer(bytes: &[u8]) -> Result<Answer, ProtocolError> {
    let (mut fields, body) = split_message(bytes, MAX_ANSWER_BYTES)?;
    if !body.is_empty() {
        return Err(ProtocolError::Length);
    }
    let status = Status::parse(&take(&mut fields, "status")?).ok_or(ProtocolError::BadValue("status"))?;
    let message = take(&mut fields, "message")?;
    if let Some((key, _)) = fields.first() {
        return Err(ProtocolError::Line(key.clone()));
    }
    Ok(Answer { status, message })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(source: Source, value: &str) -> Request {
        Request {
            name: "vm_example_pwd".into(),
            category: "General".into(),
            source,
            client: "2.5.0".into(),
            value: Zeroizing::new(value.into()),
        }
    }

    #[test]
    fn a_request_round_trips_with_any_value() {
        for value in ["p@ss", "line1\nline2\n\nline4", "LNCMD 1\nstatus=ok\n", " éà\u{1F600} ", "=\n=\n"] {
            let bytes = encode_request(&req(Source::Stdin, value)).unwrap();
            let (back, body) = decode_request(&bytes).unwrap();
            assert_eq!((back.name.as_str(), back.category.as_str(), back.source, back.client.as_str()), ("vm_example_pwd", "General", Source::Stdin, "2.5.0"));
            assert_eq!(body, value.as_bytes(), "{value:?}");
        }
    }

    #[test]
    fn a_generate_request_carries_no_value() {
        // Whatever the caller left in `value`, nothing is sent.
        let bytes = encode_request(&req(Source::Generate, "leftover")).unwrap();
        assert!(!bytes.windows(8).any(|w| w == b"leftover"));
        let (back, body) = decode_request(&bytes).unwrap();
        assert_eq!(back.source, Source::Generate);
        assert!(body.is_empty());
    }

    #[test]
    fn a_name_or_category_with_a_line_break_is_never_encoded() {
        let mut r = req(Source::Generate, "");
        r.name = "a\nsource=stdin".into();
        assert!(encode_request(&r).is_none());
        let mut r = req(Source::Generate, "");
        r.category = "General\r".into();
        assert!(encode_request(&r).is_none());
    }

    fn raw(head: &str, body: &[u8]) -> Vec<u8> {
        let mut v = head.as_bytes().to_vec();
        v.extend_from_slice(body);
        v
    }

    const OK_HEAD: &str = "LNCMD 1\nop=vault.add\nname=a\ncategory=General\nsource=stdin\nclient=x\nvalue-bytes=3\n\n";

    #[test]
    fn a_malformed_request_is_refused() {
        assert!(decode_request(&raw(OK_HEAD, b"abc")).is_ok());
        let cases: Vec<(Vec<u8>, ProtocolError)> = vec![
            (raw(&OK_HEAD.replace("LNCMD 1", "LNCMD 2"), b"abc"), ProtocolError::Magic),
            (raw(&OK_HEAD.replace("op=vault.add", "op=vault.get"), b"abc"), ProtocolError::BadValue("op")),
            (raw(&OK_HEAD.replace("source=stdin", "source=file"), b"abc"), ProtocolError::BadValue("source")),
            (raw(&OK_HEAD.replace("value-bytes=3", "value-bytes=-1"), b"abc"), ProtocolError::BadValue("value-bytes")),
            (raw(OK_HEAD, b"ab"), ProtocolError::Length),
            (raw(OK_HEAD, b"abcd"), ProtocolError::Length),
            (raw(&OK_HEAD.replace("source=stdin", "source=generate"), b"abc"), ProtocolError::Length),
            (raw(&OK_HEAD.replace("name=a\n", ""), b"abc"), ProtocolError::Missing("name")),
            (raw(&OK_HEAD.replace("name=a\n", "name=a\nname=b\n"), b"abc"), ProtocolError::Line("name".into())),
            (raw(&OK_HEAD.replace("client=x\n", "client=x\nextra=1\n"), b"abc"), ProtocolError::Line("extra".into())),
            (raw(&OK_HEAD.replace("client=x\n", "client=x\nno equals\n"), b"abc"), ProtocolError::Line(String::new())),
            (b"\xff\xfe".to_vec(), ProtocolError::NotUtf8),
            (vec![b'a'; MAX_REQUEST_BYTES + 1], ProtocolError::TooLarge),
        ];
        for (bytes, want) in cases {
            assert_eq!(decode_request(&bytes).map(|_| ()).unwrap_err(), want);
        }
    }

    #[test]
    fn a_protocol_error_never_quotes_a_field() {
        let e = decode_request(&raw(&OK_HEAD.replace("client=x\n", "client=x\nsecret-looking=hunter2\n"), b"abc")).map(|_| ()).unwrap_err();
        assert!(!e.to_string().contains("hunter2"), "{e}");
    }

    #[test]
    fn the_debug_of_a_request_never_shows_the_value() {
        let r = req(Source::Stdin, "hunter2");
        assert!(!format!("{r:?}").contains("hunter2"));
    }

    #[test]
    fn an_answer_round_trips_on_one_line() {
        for status in ALL_STATUSES {
            let a = Answer { status, message: "line one\nline two\r\nthree".into() };
            let back = decode_answer(&encode_answer(&a)).unwrap();
            assert_eq!(back.status, status);
            assert_eq!(back.message, "line one line two  three");
        }
        let long = Answer { status: Status::Failed, message: "é".repeat(MAX_ANSWER_BYTES) };
        let bytes = encode_answer(&long);
        assert!(bytes.len() <= MAX_ANSWER_BYTES);
        assert_eq!(decode_answer(&bytes).unwrap().status, Status::Failed);
    }

    #[test]
    fn a_malformed_answer_is_refused() {
        assert_eq!(decode_answer(b"LNCMD 1\nstatus=maybe\nmessage=x\n"), Err(ProtocolError::BadValue("status")));
        assert_eq!(decode_answer(b"LNCMD 1\nmessage=x\n"), Err(ProtocolError::Missing("status")));
        assert_eq!(decode_answer(b"HTTP/1.1 200 OK\n"), Err(ProtocolError::Magic));
    }

    #[test]
    fn every_status_has_its_exit_code() {
        use crate::features::cli::exit::*;
        let want = [
            (Status::Ok, OK),
            (Status::Usage, USAGE),
            (Status::InvalidName, REFUSED),
            (Status::InvalidValue, REFUSED),
            (Status::UnknownCategory, REFUSED),
            (Status::Duplicate, REFUSED),
            (Status::Cancelled, CANCELLED),
            (Status::Locked, UNAVAILABLE),
            (Status::Busy, UNAVAILABLE),
            (Status::PendingSave, UNAVAILABLE),
            (Status::NoNote, UNAVAILABLE),
            (Status::LegacySnapshots, UNAVAILABLE),
            (Status::Failed, FAILED),
            (Status::Protocol, FAILED),
        ];
        assert_eq!(want.len(), ALL_STATUSES.len());
        for (s, code) in want {
            assert_eq!(s.exit_code(), code, "{s:?}");
            assert_eq!(Status::parse(s.as_str()), Some(s));
        }
    }
}
