// Vault / SecretStore — Encrypted secret storage
//
// Format:
//   [LOCKNOTE_VAULT]
//   [SECRET:Name:Category]
//   value
//   [/SECRET]
//   [/LOCKNOTE_VAULT]
//
// A line of a value that starts with a reserved marker of the payload (any
// block, see `features::markers`) is written with a `\x00` prefix.
//
// Value history (2.3): right after the `[/SECRET]` of a secret, an optional
// date line and an optional previous-value block, escaped like a value:
//
//   [SECRET:Gmail:Email]
//   new password
//   [/SECRET]
//   [SECRET_MODIFIED:1764328000]      (Unix seconds UTC of the last change)
//   [SECRET_PREVIOUS]
//   old password
//   [/SECRET_PREVIOUS]
//
// They sit between secrets, where the reader of 2.2.0 and older reads
// nothing: a downgrade keeps every secret and drops the history.

use zeroize::{Zeroize, ZeroizeOnDrop};

pub mod audit;
pub mod categories;

/// A single secret entry in the vault.
///
/// The `value` field holds sensitive data and is automatically
/// zeroized when the entry is dropped (memory-dump protection).
/// `name` and `category` are considered non-sensitive (displayed
/// in the UI) and are skipped by the zeroizer.
#[derive(Debug, Clone, PartialEq, Zeroize, ZeroizeOnDrop)]
pub struct SecretEntry {
    #[zeroize(skip)]
    pub name: String,
    pub value: String,
    #[zeroize(skip)]
    pub category: String,
    /// The value it had before its last change of value (one kept). A
    /// secret like the value: wiped on drop, never logged, shown or copied
    /// only on an explicit action. `None`: no change of value known.
    pub previous: Option<String>,
    /// When the value last changed (created, edited, generated, restored),
    /// in Unix seconds UTC. `None`: unknown (secret saved by 2.2.0 or older,
    /// or the clock was unreadable).
    #[zeroize(skip)]
    pub modified: Option<u64>,
}

/// Valid categories.
pub const CATEGORIES: &[&str] = &[
    "General",
    "Email",
    "Cloud",
    "Finance",
    "API Keys",
    "Passwords",
    "Crypto",
];

use crate::crypto::wiping::WipingString;
use crate::features::markers::{
    find_loose_marker_line, find_marker_line, write_escaped, SECRET_END, SECRET_MODIFIED_PREFIX, SECRET_PREFIX,
    SECRET_PREVIOUS_END, SECRET_PREVIOUS_START, VAULT_FOOTER, VAULT_HEADER,
};
use zeroize::Zeroizing;

/// Ceiling on a single secret's value accumulator. Defensive bound for a
/// malformed `[SECRET:…]` block without its `[/SECRET]` terminator.
pub(crate) const MAX_SECRET_VALUE: usize = 1 * 1024 * 1024; // 1 MiB per secret value

impl SecretEntry {
    /// Entry in one of the 7 default categories (unknown → General). Test
    /// helper since issue 052: production code uses `in_category`.
    #[cfg(test)]
    pub fn new(name: &str, value: &str, category: &str) -> Self {
        let cat = if CATEGORIES.contains(&category) {
            category.to_string()
        } else {
            "General".to_string()
        };
        SecretEntry {
            name: name.to_string(),
            value: value.to_string(),
            category: cat,
            previous: None,
            modified: None,
        }
    }

    /// Entry in a category already validated against the user's list
    /// (issue 052): no fallback to General.
    pub fn in_category(name: &str, value: &str, category: &str) -> Self {
        SecretEntry {
            name: name.to_string(),
            value: value.to_string(),
            category: category.to_string(),
            previous: None,
            modified: None,
        }
    }

    /// This entry with the history read from a note or a backup.
    pub fn with_history(mut self, previous: Option<String>, modified: Option<u64>) -> Self {
        self.previous = previous;
        self.modified = modified;
        self
    }

    /// The entry after the edit dialog returned `name`, `value`, `category`.
    /// A new value moves the current one to `previous` (one kept) and dates
    /// the change with `now` (`None`: clock unreadable, date unknown); a
    /// rename or a category change alone keeps both.
    pub fn edited(&self, name: &str, value: &str, category: &str, now: Option<u64>) -> SecretEntry {
        let mut out = SecretEntry::in_category(name, value, category);
        if value == self.value {
            out.previous = self.previous.clone();
            out.modified = self.modified;
        } else {
            out.previous = Some(self.value.clone());
            out.modified = now;
        }
        out
    }

    /// Value and previous value swapped (Restore), dated `now`: the value
    /// changed. `None` when there is no previous value.
    pub fn restored(&self, now: Option<u64>) -> Option<SecretEntry> {
        let previous = self.previous.as_ref()?;
        let mut out = SecretEntry::in_category(&self.name, previous, &self.category);
        out.previous = Some(self.value.clone());
        out.modified = now;
        Some(out)
    }

    /// The entry without its previous value; value and date unchanged.
    pub fn without_previous(&self) -> SecretEntry {
        let mut out = SecretEntry::in_category(&self.name, &self.value, &self.category);
        out.modified = self.modified;
        out
    }
}

/// Now in Unix seconds, for the date of a change of value. `None` when the
/// system clock is before 1970 (unreadable): the date is then unknown,
/// never a made-up one.
pub fn now_unix() -> Option<u64> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs())
}

/// A name or category the `[SECRET:name:category]` line cannot carry.
#[derive(Debug, PartialEq, Eq)]
pub enum EntryError {
    NameChar(char),
    CategoryChar(char),
    /// `[SECRET:n:]` reads back as the name `n:` in General.
    EmptyCategory,
}

impl std::fmt::Display for EntryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NameChar(c) => write!(f, "forbidden character {:?} in a secret name", c),
            Self::CategoryChar(c) => write!(f, "forbidden character {:?} in a secret category", c),
            Self::EmptyCategory => write!(f, "empty secret category"),
        }
    }
}

/// What the block needs to round-trip a secret's header line: no line
/// break or NUL in the name (it may hold `[`, `]` and `:`, see the reader),
/// and a non-empty category free of `categories::FORBIDDEN_CHARS`. For entries that
/// come from outside the note (a backup); the dialogs check more.
pub fn check_entry(name: &str, category: &str) -> Result<(), EntryError> {
    if let Some(c) = name.chars().find(|c| matches!(c, '\n' | '\r' | '\0')) {
        return Err(EntryError::NameChar(c));
    }
    if let Some(c) = category.chars().find(|c| categories::FORBIDDEN_CHARS.contains(c)) {
        return Err(EntryError::CategoryChar(c));
    }
    if category.is_empty() {
        return Err(EntryError::EmptyCategory);
    }
    Ok(())
}

