// Duress password: the two-slot payload.
//
// A note without a duress password keeps the payload of every version
// (`crypto` wire bytes, section 4 of the SPEC): `seal_payload` with no slots
// is `crypto::encrypt`, byte for byte the same call as before.
//
// Once the duress password is enabled the encrypted payload becomes:
//
//   [MAGIC "LNSLOTS1" 8][len of slot 0: u64 LE][slot 0][slot 1]
//
// Each slot is a complete `crypto` wire blob (salt, iv, Argon2 params, HMAC,
// ciphertext) under its own password. Its plaintext is framed so it can be
// padded: `LNSLOT1:<n>\n` + the n bytes of the note text (what the single
// blob held: settings + blocks, compressed) + spaces up to the slot size.
// Slot ciphertexts are `SLACK` + a multiple of `BUCKET`.
//
// Nothing in clear says which slot is the real one or whether the other one
// holds anything: a slot that is not used holds random bytes shaped like a
// blob (`noise_slot`). A session only knows its own slot (`SlotContext::own`)
// and writes the other one back verbatim, so saving with the duress password
// never touches the real notes, and the reverse.
//
// Unlock (`open`) always runs both key derivations, whatever the first one
// gives, so the time does not tell which slot opened.
//
// No log line here tells which slot opened or that a second password
// exists: only structural errors are logged.

use crate::crypto::{self, CryptoError};
use zeroize::Zeroizing;

/// First bytes of a two-slot payload (after the optional legacy hint).
pub const MAGIC: &[u8; 8] = b"LNSLOTS1";
/// Magic + length of slot 0.
const HEADER_LEN: usize = 16;
/// Clear part of a `crypto` blob before the ciphertext: salt, iv, Argon2
/// params, HMAC.
const BLOB_OVERHEAD: usize = crypto::SALT_SIZE + crypto::IV_SIZE + crypto::ARGON2_PARAMS_SIZE + crypto::HMAC_SIZE;
/// The ciphertext of a slot is `SLACK` + a multiple of this (4 KiB), so a
/// slot does not give the exact size of what it holds.
pub const BUCKET: usize = 4096;
/// Room for the framing line and the PKCS7 block on top of the buckets: the
/// compressed note text is itself a multiple of 4 KiB (`compression`), and
/// without it each slot would take a whole extra bucket.
pub const SLACK: usize = 64;
/// Start of the framed plaintext of a slot.
const TAG: &str = "LNSLOT1:";

/// Argon2id cost (memory KiB, iterations, lanes).
pub type Kdf = (u32, u32, u32);
/// The cost of every save.
pub const DEFAULT_KDF: Kdf = (crypto::DEFAULT_M_COST, crypto::DEFAULT_T_COST, crypto::DEFAULT_P_LANES);

/// What a session of a two-slot file knows: which slot is its own and the
/// bytes of the other one, written back unchanged at each save.
#[derive(Clone, PartialEq)]
pub struct SlotContext {
    own: usize,
    other: Vec<u8>,
}

impl std::fmt::Debug for SlotContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SlotContext").field("own", &self.own).field("other_len", &self.other.len()).finish()
    }
}

impl SlotContext {
    /// Index (0 or 1) of the slot of this session.
    pub fn own(&self) -> usize {
        self.own
    }
    /// The other slot, as read.
    pub fn other(&self) -> &[u8] {
        &self.other
    }
    /// The same session with the other slot replaced by random bytes of at
    /// least the same size (duress password disabled: the file keeps its
    /// size and its shape).
    /// `min_len` is the size of this session's own slot (`slot_len_for` of
    /// its note text): the noise is never smaller, so a disable after the
    /// notes grew leaves two slots of the same size.
    pub fn with_noise(&self, min_len: usize) -> SlotContext {
        SlotContext { own: self.own, other: noise_slot(self.other.len().max(min_len), params_of(&self.other)) }
    }
}

/// The result of an unlock: the note text (what `crypto::decrypt` gave for a
/// single blob) and, for a two-slot payload, the slot that opened.
pub struct Opened {
    pub text: Zeroizing<String>,
    pub slots: Option<SlotContext>,
}

