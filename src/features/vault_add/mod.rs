// Adding a secret from the command line (docs/SPEC.md §10f): the rules on
// the category and on duplicates, and the change of a decrypted note used
// by the command mode of `LockNote.exe`. Pure; the comparison of names is
// passed in (`vault_panel::same_category_name` in the application).

use crate::features::cli::protocol::Status;
use crate::features::cli::NameError;
use crate::features::vault::categories::SameName;
use crate::features::vault::SecretEntry;
use crate::features::i18n::get;
use crate::settings::Settings;
use zeroize::Zeroizing;

/// Why a secret is not added.
#[derive(Debug, Clone, PartialEq)]
pub enum Refusal {
    Name(NameError),
    UnknownCategory,
    Duplicate,
    /// The note still holds a history block written before the safety
    /// backups: only the application handles it.
    LegacySnapshots,
    /// The comparison of names failed (Windows call): never taken as a match
    /// nor as a difference.
    Compare(String),
    /// The generator refused the note's options.
    Generate(String),
}

impl Refusal {
    pub fn status(&self) -> Status {
        match self {
            Refusal::Name(_) => Status::InvalidName,
            Refusal::UnknownCategory => Status::UnknownCategory,
            Refusal::Duplicate => Status::Duplicate,
            Refusal::LegacySnapshots => Status::LegacySnapshots,
            Refusal::Compare(_) | Refusal::Generate(_) => Status::Failed,
        }
    }

    /// Message for the answer, in the current language. The detail of a
    /// failed Windows call or of the generator is not shown: the caller logs
    /// `log_detail`.
    pub fn message(&self, name: &str, category: &str) -> String {
        let text = match self {
            Refusal::Name(e) => return e.message(),
            Refusal::UnknownCategory => get("cli.refused.unknown_category"),
            Refusal::Duplicate => get("cli.refused.duplicate"),
            Refusal::LegacySnapshots => get("cli.refused.legacy_snapshots"),
            Refusal::Compare(_) => get("cli.refused.compare"),
            Refusal::Generate(_) => get("cli.refused.generate"),
        };
        text.replace("{name}", name).replace("{category}", category)
    }
}

impl Refusal {
    /// The line to log: the status, and the detail of a failed comparison
    /// or generation (never a name, a category or a value).
    pub fn log_detail(&self) -> String {
        match self {
            Refusal::Compare(d) | Refusal::Generate(d) => format!("reason={} detail={}", self.status().as_str(), d),
            _ => format!("reason={}", self.status().as_str()),
        }
    }
}

/// A note with the secret added: the text to compress, seal and write, and
/// the name and category as stored (trimmed, the note's spelling).
pub struct Added {
    pub text: Zeroizing<String>,
    pub name: String,
    pub category: String,
}

fn compare(same: SameName, a: &str, b: &str) -> Result<bool, Refusal> {
    same(a, b).map_err(|e| Refusal::Compare(format!("{:?}", e)))
}

/// The trimmed name and the category as the note spells it, once every
/// rule passed on `secrets` as they are: name syntax (`cli::check_name`),
/// a category of `categories` (ignoring case and accents with `same`),
/// no secret of that category with the same name (same comparison).
pub fn check_new(
    secrets: &[SecretEntry],
    categories: &[String],
    name: &str,
    category: &str,
    same: SameName,
) -> Result<(String, String), Refusal> {
    let name = crate::features::cli::check_name(name).map_err(Refusal::Name)?;
    let wanted = category.trim();
    let mut found = None;
    for c in categories {
        if compare(same, c, wanted)? {
            found = Some(c.clone());
            break;
        }
    }
    let category = found.ok_or(Refusal::UnknownCategory)?;
    for s in secrets.iter().filter(|s| s.category == category) {
        if compare(same, &s.name, &name)? {
            return Err(Refusal::Duplicate);
        }
    }
    Ok((name, category))
}

/// A value drawn with the note's generator options.
pub fn generate_value(settings: &Settings) -> Result<Zeroizing<String>, Refusal> {
    crate::features::passgen::generate(&settings.passgen).map_err(|e| Refusal::Generate(format!("{:?}", e)))
}

/// `note_text` (after `Settings::parse`) with the secret added, serialized
/// with `settings` (`Added`). The value is
/// asked for (`value`) only once every rule passed. Everything else of the
/// note is written back as it was read (`parse_payload` then `compose`, the
/// path of a save); a note still holding a legacy history block is refused.
pub fn add_to_note<F>(
    settings: &Settings,
    note_text: &str,
    name: &str,
    category: &str,
    value: F,
    now: Option<u64>,
    same: SameName,
) -> Result<Added, Refusal>
where
    F: FnOnce(&Settings) -> Result<Zeroizing<String>, Refusal>,
{
    let categories = crate::features::vault::categories::effective(&settings.vault_categories);
    let mut parsed = crate::features::payload::parse_payload(note_text, &categories);
    if !parsed.snapshots.is_empty() {
        return Err(Refusal::LegacySnapshots);
    }
    let (name, category) = check_new(&parsed.secrets, &categories, name, category, same)?;
    let value = value(settings)?;
    parsed.secrets.push(SecretEntry::in_category(&name, &value, &category).with_history(None, now));
    drop(value);
    let state = parsed.session.take().unwrap_or_default();
    let tabs = Zeroizing::new(std::mem::take(&mut parsed.tabs));
    let text = Zeroizing::new(crate::features::payload::compose(&tabs, &parsed.prompts, &parsed.secrets, &parsed.attachments, &state));
    Ok(Added { text: Zeroizing::new(settings.serialize(&text)), name, category })
}

#[cfg(test)]
mod tests;
