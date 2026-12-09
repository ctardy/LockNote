// Backup — full export / import of a note.
//
// A backup carries everything the note holds except machine state: tabs,
// snapshots, prompts, vault, attachments and settings (TOTP included). It is
// encrypted with the note password, never written in clear.
//
// File layout:
//
//   [MAGIC "LNBACKUP" 8][format u16 LE][crypto wire bytes]
//
//   crypto plaintext = compression::compress(JSON)      (see `crypto`)
//
// The JSON object is built here, not with the marker-based text of the exe
// payload: markers are fragile in free text (issue 050) and a block added by a
// later version would be glued into the tabs by an older reader.
//
// Compatibility contract (never break it, see docs/SPEC.md "Full backup"):
//   * `format` is the major version. A build reads every format up to
//     `FORMAT` and writes `FORMAT`. A higher format is refused with a clear
//     message BEFORE the password is asked (`peek_format`).
//   * Inside a format, additions are compatible: readers ignore unknown JSON
//     fields and give missing optional fields their default. Anything that
//     changes the meaning of an existing field, or removes one, bumps `format`.
//   * The format is repeated inside the authenticated JSON and must match the
//     one in the clear header, so the header cannot be edited to downgrade.
//   * `fixtures/v1_basic.lnbak` is a frozen format-1 file. It must keep
//     decoding forever; never regenerate it. Same for `v1_all_settings.lnbak`
//     and `v1_prompts.lnbak` ("prompts", added inside format 1 by issue 058:
//     absent from older files, read as no prompt), `v1_vault_history.lnbak`
//     (vault "modified_unix" / "previous", added inside format 1 in 2.3:
//     absent from older files, read as no history) and
//     `v1_system_lock_off.lnbak` (setting `lock_on_system_lock=off`, added
//     inside format 1: absent from older files, read as on).
//
// Not exported on purpose: session state (active tab, caret line, keys loaded
// in ssh-agent) and window geometry. They belong to this machine and session.
// Nor the OpenBao token: it opens a server that holds other secrets, so it
// stays in the note that holds it (dropped at export and at read, kept by
// an import, see `portable_settings` and `keep_local_secrets`).

use crate::features::attachments::Attachment;
use crate::features::prompts::PromptEntry;
use crate::features::snapshots::Snapshot;
use crate::features::tabs::NoteTab;
use crate::features::vault::SecretEntry;
use crate::crypto::wiping::WipingString;
use crate::settings::Settings;
use base64::Engine;
use serde_json::{Map, Value};
use zeroize::{Zeroize, Zeroizing};

/// Clear magic at the start of every backup file.
pub const MAGIC: &[u8; 8] = b"LNBACKUP";
/// Highest format this build reads, and the one it writes.
pub const FORMAT: u16 = 1;
/// Extension proposed by the dialogs (without the dot).
pub const FILE_EXTENSION: &str = "lnbak";
/// Upper bound accepted by the import dialog before reading the file.
pub const MAX_FILE_SIZE: u64 = 512 * 1024 * 1024;
/// Largest JSON body written. Below `compression::MAX_WRITE_PLAINTEXT_BYTES`
/// (256 MiB, the cap of `compress`, itself the read cap of LockNote 2.0.0
/// to 2.2.0), so every backup written reads back, here and in those builds.
pub const MAX_JSON_BYTES: usize = 200 * 1024 * 1024;
/// Ceilings on the Argon2id cost read from the (unauthenticated) header of a
/// file picked by the user, checked before any key derivation. About 8x the
/// cost used today: a forged header cannot freeze the app for minutes.
pub const MAX_KDF_MEMORY_KIB: u32 = 512 * 1024;
pub const MAX_KDF_ITERATIONS: u32 = 20;
pub const MAX_KDF_LANES: u32 = 16;

const HEADER_LEN: usize = MAGIC.len() + 2;
const KIND: &str = "locknote-full-backup";

/// Argon2id parameters: memory (KiB), iterations, lanes.
pub type Kdf = (u32, u32, u32);

/// The parameters used for real exports (same as saving the note).
pub const DEFAULT_KDF: Kdf = (
    crate::crypto::DEFAULT_M_COST,
    crate::crypto::DEFAULT_T_COST,
    crate::crypto::DEFAULT_P_LANES,
);

/// Everything a backup holds.
#[derive(Debug, Clone)]
pub struct Backup {
    pub settings: Settings,
    /// Always at least one tab after `decode`.
    pub tabs: Vec<NoteTab>,
    pub snapshots: Vec<Snapshot>,
    pub prompts: Vec<PromptEntry>,
    pub secrets: Vec<SecretEntry>,
    pub attachments: Vec<Attachment>,
    /// Unix time of the export (0 when unknown).
    pub created_unix: u64,
    /// LockNote version that wrote the file (empty when unknown).
    pub app_version: String,
}

impl Backup {
    /// Wipe every plaintext this backup owns. Call it on the copy built for an
    /// export once the file is written: `on_save` wipes its buffers too.
    pub fn wipe(&mut self) {
        use zeroize::Zeroize;
        for t in &mut self.tabs {
            t.content.zeroize();
            t.saved_content.zeroize();
        }
        for s in &mut self.snapshots {
            s.wipe();
        }
        for a in &mut self.attachments {
            a.wipe();
        }
        // SecretEntry, PromptEntry and TotpEntry are ZeroizeOnDrop.
        self.secrets.clear();
        self.prompts.clear();
        self.settings.totp_entries.clear();
        self.settings.totp_2fa_secret.zeroize();
        self.settings.openbao_token.zeroize();
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackupError {
    /// Not a LockNote backup (bad magic, truncated header, format 0).
    NotABackup,
    /// Written by a newer LockNote: `found` > `supported`.
    NewerFormat { found: u16, supported: u16 },
    /// The clear header and the authenticated JSON disagree on the format.
    FormatMismatch,
    /// HMAC failure: wrong password or altered file (indistinguishable on
    /// purpose, see `CryptoError::HmacMismatch`).
    WrongPasswordOrCorrupt,
    /// Structurally invalid content (not JSON, wrong field type, ...).
    Corrupt(String),
    /// Encryption failed while writing (or the password is empty).
    Crypto(String),
    /// The note is too big for a backup that can be read back.
    TooLarge,
    /// The content read is over the decompression cap (`limit` bytes).
    ContentTooLarge { limit: u64 },
    /// Memory ran out while decompressing the content read.
    OutOfMemory,
}

impl BackupError {
    /// Short name for the logs (`reason=`).
    pub fn reason(&self) -> &'static str {
        match self {
            Self::NotABackup => "not_a_backup",
            Self::NewerFormat { .. } => "newer_format",
            Self::FormatMismatch => "format_mismatch",
            Self::WrongPasswordOrCorrupt => "wrong_password",
            Self::Corrupt(_) => "corrupt",
            Self::Crypto(_) => "crypto",
            Self::TooLarge => "too_large",
            Self::ContentTooLarge { .. } => "content_too_large",
            Self::OutOfMemory => "out_of_memory",
        }
    }

    /// The error of a content read that could not be decompressed.
    fn from_decompress(err: crate::features::compression::DecompressError) -> Self {
        use crate::features::compression::DecompressError;
        match err {
            DecompressError::TooLarge { limit } => Self::ContentTooLarge { limit },
            DecompressError::OutOfMemory => Self::OutOfMemory,
            DecompressError::Corrupt(stage) => Self::Corrupt(format!("compressed content: {}", stage)),
        }
    }
}

impl std::fmt::Display for BackupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotABackup => write!(f, "not a LockNote backup file"),
            Self::NewerFormat { found, supported } => write!(
                f,
                "backup format {} is newer than this LockNote supports (format {})",
                found, supported
            ),
            Self::FormatMismatch => write!(f, "backup header and content disagree on the format"),
            Self::WrongPasswordOrCorrupt => write!(f, "wrong password or corrupted backup"),
            Self::Corrupt(s) => write!(f, "corrupted backup: {}", s),
            Self::Crypto(s) => write!(f, "backup encryption failed: {}", s),
            Self::TooLarge => write!(
                f,
                "the note is too large for a full backup (limit {} MiB of data)",
                MAX_JSON_BYTES / (1024 * 1024)
            ),
            Self::ContentTooLarge { limit } => write!(
                f,
                "the content is larger than this LockNote can open (limit {} MiB)",
                limit / (1024 * 1024)
            ),
            Self::OutOfMemory => write!(f, "out of memory while reading the content"),
        }
    }
}

impl std::error::Error for BackupError {}

/// Check the clear header only: magic and format. Lets the UI refuse a file
/// from a newer version without asking for the password. Returns the format.
pub fn peek_format(bytes: &[u8]) -> Result<u16, BackupError> {
    if bytes.len() < HEADER_LEN || &bytes[..MAGIC.len()] != MAGIC {
        return Err(BackupError::NotABackup);
    }
    let format = u16::from_le_bytes([bytes[MAGIC.len()], bytes[MAGIC.len() + 1]]);
    if format == 0 {
        return Err(BackupError::NotABackup);
    }
    if format > FORMAT {
        return Err(BackupError::NewerFormat { found: format, supported: FORMAT });
    }
    Ok(format)
}

/// Settings as they travel: window geometry, side panel widths and the active
/// tab are machine or session state, so they are reset to the defaults.
fn portable_settings(settings: &Settings) -> Settings {
    let defaults = Settings::default();
    let mut s = settings.clone();
    s.window_width = defaults.window_width;
    s.window_height = defaults.window_height;
    s.window_x = defaults.window_x;
    s.window_y = defaults.window_y;
    s.window_maximized = defaults.window_maximized;
    s.vault_panel_width = defaults.vault_panel_width;
    s.totp_panel_width = defaults.totp_panel_width;
    s.attach_panel_width = defaults.attach_panel_width;
    s.prompts_panel_width = defaults.prompts_panel_width;
    s.active_tab = 0;
    // The OpenBao token opens a server holding other secrets: it stays in
    // this note and never travels (the URL, mount and path do).
    zeroize::Zeroize::zeroize(&mut s.openbao_token);
    // A folder of this machine (cloud backup, §10g): meaningless elsewhere,
    // and an import must not point this note's backups at another folder.
    s.cloud_backup_dir.clear();
    // Its settings are this note's too: an old backup with `keep=1` would
    // delete this note's backups at the next save.
    s.cloud_backup = defaults.cloud_backup;
    // File state: whether this note owns the second slot of ITS file
    // (duress password). A backup restored elsewhere has no such slot.
    s.duress = defaults.duress;
    s
}

/// Secrets of this note that an import never brings and must not drop
/// silently: copied from the current settings `from` into the imported
/// `into` (the OpenBao token, see `portable_settings`), and the cloud
/// backup folder, a path of this machine kept whatever the import holds.
///
/// The token belongs to one server: it is kept only when the import names
/// the same server (`openbao::same_server`). Otherwise it is dropped (INFO
/// log), so a crafted backup or exe cannot point the sync at a host of its
/// choice and receive this note's token there.
pub fn keep_local_secrets(from: &Settings, into: &mut Settings) {
    // The cloud backup folder is this machine's: always the current note's
    // (an import never switches it off nor points it elsewhere, §10g).
    into.cloud_backup_dir.clone_from(&from.cloud_backup_dir);
    into.cloud_backup = from.cloud_backup;
    zeroize::Zeroize::zeroize(&mut into.openbao_token);
    if from.openbao_token.is_empty() {
        return;
    }
    if crate::features::openbao::same_server(&from.openbao_url, &into.openbao_url) {
        into.openbao_token.push_str(&from.openbao_token);
    } else {
        eprintln!("INFO openbao: stored token dropped reason=server_changed");
    }
}