/// True when `encrypted` (the payload without its legacy hint) is a two-slot
/// payload. A single blob starts with its random salt: the chance that one
/// starts with the 8 bytes of `MAGIC` is 2^-64.
pub fn is_two_slot(encrypted: &[u8]) -> bool {
    encrypted.len() >= HEADER_LEN && &encrypted[..MAGIC.len()] == MAGIC
}

/// The two slots of a two-slot payload. Structural errors name what is wrong.
pub fn split(encrypted: &[u8]) -> Result<[&[u8]; 2], CryptoError> {
    if !is_two_slot(encrypted) {
        return Err(CryptoError::InvalidInput("not a two-slot payload".into()));
    }
    let mut len = [0u8; 8];
    len.copy_from_slice(&encrypted[MAGIC.len()..HEADER_LEN]);
    let len0 = u64::from_le_bytes(len);
    let rest = encrypted.len() - HEADER_LEN;
    let len0 = match usize::try_from(len0) {
        Ok(l) if l <= rest => l,
        _ => {
            eprintln!("WARN slots: invalid layout reason=slot0_len len0={} rest={}", len0, rest);
            return Err(CryptoError::InvalidInput(format!("slot 0 length {} exceeds the payload ({} bytes)", len0, rest)));
        }
    };
    let slot0 = &encrypted[HEADER_LEN..HEADER_LEN + len0];
    let slot1 = &encrypted[HEADER_LEN + len0..];
    if slot0.len() < crypto::MIN_PAYLOAD_SIZE || slot1.len() < crypto::MIN_PAYLOAD_SIZE {
        eprintln!("WARN slots: invalid layout reason=slot_too_short slot0={} slot1={}", slot0.len(), slot1.len());
        return Err(CryptoError::InvalidInput(format!(
            "slot too short ({} and {} bytes, min {})",
            slot0.len(),
            slot1.len(),
            crypto::MIN_PAYLOAD_SIZE
        )));
    }
    Ok([slot0, slot1])
}

/// A wrong password (as opposed to a structural error).
fn is_wrong_password(e: &CryptoError) -> bool {
    matches!(e, CryptoError::HmacMismatch | CryptoError::Decryption(_))
}

/// Decrypt the payload of a note: a single blob as before, or a two-slot
/// payload (both slots always tried).
pub fn open(encrypted: &[u8], password: &str) -> Result<Opened, CryptoError> {
    if !is_two_slot(encrypted) {
        return crypto::decrypt(encrypted, password).map(|text| Opened { text, slots: None });
    }
    let [slot0, slot1] = split(encrypted)?;
    // Both derivations, always, in this order: no early return between them.
    let r0 = crypto::decrypt(slot0, password);
    let r1 = crypto::decrypt(slot1, password);
    let (own, text, other) = match (r0, r1) {
        (Ok(_), Ok(_)) => {
            eprintln!("WARN slots: invalid layout reason=both_slots_open");
            return Err(CryptoError::InvalidInput("both slots open with this password".into()));
        }
        (Ok(text), Err(_)) => (0, text, slot1),
        (Err(_), Ok(text)) => (1, text, slot0),
        (Err(e0), Err(e1)) => {
            return Err(match (is_wrong_password(&e0), is_wrong_password(&e1)) {
                (true, true) => CryptoError::HmacMismatch,
                (false, _) => e0,
                (_, false) => e1,
            });
        }
    };
    let text = unframe(text)?;
    Ok(Opened { text, slots: Some(SlotContext { own, other: other.to_vec() }) })
}

/// `open` for a session that is already open (unlock after a lock): only
/// its own slot unlocks it (`own`: `None` for a single-blob note). The other
/// password is refused like a wrong one, after the same work: a lock never
/// switches to the other content, and so never skips its two-factor check.
pub fn open_as(encrypted: &[u8], password: &str, own: Option<usize>) -> Result<Opened, CryptoError> {
    let opened = open(encrypted, password)?;
    if opened.slots.as_ref().map(|s| s.own) != own {
        return Err(CryptoError::HmacMismatch);
    }
    Ok(opened)
}