/// Parse vault from input, accepting the user's category list `known`
/// (issue 052). A category absent from `known` keeps the legacy reading.
pub fn parse_with_categories(input: &str, known: &[String]) -> (Vec<SecretEntry>, String) {
    parse_inner(input, &|c: &str| known.iter().any(|k| k == c))
}

/// Parse vault from input. Returns (secrets, remaining_tab_data).
/// The vault block is expected at the end of the input; everything before it is tab data.
/// Only the 7 default categories are recognized (see `parse_with_categories`).
#[cfg(test)]
pub fn parse(input: &str) -> (Vec<SecretEntry>, String) {
    parse_inner(input, &|c: &str| CATEGORIES.contains(&c))
}

/// Where the parser sees the vault block start in `input`: the first line
/// that is the header and nothing else, never text inside a line nor an
/// escaped line of a tab (issue 050).
pub fn header_line(input: &str) -> Option<usize> {
    find_marker_line(input, VAULT_HEADER, 0)
}

/// `header_line` with a lone `\r` counted as a line bound too: where the
/// parser sees the vault header, or could once the reading chain has dropped
/// line breaks around it (`markers::find_loose_marker_line`). For the
/// decision made when writing (`payload::compose`), not for reading.
pub fn loose_header_line(input: &str) -> Option<usize> {
    find_loose_marker_line(input, VAULT_HEADER, 0)
}

fn parse_inner(input: &str, is_known: &dyn Fn(&str) -> bool) -> (Vec<SecretEntry>, String) {
    if input.is_empty() {
        return (Vec::new(), String::new());
    }

    let vault_start = match header_line(input) {
        Some(pos) => pos,
        None => return (Vec::new(), input.to_string()),
    };

    let tab_data = &input[..vault_start];
    // Trim trailing newline from tab data
    let tab_data = tab_data.trim_end_matches('\n').trim_end_matches('\r');

    let after_header = vault_start + VAULT_HEADER.len();

    // Parse line by line (escaped lines start with \x00, so real markers are distinguishable)
    let block = &input[after_header..];

    let mut secrets: Vec<SecretEntry> = Vec::new();
    let mut current_name: Option<String> = None;
    let mut current_category = String::new();
    // Grows without leaving copies; the value read is wiped once in its
    // entry (issue #42).
    let mut current_value = WipingString::new();
    // The secret the history lines that follow belong to: the last one
    // closed by `[/SECRET]`, until another secret starts.
    let mut history_of: Option<usize> = None;
    // Inside a `[SECRET_PREVIOUS]` block: its text so far.
    let mut previous: Option<WipingString> = None;
    // Lines of `previous` starting with `\x00`, counted like `escaped_lines`
    // for a value: the bound is on the previous value as read.
    let mut previous_escaped_lines = 0usize;
    // Lines of `previous` so far: an empty first line is a line too.
    let mut previous_lines = 0usize;
    // Lines of `current_value` starting with `\x00`: unescaping removes one
    // byte from each, so the value as read is `current_value.len()` minus
    // this count.
    let mut escaped_lines = 0usize;
    // Lines of `current_value` so far: an empty first line is a line too.
    let mut value_lines = 0usize;

    for line in block.split('\n') {
        let trimmed = line.trim_start();

        // Check for real (unescaped) vault footer
        if trimmed == VAULT_FOOTER {
            break;
        }

        // Inside a previous value: its end, or a damaged block (a secret
        // starts: what was read is kept, as for an unclosed secret), or one
        // more line of it.
        if let Some(text) = previous.as_mut() {
            let starts_secret = trimmed.starts_with(SECRET_PREFIX) && !line.starts_with('\x00');
            if trimmed == SECRET_PREVIOUS_END || starts_secret {
                if let Some(text) = previous.take() {
                    attach_previous(&mut secrets, history_of, &text);
                }
                if !starts_secret {
                    continue;
                }
            } else {
                if previous_lines > 0 {
                    text.push('\n');
                }
                text.push_str(line);
                previous_lines += 1;
                if line.starts_with('\x00') {
                    previous_escaped_lines += 1;
                }
                // As for a value: the ceiling is on the text as read, not on
                // its escaped form (issue 058).
                if text.len() - previous_escaped_lines > MAX_SECRET_VALUE {
                    // Same bound and same end as a value: stop reading.
                    eprintln!("WARN vault: previous value over the bound, reading stopped secrets={}", secrets.len());
                    previous = None;
                    break;
                }
                continue;
            }
        }

        // History lines, between secrets only: inside a secret they are
        // value text (2.2.0 did not reserve them).
        if current_name.is_none() && !line.starts_with('\x00') {
            if let Some(rest) = trimmed.strip_prefix(SECRET_MODIFIED_PREFIX) {
                if let Some(i) = history_of {
                    let date = rest.strip_suffix(']').and_then(|n| n.parse::<u64>().ok());
                    if date.is_none() {
                        eprintln!("WARN vault: modified date unreadable, kept as unknown secret_index={}", i);
                    }
                    secrets[i].modified = date;
                }
                continue;
            }
            if trimmed == SECRET_PREVIOUS_START {
                previous = Some(WipingString::new());
                previous_escaped_lines = 0;
                previous_lines = 0;
                continue;
            }
        }

        // Check for [SECRET:name:category] or [SECRET:name]
        if trimmed.starts_with(SECRET_PREFIX) && !line.starts_with('\x00') {
            // The last `]`: a name may hold one (the category never does).
            if let Some(end) = trimmed.rfind(']') {
                let inner = &trimmed[SECRET_PREFIX.len()..end];
                history_of = None;

                // Save previous secret
                if let Some(name) = current_name.take() {
                    let value = Zeroizing::new(unescape_lines(current_value.as_str()));
                    secrets.push(SecretEntry::in_category(&name, &value, &current_category));
                    current_value.clear();
                    escaped_lines = 0;
                    value_lines = 0;
                }

                // Parse name and optional category
                if let Some(colon_pos) = inner.rfind(':') {
                    let maybe_cat = &inner[colon_pos + 1..];
                    if is_known(maybe_cat) {
                        current_name = Some(inner[..colon_pos].to_string());
                        current_category = maybe_cat.to_string();
                    } else {
                        current_name = Some(inner.to_string());
                        current_category = "General".to_string();
                    }
                } else {
                    current_name = Some(inner.to_string());
                    current_category = "General".to_string();
                }
                continue;
            }
        }

        // Check for [/SECRET]
        if trimmed == SECRET_END {
            let name = match current_name.take() {
                Some(n) => n,
                None => continue,
            };
            let value = Zeroizing::new(unescape_lines(current_value.as_str()));
            secrets.push(SecretEntry::in_category(&name, &value, &current_category));
            history_of = Some(secrets.len() - 1);
            current_value.clear();
            escaped_lines = 0;
            value_lines = 0;
            current_category.clear();
            continue;
        }

        if current_name.is_some() {
            if value_lines > 0 {
                current_value.push('\n');
            }
            current_value.push_str(line);
            value_lines += 1;
            if line.starts_with('\x00') {
                escaped_lines += 1;
            }
            // The ceiling is on the value as read, not on its escaped form:
            // a value of lines starting with `\x00` takes up to half as much
            // again on disk (issue 058).
            if current_value.len() - escaped_lines > MAX_SECRET_VALUE {
                // Abort this entry and stop parsing further secrets.
                eprintln!(
                    "WARN vault: an unterminated secret over {} bytes was dropped kept={}",
                    MAX_SECRET_VALUE,
                    secrets.len()
                );
                current_name = None;
                current_value.clear();
                current_category.clear();
                break;
            }
        }
    }

    // A previous value cut by the footer or the end: kept as read, like an
    // unclosed secret.
    if let Some(text) = previous.take() {
        attach_previous(&mut secrets, history_of, &text);
    }

    // Save any unclosed secret
    if let Some(name) = current_name.take() {
        let value = Zeroizing::new(unescape_lines(current_value.as_str()));
        secrets.push(SecretEntry::in_category(&name, &value, &current_category));
    }

    (secrets, tab_data.to_string())
}