/// Append `s` as a JSON string literal. Hand-written so secrets go straight
/// into the caller's wiped buffer instead of through temporary `String`s.
fn push_json_str(out: &mut WipingString, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str("\\u00");
                out.push(char::from(HEX[(c as usize) >> 4]));
                out.push(char::from(HEX[(c as usize) & 0xf]));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Lowercase hex digits of the `\u00XX` escape.
const HEX: &[u8; 16] = b"0123456789abcdef";

/// Rough size of the JSON, the first size of its buffer. A `WipingString`
/// wipes what it leaves behind when an escaped text outgrows it (issue #42:
/// a `String` left an unwiped copy of the note at every reallocation).
fn estimate_json_len(backup: &Backup) -> usize {
    let text: usize = backup.tabs.iter().map(|t| t.name.len() + t.content.len() + 40).sum::<usize>()
        + backup.snapshots.iter().map(|s| s.name.len() + s.content.len() + 60).sum::<usize>()
        + backup
            .secrets
            .iter()
            .map(|s| s.name.len() + s.value.len() + s.category.len() + s.previous.as_ref().map_or(0, |p| p.len() + 40) + 60)
            .sum::<usize>()
        + backup.prompts.iter().map(|p| p.name.len() + p.text.len() + p.category.len() + 60).sum::<usize>()
        + backup.attachments.iter().map(|a| a.name.len() + a.data.len() / 3 * 4 + 60).sum::<usize>();
    // x2 absorbs JSON escaping of control characters and quotes.
    text.saturating_mul(2).saturating_add(8 * 1024)
}

fn to_json(backup: &Backup, format: u16) -> Zeroizing<String> {
    let mut o = WipingString::with_capacity(estimate_json_len(backup));
    o.push_str(&format!("{{\"format\":{},\"kind\":\"{}\",\"created_unix\":{},\"app_version\":", format, KIND, backup.created_unix));
    push_json_str(&mut o, &backup.app_version);

    o.push_str(",\"settings\":");
    // The portable copy holds the 2FA secret: wiped once serialized (its
    // TOTP entries wipe themselves on drop; issue #41).
    let mut portable = portable_settings(&backup.settings);
    let settings_text: Zeroizing<String> = Zeroizing::new(portable.serialize(""));
    zeroize::Zeroize::zeroize(&mut portable.totp_2fa_secret);
    push_json_str(&mut o, &settings_text);

    o.push_str(",\"tabs\":[");
    for (i, t) in backup.tabs.iter().enumerate() {
        if i > 0 {
            o.push(',');
        }
        o.push_str("{\"name\":");
        push_json_str(&mut o, &t.name);
        o.push_str(",\"content\":");
        push_json_str(&mut o, &t.content);
        if let Some(color) = &t.color {
            o.push_str(",\"color\":");
            push_json_str(&mut o, color);
        }
        o.push('}');
    }

    o.push_str("],\"snapshots\":[");
    for (i, s) in backup.snapshots.iter().enumerate() {
        if i > 0 {
            o.push(',');
        }
        o.push_str(&format!("{{\"timestamp\":{},\"name\":", s.timestamp));
        push_json_str(&mut o, &s.name);
        o.push_str(",\"content\":");
        push_json_str(&mut o, &s.content);
        o.push('}');
    }

    o.push_str("],\"prompts\":[");
    for (i, p) in backup.prompts.iter().enumerate() {
        if i > 0 {
            o.push(',');
        }
        o.push_str("{\"name\":");
        push_json_str(&mut o, &p.name);
        o.push_str(",\"text\":");
        push_json_str(&mut o, &p.text);
        o.push_str(",\"category\":");
        push_json_str(&mut o, &p.category);
        o.push('}');
    }

    o.push_str("],\"vault\":[");
    for (i, s) in backup.secrets.iter().enumerate() {
        if i > 0 {
            o.push(',');
        }
        o.push_str("{\"name\":");
        push_json_str(&mut o, &s.name);
        o.push_str(",\"value\":");
        push_json_str(&mut o, &s.value);
        o.push_str(",\"category\":");
        push_json_str(&mut o, &s.category);
        // Value history (2.3), written only when known: a vault without
        // history is the JSON of 2.2.0 byte for byte.
        if let Some(date) = s.modified {
            o.push_str(&format!(",\"modified_unix\":{}", date));
        }
        if let Some(previous) = &s.previous {
            o.push_str(",\"previous\":");
            push_json_str(&mut o, previous);
        }
        o.push('}');
    }

    o.push_str("],\"attachments\":[");
    for (i, a) in backup.attachments.iter().enumerate() {
        if i > 0 {
            o.push(',');
        }
        o.push_str("{\"name\":");
        push_json_str(&mut o, &a.name);
        o.push_str(",\"data_b64\":\"");
        o.push_base64(&a.data);
        o.push_str("\"}");
    }
    o.push_str("]}");
    Zeroizing::new(o.into_string())
}

/// Wrap `json` in the container with `format` in the clear header.
fn seal(json: &str, format: u16, password: &str, kdf: Kdf) -> Result<Vec<u8>, BackupError> {
    // The JSON is capped at MAX_JSON_BYTES, below the compression cap.
    let compressed: Zeroizing<String> =
        Zeroizing::new(crate::features::compression::compress(json).map_err(|_| BackupError::TooLarge)?);
    let encrypted = crate::crypto::encrypt(&compressed, password, kdf.0, kdf.1, kdf.2)
        .map_err(|e| BackupError::Crypto(e.to_string()))?;
    let mut out = Vec::with_capacity(HEADER_LEN + encrypted.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&format.to_le_bytes());
    out.extend_from_slice(&encrypted);
    Ok(out)
}

/// Refuse a JSON body that could be written but not read back.
fn check_json_size(len: usize) -> Result<(), BackupError> {
    if len > MAX_JSON_BYTES {
        return Err(BackupError::TooLarge);
    }
    Ok(())
}

/// Build the backup file bytes. An empty password is refused: it is what a
/// locked note holds, and the result would open for anyone.
pub fn encode(backup: &Backup, password: &str, kdf: Kdf) -> Result<Vec<u8>, BackupError> {
    if password.is_empty() {
        return Err(BackupError::Crypto("empty password".into()));
    }
    let json = to_json(backup, FORMAT);
    check_json_size(json.len())?;
    seal(&json, FORMAT, password, kdf)
}

/// Encrypt `backup` with `password` and put it at `path`: written to a
/// temporary file next to it (`<path>.<pid>.tmp`, created new), read back
/// and decoded, then moved into place, so a crash or a failed check never
/// leaves a half-written file under the final name. Returns the size
/// written, or `(stage, detail)`. Free of any window: the cloud backup runs
/// it on a worker thread.
pub fn write_file(backup: &Backup, password: &str, kdf: Kdf, path: &std::path::Path) -> Result<usize, (&'static str, String)> {
    use std::io::Write;

    let bytes = encode(backup, password, kdf).map_err(|e| ("encode", e.to_string()))?;

    // Unique name, created with create_new: never touches an existing file.
    let mut tmp_name = path.as_os_str().to_owned();
    tmp_name.push(format!(".{}.tmp", std::process::id()));
    let tmp = std::path::PathBuf::from(tmp_name);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(|e| ("write", e.to_string()))?;
    let write_result = file.write_all(&bytes).and_then(|_| file.sync_all());
    drop(file);

    let result = write_result
        .map_err(|e| ("write", e.to_string()))
        .and_then(|_| std::fs::read(&tmp).map_err(|e| ("verify", e.to_string())))
        .and_then(|written| {
            let mut back = decode(&written, password).map_err(|e| ("verify", e.to_string()))?;
            let same = back.tabs.len() == backup.tabs.len()
                && back.snapshots.len() == backup.snapshots.len()
                && back.secrets.len() == backup.secrets.len()
                && back.attachments.len() == backup.attachments.len()
                && back.prompts.len() == backup.prompts.len();
            // The decoded copy is the whole note in clear: wiped at once.
            back.wipe();
            if same {
                Ok(())
            } else {
                Err(("verify", "the written file does not match the note".to_string()))
            }
        })
        .and_then(|_| std::fs::rename(&tmp, path).map_err(|e| ("rename", e.to_string())));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result.map(|_| bytes.len())
}

/// Check the Argon2id cost announced by the file before deriving anything.
/// `wire` is the crypto layer: salt[16] iv[16] m[4] t[4] p[4] ...
fn check_kdf_cost(wire: &[u8]) -> Result<(), BackupError> {
    let at = crate::crypto::SALT_SIZE + crate::crypto::IV_SIZE;
    if wire.len() < at + crate::crypto::ARGON2_PARAMS_SIZE {
        return Ok(()); // too short: `decrypt` reports it
    }
    let word = |i: usize| u32::from_le_bytes([wire[at + i], wire[at + i + 1], wire[at + i + 2], wire[at + i + 3]]);
    let (m, t, p) = (word(0), word(4), word(8));
    if m > MAX_KDF_MEMORY_KIB || t > MAX_KDF_ITERATIONS || p > MAX_KDF_LANES {
        return Err(BackupError::Corrupt("unreasonable key derivation settings".into()));
    }
    Ok(())
}

/// Read a backup file. Every failure is an explicit `BackupError`; nothing is
/// guessed or defaulted when the content is structurally wrong.
pub fn decode(bytes: &[u8], password: &str) -> Result<Backup, BackupError> {
    let format = peek_format(bytes)?;
    check_kdf_cost(&bytes[HEADER_LEN..])?;
    let compressed: Zeroizing<String> =
        crate::crypto::decrypt(&bytes[HEADER_LEN..], password).map_err(|e| match e {
            crate::crypto::CryptoError::HmacMismatch => BackupError::WrongPasswordOrCorrupt,
            other => BackupError::Corrupt(other.to_string()),
        })?;
    let json: Zeroizing<String> =
        Zeroizing::new(crate::features::compression::decompress(&compressed).map_err(BackupError::from_decompress)?);
    let mut tree = WipedJson(
        serde_json::from_str(&json).map_err(|_| BackupError::Corrupt("content is not valid JSON".into()))?,
    );
    drop(json);

    let Value::Object(root) = &mut tree.0 else {
        return Err(BackupError::Corrupt("content is not a JSON object".into()));
    };
    let inner = root.get("format").and_then(Value::as_u64);
    if inner != Some(u64::from(format)) {
        return Err(BackupError::FormatMismatch);
    }

    match format {
        1 => parse_v1(root),
        // peek_format only lets 1..=FORMAT through, so a new FORMAT must add
        // its parser here; failing loudly beats silently reading it as v1.
        other => Err(BackupError::Corrupt(format!("no reader for format {}", other))),
    }
}

/// Read the data of another LockNote file (an older exe, or its staging file):
/// `raw_payload` is what `storage::read_data` returns (everything after the
/// marker). The result is the same `Backup` an import applies, so migrating
/// from an old exe and restoring a `.lnbak` share one confirmation and one
/// apply path. Session state (active tab, caret, ssh-agent keys) is dropped,
/// like in an export.
pub fn decode_exe_payload(raw_payload: &[u8], password: &str) -> Result<Backup, BackupError> {
    let (_hint, encrypted) = crate::storage::split_hint_and_encrypted(raw_payload);
    // A two-slot payload (duress password): the cost of each slot is checked
    // before any derivation, then the slot the password opens is imported.
    if crate::features::duress::is_two_slot(&encrypted) {
        let slots = crate::features::duress::split(&encrypted).map_err(|e| BackupError::Corrupt(e.to_string()))?;
        for slot in slots {
            check_kdf_cost(slot)?;
        }
    } else {
        check_kdf_cost(&encrypted)?;
    }
    let plain: Zeroizing<String> =
        crate::features::duress::open(&encrypted, password).map(|o| o.text).map_err(|e| match e {
            crate::crypto::CryptoError::HmacMismatch => BackupError::WrongPasswordOrCorrupt,
            other => BackupError::Corrupt(other.to_string()),
        })?;
    // Never a backup of an empty or a raw compressed note, applied over the
    // current one: a note that cannot be decompressed is refused.
    let (mut settings, note_text) = crate::settings::parse_decrypted(&plain).map_err(BackupError::from_decompress)?;
    drop(plain);

    let categories = crate::features::vault::categories::effective(&settings.vault_categories);
    let parsed = crate::features::payload::parse_payload(&note_text, &categories);
    let portable = portable_settings(&settings);
    // The settings read hold the 2FA secret: wiped, the backup keeps its
    // own copy (the TOTP entries wipe themselves on drop; issue #41).
    zeroize::Zeroize::zeroize(&mut settings.totp_2fa_secret);
    Ok(Backup {
        settings: portable,
        tabs: parsed.tabs,
        snapshots: parsed.snapshots,
        prompts: parsed.prompts,
        secrets: parsed.secrets,
        attachments: parsed.attachments,
        created_unix: 0,
        app_version: String::new(),
    })
}

/// The JSON tree of a backup being read: its strings hold the note. Wiped
/// when dropped, on every way out of `decode` (issue #42); `parse_v1`
/// moves the strings it keeps out of it, leaving empty ones.
struct WipedJson(Value);

impl Drop for WipedJson {
    fn drop(&mut self) {
        wipe_json(&mut self.0);
    }
}

fn wipe_json(v: &mut Value) {
    match v {
        Value::String(s) => s.zeroize(),
        Value::Array(a) => a.iter_mut().for_each(wipe_json),
        Value::Object(m) => m.values_mut().for_each(wipe_json),
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

/// The string at `key`, moved out of the tree (an empty one stays there).
fn take_string(m: &mut Map<String, Value>, key: &str) -> Result<String, BackupError> {
    match m.get_mut(key) {
        Some(Value::String(s)) => Ok(std::mem::take(s)),
        _ => Err(BackupError::Corrupt(format!("missing or invalid \"{}\"", key))),
    }
}

fn take_opt_string(m: &mut Map<String, Value>, key: &str) -> Result<Option<String>, BackupError> {
    match m.get_mut(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(std::mem::take(s))),
        Some(_) => Err(BackupError::Corrupt(format!("invalid \"{}\"", key))),
    }
}

/// The entries of the array at `key`, left in the tree (wiped with it).
fn array_mut<'a>(m: &'a mut Map<String, Value>, key: &str) -> Result<&'a mut [Value], BackupError> {
    match m.get_mut(key) {
        None | Some(Value::Null) => Ok(&mut []),
        Some(Value::Array(a)) => Ok(a.as_mut_slice()),
        Some(_) => Err(BackupError::Corrupt(format!("invalid \"{}\"", key))),
    }
}

fn object_mut<'a>(v: &'a mut Value, what: &str) -> Result<&'a mut Map<String, Value>, BackupError> {
    match v {
        Value::Object(m) => Ok(m),
        _ => Err(BackupError::Corrupt(format!("invalid {} entry", what))),
    }
}

/// Format 1. Unknown fields are ignored (forward compatibility); optional
/// blocks that are absent are empty. What was read before a fault is wiped
/// (issue #42).
fn parse_v1(root: &mut Map<String, Value>) -> Result<Backup, BackupError> {
    let mut b = Backup {
        settings: Settings::default(),
        tabs: Vec::new(),
        snapshots: Vec::new(),
        prompts: Vec::new(),
        secrets: Vec::new(),
        attachments: Vec::new(),
        created_unix: 0,
        app_version: String::new(),
    };
    match read_v1(root, &mut b) {
        Ok(()) => Ok(b),
        Err(e) => {
            b.wipe();
            Err(e)
        }
    }
}

/// The reading of `parse_v1`, into `b`.
fn read_v1(root: &mut Map<String, Value>, b: &mut Backup) -> Result<(), BackupError> {
    b.settings = match take_opt_string(root, "settings")? {
        Some(text) => {
            // The settings text holds the secrets: wiped once read (issue #41).
            let text = Zeroizing::new(text);
            let mut settings = Settings::parse(&text).0;
            // Never written by an export: a token found here is not taken
            // (`portable_settings`).
            zeroize::Zeroize::zeroize(&mut settings.openbao_token);
            // Never written by an export either (§10g).
            settings.cloud_backup_dir.clear();
            settings.cloud_backup = Default::default();
            settings
        }
        None => Settings::default(),
    };

    for v in array_mut(root, "tabs")? {
        let m = object_mut(v, "tab")?;
        let name = take_string(m, "name")?;
        let content = Zeroizing::new(take_string(m, "content")?);
        let color = take_opt_string(m, "color")?;
        b.tabs.push(NoteTab::with_content(&name, &content, color.as_deref()));
    }
    if b.tabs.is_empty() {
        // Same contract as `tabs::parse`: there is always at least one tab.
        b.tabs.push(NoteTab::with_content("Note 1", "", None));
    }

    for v in array_mut(root, "snapshots")? {
        let m = object_mut(v, "snapshot")?;
        let timestamp = m
            .get("timestamp")
            .and_then(Value::as_u64)
            .ok_or_else(|| BackupError::Corrupt("missing or invalid \"timestamp\"".into()))?;
        let name = take_opt_string(m, "name")?.unwrap_or_default();
        let content = take_string(m, "content")?;
        b.snapshots.push(Snapshot { timestamp, name, content });
    }

    // Added inside format 1 (issue 058): absent from older files, no prompt.
    // A prompt the note could not hold (see `prompts::check_entry`) is
    // refused, not changed (the entry wipes its text when dropped).
    for v in array_mut(root, "prompts")? {
        let m = object_mut(v, "prompt")?;
        let name = take_string(m, "name")?;
        let text = take_string(m, "text")?;
        let category = take_string(m, "category")?;
        let entry = PromptEntry { name, text, category };
        crate::features::prompts::check_entry(&entry.name, &entry.text, &entry.category)
            .map_err(|e| BackupError::Corrupt(format!("prompt {}: {}", b.prompts.len() + 1, e)))?;
        b.prompts.push(entry);
    }

    for v in array_mut(root, "vault")? {
        let m = object_mut(v, "vault")?;
        let name = take_string(m, "name")?;
        let value = Zeroizing::new(take_string(m, "value")?);
        let category = take_opt_string(m, "category")?.unwrap_or_else(|| "General".to_string());
        // A secret the note could not hold is refused, not changed: checked
        // before the previous value is read (a plain string), the value
        // wipes itself when dropped.
        crate::features::vault::check_entry(&name, &category)
            .map_err(|e| BackupError::Corrupt(format!("secret {}: {}", b.secrets.len() + 1, e)))?;
        // Value history, added inside format 1 (2.3): absent or null = none.
        let modified = match m.get("modified_unix") {
            None | Some(Value::Null) => None,
            Some(v) => Some(v.as_u64().ok_or_else(|| BackupError::Corrupt("invalid \"modified_unix\"".into()))?),
        };
        let previous = take_opt_string(m, "previous")?;
        // `in_category`, not `new`: the backup's categories were valid in the note
        // it came from, and custom ones (issue 052) must not fall back to General.
        b.secrets.push(SecretEntry::in_category(&name, &value, &category).with_history(previous, modified));
    }

    for v in array_mut(root, "attachments")? {
        let m = object_mut(v, "attachment")?;
        let name = take_string(m, "name")?;
        let b64 = Zeroizing::new(take_string(m, "data_b64")?);
        let data = base64::engine::general_purpose::STANDARD
            .decode(b64.as_bytes())
            .map_err(|_| BackupError::Corrupt(format!("attachment \"{}\" is not valid base64", name)))?;
        b.attachments.push(Attachment::new(&name, data));
    }

    b.created_unix = match root.get("created_unix") {
        None | Some(Value::Null) => 0,
        Some(v) => v
            .as_u64()
            .ok_or_else(|| BackupError::Corrupt("invalid \"created_unix\"".into()))?,
    };
    b.app_version = take_opt_string(root, "app_version")?.unwrap_or_default();
    Ok(())
}