/// The slot an unlock of this open session expects (lock screen, unlock
/// window after a lock): its own, `None` for a single blob.
pub fn session_slot(slots: Option<&SlotContext>) -> Option<usize> {
    slots.map(|s| s.own)
}

/// Which slots an unlock may open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expect {
    /// Startup: whichever slot the password opens.
    Any,
    /// A session already open (`own`: its slot, `None` for a single blob).
    Session(Option<usize>),
}

/// When the unlock dialog is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnlockAt {
    /// Startup: no session yet.
    Startup,
    /// After a lock: the session's own slot (`session_slot`).
    Locked(Option<usize>),
}

/// The slots an unlock may open: any at startup, only the session's own
/// after a lock (the other password then counts as a wrong one, so a lock
/// never switches content and never skips the two-factor check).
pub fn expect_at(at: UnlockAt) -> Expect {
    match at {
        UnlockAt::Startup => Expect::Any,
        UnlockAt::Locked(own) => Expect::Session(own),
    }
}

/// `open` or `open_as`, as `expect` says (the unlock dialog serves both).
pub fn open_expecting(encrypted: &[u8], password: &str, expect: Expect) -> Result<Opened, CryptoError> {
    match expect {
        Expect::Any => open(encrypted, password),
        Expect::Session(own) => open_as(encrypted, password, own),
    }
}

/// Remove the framing of a decrypted slot: the note text, strictly (a slot
/// this code did not write is an error, never a guess).
fn unframe(plain: Zeroizing<String>) -> Result<Zeroizing<String>, CryptoError> {
    let bad = |what: &str| {
        eprintln!("WARN slots: invalid layout reason=framing detail={}", what);
        CryptoError::InvalidInput(format!("slot framing: {}", what))
    };
    let rest = plain.strip_prefix(TAG).ok_or_else(|| bad("tag"))?;
    let nl = rest.find('\n').ok_or_else(|| bad("length line"))?;
    let digits = &rest[..nl];
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(bad("length"));
    }
    let n: usize = digits.parse().map_err(|_| bad("length"))?;
    let after = &rest[nl + 1..];
    let body = after.get(..n).ok_or_else(|| bad("body"))?;
    if !after[n..].bytes().all(|b| b == b' ') {
        return Err(bad("filler"));
    }
    Ok(Zeroizing::new(body.to_string()))
}

fn round_up(v: usize, to: usize) -> usize {
    v.div_ceil(to) * to
}

/// Ciphertext size of a slot that needs `need` bytes (framed text + the
/// PKCS7 block): `SLACK` + at least one bucket.
fn cipher_len_for(need: usize) -> usize {
    SLACK + round_up(need.saturating_sub(SLACK).max(1), BUCKET)
}

/// Bytes a framed note text of `body_len` bytes needs in a ciphertext.
fn need_for(body_len: usize) -> usize {
    TAG.len() + body_len.to_string().len() + 1 + body_len + 16
}

/// Size of the slot that holds a note text of `body_len` bytes, at the
/// smallest: what a slot written beside it is padded to.
pub fn slot_len_for(body_len: usize) -> usize {
    BLOB_OVERHEAD + cipher_len_for(need_for(body_len))
}

/// Encrypt `body` into a slot of at least `min_len` bytes.
pub fn seal_slot(body: &str, password: &str, kdf: Kdf, min_len: usize) -> Result<Vec<u8>, CryptoError> {
    let cipher_len = cipher_len_for(need_for(body.len()).max(min_len.saturating_sub(BLOB_OVERHEAD)));
    // PKCS7 adds 1 to 16 bytes: a plaintext of cipher_len - 16 bytes gives
    // exactly cipher_len.
    let plain_len = cipher_len - 16;
    let mut plain: Zeroizing<String> = Zeroizing::new(String::with_capacity(plain_len));
    plain.push_str(TAG);
    plain.push_str(&body.len().to_string());
    plain.push('\n');
    plain.push_str(body);
    while plain.len() < plain_len {
        plain.push(' ');
    }
    debug_assert_eq!(plain.len(), plain_len);
    let slot = crypto::encrypt(&plain, password, kdf.0, kdf.1, kdf.2)?;
    debug_assert_eq!(slot.len(), BLOB_OVERHEAD + cipher_len);
    Ok(slot)
}