/// Give the previous value read (`text`, escaped) to the secret `to`; lost
/// when no secret precedes it (never written).
fn attach_previous(secrets: &mut [SecretEntry], to: Option<usize>, text: &WipingString) {
    if let Some(entry) = to.and_then(|i| secrets.get_mut(i)) {
        entry.previous = Some(unescape_lines(text.as_str()));
    }
}

/// The text of the escaped lines `raw` (the lines between a secret's header
/// and its end, joined by `\n`), each line unescaped on its own as the
/// prompts reader does. `unescape_content` is not used: on a whole text
/// ending with `\n` it adds one.
///
/// The writer ends every non-empty text with exactly one line break before
/// the end marker, which the lines do not hold: the text is read back byte
/// for byte. Never longer than `raw`, so allocated once: no copy of the
/// value is left behind (issue #42).
fn unescape_lines(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for (i, line) in raw.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str(line.strip_prefix('\x00').unwrap_or(line));
    }
    out
}

/// Serialize secrets into the vault format.
/// (`payload::compose` writes the block with `write_block`.)
#[cfg(test)]
pub fn serialize(secrets: &[SecretEntry]) -> String {
    let mut out = WipingString::new();
    write_block(&mut out, secrets);
    out.into_string()
}

/// The vault block, appended to `out` (nothing for no secret). `out` grows
/// without leaving copies of the values (issue #42).
pub fn write_block(out: &mut WipingString, secrets: &[SecretEntry]) {
    if secrets.is_empty() {
        return;
    }

    out.push_str(VAULT_HEADER);
    out.push('\n');

    for secret in secrets {
        out.push_str(SECRET_PREFIX);
        out.push_str(&secret.name);
        out.push(':');
        out.push_str(&secret.category);
        out.push_str("]\n");
        write_escaped(out, &secret.value);
        if !secret.value.is_empty() && !secret.value.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(SECRET_END);
        out.push('\n');
        // History: nothing for a secret without one (the 2.2.0 block).
        if let Some(date) = secret.modified {
            out.push_str(SECRET_MODIFIED_PREFIX);
            out.push_str(&date.to_string());
            out.push_str("]\n");
        }
        if let Some(previous) = &secret.previous {
            out.push_str(SECRET_PREVIOUS_START);
            out.push('\n');
            write_escaped(out, previous);
            if !previous.is_empty() && !previous.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(SECRET_PREVIOUS_END);
            out.push('\n');
        }
    }

    out.push_str(VAULT_FOOTER);
}