#[cfg(test)]
mod json_tool;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::prompts::PromptEntry;

    const PW: &str = "correct horse";
    /// Smallest valid Argon2 parameters: keeps the tests fast.
    const FAST: Kdf = (8, 1, 1);

    fn sample() -> Backup {
        let mut settings = Settings::default();
        settings.theme = crate::settings::ThemeChoice::Light;
        settings.auto_lock = 7;
        settings.vault_categories = vec!["Work".into(), "Home".into()];
        settings.totp_2fa = true;
        settings.totp_2fa_secret = "JBSWY3DPEHPK3PXP".into();
        Backup {
            settings,
            tabs: vec![
                NoteTab::with_content("Alpha", "first\nsecond", None),
                NoteTab::with_content("Beta", "b", Some("blue")),
            ],
            snapshots: vec![Snapshot::with_name(1_700_000_000, "v1", "old text")],
            prompts: vec![
                PromptEntry::new("Summarize", "Summarize this:\n\n", "Writing"),
                PromptEntry::new("Review", "Review the diff", "Code"),
            ],
            secrets: vec![SecretEntry::new("gmail", "s3cret", "Email")],
            attachments: vec![Attachment::new("a.bin", vec![0, 1, 2, 255, 254])],
            created_unix: 1_760_000_000,
            app_version: "1.2.17".into(),
        }
    }

    fn tab_view(tabs: &[NoteTab]) -> Vec<(String, String, Option<String>)> {
        tabs.iter().map(|t| (t.name.clone(), t.content.clone(), t.color.clone())).collect()
    }

    /// Wrap hand-written JSON like a future/odd writer would.
    fn seal_json(json: &str, outer_format: u16) -> Vec<u8> {
        seal(json, outer_format, PW, FAST).unwrap()
    }

    /// The bytes after the marker of an exe as the versions with snapshots
    /// wrote them: always the tabs block, then the history block that
    /// `on_save` no longer writes, vault, attachments, session, settings
    /// header, compression, encryption, with an optional plaintext hint
    /// prefix. For what `on_save` writes today, see
    /// `exe_payload_with_reserved_markers_migrates_whole` (`payload::compose`).
    fn exe_payload(b: &Backup, hint: Option<&str>, compress: bool) -> Vec<u8> {
        let mut text = crate::features::tabs::serialize(&b.tabs);
        text = crate::features::snapshots::combine(&text, &b.snapshots);
        text = crate::features::vault::combine(&text, &b.secrets);
        text = crate::features::attachments::combine(&text, &b.attachments);
        let session = crate::features::session_state::SessionState {
            active_tab: 1,
            cursor_line: 9,
            agent_keys: vec!["ssh-ed25519 AAAA machine-key".into()],
            vault_collapsed: vec!["Email".into()],
        };
        text = crate::features::session_state::combine(&text, &session);
        let mut plain = b.settings.serialize(&text);
        if compress {
            plain = crate::features::compression::compress(&plain).unwrap();
        }
        let enc = crate::crypto::encrypt(&plain, PW, FAST.0, FAST.1, FAST.2).unwrap();
        let mut out = Vec::new();
        if let Some(h) = hint {
            out.extend_from_slice(b"HNT\x00");
            out.extend_from_slice(&(h.len() as u16).to_le_bytes());
            out.extend_from_slice(h.as_bytes());
        }
        out.extend_from_slice(&enc);
        out
    }

    #[test]
    fn exe_payload_migrates_every_block() {
        // Categories must belong to the user's list, as in a real note.
        let mut b = sample();
        b.secrets = vec![
            SecretEntry::in_category("gmail", "s3cret", "Work"),
            SecretEntry::in_category("nas", "p@ss", "Home"),
        ];
        for (hint, compress) in [(None, true), (Some("my hint"), true), (None, false)] {
            let got = decode_exe_payload(&exe_payload(&b, hint, compress), PW).unwrap();
            assert_eq!(tab_view(&got.tabs), tab_view(&b.tabs));
            assert_eq!(got.snapshots, b.snapshots);
            // That layout has no prompts block (versions before issue 058).
            assert!(got.prompts.is_empty());
            assert_eq!(got.secrets, b.secrets);
            assert_eq!(got.attachments, b.attachments);
            assert_eq!(got.settings.vault_categories, b.settings.vault_categories);
            assert_eq!(got.settings.auto_lock, 7);
            assert!(got.settings.totp_2fa);
            assert_eq!(got.settings.totp_2fa_secret, "JBSWY3DPEHPK3PXP");
        }
    }

    /// The capture exclusion travels: export / import of a backup, and the
    /// import from another LockNote exe (its settings header). Off when the
    /// source never had it.
    #[test]
    fn capture_exclusion_travels_in_a_backup_and_from_another_exe() {
        let mut b = sample();
        assert!(!decode(&encode(&b, PW, FAST).unwrap(), PW).unwrap().settings.exclude_from_capture);
        assert!(!decode_exe_payload(&exe_payload(&b, None, true), PW).unwrap().settings.exclude_from_capture);
        b.settings.exclude_from_capture = true;
        assert!(decode(&encode(&b, PW, FAST).unwrap(), PW).unwrap().settings.exclude_from_capture);
        assert!(decode_exe_payload(&exe_payload(&b, None, true), PW).unwrap().settings.exclude_from_capture);
        assert!(decode_exe_payload(&exe_payload(&b, Some("hint"), false), PW).unwrap().settings.exclude_from_capture);
    }

    /// The option "lock when Windows locks or sleeps" travels from another
    /// exe (File > Import from another LockNote) and through a backup, off
    /// as well as on (off is the only value written).
    #[test]
    fn the_system_lock_option_travels_from_an_exe_and_a_backup() {
        for on in [false, true] {
            let mut b = sample();
            b.settings.lock_on_system_lock = on;
            let from_exe = decode_exe_payload(&exe_payload(&b, None, true), PW).unwrap();
            assert_eq!(from_exe.settings.lock_on_system_lock, on, "exe import, option {}", on);
            let from_backup = decode(&encode(&b, PW, FAST).unwrap(), PW).unwrap();
            assert_eq!(from_backup.settings.lock_on_system_lock, on, "backup, option {}", on);
        }
    }

    #[test]
    fn exe_payload_drops_machine_and_session_state() {
        let mut b = sample();
        b.settings.window_x = 321;
        b.settings.window_width = 777;
        b.settings.window_maximized = true;
        b.settings.active_tab = 1;
        b.settings.vault_panel_width = 501;
        b.settings.totp_panel_width = 502;
        b.settings.attach_panel_width = 503;
        b.settings.prompts_panel_width = 504;
        let got = decode_exe_payload(&exe_payload(&b, None, true), PW).unwrap();
        let d = Settings::default();
        assert_eq!(got.settings.window_x, d.window_x);
        assert_eq!(got.settings.window_width, d.window_width);
        assert_eq!(got.settings.window_maximized, d.window_maximized);
        assert_eq!(got.settings.active_tab, d.active_tab);
        assert_eq!(got.settings.vault_panel_width, d.vault_panel_width);
        assert_eq!(got.settings.totp_panel_width, d.totp_panel_width);
        assert_eq!(got.settings.attach_panel_width, d.attach_panel_width);
        assert_eq!(got.settings.prompts_panel_width, d.prompts_panel_width);
    }

    #[test]
    fn exe_payload_wrong_password_and_garbage() {
        let payload = exe_payload(&sample(), None, true);
        assert_eq!(decode_exe_payload(&payload, "nope").unwrap_err(), BackupError::WrongPasswordOrCorrupt);
        let mut flipped = payload.clone();
        let last = flipped.len() - 1;
        flipped[last] ^= 1;
        assert_eq!(decode_exe_payload(&flipped, PW).unwrap_err(), BackupError::WrongPasswordOrCorrupt);
        assert!(decode_exe_payload(&[7u8; 10], PW).is_err());
        assert!(decode_exe_payload(&[], PW).is_err());
    }

    /// A payload whose compressed text is damaged is refused: never a backup
    /// whose tab holds the raw "LNGZ:..." text, applied over the note.
    #[test]
    fn r2_exe_payload_with_corrupt_compression_is_refused() {
        let enc = crate::crypto::encrypt("LNGZ:H4sIAAAAAAAA/!!!!", PW, FAST.0, FAST.1, FAST.2).unwrap();
        let got = decode_exe_payload(&enc, PW);
        assert!(matches!(got, Err(BackupError::Corrupt(_))), "{:?}", got.map(|b| tab_view(&b.tabs)));
    }

    /// Each decompression failure keeps its own error: over the cap and out
    /// of memory are not "damaged" (the data may be sound).
    #[test]
    fn r2_decompress_errors_map_to_their_own_backup_errors() {
        use crate::features::compression::DecompressError;
        assert_eq!(BackupError::from_decompress(DecompressError::TooLarge { limit: 5 }), BackupError::ContentTooLarge { limit: 5 });
        assert_eq!(BackupError::from_decompress(DecompressError::OutOfMemory), BackupError::OutOfMemory);
        assert_eq!(
            BackupError::from_decompress(DecompressError::Corrupt("gzip")),
            BackupError::Corrupt("compressed content: gzip".into())
        );
        assert_eq!(BackupError::ContentTooLarge { limit: 512 * 1024 * 1024 }.reason(), "content_too_large");
        assert!(BackupError::ContentTooLarge { limit: 512 * 1024 * 1024 }.to_string().contains("512 MiB"));
        // Both readers go through it (decode_exe_payload via parse_decrypted).
        let src = crate::read_source("src/features/backup/mod.rs");
        assert!(src.contains("crate::features::compression::decompress(&compressed).map_err(BackupError::from_decompress)?"));
        assert!(src.contains("crate::settings::parse_decrypted(&plain).map_err(BackupError::from_decompress)?"));
    }

    /// A `.lnbak` whose compressed text is damaged names the cause.
    #[test]
    fn r2_lnbak_corrupt_compression_names_the_cause() {
        let mut bytes = MAGIC.to_vec();
        bytes.extend_from_slice(&FORMAT.to_le_bytes());
        bytes.extend_from_slice(&crate::crypto::encrypt("LNGZ:!!!", PW, FAST.0, FAST.1, FAST.2).unwrap());
        match decode(&bytes, PW) {
            Err(BackupError::Corrupt(m)) => assert!(m.contains("compressed"), "{}", m),
            other => panic!("{:?}", other.map(|b| b.tabs.len())),
        }
    }

    #[test]
    fn exe_payload_refuses_forged_kdf_cost() {
        let mut payload = exe_payload(&sample(), None, true);
        let at = crate::crypto::SALT_SIZE + crate::crypto::IV_SIZE;
        payload[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(matches!(decode_exe_payload(&payload, PW), Err(BackupError::Corrupt(_))));
    }

    /// The whole chain on a real file layout: program + marker + payload, read
    /// back with the production `storage` functions.
    #[test]
    fn exe_file_layout_roundtrip() {
        let payload = exe_payload(&sample(), Some("h"), true);
        let mut file = vec![0x4D, 0x5A, 0x90, 0x00];
        file.extend(std::iter::repeat(0x11).take(500));
        file.extend_from_slice(&crate::storage::get_marker_for_update());
        file.extend_from_slice(&payload);
        let pos = crate::storage::find_marker(&file).unwrap();
        let after = &file[pos + 16..];
        let got = decode_exe_payload(after, PW).unwrap();
        assert_eq!(got.tabs.len(), 2);
    }

    #[test]
    fn roundtrip_all_blocks() {
        let b = sample();
        let bytes = encode(&b, PW, FAST).unwrap();
        let back = decode(&bytes, PW).unwrap();

        assert_eq!(tab_view(&back.tabs), tab_view(&b.tabs));
        assert_eq!(back.snapshots, b.snapshots);
        assert_eq!(back.prompts, b.prompts);
        assert_eq!(back.secrets, b.secrets);
        assert_eq!(back.attachments, b.attachments);
        assert_eq!(back.created_unix, 1_760_000_000);
        assert_eq!(back.app_version, "1.2.17");
        assert_eq!(back.settings.theme, b.settings.theme);
        assert_eq!(back.settings.auto_lock, 7);
        assert_eq!(back.settings.vault_categories, b.settings.vault_categories);
        assert!(back.settings.totp_2fa);
        assert_eq!(back.settings.totp_2fa_secret, "JBSWY3DPEHPK3PXP");
    }

    #[test]
    fn custom_vault_categories_survive() {
        let mut b = sample();
        b.settings.vault_categories = vec!["Work".into(), "Home".into()];
        b.secrets = vec![
            SecretEntry::in_category("a", "1", "Work"),
            SecretEntry::in_category("b", "2", "Home"),
        ];
        let back = decode(&encode(&b, PW, FAST).unwrap(), PW).unwrap();
        assert_eq!(back.secrets, b.secrets);
        assert_eq!(back.settings.vault_categories, vec!["Work".to_string(), "Home".to_string()]);
    }

    /// Every `Settings` field is listed below, on purpose and without `..`.
    /// Adding a field to `Settings` stops this test from compiling until
    /// someone decides whether it travels in a backup (add it to the
    /// round-trip below, and to the docs) or is machine state (reset it in
    /// `portable_settings` and in `machine_state_is_not_exported`).
    #[test]
    fn every_settings_field_has_a_decision() {
        let Settings {
            // travels (checked by `settings_roundtrip_every_field`)
            save_on_close: _,
            theme: _,
            word_wrap: _,
            minimize_to_tray: _,
            min_password_length: _,
            font_family: _,
            font_size: _,
            save_key: _,
            save_modifiers: _,
            language: _,
            auto_lock: _,
            lock_on_system_lock: _,
            clipboard_clear: _,
            auto_save: _,
            show_line_numbers: _,
            totp_2fa: _,
            totp_2fa_secret: _,
            totp_entries: _,
            vault_categories: _,
            hotkey_modifiers: _,
            hotkey_key: _,
            max_attachment_size_mb: _,
            max_total_attachments_mb: _,
            passgen: _,
            exclude_from_capture: _,
            openbao_url: _,
            openbao_mount: _,
            openbao_path: _,
            // a secret of this note only, emptied by `portable_settings` and
            // at read (`the_openbao_token_never_travels`), kept by an import
            // (`keep_local_secrets`)
            openbao_token: _,
            // a path of this machine (§10g): emptied by `portable_settings`
            // and at read (`the_cloud_backup_folder_never_travels`), kept by
            // an import (`keep_local_secrets`)
            cloud_backup_dir: _,
            // this note's own, like the folder: back to the defaults in
            // `portable_settings` and at read, kept by an import
            // (`the_cloud_backup_settings_never_travel`)
            cloud_backup: _,
            // machine / session state, reset by `portable_settings`
            window_width: _,
            window_height: _,
            window_x: _,
            window_y: _,
            window_maximized: _,
            active_tab: _,
            vault_panel_width: _,
            totp_panel_width: _,
            attach_panel_width: _,
            prompts_panel_width: _,
            // file state (duress password: owner of the second slot of this
            // exe), reset by `portable_settings`, kept by an import
            duress: _,
        } = Settings::default();
    }

    /// Every field set to a value that differs from the default, machine state
    /// included (it must not travel).
    fn full_settings() -> Settings {
        use crate::settings::{CloseAction, Language, ThemeChoice, TotpEntry};
        let mut s = Settings::default();
        s.save_on_close = CloseAction::Always;
        s.theme = ThemeChoice::Light;
        s.word_wrap = !s.word_wrap;
        s.minimize_to_tray = !s.minimize_to_tray;
        s.min_password_length = 11;
        s.font_family = "Cascadia Mono".into();
        s.font_size = 13.5;
        s.save_key = 0x44;
        s.save_modifiers = 0x06;
        s.language = Language::De;
        s.auto_lock = 3;
        s.lock_on_system_lock = !s.lock_on_system_lock;
        s.clipboard_clear = 12;
        s.auto_save = 45;
        s.show_line_numbers = !s.show_line_numbers;
        s.totp_2fa = true;
        s.totp_2fa_secret = "JBSWY3DPEHPK3PXP".into();
        s.totp_entries = vec![
            TotpEntry { name: "github".into(), secret: "GEZDGNBVGY3TQOJQ".into() },
            TotpEntry { name: "aws".into(), secret: "MFRGGZDFMZTWQ2LK".into() },
        ];
        s.vault_categories = vec!["Work".into(), "Home".into()];
        s.hotkey_modifiers = 3;
        s.hotkey_key = 77;
        s.max_attachment_size_mb = 7;
        s.max_total_attachments_mb = 33;
        s.passgen = crate::features::passgen::Options {
            length: 29,
            upper: false,
            lower: true,
            digits: false,
            symbols: true,
            exclude_ambiguous: true,
            symbol_set: "-_#".into(),
        };
        s.exclude_from_capture = true;
        s.duress = crate::settings::DuressRole::Enabled;
        s.window_width = 1234;
        s.window_height = 777;
        s.window_x = 10;
        s.window_y = 20;
        s.window_maximized = true;
        s.active_tab = 4;
        s.vault_panel_width = 410;
        s.totp_panel_width = 420;
        s.attach_panel_width = 430;
        s.prompts_panel_width = 440;
        s.openbao_url = "https://vault.example.com:8200".into();
        s.openbao_mount = "kv".into();
        s.openbao_path = "team/app".into();
        s.openbao_token = "hvs.FULL-SETTINGS-TOKEN".into();
        s
    }

    #[test]
    fn settings_roundtrip_every_field() {
        let s = full_settings();
        let mut b = sample();
        b.settings = s.clone();
        let back = decode(&encode(&b, PW, FAST).unwrap(), PW).unwrap();

        // Everything that travels is identical; machine state is reset.
        assert_eq!(back.settings, portable_settings(&s));
        assert_eq!(back.settings.totp_entries, s.totp_entries);
        assert_ne!(back.settings, s, "machine state must not travel");
    }

    #[test]
    fn empty_password_is_refused_at_export() {
        assert_eq!(
            encode(&sample(), "", FAST).unwrap_err(),
            BackupError::Crypto("empty password".into())
        );
    }

    #[test]
    fn oversized_body_is_refused_at_export() {
        assert_eq!(check_json_size(MAX_JSON_BYTES), Ok(()));
        assert_eq!(check_json_size(MAX_JSON_BYTES + 1), Err(BackupError::TooLarge));
        // Every body accepted fits the write cap of the compression (the read
        // cap of LockNote 2.0.0 to 2.2.0): a backup written always reads back.
        assert!(MAX_JSON_BYTES <= crate::features::compression::MAX_WRITE_PLAINTEXT_BYTES);
    }

    #[test]
    fn forged_kdf_cost_is_refused_before_any_derivation() {
        let good = encode(&sample(), PW, FAST).unwrap();
        let at = HEADER_LEN + crate::crypto::SALT_SIZE + crate::crypto::IV_SIZE;
        for (offset, value) in [
            (0usize, MAX_KDF_MEMORY_KIB + 1),
            (0, 1_048_576),
            (4, MAX_KDF_ITERATIONS + 1),
            (8, MAX_KDF_LANES + 1),
        ] {
            let mut forged = good.clone();
            forged[at + offset..at + offset + 4].copy_from_slice(&value.to_le_bytes());
            let started = std::time::Instant::now();
            assert!(matches!(decode(&forged, PW), Err(BackupError::Corrupt(_))), "offset {}", offset);
            assert!(started.elapsed().as_millis() < 500, "must fail without deriving a key");
        }
    }

    #[test]
    fn export_copy_can_be_wiped() {
        let mut b = sample();
        b.wipe();
        assert!(b.tabs.iter().all(|t| t.content.is_empty() && t.saved_content.is_empty()));
        assert!(b.snapshots.iter().all(|s| s.content.is_empty()));
        assert!(b.attachments.iter().all(|a| a.data.iter().all(|&x| x == 0)));
        assert!(b.secrets.is_empty());
        assert!(b.prompts.is_empty());
        assert!(b.settings.totp_entries.is_empty());
        assert!(b.settings.totp_2fa_secret.is_empty());
    }

    #[test]
    fn json_buffer_does_not_reallocate() {
        // A reallocation would leave an unwiped copy of the secrets behind.
        let mut b = sample();
        b.tabs[0].content = "x\"\n\t\u{1}".repeat(5000);
        b.prompts = vec![PromptEntry::new("p\"\u{2}", &"\"\\\n\u{3}".repeat(5000), "c\t")];
        b.attachments = vec![Attachment::new("big.bin", vec![7u8; 100_000])];
        // A large previous value (quotes and line breaks escaped): only fits
        // if the estimate counts it.
        b.secrets.push(SecretEntry::in_category("k", "v", "Work").with_history(Some("pw\"\n".repeat(50_000)), Some(1)));
        let json = to_json(&b, FORMAT);
        assert!(
            json.len() <= estimate_json_len(&b),
            "estimate {} < actual {}",
            estimate_json_len(&b),
            json.len()
        );
    }

    #[test]
    fn hostile_content_survives() {
        let nasty = "a [TAB:x] b\n[LOCKNOTE_VAULT]\n[/LOCKNOTE_TABS]\0\u{1}\"\\ \t\r\n é 漢 😀 [LOCKNOTE_STATE]\n\
                     [LOCKNOTE_ATTACHMENTS]\r\n[/LOCKNOTE_ATTACHMENTS]\n[LOCKNOTE_HISTORY]\n[/LOCKNOTE_HISTORY]\n\
                     [LOCKNOTE_STATE]\nactive=9\n[/LOCKNOTE_STATE]\n[/LOCKNOTE_VAULT]\n[SECRET:x]\n[/SECRET]\n[FILE:x]\n[/FILE]\n[SNAP:1]\n[/SNAP]";
        let mut b = sample();
        b.tabs = vec![NoteTab::with_content(nasty, nasty, Some("red"))];
        b.snapshots = vec![Snapshot::with_name(1, nasty, nasty)];
        // A secret name cannot hold a line break, nor its category a
        // character no category may hold (`vault::check_entry`); the value
        // can hold anything.
        b.secrets = vec![SecretEntry::new("a [TAB:x] ] [SECRET:y] \"\\ é 漢 😀 \u{1}", nasty, "Équipe \"q\" \\ \t")];
        // A prompt name and category cannot hold a line break (nor the
        // category a `:`), the text can hold anything.
        b.prompts = vec![
            PromptEntry::new("a [TAB:x] [LOCKNOTE_PROMPTS] \"\\ é 漢 😀 \u{1}", nasty, "[/PROMPT] \"q\" \\"),
            PromptEntry::new("[/LOCKNOTE_PROMPTS]", "[/PROMPT]\n[PROMPT:x:y]\n\0\r\n", "[LOCKNOTE_VAULT]"),
        ];
        b.attachments = vec![Attachment::new(nasty, vec![0u8; 3000])];
        // The generator's symbol list may hold every ASCII punctuation
        // character: quotes, backslash, brackets, `=`.
        let all_symbols: String = (0x21u8..0x7F).map(char::from).filter(|c| c.is_ascii_punctuation()).collect();
        b.settings.passgen.symbol_set = all_symbols.clone();
        let back = decode(&encode(&b, PW, FAST).unwrap(), PW).unwrap();
        assert_eq!(tab_view(&back.tabs), tab_view(&b.tabs));
        assert_eq!(back.snapshots, b.snapshots);
        assert_eq!(back.prompts, b.prompts);
        assert_eq!(back.secrets, b.secrets);
        assert_eq!(back.attachments, b.attachments);
        assert_eq!(back.settings.passgen.symbol_set, all_symbols);
    }

    /// Text with every reserved marker of the exe payload at the start of a
    /// line (LF and CRLF), inside a line, and as a line prefix.
    fn text_with_every_marker() -> String {
        let mut text = String::from("first line\r\n");
        for m in crate::features::markers::RESERVED {
            text.push_str(&format!("{}\n{}\r\n  {}\nvoir {} ici\n{}suite\n", m, m, m, m, m));
        }
        text.push_str("last line");
        text
    }

    /// Issue 050 did not touch the backup: tabs and values travel as JSON
    /// strings, so the markers of the exe payload are plain text here and the
    /// `\x00` escape of that payload never reaches the file. Same `FORMAT`.
    #[test]
    fn reserved_markers_travel_as_plain_json_text() {
        assert_eq!(FORMAT, 1);
        let text = text_with_every_marker();
        let mut b = sample();
        b.tabs = vec![
            NoteTab::with_content("Note 1", &text, None),
            NoteTab::with_content("Other", &text, Some("red")),
        ];
        b.snapshots = vec![Snapshot::with_name(1, "s", &text)];
        b.secrets = vec![SecretEntry::new("k", &text, "Email"), SecretEntry::new("after", "kept", "Cloud")];
        b.prompts = vec![PromptEntry::new("k", &text, "Cat"), PromptEntry::new("after", "kept", "Cat")];

        let json = to_json(&b, FORMAT);
        let mut as_json = WipingString::new();
        push_json_str(&mut as_json, &text);
        let as_json = as_json.into_string();
        assert_eq!(json.matches(&format!("\"content\":{}", as_json)).count(), 3, "two tabs and one snapshot");
        assert_eq!(json.matches(&format!("\"value\":{}", as_json)).count(), 1);
        assert_eq!(json.matches(&format!("\"text\":{}", as_json)).count(), 1);
        assert!(!json.contains("\\u0000"), "no payload escape in a backup");

        let back = decode(&encode(&b, PW, FAST).unwrap(), PW).unwrap();
        assert_eq!(tab_view(&back.tabs), tab_view(&b.tabs));
        assert_eq!(back.snapshots, b.snapshots);
        assert_eq!(back.prompts, b.prompts);
        assert_eq!(back.secrets, b.secrets);
        assert_eq!(back.attachments, b.attachments);
    }

    /// "Import from another LockNote" reads the exe payload: text holding the
    /// reserved markers comes back whole from a file saved by this version.
    #[test]
    fn exe_payload_with_reserved_markers_migrates_whole() {
        let text = text_with_every_marker();
        let secrets = vec![
            SecretEntry::in_category("k", &text, "Work"),
            SecretEntry::in_category("after", "kept", "Home"),
        ];
        let attachments = vec![Attachment::new("a.bin", vec![0, 1, 2, 255, 254])];
        let prompts = vec![PromptEntry::new("k", &text, "Cat"), PromptEntry::new("host:port", "kept", "Other")];
        let settings = sample().settings;
        for tabs in [
            vec![NoteTab::with_content("Note 1", &text, None)],
            vec![NoteTab::with_content("A", &text, None), NoteTab::with_content("B", "second", Some("blue"))],
        ] {
            let state = crate::features::session_state::SessionState { active_tab: 0, cursor_line: 3, ..Default::default() };
            let note = crate::features::payload::compose(&tabs, &prompts, &secrets, &attachments, &state);
            let plain = crate::features::compression::compress(&settings.serialize(&note)).unwrap();
            let payload = crate::crypto::encrypt(&plain, PW, FAST.0, FAST.1, FAST.2).unwrap();

            let got = decode_exe_payload(&payload, PW).unwrap();
            assert_eq!(tab_view(&got.tabs), tab_view(&tabs));
            assert_eq!(got.prompts, prompts);
            assert_eq!(got.secrets, secrets);
            assert_eq!(got.attachments, attachments);
            assert!(got.snapshots.is_empty());
        }
    }

    // ---- Vault value history (date of change + one previous value) ----

    /// Secrets whose history holds what the note format finds hard:
    /// multi-line, CRLF, Unicode, NUL, every reserved marker, empty.
    fn secrets_with_history() -> Vec<SecretEntry> {
        let text = text_with_every_marker();
        vec![
            SecretEntry::in_category("k", "now\r\nline 2", "Work").with_history(Some(text.clone()), Some(1_764_328_000)),
            SecretEntry::in_category("uni", "Café 漢 😀", "Home").with_history(Some("ancien \0 é\n漢\nfin".into()), Some(1)),
            SecretEntry::in_category("empty prev", "v", "Work").with_history(Some(String::new()), None),
            SecretEntry::in_category("date only", "v", "Home").with_history(None, Some(1_700_000_000)),
            SecretEntry::in_category("none", "v", "Work"),
        ]
    }

    #[test]
    fn vault_history_roundtrips_through_a_backup() {
        let mut b = sample();
        b.secrets = secrets_with_history();
        let back = decode(&encode(&b, PW, FAST).unwrap(), PW).unwrap();
        assert_eq!(back.secrets, b.secrets);
    }

    /// The JSON fields: `modified_unix` (number) and `previous` (string),
    /// written only when known, so a vault without history is the JSON of
    /// 2.2.0 byte for byte.
    #[test]
    fn vault_history_json_fields() {
        let mut b = sample();
        b.secrets = vec![
            SecretEntry::in_category("a", "v", "Email").with_history(Some("p\n\"q\"".into()), Some(1_764_328_000)),
            SecretEntry::in_category("b", "w", "Email"),
        ];
        let json = to_json(&b, FORMAT);
        assert!(
            json.contains(r#""vault":[{"name":"a","value":"v","category":"Email","modified_unix":1764328000,"previous":"p\n\"q\""},{"name":"b","value":"w","category":"Email"}]"#),
            "{}",
            *json
        );
    }

    #[test]
    fn vault_history_absent_or_null_is_none() {
        let json = r#"{"format":1,"vault":[{"name":"n","value":"v"},{"name":"m","value":"w","modified_unix":null,"previous":null}]}"#;
        let back = decode(&seal_json(json, 1), PW).unwrap();
        assert!(back.secrets.iter().all(|s| s.previous.is_none() && s.modified.is_none()));
        // The frozen files written before the history have none either.
        for (bytes, pw) in [
            (&include_bytes!("fixtures/v1_basic.lnbak")[..], "fixture-v1"),
            (&include_bytes!("fixtures/v1_prompts.lnbak")[..], "fixture-v1-prompts"),
        ] {
            let b = decode(bytes, pw).unwrap();
            assert!(b.secrets.iter().all(|s| s.previous.is_none() && s.modified.is_none()));
        }
    }

    #[test]
    fn vault_history_wrong_types_are_corrupt() {
        for (json, msg) in [
            (r#"{"format":1,"vault":[{"name":"n","value":"v","previous":7}]}"#, "invalid \"previous\""),
            (r#"{"format":1,"vault":[{"name":"n","value":"v","modified_unix":"x"}]}"#, "invalid \"modified_unix\""),
            (r#"{"format":1,"vault":[{"name":"n","value":"v","modified_unix":-1}]}"#, "invalid \"modified_unix\""),
            (r#"{"format":1,"vault":[{"name":"n","value":"v","modified_unix":1.5}]}"#, "invalid \"modified_unix\""),
        ] {
            assert_eq!(decode(&seal_json(json, 1), PW).map(|_| ()), Err(BackupError::Corrupt(msg.into())), "{}", json);
        }
    }

    /// Import from another exe: the history saved in its vault block comes
    /// along, through the save pipeline (`payload::compose`) and the old
    /// layout alike.
    #[test]
    fn exe_payload_carries_the_vault_history() {
        let mut b = sample();
        b.secrets = secrets_with_history();
        let got = decode_exe_payload(&exe_payload(&b, Some("hint"), true), PW).unwrap();
        assert_eq!(got.secrets, b.secrets);

        let tabs = vec![NoteTab::with_content("A", "x", None), NoteTab::with_content("B", "y", Some("blue"))];
        let state = crate::features::session_state::SessionState::default();
        let note = crate::features::payload::compose(&tabs, &[], &b.secrets, &[], &state);
        let plain = crate::features::compression::compress(&b.settings.serialize(&note)).unwrap();
        let payload = crate::crypto::encrypt(&plain, PW, FAST.0, FAST.1, FAST.2).unwrap();
        assert_eq!(decode_exe_payload(&payload, PW).unwrap().secrets, b.secrets);
    }

    /// The vault reading of `read_v1` in LockNote 2.2.0, frozen (a1eb7c7):
    /// name, value, category of each entry, any other field ignored.
    fn vault_like_2_2_0(json: &str) -> Vec<(String, String, String)> {
        let v: Value = serde_json::from_str(json).unwrap();
        v["vault"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| {
                (
                    e["name"].as_str().unwrap().to_string(),
                    e["value"].as_str().unwrap().to_string(),
                    e.get("category").and_then(Value::as_str).unwrap_or("General").to_string(),
                )
            })
            .collect()
    }

    /// Downgrade: 2.2.0 imports a backup holding the history with every
    /// secret's name, value and category, and drops the dates and previous
    /// values (unknown fields, contract point 3).
    #[test]
    fn reader_2_2_0_of_a_backup_keeps_every_secret() {
        let mut b = sample();
        b.secrets = secrets_with_history();
        let json = to_json(&b, FORMAT);
        let expected: Vec<(String, String, String)> =
            b.secrets.iter().map(|s| (s.name.clone(), s.value.clone(), s.category.clone())).collect();
        assert_eq!(vault_like_2_2_0(&json), expected);
    }

    /// Lines starting with U+0000 survive the whole data path: .lnbak export
    /// and import (JSON, no payload escape), then the exe payload written by
    /// the save and read back (startup and Import from another LockNote).
    #[test]
    fn lines_starting_with_nul_survive_backup_import_then_exe_payload() {
        let text = "a\n\0b\n\0\0c\r\n\0[TAB:x]\n\0[LOCKNOTE_VAULT]\n\0";
        let mut b = sample();
        b.tabs = vec![NoteTab::with_content("A", text, None), NoteTab::with_content("B", text, Some("blue"))];
        b.snapshots.clear();
        b.attachments.clear();
        b.secrets = vec![SecretEntry::in_category("k", text, "Work")];
        b.prompts = vec![PromptEntry::new("p", text, "Cat")];
        let imported = decode(&encode(&b, PW, FAST).unwrap(), PW).unwrap();
        assert_eq!(tab_view(&imported.tabs), tab_view(&b.tabs));
        assert_eq!(imported.prompts, b.prompts);
        assert_eq!(imported.secrets, b.secrets);

        let state = crate::features::session_state::SessionState::default();
        let note = crate::features::payload::compose(&imported.tabs, &imported.prompts, &imported.secrets, &[], &state);
        let settings = sample().settings;
        let plain = crate::features::compression::compress(&settings.serialize(&note)).unwrap();
        let payload = crate::crypto::encrypt(&plain, PW, FAST.0, FAST.1, FAST.2).unwrap();
        let got = decode_exe_payload(&payload, PW).unwrap();
        assert_eq!(tab_view(&got.tabs), tab_view(&b.tabs));
        assert_eq!(got.prompts, b.prompts);
        assert_eq!(got.secrets, b.secrets);
    }

    #[test]
    fn empty_backup_has_one_default_tab() {
        let mut b = sample();
        b.tabs.clear();
        b.snapshots.clear();
        b.secrets.clear();
        b.prompts.clear();
        b.attachments.clear();
        let back = decode(&encode(&b, PW, FAST).unwrap(), PW).unwrap();
        assert_eq!(tab_view(&back.tabs), vec![("Note 1".into(), String::new(), None)]);
        assert!(back.snapshots.is_empty() && back.secrets.is_empty() && back.attachments.is_empty());
        assert!(back.prompts.is_empty());
    }

    /// The OpenBao URL, mount and path travel like any setting; the token
    /// never does: not written by an export, not taken from an old exe, not
    /// read from a file that holds one.
    #[test]
    fn the_openbao_token_never_travels() {
        let mut b = sample();
        b.settings.openbao_url = "https://vault.example.com".into();
        b.settings.openbao_mount = "kv".into();
        b.settings.openbao_path = "team".into();
        b.settings.openbao_token = "hvs.MUST-NOT-TRAVEL".into();

        let bytes = encode(&b, PW, FAST).unwrap();
        let back = decode(&bytes, PW).unwrap();
        assert_eq!(back.settings.openbao_url, "https://vault.example.com");
        assert_eq!(back.settings.openbao_mount, "kv");
        assert_eq!(back.settings.openbao_path, "team");
        assert_eq!(back.settings.openbao_token, "");
        let json = to_json(&b, FORMAT);
        assert!(!json.contains("MUST-NOT-TRAVEL") && !json.contains("openbao_token"));

        let got = decode_exe_payload(&exe_payload(&b, None, true), PW).unwrap();
        assert_eq!(got.settings.openbao_url, "https://vault.example.com");
        assert_eq!(got.settings.openbao_token, "");

        let forged = seal_json(
            r#"{"format":1,"settings":"[LOCKNOTE_SETTINGS]\nopenbao_url=https://h\nopenbao_token=hvs.FORGED\n[/LOCKNOTE_SETTINGS]\n","tabs":[]}"#,
            1,
        );
        let read = decode(&forged, PW).unwrap();
        assert_eq!(read.settings.openbao_url, "https://h");
        assert_eq!(read.settings.openbao_token, "", "a token found in a backup is not taken");
    }

    /// The cloud backup folder is a path of this machine (§10g): never
    /// written by an export, not taken from an old exe, not read from a file.
    #[test]
    fn the_cloud_backup_folder_never_travels() {
        let mut b = sample();
        b.settings.cloud_backup_dir = r"C:\Sync\LockNote".into();
        let back = decode(&encode(&b, PW, FAST).unwrap(), PW).unwrap();
        assert_eq!(back.settings.cloud_backup_dir, "");
        assert!(!to_json(&b, FORMAT).contains("cloud_backup_dir"));
        let got = decode_exe_payload(&exe_payload(&b, None, true), PW).unwrap();
        assert_eq!(got.settings.cloud_backup_dir, "");
        let forged = seal_json(
            r#"{"format":1,"settings":"[LOCKNOTE_SETTINGS]\ncloud_backup_dir=C:\\Evil\n[/LOCKNOTE_SETTINGS]\n","tabs":[]}"#,
            1,
        );
        assert_eq!(decode(&forged, PW).unwrap().settings.cloud_backup_dir, "");
    }

    /// The cloud backup settings are this note's: not exported, not read
    /// from a file, kept by an import (an old backup with `keep=1` must not
    /// delete this note's backups at the next save).
    #[test]
    fn the_cloud_backup_settings_never_travel() {
        use crate::features::cloud_backup::Prefs;
        let mine = Prefs { interval_min: 0, keep: 40, daily_days: 30 };
        let mut b = sample();
        b.settings.cloud_backup = mine;
        assert_eq!(decode(&encode(&b, PW, FAST).unwrap(), PW).unwrap().settings.cloud_backup, Prefs::default());
        assert!(!to_json(&b, FORMAT).contains("cloud_backup_keep"));
        let forged = seal_json(
            r#"{"format":1,"settings":"[LOCKNOTE_SETTINGS]\ncloud_backup_keep=1\n[/LOCKNOTE_SETTINGS]\n","tabs":[]}"#,
            1,
        );
        assert_eq!(decode(&forged, PW).unwrap().settings.cloud_backup, Prefs::default());
        let mut current = Settings::default();
        current.cloud_backup = mine;
        let mut imported = Settings::default();
        imported.cloud_backup = Prefs { interval_min: 5, keep: 1, daily_days: 0 };
        keep_local_secrets(&current, &mut imported);
        assert_eq!(imported.cloud_backup, mine);
    }

    /// An import never switches the cloud backup off nor points it elsewhere:
    /// the note keeps its own folder.
    #[test]
    fn an_import_keeps_this_notes_cloud_backup_folder() {
        let mut current = Settings::default();
        current.cloud_backup_dir = r"C:\Sync\Mine".into();
        let mut imported = Settings::default();
        imported.cloud_backup_dir = r"C:\Elsewhere".into();
        keep_local_secrets(&current, &mut imported);
        assert_eq!(imported.cloud_backup_dir, r"C:\Sync\Mine");
        let mut off = Settings::default();
        off.cloud_backup_dir = r"C:\Elsewhere".into();
        keep_local_secrets(&Settings::default(), &mut off);
        assert_eq!(off.cloud_backup_dir, "");
    }

    /// Restoring a backup (or importing an exe) keeps the token this note
    /// holds when the import names the same server: the import carries
    /// none, and must not drop it silently.
    #[test]
    fn an_import_keeps_this_notes_openbao_token_for_the_same_server() {
        let mut current = Settings::default();
        current.openbao_url = "https://vault.example.com:8200".into();
        current.openbao_token = "hvs.LOCAL".into();
        let mut b = sample();
        b.settings.openbao_url = "https://VAULT.example.com:8200/".into();
        let mut imported = decode(&encode(&b, PW, FAST).unwrap(), PW).unwrap().settings;
        keep_local_secrets(&current, &mut imported);
        assert_eq!(imported.openbao_token, "hvs.LOCAL");
        let mut none = Settings::default();
        keep_local_secrets(&Settings::default(), &mut none);
        assert_eq!(none.openbao_token, "");
    }

    /// The token is tied to its server: an import that names another
    /// server (or none) does not get it, otherwise a crafted backup could
    /// send this note's token to a host of its choice at the next sync.
    #[test]
    fn an_import_naming_another_server_drops_the_openbao_token() {
        let mut current = Settings::default();
        current.openbao_url = "https://vault.example.com".into();
        current.openbao_token = "hvs.LOCAL".into();
        for url in ["https://evil.example.com", "https://vault.example.com:8443", "", "garbage"] {
            let mut b = sample();
            b.settings.openbao_url = url.into();
            let mut imported = decode(&encode(&b, PW, FAST).unwrap(), PW).unwrap().settings;
            keep_local_secrets(&current, &mut imported);
            assert_eq!(imported.openbao_token, "", "{url:?}");
            assert_eq!(imported.openbao_url, url, "the imported configuration itself is taken");
        }
    }

    #[test]
    fn machine_state_is_not_exported() {
        let mut b = sample();
        b.settings.window_x = 123;
        b.settings.window_y = 456;
        b.settings.window_width = 1111;
        b.settings.window_height = 777;
        b.settings.window_maximized = true;
        b.settings.active_tab = 5;
        b.settings.vault_panel_width = 611;
        b.settings.totp_panel_width = 622;
        b.settings.attach_panel_width = 633;
        b.settings.prompts_panel_width = 644;
        let back = decode(&encode(&b, PW, FAST).unwrap(), PW).unwrap();
        let d = Settings::default();
        assert_eq!(back.settings.vault_panel_width, d.vault_panel_width);
        assert_eq!(back.settings.totp_panel_width, d.totp_panel_width);
        assert_eq!(back.settings.attach_panel_width, d.attach_panel_width);
        assert_eq!(back.settings.prompts_panel_width, d.prompts_panel_width);
        assert_eq!(back.settings.window_x, d.window_x);
        assert_eq!(back.settings.window_y, d.window_y);
        assert_eq!(back.settings.window_width, d.window_width);
        assert_eq!(back.settings.window_height, d.window_height);
        assert!(!back.settings.window_maximized);
        assert_eq!(back.settings.active_tab, 0);
    }

    #[test]
    fn file_is_encrypted() {
        let bytes = encode(&sample(), PW, FAST).unwrap();
        let hay = String::from_utf8_lossy(&bytes);
        for secret in ["s3cret", "gmail", "JBSWY3DPEHPK3PXP", "first", "Summarize this", "Review the diff"] {
            assert!(!hay.contains(secret), "{} leaked in clear", secret);
        }
    }

    #[test]
    fn wrong_password_is_refused() {
        let bytes = encode(&sample(), PW, FAST).unwrap();
        assert_eq!(decode(&bytes, "nope").unwrap_err(), BackupError::WrongPasswordOrCorrupt);
    }

    #[test]
    fn tampered_file_is_refused() {
        let mut bytes = encode(&sample(), PW, FAST).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 0x01;
        assert_eq!(decode(&bytes, PW).unwrap_err(), BackupError::WrongPasswordOrCorrupt);
    }

    #[test]
    fn not_a_backup() {
        assert_eq!(decode(b"", PW).unwrap_err(), BackupError::NotABackup);
        assert_eq!(decode(b"LNBACKU", PW).unwrap_err(), BackupError::NotABackup);
        assert_eq!(decode(b"PK\x03\x04 some zip bytes here", PW).unwrap_err(), BackupError::NotABackup);
        // Format 0 does not exist.
        let mut zero = b"LNBACKUP".to_vec();
        zero.extend_from_slice(&0u16.to_le_bytes());
        zero.extend_from_slice(&[0u8; 100]);
        assert_eq!(decode(&zero, PW).unwrap_err(), BackupError::NotABackup);
    }

    #[test]
    fn header_only_is_corrupt_not_panic() {
        let mut bytes = b"LNBACKUP".to_vec();
        bytes.extend_from_slice(&FORMAT.to_le_bytes());
        assert!(matches!(decode(&bytes, PW), Err(BackupError::Corrupt(_))));
    }

    #[test]
    fn newer_format_is_refused_before_the_password() {
        let bytes = seal_json("{\"format\":2}", FORMAT + 1);
        assert_eq!(
            peek_format(&bytes).unwrap_err(),
            BackupError::NewerFormat { found: FORMAT + 1, supported: FORMAT }
        );
        // Same answer whatever the password: it is never needed.
        assert_eq!(
            decode(&bytes, "irrelevant").unwrap_err(),
            BackupError::NewerFormat { found: FORMAT + 1, supported: FORMAT }
        );
    }

    #[test]
    fn header_cannot_be_edited_to_downgrade() {
        // A format-2 body with its header rewritten to 1 must be refused.
        let bytes = seal_json("{\"format\":2,\"tabs\":[]}", 1);
        assert_eq!(decode(&bytes, PW).unwrap_err(), BackupError::FormatMismatch);
        // And the other way round.
        let bytes = seal_json("{\"format\":1}", 1);
        let mut edited = bytes.clone();
        edited[MAGIC.len()] = 2; // header now says 2, body says 1
        assert!(decode(&edited, PW).is_err());
    }

    #[test]
    fn missing_format_inside_is_refused() {
        let bytes = seal_json("{\"tabs\":[]}", 1);
        assert_eq!(decode(&bytes, PW).unwrap_err(), BackupError::FormatMismatch);
    }

    #[test]
    fn unknown_fields_are_ignored() {
        let json = r#"{
            "format": 1,
            "kind": "locknote-full-backup",
            "future_block": {"anything": [1, 2, 3]},
            "tabs": [{"name": "T", "content": "c", "color": "green", "pinned": true}],
            "vault": [{"name": "n", "value": "v", "category": "Email", "icon": "key"}],
            "snapshots": [{"timestamp": 5, "name": "s", "content": "x", "author": "me"}],
            "attachments": [{"name": "f", "data_b64": "AAEC", "mime": "x/y"}],
            "prompts": [{"name": "p", "text": "t", "category": "c", "favorite": true}]
        }"#;
        let back = decode(&seal_json(json, 1), PW).unwrap();
        assert_eq!(back.prompts, vec![PromptEntry::new("p", "t", "c")]);
        assert_eq!(tab_view(&back.tabs), vec![("T".into(), "c".into(), Some("green".into()))]);
        assert_eq!(back.secrets, vec![SecretEntry::new("n", "v", "Email")]);
        assert_eq!(back.snapshots, vec![Snapshot::with_name(5, "s", "x")]);
        assert_eq!(back.attachments, vec![Attachment::new("f", vec![0, 1, 2])]);
    }

    #[test]
    fn missing_optional_fields_take_defaults() {
        let back = decode(&seal_json("{\"format\":1}", 1), PW).unwrap();
        assert_eq!(back.settings, Settings::default());
        assert_eq!(back.tabs.len(), 1);
        assert_eq!(back.tabs[0].name, "Note 1");
        assert!(back.snapshots.is_empty() && back.secrets.is_empty() && back.attachments.is_empty());
        // Written before issue 058: no "prompts" field, no prompt.
        assert!(back.prompts.is_empty());
        assert_eq!(back.created_unix, 0);
        assert_eq!(back.app_version, "");

        // A secret without a category lands in General, a snapshot without a name has none.
        let json = r#"{"format":1,"vault":[{"name":"n","value":"v"}],"snapshots":[{"timestamp":1,"content":"c"}]}"#;
        let back = decode(&seal_json(json, 1), PW).unwrap();
        assert_eq!(back.secrets[0].category, "General");
        assert_eq!(back.snapshots[0].name, "");
    }

    #[test]
    fn wrong_types_are_corrupt_not_defaulted() {
        for json in [
            r#"{"format":1,"tabs":"nope"}"#,
            r#"{"format":1,"created_unix":"yesterday"}"#,
            r#"{"format":1,"app_version":7}"#,
            r#"{"format":1,"tabs":[{"content":"no name"}]}"#,
            r#"{"format":1,"tabs":[42]}"#,
            r#"{"format":1,"vault":[{"name":"n"}]}"#,
            r#"{"format":1,"snapshots":[{"timestamp":"x","content":"c"}]}"#,
            r#"{"format":1,"attachments":[{"name":"f","data_b64":"!!not base64!!"}]}"#,
            r#"{"format":1,"prompts":"nope"}"#,
            r#"{"format":1,"prompts":[42]}"#,
            r#"{"format":1,"prompts":[{"text":"t","category":"c"}]}"#,
            r#"{"format":1,"prompts":[{"name":"n","category":"c"}]}"#,
            r#"{"format":1,"prompts":[{"name":"n","text":"t"}]}"#,
            r#"{"format":1,"prompts":[{"name":"n","text":7,"category":"c"}]}"#,
            r#"{"format":1,"prompts":[{"name":"n","text":"t","category":null}]}"#,
            r#"[1,2,3]"#,
            r#"not json at all"#,
        ] {
            let res = decode(&seal_json(json, 1), PW);
            // A non-object / non-JSON body is Corrupt; a body without "format" is FormatMismatch.
            assert!(
                matches!(res, Err(BackupError::Corrupt(_)) | Err(BackupError::FormatMismatch)),
                "{} -> {:?}",
                json,
                res.map(|_| ())
            );
        }
    }

    // A prompt whose name or category the exe payload cannot carry (line
    // break, NUL, `:` in the category) or whose text is over the ceiling is
    // refused at import: saved as is, it would break the prompts block.
    #[test]
    fn prompt_the_note_cannot_hold_is_corrupt() {
        let big = "x".repeat(crate::features::prompts::MAX_PROMPT_TEXT + 1);
        for (name, text, category) in [
            ("a\nb", "t", "c"),
            ("a\rb", "t", "c"),
            ("a\u{0}b", "t", "c"),
            ("n", "t", "a:b"),
            ("n", "t", "a\nb"),
            ("n", big.as_str(), "c"),
        ] {
            let mut entry = Map::new();
            entry.insert("name".into(), Value::String(name.into()));
            entry.insert("text".into(), Value::String(text.into()));
            entry.insert("category".into(), Value::String(category.into()));
            let json = serde_json::json!({ "format": 1, "prompts": [Value::Object(entry)] }).to_string();
            let res = decode(&seal_json(&json, 1), PW);
            assert!(matches!(res, Err(BackupError::Corrupt(_))), "{:?} {:?} -> {:?}", name, category, res.map(|_| ()));
        }
        // An empty name, text or category is a structurally valid prompt.
        let json = r#"{"format":1,"prompts":[{"name":"","text":"","category":""}]}"#;
        assert_eq!(decode(&seal_json(json, 1), PW).unwrap().prompts, vec![PromptEntry::new("", "", "")]);
    }

    // A secret whose name or category the vault block cannot carry (a line
    // break in the name; in the category, a character no category may hold)
    // is refused at import: saved as is, it would break `[SECRET:name:category]`.
    #[test]
    fn secret_the_note_cannot_hold_is_corrupt() {
        for (name, category) in [
            ("a\nb", "Email"),
            ("n", "a:b"),
            ("n", "a\nb"),
            ("n", "a\rb"),
            ("n", "a]b"),
            ("n", "a[b"),
            ("n", "a\u{0}b"),
            ("n", ""),
            ("a\rb", "Email"),
            ("a\u{0}b", "Email"),
        ] {
            let json = serde_json::json!({ "format": 1, "vault": [{ "name": name, "value": "v", "category": category }] }).to_string();
            let res = decode(&seal_json(&json, 1), PW);
            assert!(matches!(res, Err(BackupError::Corrupt(_))), "{:?} {:?} -> {:?}", name, category, res.map(|_| ()));
        }
        // What the block carries: `]`, `[` or `:` in a name.
        let json = serde_json::json!({ "format": 1, "vault": [{ "name": "[a]:b]", "value": "v", "category": "Email" }] }).to_string();
        assert_eq!(decode(&seal_json(&json, 1), PW).unwrap().secrets, vec![SecretEntry::new("[a]:b]", "v", "Email")]);
    }

    #[test]
    fn json_escaping_matches_serde() {
        // The hand-written writer must agree with a real JSON parser.
        for s in ["", "plain", "q\"b\\s\n\r\t", "\u{0}\u{1f}", "é漢😀", "[TAB:x]"] {
            let mut out = WipingString::new();
            push_json_str(&mut out, s);
            let parsed: String = serde_json::from_str(out.as_str()).unwrap();
            assert_eq!(parsed, s);
        }
    }

    /// Frozen format-1 file, written once by the 1.2.17 code and never
    /// regenerated. If this fails, a change broke reading of existing backups:
    /// fix the reader, do NOT touch the fixture.
    #[test]
    fn frozen_v1_fixture_still_decodes() {
        let bytes = include_bytes!("fixtures/v1_basic.lnbak");
        assert_eq!(&bytes[..MAGIC.len()], MAGIC);
        assert_eq!(peek_format(bytes), Ok(1));
        let b = decode(bytes, "fixture-v1").unwrap();

        assert_eq!(
            tab_view(&b.tabs),
            vec![
                ("Alpha".to_string(), "first line\nsecond [TAB:x] line".to_string(), None),
                ("Beta".to_string(), "caf\u{e9} \u{6f22}".to_string(), Some("blue".to_string())),
            ]
        );
        assert_eq!(b.snapshots, vec![Snapshot::with_name(1_700_000_000, "v1", "old text")]);
        assert_eq!(b.secrets, vec![SecretEntry::new("gmail", "multi\nline", "Email")]);
        assert_eq!(b.attachments, vec![Attachment::new("a.bin", vec![0, 1, 2, 255, 254])]);
        assert_eq!(b.created_unix, 1_760_000_000);
        assert_eq!(b.app_version, "1.2.17");
        assert!(b.prompts.is_empty(), "written before issue 058");
        assert_eq!(b.settings.theme, crate::settings::ThemeChoice::Light);
        assert_eq!(b.settings.auto_lock, 7);
        assert_eq!(b.settings.vault_categories, vec!["Work".to_string(), "Home".to_string()]);
    }

    /// Frozen format-1 file with EVERY setting set (TOTP included), written
    /// once and never regenerated. Values are written out on purpose: if a key
    /// of `Settings` is renamed or re-ranged, old backups would be read with
    /// other values and this fails. Fix `Settings` parsing (keep reading the
    /// old keys), do NOT touch the fixture.
    #[test]
    fn frozen_v1_all_settings_fixture_still_decodes() {
        use crate::settings::{CloseAction, Language, ThemeChoice};
        let bytes = include_bytes!("fixtures/v1_all_settings.lnbak");
        let b = decode(bytes, "fixture-v1-settings").unwrap();
        let s = &b.settings;

        assert_eq!(s.save_on_close, CloseAction::Always);
        assert_eq!(s.theme, ThemeChoice::Light);
        assert!(!s.word_wrap);
        assert!(s.minimize_to_tray);
        assert_eq!(s.min_password_length, 11);
        assert_eq!(s.font_family, "Cascadia Mono");
        assert_eq!(s.font_size, 13.5);
        assert_eq!(s.save_key, 0x44);
        assert_eq!(s.save_modifiers, 0x06);
        assert_eq!(s.language, Language::De);
        assert_eq!(s.auto_lock, 3);
        assert_eq!(s.clipboard_clear, 12);
        assert_eq!(s.auto_save, 45);
        assert!(!s.show_line_numbers);
        assert!(s.totp_2fa);
        assert_eq!(s.totp_2fa_secret, "JBSWY3DPEHPK3PXP");
        let totp: Vec<(&str, &str)> = s.totp_entries.iter().map(|e| (e.name.as_str(), e.secret.as_str())).collect();
        assert_eq!(totp, vec![("github", "GEZDGNBVGY3TQOJQ"), ("aws", "MFRGGZDFMZTWQ2LK")]);
        assert_eq!(s.vault_categories, vec!["Work".to_string(), "Home".to_string()]);
        assert_eq!(s.hotkey_modifiers, 3);
        assert_eq!(s.hotkey_key, 77);
        assert_eq!(s.max_attachment_size_mb, 7);
        assert_eq!(s.max_total_attachments_mb, 33);
        // Written before the option existed: on, its default.
        assert!(s.lock_on_system_lock);
        // Written before the password generator existed: its defaults apply.
        assert_eq!(s.passgen, crate::features::passgen::Options::default());
        // Machine state was reset at export; the side panel widths did not
        // exist yet and take their defaults.
        assert_eq!(s.active_tab, 0);
        assert_eq!((s.vault_panel_width, s.totp_panel_width, s.attach_panel_width), (300, 280, 280));
        assert_eq!(s.prompts_panel_width, 320);
        assert!(!s.window_maximized);
        assert_eq!(s.window_x, i32::MIN);

        assert_eq!(b.secrets, vec![SecretEntry::in_category("k", "v", "Work")]);
        assert_eq!(tab_view(&b.tabs), vec![("Only".to_string(), "x".to_string(), None)]);
        assert!(b.prompts.is_empty(), "written before issue 058");
        // Written before the capture exclusion existed: off.
        assert!(!s.exclude_from_capture);
    }

    /// Frozen format-1 file with prompts (issue 058), written once by
    /// `json_tool` pack (1.2.25-dev code) and never regenerated. Same rule as
    /// the other fixtures: fix the reader, do NOT touch the fixture.
    #[test]
    fn frozen_v1_prompts_fixture_still_decodes() {
        let bytes = include_bytes!("fixtures/v1_prompts.lnbak");
        assert_eq!(peek_format(bytes), Ok(1));
        let b = decode(bytes, "fixture-v1-prompts").unwrap();
        assert_eq!(
            b.prompts,
            vec![
                PromptEntry::new("Résumé", "Résume ce texte :\n\n- en 3 points\n- en français", "Écriture"),
                PromptEntry::new("host:port review", "Line 1\r\n[/PROMPT]\r\n[LOCKNOTE_VAULT]\r\n\tindented\r\n", "Code"),
                PromptEntry::new("Empty-ish", " ", "General"),
            ]
        );
        assert_eq!(tab_view(&b.tabs), vec![("Note 1".to_string(), "prompts fixture".to_string(), None)]);
        assert_eq!(b.secrets, vec![SecretEntry::in_category("k", "v", "General")]);
        assert!(b.snapshots.is_empty() && b.attachments.is_empty());
        assert_eq!(b.created_unix, 1_763_500_000);
        assert_eq!(b.app_version, "1.2.25-dev");
    }

    /// Frozen format-1 file with the vault value history (2.3: dates and
    /// previous values), written once by `json_tool` pack and never
    /// regenerated. Same rule as the other fixtures: fix the reader, do NOT
    /// touch the fixture.
    #[test]
    fn frozen_v1_vault_history_fixture_still_decodes() {
        let bytes = include_bytes!("fixtures/v1_vault_history.lnbak");
        assert_eq!(peek_format(bytes), Ok(1));
        let b = decode(bytes, "fixture-v1-vault-history").unwrap();
        let tricky = "anc1en \0 é 漢 😀\n[SECRET:faux:Banque]\n[/SECRET]\n[SECRET_MODIFIED:1]\n[SECRET_PREVIOUS]\n[/SECRET_PREVIOUS]\n[/LOCKNOTE_VAULT]\nfin";
        assert_eq!(
            b.secrets,
            vec![
                SecretEntry::in_category("Banque en ligne", "n0uveau\r\nligne 2", "Banque").with_history(Some(tricky.into()), Some(1_764_328_000)),
                SecretEntry::in_category("host:port", "8080", "General").with_history(None, Some(1_700_000_000)),
                SecretEntry::in_category("vide", "v", "General").with_history(Some(String::new()), None),
                SecretEntry::in_category("ancien", "sans historique", "Banque"),
            ]
        );
        assert_eq!(b.settings.vault_categories, vec!["General".to_string(), "Banque".to_string()]);
        assert_eq!(tab_view(&b.tabs), vec![("Note 1".to_string(), "vault history fixture".to_string(), None)]);
        assert!(b.prompts.is_empty() && b.snapshots.is_empty() && b.attachments.is_empty());
        assert_eq!(b.created_unix, 1_764_331_200);
        assert_eq!(b.app_version, "2.3.0-dev");

        // Saved in a note and read back: the history survives the vault
        // block (escaping of every marker in the previous value included).
        let note = crate::features::payload::compose(&b.tabs, &[], &b.secrets, &[], &Default::default());
        let back = crate::features::payload::parse_payload(&note, &b.settings.vault_categories);
        assert_eq!(back.secrets, b.secrets);

        // What 2.2.0 imports from this very file: every secret's name, value
        // and category; the history fields are unknown to it.
        let plain = crate::crypto::decrypt(&bytes[HEADER_LEN..], "fixture-v1-vault-history").unwrap();
        let json = crate::features::compression::decompress(&plain).unwrap();
        let expected: Vec<(String, String, String)> =
            b.secrets.iter().map(|s| (s.name.clone(), s.value.clone(), s.category.clone())).collect();
        assert_eq!(vault_like_2_2_0(&json), expected);
    }

    /// Frozen format-1 file with the option "lock when Windows locks or
    /// sleeps" turned off (its only written value, `lock_on_system_lock=off`),
    /// written once by the 2.2.0-dev code and never regenerated. Same rule as
    /// the other fixtures: fix the reader, do NOT touch the fixture.
    #[test]
    fn frozen_v1_system_lock_off_fixture_still_decodes() {
        let bytes = include_bytes!("fixtures/v1_system_lock_off.lnbak");
        assert_eq!(peek_format(bytes), Ok(1));
        let b = decode(bytes, "fixture-v1-system-lock").unwrap();
        assert!(!b.settings.lock_on_system_lock);
        assert_eq!(b.settings.auto_lock, 9);
        assert_eq!(tab_view(&b.tabs), vec![("Note 1".to_string(), "system lock fixture".to_string(), None)]);
        assert_eq!(b.secrets, vec![SecretEntry::in_category("k", "v", "General")]);
        assert!(b.snapshots.is_empty() && b.attachments.is_empty() && b.prompts.is_empty());
        assert_eq!(b.created_unix, 1_764_300_000);
        assert_eq!(b.app_version, "2.2.0-dev");
    }

    /// A scratch directory holding a staging directory and the path of an
    /// exe, for the frozen exe images below. Removed on drop.
    struct ExeDir {
        root: std::path::PathBuf,
        staging: std::path::PathBuf,
        exe: std::path::PathBuf,
    }

    impl Drop for ExeDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn exe_dir(tag: &str, exe_name: &str, image: &[u8]) -> ExeDir {
        let root = std::env::temp_dir().join(format!("ln-frozen-exe-{}-{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let staging = root.join("staging");
        let app = root.join("app");
        std::fs::create_dir_all(&staging).unwrap();
        std::fs::create_dir_all(&app).unwrap();
        let exe = app.join(exe_name);
        std::fs::write(&exe, image).unwrap();
        ExeDir { root, staging, exe }
    }

    const FROZEN_1_2_27_EXE: &[u8] = include_bytes!("fixtures/v1_2_27_exe_payload.bin");
    const FROZEN_1_2_27_TMP: &[u8] = include_bytes!("fixtures/v1_2_27_tmp_payload.bin");
    const FROZEN_1_2_27_PW: &str = "fixture-1.2.27";
    /// Public line of the Ed25519 key generated (`ssh_keys::generate`) into
    /// the 1.2.27 fixtures. A throwaway key, only ever used there.
    const FROZEN_1_2_27_SSH_PUB: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIMbWMh39NoIXDGk17oFOsd4Nm6F1u5rioWBNeJg6+8H/ fixture@locknote";

    /// Every block of the notes saved in the 1.2.27 fixtures but the tabs
    /// and the vault (they differ between the exe and the .tmp).
    fn assert_frozen_1_2_27_blocks(b: &Backup) {
        use crate::settings::{CloseAction, Language, ThemeChoice, TotpEntry};
        assert_eq!(
            b.prompts,
            vec![PromptEntry::new("R\u{e9}sum\u{e9}", "R\u{e9}sume ce texte :\n\n- en 3 points", "\u{c9}criture")]
        );
        assert_eq!(b.attachments, vec![Attachment::new("a.bin", vec![0, 1, 2, 255, 254])]);
        // 1.2.27 writes no history block (the safety backups replaced it).
        assert!(b.snapshots.is_empty());

        let s = &b.settings;
        assert_eq!(s.save_on_close, CloseAction::Always);
        assert_eq!(s.theme, ThemeChoice::Light);
        assert!(!s.word_wrap);
        assert!(s.minimize_to_tray);
        assert_eq!(s.min_password_length, 8);
        assert_eq!(s.font_family, "Cascadia Mono");
        assert_eq!(s.font_size, 12.5);
        assert_eq!(s.language, Language::Fr);
        assert_eq!(s.auto_lock, 7);
        assert_eq!(s.clipboard_clear, 12);
        assert_eq!(s.auto_save, 45);
        assert!(!s.show_line_numbers);
        assert_eq!(s.totp_entries, vec![TotpEntry { name: "github".into(), secret: "GEZDGNBVGY3TQOJQ".into() }]);
        assert!(!s.totp_2fa);
        assert_eq!(
            s.vault_categories,
            vec!["General".to_string(), "Work".to_string(), crate::features::ssh_keys::VAULT_CATEGORY.to_string()]
        );
        assert_eq!((s.hotkey_modifiers, s.hotkey_key), (3, 77));
        assert_eq!((s.max_attachment_size_mb, s.max_total_attachments_mb), (7, 33));
        // Written before the option "lock when Windows locks": on.
        assert!(s.lock_on_system_lock);
        let mut passgen = crate::features::passgen::Options::default();
        passgen.length = 24;
        passgen.symbols = false;
        assert_eq!(s.passgen, passgen);
        // Machine and session state were saved (window, active tab, panel
        // widths, caret, ssh-agent key) and are not imported.
        assert_eq!(s.window_x, i32::MIN);
        assert_eq!(s.active_tab, 0);
        assert_eq!((s.vault_panel_width, s.prompts_panel_width), (300, 320));
    }

    /// The SSH key of the fixtures: private key and public line in the
    /// `SSH Keys` category, the public line still derived from the private key.
    fn assert_frozen_1_2_27_ssh_key(secrets: &[SecretEntry]) {
        let cat = crate::features::ssh_keys::VAULT_CATEGORY;
        let private = secrets.iter().find(|e| e.name == "id_fixture").expect("private key in the vault");
        assert_eq!(private.category, cat);
        assert!(private.value.starts_with("-----BEGIN OPENSSH PRIVATE KEY-----"));
        assert_eq!(crate::features::ssh_keys::public_line_from_private(&private.value, "").unwrap(), FROZEN_1_2_27_SSH_PUB);
        assert_eq!(
            secrets.iter().find(|e| e.name == "id_fixture.pub"),
            Some(&SecretEntry::in_category("id_fixture.pub", FROZEN_1_2_27_SSH_PUB, cat))
        );
    }

    /// Frozen exe image written once by the 1.2.27 code (issue 059) and never
    /// regenerated: a fake program (a few bytes) followed by the notes, as
    /// the public writer of `storage` stages them (`open_session_in`, then
    /// `write_data_in` with the payload built like `EditorForm::on_save`:
    /// `payload::compose`, `Settings::serialize`, `compression::compress`,
    /// `crypto::encrypt` at the default cost). Read here by the path of File >
    /// Import from another LockNote, without the UI: `storage::read_data_in`
    /// then `decode_exe_payload`. If this fails, fix the reader, do NOT touch
    /// the fixture: it is how the 1.2.27 installations migrate to 2.0.
    #[test]
    fn frozen_1_2_27_exe_imports_everything() {
        let d = exe_dir("1227", "LockNote-Pro.exe", FROZEN_1_2_27_EXE);
        let payload = crate::storage::read_data_in(&d.staging, &d.exe).unwrap().expect("notes in the exe");
        let b = decode_exe_payload(&payload, FROZEN_1_2_27_PW).unwrap();

        assert_eq!(
            tab_view(&b.tabs),
            vec![
                ("Courses".to_string(), "lait\n\u{153}ufs \u{6f22}".to_string(), None),
                ("Travail".to_string(), "r\u{e9}union 10h\n[TAB:x] pas un onglet".to_string(), Some("blue".to_string())),
            ]
        );
        assert_eq!(b.secrets.len(), 3);
        assert_eq!(b.secrets[0], SecretEntry::in_category("gmail", "s3cret\nligne 2", "Work"));
        assert_frozen_1_2_27_ssh_key(&b.secrets);
        assert_frozen_1_2_27_blocks(&b);
        assert_eq!(decode_exe_payload(&payload, "fixture-1.2.26").unwrap_err(), BackupError::WrongPasswordOrCorrupt);
    }

    /// Companion written by the 1.2.27 code next to `FROZEN_1_2_27_TMP`
    /// (`write_data_in`), copied as it was. Only the `exe=` path is replaced
    /// (`{exe}`): the format holds the absolute path of the exe, which is the
    /// scratch directory of each run. `base` is the SHA-256 of the notes of
    /// `FROZEN_1_2_27_EXE`; `volume` is the serial of the volume it was
    /// written on (only the "Temporary files" dialog reads it).
    const FROZEN_1_2_27_COMPANION: &str = "LockNote staging companion 1\n\
        exe={exe}\n\
        base=d9511e880201bd8921c8c330853c9dc2b5df841175faa741aed867bc75043993\n\
        program=exe\n\
        volume=fcbf08c1\n";

    /// The state of the production installations: the exe of the fixture
    /// above, and a newer save still pending in its .tmp (frozen image of a
    /// later `write_data_in` on that exe, never regenerated) with the
    /// companion that save wrote (frozen text). The .tmp must win.
    #[test]
    fn frozen_1_2_27_pending_tmp_wins_over_the_exe() {
        use sha2::Digest;
        let d = exe_dir("1227-tmp", "LockNote-Pro.exe", FROZEN_1_2_27_EXE);
        let marker = crate::storage::find_marker(FROZEN_1_2_27_EXE).expect("marker in the frozen exe");
        let exe_notes = &FROZEN_1_2_27_EXE[marker + crate::storage::get_marker_for_update().len()..];
        let base_hex: String = sha2::Sha256::digest(exe_notes).iter().map(|b| format!("{:02x}", b)).collect();
        assert!(FROZEN_1_2_27_COMPANION.contains(&format!("\nbase={}\n", base_hex)), "the frozen companion is based on the frozen exe");
        std::fs::write(crate::storage::get_tmp_path_in(&d.staging, &d.exe), FROZEN_1_2_27_TMP).unwrap();
        let companion = FROZEN_1_2_27_COMPANION.replace("{exe}", &d.exe.display().to_string());
        std::fs::write(crate::storage::companion_path_in(&d.staging, &d.exe), companion).unwrap();
        assert_eq!(
            crate::storage::pending_decision_in(&d.staging, &d.exe),
            crate::storage::PendingDecision::Promote
        );

        let payload = crate::storage::read_data_in(&d.staging, &d.exe).unwrap().expect("notes in the .tmp");
        let b = decode_exe_payload(&payload, FROZEN_1_2_27_PW).unwrap();
        assert_eq!(
            tab_view(&b.tabs),
            vec![
                ("Courses".to_string(), "lait\n\u{153}ufs \u{6f22}".to_string(), None),
                ("Travail".to_string(), "r\u{e9}union 10h\n[TAB:x] pas un onglet".to_string(), Some("blue".to_string())),
                ("Nouveau".to_string(), "\u{e9}crit apr\u{e8}s".to_string(), None),
            ]
        );
        assert_eq!(b.secrets.len(), 3);
        assert_eq!(b.secrets[0], SecretEntry::in_category("gmail", "n0uveau", "Work"));
        assert_frozen_1_2_27_ssh_key(&b.secrets);
        assert_frozen_1_2_27_blocks(&b);
    }

    // ── Duress password (two-slot payload) ──

    const DECOY_PW: &str = "decoy password 9";

    /// A two-slot payload built like `EditorForm::save_note` then the duress
    /// activation: real notes = `b`, decoy = one tab.
    fn two_slot_payload(b: &Backup, hint: Option<&str>) -> Vec<u8> {
        let state = crate::features::session_state::SessionState::default();
        let mut settings = b.settings.clone();
        settings.duress = crate::settings::DuressRole::Enabled;
        let note = crate::features::payload::compose(&b.tabs, &b.prompts, &b.secrets, &b.attachments, &state);
        let real = crate::features::compression::compress(&settings.serialize(&note)).unwrap();
        let decoy_tabs = vec![NoteTab::with_content("Note 1", "milk\neggs", None)];
        let decoy_note = crate::features::payload::compose(&decoy_tabs, &[], &[], &[], &state);
        let decoy = crate::features::compression::compress(&Settings::default().serialize(&decoy_note)).unwrap();
        let (enc, _) = crate::features::duress::enable(&real, PW, &decoy, DECOY_PW, None, FAST).unwrap();
        let mut out = Vec::new();
        if let Some(h) = hint {
            out.extend_from_slice(b"HNT\x00");
            out.extend_from_slice(&(h.len() as u16).to_le_bytes());
            out.extend_from_slice(h.as_bytes());
        }
        out.extend_from_slice(&enc);
        out
    }

    /// Import from another LockNote of a file with a duress password: the
    /// content the given password opens, and only that one; the setting
    /// that owns the second slot never comes along.
    #[test]
    fn exe_payload_with_two_slots_imports_the_slot_of_the_password() {
        // Categories must belong to the user's list, as in a real note.
        let mut b = sample();
        b.secrets = vec![SecretEntry::in_category("gmail", "s3cret", "Work")];
        for hint in [None, Some("h")] {
            let payload = two_slot_payload(&b, hint);
            let real = decode_exe_payload(&payload, PW).unwrap();
            assert_eq!(tab_view(&real.tabs), tab_view(&b.tabs));
            assert_eq!(real.secrets, b.secrets);
            assert_eq!(real.settings.duress, crate::settings::DuressRole::None);
            let decoy = decode_exe_payload(&payload, DECOY_PW).unwrap();
            assert_eq!(tab_view(&decoy.tabs), vec![("Note 1".to_string(), "milk\neggs".to_string(), None)]);
            assert!(decoy.secrets.is_empty() && decoy.attachments.is_empty() && decoy.prompts.is_empty());
            assert_eq!(decode_exe_payload(&payload, "nope").unwrap_err(), BackupError::WrongPasswordOrCorrupt);
        }
    }

    #[test]
    fn exe_payload_with_two_slots_refuses_a_forged_kdf_cost_in_either_slot() {
        let payload = two_slot_payload(&sample(), None);
        let [_, slot1] = crate::features::duress::split(&payload).unwrap();
        let slot1_at = payload.len() - slot1.len();
        for at in [16, slot1_at] {
            let mut p = payload.clone();
            let off = at + crate::crypto::SALT_SIZE + crate::crypto::IV_SIZE;
            p[off..off + 4].copy_from_slice(&u32::MAX.to_le_bytes());
            assert!(matches!(decode_exe_payload(&p, PW), Err(BackupError::Corrupt(_))), "slot at {at}");
        }
        let mut p = payload.clone();
        p[8..16].copy_from_slice(&u64::MAX.to_le_bytes());
        assert!(matches!(decode_exe_payload(&p, PW), Err(BackupError::Corrupt(_))));
    }

    /// The export of a session (the decoy's included) carries what it holds
    /// and never the setting that owns the second slot of its exe.
    #[test]
    fn the_duress_setting_never_travels_in_a_backup() {
        let mut b = sample();
        b.settings.duress = crate::settings::DuressRole::Enabled;
        let back = decode(&encode(&b, PW, FAST).unwrap(), PW).unwrap();
        assert_eq!(back.settings.duress, crate::settings::DuressRole::None);
        b.settings.duress = crate::settings::DuressRole::Disabled;
        let back = decode(&encode(&b, PW, FAST).unwrap(), PW).unwrap();
        assert_eq!(back.settings.duress, crate::settings::DuressRole::None);
    }

    const FROZEN_DURESS_EXE: &[u8] = include_bytes!("fixtures/v2_3_duress_exe_payload.bin");
    const FROZEN_DURESS_PW: &str = "fixture-duress-real";
    const FROZEN_DURESS_DECOY_PW: &str = "fixture-duress-decoy";

    /// The notes of the duress fixture, by password.
    fn frozen_duress_notes() -> (Vec<NoteTab>, Vec<SecretEntry>, Vec<NoteTab>) {
        (
            vec![
                NoteTab::with_content("R\u{e9}el", "compte: 1234\n[TAB:x] pas un onglet", None),
                NoteTab::with_content("Codes", "porte 4711", Some("red")),
            ],
            vec![SecretEntry::in_category("banque", "s3cret\nligne 2", "Banque")],
            vec![NoteTab::with_content("Note 1", "Courses : lait, \u{153}ufs", None)],
        )
    }

    /// Written once (`write_frozen_duress_fixture`, ignored) by the code that
    /// introduced the duress password: a fake program, the marker and a
    /// two-slot payload (default Argon2 cost) staged by `write_data_in`, as
    /// the activation writes it. Never regenerated: fix the reader.
    #[test]
    fn frozen_duress_exe_opens_each_content_with_its_password() {
        let (real_tabs, real_secrets, decoy_tabs) = frozen_duress_notes();
        let d = exe_dir("duress", "LockNote.exe", FROZEN_DURESS_EXE);
        let payload = crate::storage::read_data_in(&d.staging, &d.exe).unwrap().expect("notes in the exe");
        let (hint, encrypted) = crate::storage::split_hint_and_encrypted(&payload);
        assert_eq!(hint, "");
        assert!(crate::features::duress::is_two_slot(&encrypted));
        let [a, b] = crate::features::duress::split(&encrypted).unwrap();
        assert_eq!(a.len(), b.len(), "both slots have the same size");

        // Startup with the password: the real notes, owner of the slot.
        let opened = crate::features::duress::open(&encrypted, FROZEN_DURESS_PW).unwrap();
        let own = opened.slots.as_ref().expect("two slots").own();
        let text = crate::features::compression::decompress(&opened.text).unwrap();
        let (s, note) = Settings::parse(&text);
        assert_eq!(s.duress, crate::settings::DuressRole::Enabled);
        let parsed = crate::features::payload::parse_payload(&note, &crate::features::vault::categories::effective(&s.vault_categories));
        assert_eq!(tab_view(&parsed.tabs), tab_view(&real_tabs));
        assert_eq!(parsed.secrets, real_secrets);

        // Startup with the duress password: the decoy, the other slot.
        let opened = crate::features::duress::open(&encrypted, FROZEN_DURESS_DECOY_PW).unwrap();
        assert_eq!(opened.slots.as_ref().expect("two slots").own(), 1 - own);
        let text = crate::features::compression::decompress(&opened.text).unwrap();
        let (s, note) = Settings::parse(&text);
        assert_eq!(s.duress, crate::settings::DuressRole::None);
        let parsed = crate::features::payload::parse_payload(&note, &crate::features::vault::categories::effective(&s.vault_categories));
        assert_eq!(tab_view(&parsed.tabs), tab_view(&decoy_tabs));
        assert!(parsed.secrets.is_empty());

        assert!(matches!(
            crate::features::duress::open(&encrypted, "fixture-duress"),
            Err(crate::crypto::CryptoError::HmacMismatch)
        ));
    }

    /// Wrote `fixtures/v2_3_duress_exe_payload.bin` once, over the empty
    /// placeholder that let this module compile before. Refuses any file
    /// with content: the fixture is frozen.
    #[test]
    #[ignore]
    fn write_frozen_duress_fixture() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/features/backup/fixtures/v2_3_duress_exe_payload.bin");
        let existing = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        assert_eq!(existing, 0, "frozen fixture: never regenerated");
        let (real_tabs, real_secrets, decoy_tabs) = frozen_duress_notes();
        let program = b"MZ fake program of the duress fixture".to_vec();
        let d = exe_dir("duress-write", "LockNote.exe", &program);
        let state = crate::features::session_state::SessionState::default();
        let mut real_settings = Settings::default();
        real_settings.language = crate::settings::Language::Fr;
        real_settings.vault_categories = vec!["Banque".into(), "Divers".into()];
        real_settings.duress = crate::settings::DuressRole::Enabled;
        let real_note = crate::features::payload::compose(&real_tabs, &[], &real_secrets, &[], &state);
        let real = crate::features::compression::compress(&real_settings.serialize(&real_note)).unwrap();
        let mut decoy_settings = Settings::default();
        decoy_settings.language = crate::settings::Language::Fr;
        let decoy_note = crate::features::payload::compose(&decoy_tabs, &[], &[], &[], &state);
        let decoy = crate::features::compression::compress(&decoy_settings.serialize(&decoy_note)).unwrap();
        let (payload, _) = crate::features::duress::enable(
            &real,
            FROZEN_DURESS_PW,
            &decoy,
            FROZEN_DURESS_DECOY_PW,
            None,
            crate::features::duress::DEFAULT_KDF,
        )
        .unwrap();
        let (mut session, _) = crate::storage::open_session_in(&d.staging, &d.exe).unwrap();
        crate::storage::write_data_in(&d.staging, &mut session, &payload).unwrap();
        let image = std::fs::read(crate::storage::get_tmp_path_in(&d.staging, &d.exe)).unwrap();
        std::fs::write(&path, image).unwrap();
    }

    const FROZEN_1_2_1_EXE: &[u8] = include_bytes!("fixtures/v1_2_1_exe_payload.bin");
    const FROZEN_1_2_1_PW: &str = "fixture-1.2.1";
    const FROZEN_1_2_1_NOTE: &str = "Note publique 1.2.1\nligne 2 : caf\u{e9} \u{6f22}\n[TAB:x] pas un onglet\n";

    /// Frozen exe image written once by the code of the former public
    /// LockNote 1.2.1 (repository `ctardy/LockNote`, in a disposable copy):
    /// `Settings::serialize`, `crypto::encrypt`, `storage::write_data` (the
    /// .tmp it wrote). No compression, no block, one note. The 1.2.1
    /// installations update themselves to 2.0 and keep this payload, so 2.0
    /// must read it: at startup (decrypt, decompress, `Settings::parse`,
    /// `payload::parse_payload`, as `ui::run_session` and the editor do) and
    /// through File > Import from another LockNote. Never regenerated: fix
    /// the reader, do NOT touch the fixture.
    #[test]
    fn frozen_1_2_1_public_exe_is_read() {
        use crate::settings::{CloseAction, ThemeChoice};
        let d = exe_dir("121", "LockNote.exe", FROZEN_1_2_1_EXE);
        let payload = crate::storage::read_data_in(&d.staging, &d.exe).unwrap().expect("notes in the exe");

        // Startup after the update.
        let (hint, encrypted) = crate::storage::split_hint_and_encrypted(&payload);
        assert_eq!(hint, "");
        let text = crate::features::compression::decompress(&crate::crypto::decrypt(&encrypted, FROZEN_1_2_1_PW).unwrap()).unwrap();
        let (s, note_text) = Settings::parse(&text);
        assert_eq!(s.save_on_close, CloseAction::Always);
        assert_eq!(s.theme, ThemeChoice::Light);
        assert!(!s.word_wrap);
        assert!(s.minimize_to_tray);
        assert_eq!(s.min_password_length, 5);
        assert_eq!(s.font_family, "Cascadia Mono");
        assert_eq!(s.font_size, 13.5);
        assert_eq!((s.save_key, s.save_modifiers), (0x44, 0x06));
        assert_eq!((s.window_width, s.window_height, s.window_x, s.window_y), (1000, 700, 120, 80));
        assert!(!s.window_maximized);
        // Keys 1.2.1 never wrote take the values `Settings::parse` falls
        // back to.
        let (fallback, _) = Settings::parse("");
        assert_eq!((s.language, s.auto_lock, s.clipboard_clear, s.auto_save), (fallback.language, 15, 30, 30));
        assert_eq!(s.totp_entries, fallback.totp_entries);
        assert_eq!(s.vault_categories, fallback.vault_categories);
        assert!(s.lock_on_system_lock && fallback.lock_on_system_lock, "no key: the option is on");
        let parsed = crate::features::payload::parse_payload(
            &note_text,
            &crate::features::vault::categories::effective(&s.vault_categories),
        );
        assert_eq!(
            tab_view(&parsed.tabs),
            vec![(crate::features::payload::DEFAULT_TAB_NAME.to_string(), FROZEN_1_2_1_NOTE.to_string(), None)]
        );
        assert!(parsed.session.is_none());
        assert!(parsed.secrets.is_empty() && parsed.prompts.is_empty() && parsed.attachments.is_empty());

        // Import from another LockNote.
        let b = decode_exe_payload(&payload, FROZEN_1_2_1_PW).unwrap();
        assert_eq!(tab_view(&b.tabs), tab_view(&parsed.tabs));
        assert_eq!(b.settings.theme, ThemeChoice::Light);
        assert_eq!(b.settings.min_password_length, 5);
        assert_eq!(b.settings.window_x, i32::MIN, "machine state is not imported");
        assert!(b.secrets.is_empty() && b.prompts.is_empty() && b.attachments.is_empty() && b.snapshots.is_empty());
    }

    #[test]
    fn the_2fa_and_totp_secrets_survive_export_import_and_exe_migration() {
        let mut b = sample();
        b.settings.totp_entries = vec![
            crate::settings::TotpEntry { name: "github".into(), secret: "GEZDGNBVGY3TQOJQ".into() },
            crate::settings::TotpEntry { name: "aws".into(), secret: "MFRGGZDFMZTWQ2LK".into() },
        ];
        let before = b.settings.clone();
        let bytes = encode(&b, PW, FAST).unwrap();
        // The live settings handed to the export are untouched.
        assert!(b.settings == before);
        assert_eq!(b.settings.totp_2fa_secret, "JBSWY3DPEHPK3PXP");
        let back = decode(&bytes, PW).unwrap();
        assert_eq!(back.settings.totp_2fa_secret, "JBSWY3DPEHPK3PXP");
        assert_eq!(back.settings.totp_entries, b.settings.totp_entries);
        for (hint, compress) in [(None, true), (Some("h"), false)] {
            let got = decode_exe_payload(&exe_payload(&b, hint, compress), PW).unwrap();
            assert!(got.settings.totp_2fa);
            assert_eq!(got.settings.totp_2fa_secret, "JBSWY3DPEHPK3PXP");
            assert_eq!(got.settings.totp_entries, b.settings.totp_entries);
            // And it exports again with its secrets.
            let again = decode(&encode(&got, PW, FAST).unwrap(), PW).unwrap();
            assert_eq!(again.settings.totp_2fa_secret, "JBSWY3DPEHPK3PXP");
            assert_eq!(again.settings.totp_entries, b.settings.totp_entries);
        }
    }

    // ---- Issue #42 characterisation (written and green before the change) ----

    fn issue42_sha(b: &[u8]) -> String {
        use sha2::Digest;
        sha2::Sha256::digest(b).iter().map(|x| format!("{:02x}", x)).collect()
    }

    /// The exact JSON an export writes: the sample, and a backup whose texts
    /// are mostly control characters (six bytes each once escaped, far over
    /// the size estimate) with a large attachment.
    #[test]
    fn issue42_export_json_bytes_are_pinned() {
        let mut b = sample();
        b.settings.totp_entries = vec![crate::settings::TotpEntry { name: "gh".into(), secret: "GEZDGNBVGY3TQOJQ".into() }];
        let json = to_json(&b, FORMAT);
        assert_eq!((json.len(), issue42_sha(json.as_bytes())), (1216, "825f5bac97c8521e70f911e0eab9237d9850c0a7ae5dae2af1a375f6016244f0".to_string()));
        let mut hostile = sample();
        hostile.tabs[0].content = "\u{1}\u{2}\u{1f}\"\\".repeat(20_000);
        hostile.secrets = vec![SecretEntry::in_category("n\u{3}", &"\u{4}".repeat(30_000), "Email")];
        hostile.attachments = vec![Attachment::new("big.bin", (0..=255u8).cycle().take(300_000).collect())];
        let json = to_json(&hostile, FORMAT);
        assert_eq!((json.len(), issue42_sha(json.as_bytes())), (1021161, "3cb4d1d249dd5321ab4a6771e389bd48b132d3f697d37be7fa2fd3ce4dcf4be1".to_string()));
        let back = decode(&seal(&json, FORMAT, PW, FAST).unwrap(), PW).unwrap();
        assert_eq!(tab_view(&back.tabs), tab_view(&hostile.tabs));
        assert_eq!(back.secrets, hostile.secrets);
        assert_eq!(back.attachments, hostile.attachments);
    }

    /// The import's verdict on each structural fault, message included, and
    /// which fault wins when there are several (the first block read).
    #[test]
    fn issue42_import_errors_are_pinned() {
        let mut got = Vec::new();
        for json in [
            r#"{"format":1,"tabs":[{"name":"a","content":"x"},{"name":"b"}]}"#,
            r#"{"format":1,"tabs":[{"name":"a","content":"x"},7]}"#,
            r#"{"format":1,"tabs":[{"name":"a"}],"vault":[{"name":"n"}]}"#,
            r#"{"format":1,"vault":[{"name":"n","value":"v"},{"value":"w"}],"attachments":[{"name":"f","data_b64":"!"}]}"#,
            r#"{"format":1,"attachments":[{"name":"f","data_b64":"AAEC"},{"name":"g","data_b64":"%%"}]}"#,
            r#"{"format":1,"settings":7}"#,
            r#"{"format":1,"settings":"[LOCKNOTE_SETTINGS]\ntotp_2fa_secret=ABC\n[/LOCKNOTE_SETTINGS]\n","tabs":[{"name":1,"content":"x"}]}"#,
            r#"{"format":1,"created_unix":-1}"#,
            r#"{"format":1,"snapshots":[{"timestamp":1}]}"#,
            r#"{"format":1,"prompts":[{"name":"n","text":"t","category":"c"},{"name":"a\nb","text":"t","category":"c"}]}"#,
        ] {
            got.push(format!("{:?}", decode(&seal_json(json, 1), PW).map(|_| ())));
        }
        assert_eq!(format!("{:#?}", got), "[\n    \"Err(Corrupt(\\\"missing or invalid \\\\\\\"content\\\\\\\"\\\"))\",\n    \"Err(Corrupt(\\\"invalid tab entry\\\"))\",\n    \"Err(Corrupt(\\\"missing or invalid \\\\\\\"content\\\\\\\"\\\"))\",\n    \"Err(Corrupt(\\\"missing or invalid \\\\\\\"name\\\\\\\"\\\"))\",\n    \"Err(Corrupt(\\\"attachment \\\\\\\"g\\\\\\\" is not valid base64\\\"))\",\n    \"Err(Corrupt(\\\"invalid \\\\\\\"settings\\\\\\\"\\\"))\",\n    \"Err(Corrupt(\\\"missing or invalid \\\\\\\"name\\\\\\\"\\\"))\",\n    \"Err(Corrupt(\\\"invalid \\\\\\\"created_unix\\\\\\\"\\\"))\",\n    \"Err(Corrupt(\\\"missing or invalid \\\\\\\"content\\\\\\\"\\\"))\",\n    \"Err(Corrupt(\\\"prompt 2: forbidden character '\\\\\\\\n' in a prompt name\\\"))\",\n]");
        let ok = decode(&seal_json(r#"{"format":1,"settings":"[LOCKNOTE_SETTINGS]\ntotp_2fa=on\ntotp_2fa_secret=ABC\n[/LOCKNOTE_SETTINGS]\n","tabs":[{"name":"a","content":"x","extra":{"deep":["s",{"t":"u"}]}}]}"#, 1), PW).unwrap();
        assert_eq!(ok.settings.totp_2fa_secret, "ABC");
        assert_eq!(tab_view(&ok.tabs), vec![("a".into(), "x".into(), None)]);
    }

    // ---- Issue #42 ----

    /// The JSON tree of an import is wiped on every way out: every string
    /// left in it (unknown fields, the entries after a fault) is zeroed.
    #[test]
    fn issue42_wipe_json_zeroes_every_string_of_the_tree() {
        let mut tree: Value = serde_json::from_str(
            r#"{"a":"secret one","b":[1,"two",{"c":"three","d":[null,true,"four"]}],"e":{"f":"five"}}"#,
        )
        .unwrap();
        let mut ptrs = Vec::new();
        fn collect(v: &Value, out: &mut Vec<(*const u8, usize)>) {
            match v {
                Value::String(s) => out.push((s.as_ptr(), s.capacity())),
                Value::Array(a) => a.iter().for_each(|x| collect(x, out)),
                Value::Object(m) => m.values().for_each(|x| collect(x, out)),
                _ => {}
            }
        }
        collect(&tree, &mut ptrs);
        assert_eq!(ptrs.len(), 5);
        wipe_json(&mut tree);
        assert_eq!(tree, serde_json::json!({"a":"","b":[1,"",{"c":"","d":[null,true,""]}],"e":{"f":""}}));
        for (p, cap) in ptrs {
            // SAFETY: the strings are still alive in `tree` (emptied, same
            // allocations), and zeroize wrote their whole capacity.
            let bytes = unsafe { std::slice::from_raw_parts(p, cap) };
            assert!(bytes.iter().all(|&x| x == 0));
        }
    }

    /// What the import keeps is moved out of the tree, the rest stays in it.
    #[test]
    fn issue42_take_moves_strings_out_of_the_tree() {
        let mut m: Map<String, Value> = serde_json::from_str(r#"{"k":"value","n":null,"x":7}"#).unwrap();
        let ptr = match &m["k"] { Value::String(s) => s.as_ptr(), _ => unreachable!() };
        let got = take_string(&mut m, "k").unwrap();
        assert_eq!((got.as_str(), got.as_ptr()), ("value", ptr));
        assert_eq!(m["k"], Value::String(String::new()));
        assert_eq!(take_opt_string(&mut m, "n").unwrap(), None);
        assert!(take_string(&mut m, "x").is_err());
        assert_eq!(m.len(), 3, "nothing removed from the tree");
    }

    /// The parts tests cannot watch, pinned in the source.
    #[test]
    fn issue42_backup_wipes_its_json() {
        let read = |p: &str| crate::read_source(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(p));
        let src = read("src/features/backup/mod.rs");
        let region = |start: &str| -> String {
            let at = src.find(start).unwrap_or_else(|| panic!("{start}"));
            let len = src[at..].find("\n}\n").unwrap();
            src[at..at + len].to_string()
        };
        let decode = region("pub fn decode(");
        assert!(decode.contains("let mut tree = WipedJson(\n        serde_json::from_str(&json)"));
        assert!(decode.contains("let Value::Object(root) = &mut tree.0 else {"));
        assert!(!decode.contains("let root: Value"), "a tree outside its guard");
        assert!(region("impl Drop for WipedJson {").contains("wipe_json(&mut self.0);"));
        let parse = region("fn parse_v1(");
        assert!(parse.contains("        Err(e) => {\n            b.wipe();\n            Err(e)\n        }"));
        let read_v1 = region("fn read_v1(");
        assert!(!read_v1.contains(".remove("), "a value taken out of the tree's guard");
        for wrapped in ["let content = Zeroizing::new(take_string(m, \"content\")?);", "let value = Zeroizing::new(take_string(m, \"value\")?);",
                        "let b64 = Zeroizing::new(take_string(m, \"data_b64\")?);", "let entry = PromptEntry { name, text, category };"] {
            assert!(read_v1.contains(wrapped), "{wrapped}");
        }
        assert_eq!(read_v1.matches("check_entry(").count(), 2);
        let check = read_v1.find("check_entry(&name, &category)").expect("the secret check");
        assert!(check < read_v1.find("take_opt_string(m, \"previous\")").unwrap(), "a refused secret checked before its previous value is read");
        assert!(read_v1.contains("check_entry(&entry.name, &entry.text, &entry.category)"), "a refused prompt checked before its entry wipes it");
        for helper in ["fn take_string(", "fn take_opt_string(", "fn array_mut<'a>(", "fn object_mut<'a>("] {
            let h = region(helper);
            assert!(!h.contains(".remove("), "{helper}");
        }
        let to_json = region("fn to_json(");
        assert!(to_json.contains("let mut o = WipingString::with_capacity(estimate_json_len(backup));"));
        assert!(to_json.contains("o.push_base64(&a.data);"));
        assert!(to_json.contains("Zeroizing::new(o.into_string())"));
        assert!(!to_json.contains("encode_string"));
        assert!(!region("fn push_json_str(").contains("format!"));
    }
}