/// The Argon2 params field of a blob (the noise of a slot copies it, so the
/// noise looks like what it replaces).
fn params_of(blob: &[u8]) -> [u8; crypto::ARGON2_PARAMS_SIZE] {
    let start = crypto::SALT_SIZE + crypto::IV_SIZE;
    let mut p = [0u8; crypto::ARGON2_PARAMS_SIZE];
    let end = start + crypto::ARGON2_PARAMS_SIZE;
    if blob.len() >= end {
        p.copy_from_slice(&blob[start..end]);
    }
    p
}

/// The params field of a blob written at `kdf`.
#[cfg_attr(not(test), allow(dead_code))]
pub fn kdf_params(kdf: Kdf) -> [u8; crypto::ARGON2_PARAMS_SIZE] {
    let mut p = [0u8; crypto::ARGON2_PARAMS_SIZE];
    p[0..4].copy_from_slice(&kdf.0.to_le_bytes());
    p[4..8].copy_from_slice(&kdf.1.to_le_bytes());
    p[8..12].copy_from_slice(&kdf.2.to_le_bytes());
    p
}

/// A slot of `len` bytes that no password opens, shaped like a blob: random
/// salt, iv, HMAC and ciphertext, and a valid params field (random bytes
/// there would give it away).
pub fn noise_slot(len: usize, params: [u8; crypto::ARGON2_PARAMS_SIZE]) -> Vec<u8> {
    use rand::Rng;
    let len = len.max(BLOB_OVERHEAD + SLACK + BUCKET);
    let mut out = vec![0u8; len];
    rand::rng().fill_bytes(&mut out);
    let start = crypto::SALT_SIZE + crypto::IV_SIZE;
    out[start..start + params.len()].copy_from_slice(&params);
    out
}

/// The two-slot payload with `own` at index `own_index`.
pub fn assemble(own_index: usize, own: &[u8], other: &[u8]) -> Vec<u8> {
    let (slot0, slot1) = if own_index == 0 { (own, other) } else { (other, own) };
    let mut out = Vec::with_capacity(HEADER_LEN + slot0.len() + slot1.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(slot0.len() as u64).to_le_bytes());
    out.extend_from_slice(slot0);
    out.extend_from_slice(slot1);
    out
}

/// The payload of a save. Without slots: `crypto::encrypt`, the format of
/// every version. With slots: this session's slot re-encrypted, padded to at
/// least the size of the other one, and the other one copied as it is.
pub fn seal_payload(body: &str, password: &str, slots: Option<&SlotContext>, kdf: Kdf) -> Result<Vec<u8>, CryptoError> {
    match slots {
        None => crypto::encrypt(body, password, kdf.0, kdf.1, kdf.2),
        Some(ctx) => {
            let own = seal_slot(body, password, kdf, ctx.other.len())?;
            Ok(assemble(ctx.own, &own, &ctx.other))
        }
    }
}

/// Enable (or replace) the decoy: the payload holding `body` under
/// `password` and `decoy_body` under `decoy_password`, both slots of the
/// same size, and the session context of `body`. `own_index` keeps the slot
/// of a file that already has two; `None` draws it at random.
pub fn enable(
    body: &str,
    password: &str,
    decoy_body: &str,
    decoy_password: &str,
    own_index: Option<usize>,
    kdf: Kdf,
) -> Result<(Vec<u8>, SlotContext), CryptoError> {
    enable_at_least(body, password, decoy_body, decoy_password, own_index, 0, kdf)
}