/// Combine tab data and secrets into a single string (what
/// `payload::compose` writes, for the tests that build a payload block by
/// block).
#[cfg(test)]
pub fn combine(tab_data: &str, secrets: &[SecretEntry]) -> String {
    let vault_block = serialize(secrets);
    if vault_block.is_empty() {
        return tab_data.to_string();
    }
    if tab_data.is_empty() {
        return vault_block;
    }
    format!("{}\n{}", tab_data, vault_block)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::markers::unescape_content;

    #[test]
    fn custom_category_roundtrip() {
        let known = vec!["General".to_string(), "Perso".to_string()];
        let secrets = vec![SecretEntry::in_category("Gmail", "pw", "Perso")];
        let (parsed, rest) = parse_with_categories(&combine("note", &secrets), &known);
        assert_eq!(rest, "note");
        assert_eq!(parsed, secrets);
    }

    #[test]
    fn category_absent_from_list_keeps_legacy_reading() {
        // Name containing ':' written without category by old versions,
        // or a category the list does not know: unchanged legacy behaviour.
        let known = vec!["General".to_string()];
        let (parsed, _) = parse_with_categories("[LOCKNOTE_VAULT]\n[SECRET:user:pass]\nv\n[/SECRET]\n[/LOCKNOTE_VAULT]", &known);
        assert_eq!(parsed[0].name, "user:pass");
        assert_eq!(parsed[0].category, "General");
    }

    #[test]
    fn test_no_vault() {
        let (secrets, remaining) = parse("Just tab data here");
        assert!(secrets.is_empty());
        assert_eq!(remaining, "Just tab data here");
    }

    #[test]
    fn test_empty_input() {
        let (secrets, remaining) = parse("");
        assert!(secrets.is_empty());
        assert_eq!(remaining, "");
    }

    #[test]
    fn test_single_secret() {
        let input = "[LOCKNOTE_VAULT]\n[SECRET:Gmail:Email]\nmypassword123\n[/SECRET]\n[/LOCKNOTE_VAULT]";
        let (secrets, remaining) = parse(input);
        assert_eq!(secrets.len(), 1);
        assert_eq!(secrets[0].name, "Gmail");
        assert_eq!(secrets[0].value, "mypassword123");
        assert_eq!(secrets[0].category, "Email");
        assert_eq!(remaining, "");
    }

    #[test]
    fn test_multi_secrets() {
        let input = "[LOCKNOTE_VAULT]\n[SECRET:Gmail:Email]\npass1\n[/SECRET]\n[SECRET:AWS Key:Cloud]\nAKIA123\n[/SECRET]\n[/LOCKNOTE_VAULT]";
        let (secrets, _) = parse(input);
        assert_eq!(secrets.len(), 2);
        assert_eq!(secrets[0].name, "Gmail");
        assert_eq!(secrets[0].category, "Email");
        assert_eq!(secrets[1].name, "AWS Key");
        assert_eq!(secrets[1].category, "Cloud");
        assert_eq!(secrets[1].value, "AKIA123");
    }

    #[test]
    fn test_no_category_defaults_general() {
        let input = "[LOCKNOTE_VAULT]\n[SECRET:MySecret]\nvalue\n[/SECRET]\n[/LOCKNOTE_VAULT]";
        let (secrets, _) = parse(input);
        assert_eq!(secrets[0].category, "General");
    }

    #[test]
    fn test_roundtrip() {
        let secrets = vec![
            SecretEntry::new("Gmail", "password123", "Email"),
            SecretEntry::new("AWS", "AKIAIOSFODNN7EXAMPLE", "Cloud"),
            SecretEntry::new("Bitcoin", "xprv9s21ZrQH...", "Crypto"),
        ];
        let serialized = serialize(&secrets);
        let (parsed, remaining) = parse(&serialized);
        assert_eq!(remaining, "");
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0], secrets[0]);
        assert_eq!(parsed[1], secrets[1]);
        assert_eq!(parsed[2], secrets[2]);
    }

    #[test]
    fn test_multiline_values() {
        let secret = SecretEntry::new("SSH Key", "-----BEGIN RSA PRIVATE KEY-----\nMIIEpAIBAAKCAQEA\n-----END RSA PRIVATE KEY-----", "Passwords");
        let serialized = serialize(&[secret.clone()]);
        let (parsed, _) = parse(&serialized);
        assert_eq!(parsed[0].value, secret.value);
    }

    #[test]
    fn test_combine_with_tabs() {
        let tab_data = "[LOCKNOTE_TABS]\n[TAB:Note 1]\nHello\n[/LOCKNOTE_TABS]";
        let secrets = vec![SecretEntry::new("Test", "value", "General")];
        let combined = combine(tab_data, &secrets);

        assert!(combined.starts_with("[LOCKNOTE_TABS]"));
        assert!(combined.contains("[LOCKNOTE_VAULT]"));

        let (parsed_secrets, parsed_tabs) = parse(&combined);
        assert_eq!(parsed_secrets.len(), 1);
        assert_eq!(parsed_secrets[0].name, "Test");
        assert_eq!(parsed_tabs, tab_data);
    }

    #[test]
    fn test_combine_empty_secrets() {
        let tab_data = "tab content";
        let combined = combine(tab_data, &[]);
        assert_eq!(combined, "tab content");
    }

    #[test]
    fn test_combine_empty_tabs() {
        let secrets = vec![SecretEntry::new("Test", "val", "General")];
        let combined = combine("", &secrets);
        assert!(combined.starts_with("[LOCKNOTE_VAULT]"));
    }

    #[test]
    fn test_serialize_empty() {
        assert_eq!(serialize(&[]), "");
    }

    #[test]
    fn test_all_categories() {
        for cat in CATEGORIES {
            let secret = SecretEntry::new("Test", "value", cat);
            assert_eq!(secret.category, *cat);
        }
    }

    #[test]
    fn test_invalid_category_defaults_general() {
        let secret = SecretEntry::new("Test", "value", "InvalidCat");
        assert_eq!(secret.category, "General");
    }

    #[test]
    fn test_escaping_vault_markers_in_value() {
        let secret = SecretEntry::new("Test", "[SECRET:fake]\n[/SECRET]\n[LOCKNOTE_VAULT]", "General");
        let serialized = serialize(&[secret.clone()]);
        let (parsed, _) = parse(&serialized);
        assert_eq!(parsed[0].value, secret.value);
    }

    #[test]
    fn test_tab_data_before_vault() {
        let input = "Some tab data\nMore data\n[LOCKNOTE_VAULT]\n[SECRET:Key:General]\nval\n[/SECRET]\n[/LOCKNOTE_VAULT]";
        let (secrets, tab_data) = parse(input);
        assert_eq!(tab_data, "Some tab data\nMore data");
        assert_eq!(secrets.len(), 1);
        assert_eq!(secrets[0].name, "Key");
    }

    #[test]
    fn test_empty_name_and_value() {
        let secret = SecretEntry::new("", "", "General");
        assert_eq!(secret.name, "");
        assert_eq!(secret.value, "");
        let serialized = serialize(&[secret]);
        let (parsed, _) = parse(&serialized);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].name, "");
    }

    #[test]
    fn test_unicode_name_and_value() {
        let secret = SecretEntry::new("Clé secrète 🔑", "Café données 日本語", "General");
        let serialized = serialize(&[secret.clone()]);
        let (parsed, _) = parse(&serialized);
        assert_eq!(parsed[0].name, secret.name);
        assert_eq!(parsed[0].value, secret.value);
    }

    #[test]
    fn test_multiline_value() {
        let secret = SecretEntry::new("Multi", "line1\nline2\nline3", "General");
        let serialized = serialize(&[secret.clone()]);
        let (parsed, _) = parse(&serialized);
        assert_eq!(parsed[0].value, "line1\nline2\nline3");
    }

    #[test]
    fn test_parse_no_vault_returns_empty() {
        let input = "Just plain text, no vault";
        let (secrets, tab_data) = parse(input);
        assert!(secrets.is_empty());
        assert_eq!(tab_data, input);
    }

    #[test]
    fn test_multiple_secrets_roundtrip() {
        let secrets = vec![
            SecretEntry::new("A", "val_a", "Email"),
            SecretEntry::new("B", "val_b", "Finance"),
            SecretEntry::new("C", "val_c", "Cloud"),
        ];
        let serialized = serialize(&secrets);
        let (parsed, _) = parse(&serialized);
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0].name, "A");
        assert_eq!(parsed[1].category, "Finance");
        assert_eq!(parsed[2].value, "val_c");
    }

    #[test]
    fn test_colon_in_name() {
        let secret = SecretEntry::new("host:port", "8080", "General");
        let serialized = serialize(&[secret]);
        let (parsed, _) = parse(&serialized);
        assert_eq!(parsed[0].name, "host:port");
    }

    // ---- Value history (date of change + one previous value) ----

    /// Values that stress the block: multi-line, CRLF, Unicode, NUL, every
    /// reserved marker at the start of a line (the history markers too),
    /// empty, a lone line break.
    fn history_corpus() -> Vec<String> {
        let mut v: Vec<String> = [
            "",
            "plain",
            "line1\nline2\r\nline3",
            "Café 日本語 🔑",
            "nul \0 inside\n\0leading nul",
            "\n",
            "ends with break\n",
            "  indented\n\n\nlast",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        for m in crate::features::markers::RESERVED {
            v.push(format!("a\n{}\n  {}x\nb", m, m));
        }
        for m in ["[SECRET_MODIFIED:1]", "[SECRET_PREVIOUS]", "[/SECRET_PREVIOUS]", "[SECRET:x:General]", "[/SECRET]", "[/LOCKNOTE_VAULT]"] {
            v.push(m.to_string());
            v.push(format!("{}\nafter", m));
        }
        v
    }

    fn with(name: &str, value: &str, previous: Option<&str>, modified: Option<u64>) -> SecretEntry {
        SecretEntry::in_category(name, value, "General").with_history(previous.map(str::to_string), modified)
    }

    /// The previous value reads back exactly as a value with the same text
    /// does (same escaping, same final line break rule), and the date as
    /// written; the secrets around are untouched.
    #[test]
    fn history_roundtrips_through_the_vault_block() {
        for text in history_corpus() {
            let as_value = parse(&serialize(&[with("v", &text, None, None)])).0.remove(0).value.clone();
            let secrets = vec![
                with("before", "b", None, Some(1)),
                with("k", "current\n[SECRET_PREVIOUS]", Some(&text), Some(1_764_328_000)),
                with("after", &text, Some("old after"), None),
                with("last", "z", None, None),
            ];
            let (parsed, rest) = parse(&combine("tabs", &secrets));
            assert_eq!(rest, "tabs");
            assert_eq!(parsed.len(), 4, "{:?}", text);
            assert_eq!(parsed[0], secrets[0]);
            assert_eq!(parsed[1].value, "current\n[SECRET_PREVIOUS]");
            assert_eq!(parsed[1].previous.as_deref(), Some(as_value.as_str()), "{:?}", text);
            assert_eq!(parsed[1].modified, Some(1_764_328_000));
            assert_eq!(parsed[2].value, as_value);
            assert_eq!(parsed[2].previous.as_deref(), Some("old after"));
            assert_eq!(parsed[2].modified, None);
            assert_eq!(parsed[3], secrets[3]);
        }
    }

    /// The block as written: the history follows the `[/SECRET]` of its
    /// secret; nothing is written for a secret without history (the vault
    /// block of 2.2.0, byte for byte).
    #[test]
    fn history_is_written_after_its_secret() {
        let secrets = vec![
            with("a", "v1", Some("v0\n[/SECRET_PREVIOUS]"), Some(1_764_328_000)),
            with("b", "w", None, Some(5)),
            with("c", "x", Some(""), None),
            with("d", "y", None, None),
        ];
        assert_eq!(
            serialize(&secrets),
            "[LOCKNOTE_VAULT]\n\
             [SECRET:a:General]\nv1\n[/SECRET]\n[SECRET_MODIFIED:1764328000]\n[SECRET_PREVIOUS]\nv0\n\0[/SECRET_PREVIOUS]\n[/SECRET_PREVIOUS]\n\
             [SECRET:b:General]\nw\n[/SECRET]\n[SECRET_MODIFIED:5]\n\
             [SECRET:c:General]\nx\n[/SECRET]\n[SECRET_PREVIOUS]\n[/SECRET_PREVIOUS]\n\
             [SECRET:d:General]\ny\n[/SECRET]\n\
             [/LOCKNOTE_VAULT]"
        );
        let plain = vec![SecretEntry::new("g", "p", "Email")];
        assert_eq!(serialize(&plain), "[LOCKNOTE_VAULT]\n[SECRET:g:Email]\np\n[/SECRET]\n[/LOCKNOTE_VAULT]");
        assert_eq!(parse(&serialize(&secrets)).0, secrets);
    }

    /// A value and a previous value read back byte for byte: line breaks
    /// ending them and empty lines opening them included, between other
    /// secrets.
    #[test]
    fn values_read_back_exactly() {
        let mut corpus = history_corpus();
        for t in ["a\n", "a\n\n", "\n\n", "\na", "\n\na", "\na\n", "a\r\n", "\r\n", "a\r", "\r", " \n", "a\n ", "\n\0[SECRET:x]\n"] {
            corpus.push(t.to_string());
        }
        let mut bad = Vec::new();
        for text in &corpus {
            let secrets = vec![with("before", "b", None, None), with("v", text, Some(text), Some(1)), with("after", text, None, None)];
            let (parsed, rest) = parse(&combine("tabs", &secrets));
            if parsed != secrets || rest != "tabs" {
                bad.push(format!("{:?} -> {:?}", text, parsed));
            }
        }
        assert!(bad.is_empty(), "\n{}", bad.join("\n"));
    }

    /// A name holding `]`, `[` or `:` reads back with its category (the
    /// category follows the last `:` and ends at the last `]`).
    #[test]
    fn a_name_holding_brackets_reads_back() {
        let known = vec!["General".to_string(), "Travail".to_string()];
        let secrets: Vec<SecretEntry> = ["a]b", "[x]", "]", "a:b]c", "[SECRET:y]", "a]b:General"]
            .iter()
            .map(|n| SecretEntry::in_category(n, "v", "Travail"))
            .collect();
        let (parsed, rest) = parse_with_categories(&combine("note", &secrets), &known);
        assert_eq!(rest, "note");
        assert_eq!(parsed, secrets);
    }

    /// A vault written by 2.2.0 or older: no date ("unknown"), no previous.
    #[test]
    fn old_vault_has_no_history() {
        let (parsed, _) = parse("[LOCKNOTE_VAULT]\n[SECRET:Gmail:Email]\npw\n[/SECRET]\n[SECRET:x]\nunclosed");
        assert_eq!(parsed.len(), 2);
        assert!(parsed.iter().all(|s| s.previous.is_none() && s.modified.is_none()));
    }

    /// 2.2.0 did not reserve the history markers: a value it wrote may hold
    /// them unescaped. Inside a secret they are value text.
    #[test]
    fn history_markers_inside_a_value_written_by_2_2_0_are_text() {
        let old = "[LOCKNOTE_VAULT]\n[SECRET:k:Email]\na\n[SECRET_MODIFIED:9]\n[SECRET_PREVIOUS]\nb\n[/SECRET_PREVIOUS]\n[/SECRET]\n[/LOCKNOTE_VAULT]";
        let (parsed, _) = parse(old);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].value, "a\n[SECRET_MODIFIED:9]\n[SECRET_PREVIOUS]\nb\n[/SECRET_PREVIOUS]");
        assert_eq!((parsed[0].previous.as_deref(), parsed[0].modified), (None, None));
    }

    /// History lines with no secret right before them (never written) are
    /// ignored, as 2.2.0 ignores any line between secrets; an unreadable
    /// date is unknown; a later secret never inherits a history.
    #[test]
    fn stray_or_unreadable_history_is_ignored() {
        let text = "[LOCKNOTE_VAULT]\n[SECRET_MODIFIED:7]\n[SECRET_PREVIOUS]\nlost\n[/SECRET_PREVIOUS]\n\
                    [SECRET:a:General]\nv\n[/SECRET]\n[SECRET_MODIFIED:soon]\n\
                    [SECRET:b:General]\nw\n[/SECRET]\n[SECRET_MODIFIED:-3]\n[SECRET_MODIFIED:99999999999999999999999]\n\
                    [SECRET:c:General]\nx\n[/SECRET]\n[/LOCKNOTE_VAULT]";
        let (parsed, _) = parse(text);
        assert_eq!(parsed, vec![with("a", "v", None, None), with("b", "w", None, None), with("c", "x", None, None)]);
    }

    /// A previous value without its end marker (damaged block) keeps what
    /// was read, like an unclosed secret; the next secret is still read.
    #[test]
    fn unterminated_previous_keeps_what_was_read() {
        let text = "[LOCKNOTE_VAULT]\n[SECRET:a:General]\nv\n[/SECRET]\n[SECRET_PREVIOUS]\nold\n[SECRET:b:General]\nw\n[/SECRET]\n[/LOCKNOTE_VAULT]";
        let (parsed, _) = parse(text);
        assert_eq!(parsed, vec![with("a", "v", Some("old"), None), with("b", "w", None, None)]);
        let cut = "[LOCKNOTE_VAULT]\n[SECRET:a:General]\nv\n[/SECRET]\n[SECRET_PREVIOUS]\nold\n[/LOCKNOTE_VAULT]";
        assert_eq!(parse(cut).0, vec![with("a", "v", Some("old"), None)]);
    }

    /// A previous value over the 1 MiB bound of a value stops reading the
    /// vault like an oversized value: the secrets before it are kept, the
    /// oversized previous value and what follows are not. At the bound
    /// exactly, it is read.
    #[test]
    fn previous_over_the_bound_stops_reading() {
        let block = |previous: &str| {
            format!(
                "[LOCKNOTE_VAULT]\n[SECRET:a:General]\nv\n[/SECRET]\n[SECRET_MODIFIED:5]\n[SECRET_PREVIOUS]\n{}\n[/SECRET_PREVIOUS]\n\
                 [SECRET:b:General]\nw\n[/SECRET]\n[/LOCKNOTE_VAULT]",
                previous
            )
        };
        let at_bound = "p".repeat(MAX_SECRET_VALUE);
        assert_eq!(
            parse(&block(&at_bound)).0,
            vec![with("a", "v", Some(&at_bound), Some(5)), with("b", "w", None, None)]
        );
        let over = "p".repeat(MAX_SECRET_VALUE + 1);
        assert_eq!(parse(&block(&over)).0, vec![with("a", "v", None, Some(5))]);
        // Over the bound across several lines too.
        let lines = format!("{}\n{}", "p".repeat(MAX_SECRET_VALUE / 2), "q".repeat(MAX_SECRET_VALUE / 2));
        assert_eq!(parse(&block(&lines)).0, vec![with("a", "v", None, Some(5))]);
    }

    /// `strip_trailing_newline` of 2.2.0 (one trailing `\n` and the `\r`
    /// before it removed), for the frozen reader below.
    fn strip_trailing_newline(s: &str) -> &str {
        match s.strip_suffix('\n') {
            Some(rest) => rest.strip_suffix('\r').unwrap_or(rest),
            None => s,
        }
    }

    /// The vault reader of LockNote 2.2.0, frozen (copied from
    /// `parse_inner` at release 2.2.0, a1eb7c7): what a downgrade reads.
    fn parse_like_2_2_0(input: &str) -> Vec<(String, String, String)> {
        let known = |c: &str| CATEGORIES.contains(&c);
        let Some(vault_start) = header_line(input) else { return Vec::new() };
        let block = &input[vault_start + VAULT_HEADER.len()..];
        let mut out = Vec::new();
        let mut current_name: Option<String> = None;
        let mut current_category = String::new();
        let mut current_value = String::new();
        for line in block.split('\n') {
            let trimmed = line.trim_start();
            if trimmed == VAULT_FOOTER {
                break;
            }
            if trimmed.starts_with(SECRET_PREFIX) && !line.starts_with('\x00') {
                if let Some(end) = trimmed.find(']') {
                    let inner = &trimmed[SECRET_PREFIX.len()..end];
                    if let Some(name) = current_name.take() {
                        out.push((name, unescape_content(strip_trailing_newline(&current_value)), current_category.clone()));
                        current_value.clear();
                    }
                    match inner.rfind(':') {
                        Some(c) if known(&inner[c + 1..]) => {
                            current_name = Some(inner[..c].to_string());
                            current_category = inner[c + 1..].to_string();
                        }
                        _ => {
                            current_name = Some(inner.to_string());
                            current_category = "General".to_string();
                        }
                    }
                    continue;
                }
            }
            if trimmed == SECRET_END {
                let Some(name) = current_name.take() else { continue };
                out.push((name, unescape_content(strip_trailing_newline(&current_value)), current_category.clone()));
                current_value.clear();
                current_category.clear();
                continue;
            }
            if current_name.is_some() {
                if !current_value.is_empty() {
                    current_value.push('\n');
                }
                current_value.push_str(line);
            }
        }
        if let Some(name) = current_name.take() {
            out.push((name, unescape_content(strip_trailing_newline(&current_value)), current_category));
        }
        out
    }

    /// Downgrade to 2.2.0: it reads every secret (name, value, category)
    /// as it reads the same vault without history, whatever the history
    /// holds, and ignores the history lines (they sit between secrets, where
    /// 2.2.0 reads nothing). A save by 2.2.0 then drops the dates and
    /// previous values; like every version before 2.5, it also drops a line
    /// break ending a value and the empty lines opening it.
    #[test]
    fn reader_2_2_0_keeps_every_secret_and_ignores_the_history() {
        for text in history_corpus() {
            let secrets = vec![
                SecretEntry::new("a", &text, "Email").with_history(Some(text.clone()), Some(1_764_328_000)),
                SecretEntry::new("b", "w", "Cloud").with_history(Some(format!("{}\n[SECRET:evil:Email]\nx", text)), None),
                SecretEntry::new("c", "x", "General"),
            ];
            let written = serialize(&secrets);
            let expected = parse_like_2_2_0(&serialize(
                &secrets.iter().map(|s| SecretEntry::in_category(&s.name, &s.value, &s.category)).collect::<Vec<_>>(),
            ));
            assert_eq!(expected.len(), 3, "{:?}", text);
            assert_eq!(parse_like_2_2_0(&written), expected, "{:?}", text);
        }
    }

    // ---- What changes the history ----

    #[test]
    fn a_new_value_moves_the_old_one_to_previous_and_dates_it() {
        let s = with("k", "old", Some("older"), Some(100));
        let e = s.edited("k", "new", "General", Some(200));
        assert_eq!(e, with("k", "new", Some("old"), Some(200)));
        // Clock unreadable: the date becomes unknown, never the old one.
        assert_eq!(s.edited("k", "new", "General", None), with("k", "new", Some("old"), None));
        // A secret that had no history gets one.
        assert_eq!(with("k", "a", None, None).edited("k", "b", "General", Some(9)), with("k", "b", Some("a"), Some(9)));
    }

    #[test]
    fn renaming_or_moving_alone_keeps_the_history() {
        let s = SecretEntry::in_category("k", "same", "Work").with_history(Some("p".into()), Some(100));
        let e = s.edited("renamed", "same", "Home", Some(200));
        assert_eq!(e, SecretEntry::in_category("renamed", "same", "Home").with_history(Some("p".into()), Some(100)));
        let none = SecretEntry::in_category("k", "same", "Work");
        assert_eq!(none.edited("k", "same", "Work", Some(200)), none);
    }

    #[test]
    fn restore_swaps_value_and_previous_and_dates_it() {
        let s = with("k", "new", Some("old"), Some(100));
        assert_eq!(s.restored(Some(300)), Some(with("k", "old", Some("new"), Some(300))));
        assert_eq!(s.restored(None), Some(with("k", "old", Some("new"), None)));
        assert_eq!(with("k", "v", None, Some(1)).restored(Some(2)), None);
    }

    #[test]
    fn clearing_the_previous_value_keeps_value_and_date() {
        let s = with("k", "v", Some("old"), Some(100));
        assert_eq!(s.without_previous(), with("k", "v", None, Some(100)));
    }

    /// The previous value is wiped with the entry (lock, delete, backup wipe).
    #[test]
    fn previous_value_is_zeroized() {
        let mut s = with("k", "v", Some("old secret"), Some(1));
        zeroize::Zeroize::zeroize(&mut s);
        assert_eq!(s.previous, None);
        assert!(s.value.is_empty());
        assert_eq!(s.modified, Some(1), "the date is not a secret");
    }

    // Regression test for 6859d13: "Fix vault secrets lost on reload after manual save".
    // Write order is tabs → snapshots → vault, so [VAULT] sits AFTER [HISTORY].
    // Read order must be vault BEFORE snapshots: vault::parse() splits on its own header
    // and returns everything before it as remaining. If snapshots::parse ran first, it
    // would strip [HISTORY] but also discard the [VAULT] block that follows it.
    #[test]
    fn test_regression_vault_survives_after_snapshots_block() {
        use crate::features::snapshots::{self, Snapshot};

        let tab_data = "Some note content\nwith multiple lines";
        let snaps = vec![
            Snapshot::new(1_700_000_000, "old version 1"),
            Snapshot::new(1_700_000_100, "old version 2"),
        ];
        let secrets = vec![
            SecretEntry::new("Gmail", "pass1", "Email"),
            SecretEntry::new("AWS", "AKIA123", "Cloud"),
        ];

        // Write order: tabs → snapshots → vault (matches editor.rs:3796-3808)
        let payload = snapshots::combine(tab_data, &snaps);
        let payload = combine(&payload, &secrets);

        // Read in correct order: vault FIRST, then snapshots
        let (parsed_secrets, remaining) = parse(&payload);
        let (parsed_snaps, remaining) = snapshots::parse(&remaining);

        assert_eq!(parsed_secrets.len(), 2, "vault secrets must survive snapshots block");
        assert_eq!(parsed_secrets[0].name, "Gmail");
        assert_eq!(parsed_secrets[1].value, "AKIA123");
        assert_eq!(parsed_snaps.len(), 2);
        assert_eq!(parsed_snaps[0].content, "old version 1");
        assert_eq!(remaining, tab_data);
    }

    // The wrong order (snapshots before vault) is what caused the bug: it silently
    // dropped the vault block. This test documents that failure mode so the fix
    // stays honest.
    #[test]
    fn test_regression_wrong_order_loses_vault() {
        use crate::features::snapshots::{self, Snapshot};

        let tab_data = "tab";
        let snaps = vec![Snapshot::new(1_700_000_000, "v1")];
        let secrets = vec![SecretEntry::new("Key", "secret", "General")];

        let payload = snapshots::combine(tab_data, &snaps);
        let payload = combine(&payload, &secrets);

        // Wrong read order: snapshots first — the [VAULT] block trailing [/HISTORY]
        // is discarded because snapshots::parse returns only content BEFORE its header.
        let (_parsed_snaps, remaining) = snapshots::parse(&payload);
        let (parsed_secrets, _) = parse(&remaining);

        assert!(parsed_secrets.is_empty(), "wrong order must drop vault — proves bug existed");
    }

    // The value ceiling is on the value as read, not on its escaped form
    // (refuter of issue 058): a line starting with `\x00` is written with one
    // more `\x00`, so a value made of such lines grows by up to half on disk.
    #[test]
    fn value_of_nul_lines_under_the_limit_keeps_the_vault() {
        let mut big = "\x00\n".repeat(349_999);
        big.push_str("\x00x");
        assert!(big.len() < MAX_SECRET_VALUE);
        let secrets = vec![SecretEntry::new("big", &big, "General"), SecretEntry::new("after", "keep", "General")];
        let (parsed, rest) = parse(&serialize(&secrets));
        assert_eq!(rest, "");
        let names: Vec<&str> = parsed.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["big", "after"]);
        assert!(parsed == secrets, "values changed");
    }

    #[test]
    fn value_of_nul_lines_at_the_exact_limit_is_read() {
        let mut big = "\x00\n".repeat(MAX_SECRET_VALUE / 2 - 1);
        big.push_str("\x00x");
        assert_eq!(big.len(), MAX_SECRET_VALUE);
        let secrets = vec![SecretEntry::new("big", &big, "General"), SecretEntry::new("after", "keep", "General")];
        let (parsed, _) = parse(&serialize(&secrets));
        let names: Vec<&str> = parsed.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["big", "after"]);
        assert!(parsed == secrets, "values changed");
    }

    #[test]
    fn unterminated_value_over_the_limit_is_still_dropped() {
        // Plain lines: the defensive bound of a `[SECRET:…]` without its end
        // is unchanged.
        let mut input = String::from("[LOCKNOTE_VAULT]\n[SECRET:a]\nkeep\n[/SECRET]\n[SECRET:b]\n");
        input.push_str(&"y\n".repeat(MAX_SECRET_VALUE / 2 + 1));
        let (parsed, _) = parse(&input);
        assert_eq!(parsed, vec![SecretEntry::new("a", "keep", "General")]);

        // Escaped NUL lines: the value as read is over the limit too.
        let mut input = String::from("[LOCKNOTE_VAULT]\n[SECRET:a]\nkeep\n[/SECRET]\n[SECRET:b]\n");
        input.push_str(&"\x00\x00\n".repeat(MAX_SECRET_VALUE / 2 + 1));
        let (parsed, _) = parse(&input);
        assert_eq!(parsed, vec![SecretEntry::new("a", "keep", "General")]);
    }

    #[test]
    fn nul_line_count_restarts_with_each_secret() {
        // A secret of escaped lines, then an unterminated plain one just over
        // the limit: the count of the first must not shrink the second.
        let mut first = "\x00\n".repeat(1000);
        first.push('\x00');
        let mut input = serialize(&[SecretEntry::new("a", &first, "General")]);
        input.truncate(input.rfind("[/LOCKNOTE_VAULT]").unwrap());
        input.push_str("[SECRET:b]\n");
        input.push_str(&"y".repeat(MAX_SECRET_VALUE + 1));
        input.push('\n');
        let (parsed, _) = parse(&input);
        let names: Vec<&str> = parsed.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["a"]);
        assert!(parsed[0].value == first, "first value changed");
    }

    #[test]
    fn nul_line_count_restarts_when_a_secret_follows_an_unclosed_one() {
        // An unterminated secret of escaped lines, then a new `[SECRET:…]`:
        // its count must not carry over to the next values.
        let mut input = String::from("[LOCKNOTE_VAULT]\n[SECRET:a]\n");
        input.push_str(&"\x00\x00\n".repeat(1000));
        input.push_str("[SECRET:b]\ny\n[/SECRET]\n[SECRET:c]\n");
        input.push_str(&"y".repeat(MAX_SECRET_VALUE - 10));
        input.push_str("\n[/SECRET]\n[/LOCKNOTE_VAULT]");
        let (parsed, _) = parse(&input);
        let names: Vec<&str> = parsed.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["a", "b", "c"]);
        let mut first = "\x00\n".repeat(999);
        first.push('\x00');
        assert_eq!(parsed[0].value, first);
        assert_eq!(parsed[1].value, "y");
    }

    // The previous value (vault history) is written like a value, so a line
    // starting with `\x00` is escaped there too (issue 058) and its ceiling
    // is on the text as read: a previous value under 1 MiB made of such
    // lines keeps the secrets after it.
    #[test]
    fn previous_value_keeps_lines_starting_with_nul() {
        let text = "a\n\x00b\n\x00\x00c\n\x00[/SECRET_PREVIOUS]\n\x00[SECRET:x]\n\x00";
        let secrets = vec![with("k", "now", Some(text), Some(7)), with("after", "keep", None, None)];
        let (parsed, rest) = parse(&serialize(&secrets));
        assert_eq!(rest, "");
        assert_eq!(parsed, secrets);
    }

    #[test]
    fn previous_value_of_nul_lines_under_the_limit_keeps_the_vault() {
        let mut big = "\x00\n".repeat(MAX_SECRET_VALUE / 2 - 1);
        big.push_str("\x00x");
        assert_eq!(big.len(), MAX_SECRET_VALUE);
        let secrets = vec![with("big", "now", Some(&big), Some(7)), with("after", "keep", Some("old"), None)];
        let (parsed, _) = parse(&serialize(&secrets));
        let names: Vec<&str> = parsed.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["big", "after"]);
        assert!(parsed == secrets, "values changed");
    }

    #[test]
    fn previous_value_over_the_limit_still_stops_reading() {
        let mut input = String::from("[LOCKNOTE_VAULT]\n[SECRET:a]\nkeep\n[/SECRET]\n[SECRET_PREVIOUS]\n");
        input.push_str(&"\x00\x00\n".repeat(MAX_SECRET_VALUE / 2 + 1));
        input.push_str("[/SECRET_PREVIOUS]\n[SECRET:b]\nlost\n[/SECRET]\n[/LOCKNOTE_VAULT]\n");
        let (parsed, _) = parse(&input);
        assert_eq!(parsed, vec![SecretEntry::new("a", "keep", "General")]);
    }
}