/// `enable`, with both slots at least `min_len` bytes: replacing a decoy or
/// enabling again after Disable passes the size of the slot it replaces, so
/// the file never shrinks (a shrink would tell the old slot was larger).
pub fn enable_at_least(
    body: &str,
    password: &str,
    decoy_body: &str,
    decoy_password: &str,
    own_index: Option<usize>,
    min_len: usize,
    kdf: Kdf,
) -> Result<(Vec<u8>, SlotContext), CryptoError> {
    if password == decoy_password {
        return Err(CryptoError::InvalidInput("the duress password equals the password".into()));
    }
    let own = match own_index {
        Some(i) if i < 2 => i,
        Some(i) => return Err(CryptoError::InvalidInput(format!("slot index {}", i))),
        None => {
            use rand::Rng;
            (rand::rng().next_u32() & 1) as usize
        }
    };
    let size = slot_len_for(body.len()).max(slot_len_for(decoy_body.len())).max(min_len);
    let decoy = seal_slot(decoy_body, decoy_password, kdf, size)?;
    let ctx = SlotContext { own, other: decoy };
    let payload = seal_payload(body, password, Some(&ctx), kdf)?;
    Ok((payload, ctx))
}

/// The settings of a new decoy: those of the note (language, theme, font,
/// locks: what an observer sees first), without anything secret or that
/// belongs to the real notes: no two-factor check or TOTP seed, no TOTP
/// entry, no custom vault category, no OpenBao server or token, and no
/// claim on the other slot (`every_settings_field_has_a_decoy_decision`).
pub fn decoy_settings(base: &crate::settings::Settings) -> crate::settings::Settings {
    let mut s = base.clone();
    s.duress = crate::settings::DuressRole::None;
    s.totp_2fa = false;
    zeroize::Zeroize::zeroize(&mut s.totp_2fa_secret);
    // The token is the real notes' vault credential: the duress password
    // must not reach it (nor sync the real secrets into the decoy). The
    // server, mount and path would hint at a vault the decoy does not have.
    zeroize::Zeroize::zeroize(&mut s.openbao_token);
    s.openbao_url.clear();
    s.openbao_mount.clear();
    s.openbao_path.clear();
    // The cloud backup names do not depend on the password: a decoy writing
    // there would overwrite the real notes' backups (§10g).
    s.cloud_backup_dir.clear();
    s.cloud_backup = Default::default();
    s.totp_entries.clear();
    s.vault_categories.clear();
    s.active_tab = 0;
    // Resized side panels would hint at a vault or TOTP the decoy lacks.
    use crate::ui::side_panel::{default_width, SidePanel};
    s.vault_panel_width = default_width(SidePanel::Vault);
    s.totp_panel_width = default_width(SidePanel::Totp);
    s.attach_panel_width = default_width(SidePanel::Attach);
    s.prompts_panel_width = default_width(SidePanel::Prompts);
    s
}

/// The note text of a new decoy holding `text` in one tab, as a save
/// writes it (settings header, payload, compression). Refused, as a save
/// is, over the compression cap `limit` (written, it could not be read
/// back): the save's `compression::MAX_WRITE_PLAINTEXT_BYTES`, passed by
/// `stage_request`; tests use a small one.
pub fn decoy_body(
    base: &crate::settings::Settings,
    text: &str,
    limit: usize,
) -> Result<Zeroizing<String>, crate::features::compression::CompressError> {
    let tabs = vec![crate::features::tabs::NoteTab::with_content(crate::features::payload::DEFAULT_TAB_NAME, text, None)];
    let note = Zeroizing::new(crate::features::payload::compose(
        &tabs,
        &[],
        &[],
        &[],
        &crate::features::session_state::SessionState::default(),
    ));
    let settings = decoy_settings(base);
    let combined = Zeroizing::new(settings.serialize(&note));
    crate::features::compression::compress_bounded(&combined, limit).map(Zeroizing::new)
}

/// True when `password` opens the other slot: a new password that would
/// is refused (the two passwords must stay different, or one of the two
/// contents could no longer be opened).
pub fn other_opens_with(slots: &SlotContext, password: &str) -> bool {
    crypto::decrypt(&slots.other, password).is_ok()
}

/// True when `new_password` may become the password of this session: a
/// single blob takes any password; with two slots, a password that opens
/// the other slot is refused (both slots would then open with it, `open`
/// refuses that payload, and neither content could be reached again). One
/// key derivation with two slots.
pub fn password_fits(slots: Option<&SlotContext>, new_password: &str) -> bool {
    match slots {
        None => true,
        Some(ctx) => !other_opens_with(ctx, new_password),
    }
}

/// Levenshtein distance in characters (the duress password must not be a
/// small variation of the password).
pub fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for (i, ca) in a.chars().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = if ca == *cb { 0 } else { 1 };
            cur[j + 1] = (prev[j] + cost).min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// Minimum distance between the password and the duress password.
pub const MIN_DISTANCE: usize = 3;

/// Why a duress password is refused (i18n key of the message).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    Empty,
    TooShort,
    Mismatch,
    SameAsPassword,
    TooClose,
}

impl Refusal {
    pub fn key(self) -> &'static str {
        match self {
            Refusal::Empty => "duress.err.empty",
            Refusal::TooShort => "duress.err.short",
            Refusal::Mismatch => "duress.err.mismatch",
            Refusal::SameAsPassword => "duress.err.same",
            Refusal::TooClose => "duress.err.close",
        }
    }
}

/// Check a duress password typed twice against the note's password.
pub fn validate(duress: &str, confirm: &str, password: &str, min_len: u32) -> Result<(), Refusal> {
    if duress.is_empty() {
        return Err(Refusal::Empty);
    }
    if (duress.chars().count() as u32) < min_len {
        return Err(Refusal::TooShort);
    }
    if duress != confirm {
        return Err(Refusal::Mismatch);
    }
    if duress == password {
        return Err(Refusal::SameAsPassword);
    }
    if distance(duress, password) < MIN_DISTANCE {
        return Err(Refusal::TooClose);
    }
    Ok(())
}

/// What the Security dialog offers for the duress password.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry {
    /// Single-blob note: the duress password can be enabled.
    Offer,
    /// This session owns the second slot: replace the decoy, disable (when
    /// `enabled`), or enable again.
    Owner { enabled: bool },
    /// The session of a slot that does not own the other one (the decoy):
    /// nothing is shown, so nothing can overwrite the real notes from here.
    Hidden,
}

/// The entry for a session, from its slots and its (encrypted) setting.
pub fn entry(slots: Option<&SlotContext>, role: crate::settings::DuressRole) -> Entry {
    use crate::settings::DuressRole;
    match (slots, role) {
        (None, _) => Entry::Offer,
        (Some(_), DuressRole::Enabled) => Entry::Owner { enabled: true },
        (Some(_), DuressRole::Disabled) => Entry::Owner { enabled: false },
        (Some(_), DuressRole::None) => Entry::Hidden,
    }
}

/// The setting a session keeps once opened: a single-blob note owns no
/// second slot, whatever its settings say (logged, then reset).
pub fn reconcile(slots: Option<&SlotContext>, role: crate::settings::DuressRole) -> crate::settings::DuressRole {
    use crate::settings::DuressRole;
    if slots.is_none() && role != DuressRole::None {
        eprintln!("WARN slots: setting reset reason=single_blob");
        return DuressRole::None;
    }
    role
}

/// Read the opened (decompressed) text of an unlock: settings and note,
/// with the claim on a second slot reconciled with the file (`reconcile`).
/// Every unlock path reads an opened payload through this function.
pub fn parse_opened(plaintext: &str, slots: Option<&SlotContext>) -> (crate::settings::Settings, String) {
    let (mut settings, note) = crate::settings::Settings::parse(plaintext);
    settings.duress = reconcile(slots, settings.duress);
    (settings, note)
}

/// Decode the decrypted text of an unlock (startup, unlock window after a
/// lock, lock screen): decompress it strictly, then read it with
/// `parse_opened`. A text that cannot be decompressed is an error, never an
/// empty note with default settings (which a save would write over the
/// real one, and which would skip the 2FA check) nor the raw compressed
/// text; the caller refuses to open it. The decompressed text is wiped on
/// drop; the note is handed back wrapped.
pub fn decode_opened(
    decrypted: &str,
    slots: Option<&SlotContext>,
) -> Result<(crate::settings::Settings, Zeroizing<String>), crate::features::compression::DecompressError> {
    let text = Zeroizing::new(crate::features::compression::decompress(decrypted)?);
    let (settings, note) = parse_opened(&text, slots);
    Ok((settings, Zeroizing::new(note)))
}

#[cfg(test)]
mod tests;
