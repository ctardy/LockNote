// Vault audit (Tools > Vault Audit...): which secrets share a value and
// which values are weak, checked on this computer only (no network, no new
// dependency).
//
// The report holds the index, name and category of each secret flagged,
// never a value. Duplicates are found by comparing the values in place
// (indexes sorted by the borrowed value): no copy of a value, not even a
// digest, is made. The working copies the weak rules make of a value (its
// characters, its lower-case form) are held in `Zeroizing`.
//
// Rules (SPEC "Vault audit"):
// - not checked for strength (listed apart, "not a password"): an empty
//   value, a value on several lines, an SSH key (OpenSSH/PEM private key,
//   public key line) or an otpauth:// link, whatever its category, and any
//   value of the category `SSH Keys` (where Tools > SSH Keys stores keys);
// - weak: fewer than 12 characters; one kind of character only (lower
//   case, upper case, digits, other); the whole value a sequence (abc, 321)
//   or a repetition (aaaa, abab); a password of the short list below, alone
//   or followed by digits and symbols ("Password123!");
// - duplicate: the same value, exactly (case and spaces count), as at least
//   one other secret, empty values excepted. Values not checked for strength
//   are still compared: the same key stored twice is reported;
// - old: a password (checked for strength) whose value last changed more
//   than a year ago (`OLD_AFTER_SECS`), from the date of change kept with
//   each secret. A secret without a date (written before dates were kept)
//   or a clock that cannot be read flags nothing: no age is guessed.

use super::SecretEntry;
use zeroize::Zeroizing;

/// Values shorter than this (in characters) are weak.
pub const MIN_LENGTH: usize = 12;

/// A password whose value is older than this (365 days, in seconds) is
/// listed as unchanged for more than a year.
pub const OLD_AFTER_SECS: u64 = 365 * 24 * 60 * 60;

/// The short built-in list of very common passwords (lower case). Small on
/// purpose: it catches the obvious, it is not a dictionary.
pub const COMMON: &[&str] = &[
    "password", "passw0rd", "motdepasse", "passwort", "contrasena", "contraseña", "qwerty", "azerty", "qwertz",
    "qwertyuiop", "azertyuiop", "123456", "1234567890", "111111", "000000", "abc123", "letmein", "welcome",
    "admin", "administrator", "root", "iloveyou", "monkey", "dragon", "football", "sunshine", "princess",
    "master", "shadow", "secret", "changeme", "bonjour", "soleil", "hallo", "test",
];

/// Why a value is weak.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeakReason {
    TooShort,
    OneClass,
    Sequence,
    Repetition,
    Common,
}

/// Why a value is not checked for strength.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Skip {
    Empty,
    MultiLine,
    SshKey,
    OtpAuth,
}

/// A secret of the report: where it is and what it is called, no value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub index: usize,
    pub name: String,
    pub category: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Weak {
    pub item: Item,
    pub reasons: Vec<WeakReason>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    pub item: Item,
    pub why: Skip,
}

/// A password unchanged for more than `OLD_AFTER_SECS`: its age in whole
/// days (its date of change is shown by the vault panel).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Old {
    pub item: Item,
    pub days: u64,
}

/// What the audit found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// Number of secrets in the vault.
    pub total: usize,
    /// Groups of secrets with the same value (2 or more each), ordered by
    /// their first index, each group by index.
    pub duplicates: Vec<Vec<Item>>,
    /// Weak values, by index.
    pub weak: Vec<Weak>,
    /// Values not checked for strength, by index.
    pub skipped: Vec<Skipped>,
    /// Passwords unchanged for more than a year, by index.
    pub old: Vec<Old>,
}

impl Report {
    /// Number of secrets in a duplicate group.
    pub fn duplicate_count(&self) -> usize {
        self.duplicates.iter().map(Vec::len).sum()
    }
}

/// `audit_at` without a clock: nothing is listed as old.
#[cfg(test)]
pub fn audit(secrets: &[SecretEntry]) -> Report {
    audit_at(secrets, None)
}

/// The age in whole days of a value changed at `modified`, when it is
/// older than a year at `now`. Unknown either way (no date kept, clock
/// unreadable): not old. A date in the future (clock moved back): not old.
pub fn is_old(modified: Option<u64>, now: Option<u64>) -> Option<u64> {
    let (m, n) = (modified?, now?);
    let age = n.checked_sub(m)?;
    (age > OLD_AFTER_SECS).then_some(age / 86_400)
}

/// Audit the vault at `now` (Unix seconds UTC, `None`: clock unreadable).
/// No log here: the flow (`vault_audit_ops`) logs the counts, never a name
/// or a value.
pub fn audit_at(secrets: &[SecretEntry], now: Option<u64>) -> Report {
    let item = |i: usize| Item { index: i, name: secrets[i].name.clone(), category: secrets[i].category.clone() };

    // Duplicates: indexes of the non-empty values, sorted by the borrowed
    // value (stable: equal values keep their index order), then runs.
    let mut order: Vec<usize> = (0..secrets.len()).filter(|&i| !secrets[i].value.is_empty()).collect();
    order.sort_by(|&a, &b| secrets[a].value.cmp(&secrets[b].value));
    let mut duplicates: Vec<Vec<Item>> = Vec::new();
    let mut start = 0;
    while start < order.len() {
        let mut end = start + 1;
        while end < order.len() && secrets[order[end]].value == secrets[order[start]].value {
            end += 1;
        }
        if end - start > 1 {
            duplicates.push(order[start..end].iter().map(|&i| item(i)).collect());
        }
        start = end;
    }
    duplicates.sort_by_key(|g| g[0].index);

    let mut weak = Vec::new();
    let mut skipped = Vec::new();
    let mut old = Vec::new();
    for (i, entry) in secrets.iter().enumerate() {
        if let Some(why) = not_a_password(&entry.value, &entry.category) {
            skipped.push(Skipped { item: item(i), why });
            continue;
        }
        let reasons = weak_reasons(&entry.value);
        if !reasons.is_empty() {
            weak.push(Weak { item: item(i), reasons });
        }
        if let Some(days) = is_old(entry.modified, now) {
            old.push(Old { item: item(i), days });
        }
    }
    Report { total: secrets.len(), duplicates, weak, skipped, old }
}

/// Why `value` is not a password to check, if it is not one.
pub fn not_a_password(value: &str, category: &str) -> Option<Skip> {
    if value.is_empty() {
        return Some(Skip::Empty);
    }
    if value.contains(['\n', '\r']) {
        return Some(Skip::MultiLine);
    }
    const SSH_PUBLIC: &[&str] = &["ssh-ed25519 ", "ssh-rsa ", "ssh-dss ", "ecdsa-sha2-", "sk-ssh-ed25519@", "sk-ecdsa-sha2-"];
    let is_private_key = value.starts_with("-----BEGIN ") && value.contains("PRIVATE KEY-----");
    if is_private_key || SSH_PUBLIC.iter().any(|p| value.starts_with(p)) || category == crate::features::ssh_keys::VAULT_CATEGORY {
        return Some(Skip::SshKey);
    }
    if value.get(..10).is_some_and(|head| head.eq_ignore_ascii_case("otpauth://")) {
        return Some(Skip::OtpAuth);
    }
    None
}

/// The weak rules `value` breaks, in the order of `WeakReason` (empty:
/// none).
pub fn weak_reasons(value: &str) -> Vec<WeakReason> {
    let chars = working_chars(value);
    let mut reasons = Vec::new();
    if chars.len() < MIN_LENGTH {
        reasons.push(WeakReason::TooShort);
    }
    if !chars.is_empty() && kinds(&chars) == 1 {
        reasons.push(WeakReason::OneClass);
    }
    if is_sequence(&chars) {
        reasons.push(WeakReason::Sequence);
    }
    if is_repetition(&chars) {
        reasons.push(WeakReason::Repetition);
    }
    if is_common(value) {
        reasons.push(WeakReason::Common);
    }
    reasons
}

/// The characters of `value`, wiped on drop. The buffer is allocated once
/// at its final size: a buffer that grows leaves its old copy, unwiped, in
/// freed memory.
fn working_chars(value: &str) -> Zeroizing<Vec<char>> {
    let mut chars = Zeroizing::new(Vec::with_capacity(value.chars().count()));
    chars.extend(value.chars());
    chars
}

/// `value` in lower case, character by character, wiped on drop. Allocated
/// once at its final size, like `working_chars` (a lower case form can be
/// longer than the value: "İ" gives "i̇").
fn working_lower(value: &str) -> Zeroizing<String> {
    let size = value.chars().flat_map(char::to_lowercase).map(char::len_utf8).sum();
    let mut lower = Zeroizing::new(String::with_capacity(size));
    lower.extend(value.chars().flat_map(char::to_lowercase));
    lower
}

/// Number of kinds of character used: lower case, upper case, digits,
/// anything else (Unicode classes).
fn kinds(chars: &[char]) -> usize {
    let (mut lower, mut upper, mut digit, mut other) = (false, false, false, false);
    for &c in chars {
        if c.is_lowercase() {
            lower = true;
        } else if c.is_uppercase() {
            upper = true;
        } else if c.is_numeric() {
            digit = true;
        } else {
            other = true;
        }
    }
    [lower, upper, digit, other].iter().filter(|&&k| k).count()
}

/// The whole value goes up or down by one code point at each character
/// (case ignored), over 3 characters or more: "abcdef", "987654".
fn is_sequence(chars: &[char]) -> bool {
    if chars.len() < 3 {
        return false;
    }
    let folded: Zeroizing<Vec<u32>> = Zeroizing::new(chars.iter().map(|&c| c.to_lowercase().next().unwrap_or(c) as u32).collect());
    let up = folded.windows(2).all(|w| w[1] == w[0].wrapping_add(1));
    let down = folded.windows(2).all(|w| w[0] == w[1].wrapping_add(1));
    up || down
}

/// The whole value is one shorter unit repeated: "aaaa", "abab".
fn is_repetition(chars: &[char]) -> bool {
    let n = chars.len();
    (1..=n / 2).any(|p| n % p == 0 && chars.chunks(p).all(|c| c == &chars[..p]))
}

/// The value, lower case, is a password of `COMMON`, alone, followed by
/// characters that are not letters ("Password123!"), or followed by
/// characters that are neither letters nor digits ("123456!!", "abc123!").
/// Something in front ("!password") is not looked for.
fn is_common(value: &str) -> bool {
    let lower = working_lower(value);
    if COMMON.contains(&lower.as_str()) {
        return true;
    }
    let keeps: [fn(char) -> bool; 2] = [char::is_alphabetic, char::is_alphanumeric];
    keeps.iter().any(|keep| {
        let base = lower.trim_end_matches(|c: char| !keep(c));
        !base.is_empty() && COMMON.contains(&base)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(name: &str, value: &str, category: &str) -> SecretEntry {
        SecretEntry::in_category(name, value, category)
    }

    fn names(items: &[Item]) -> Vec<&str> {
        items.iter().map(|i| i.name.as_str()).collect()
    }

    #[test]
    fn a_password_unchanged_for_more_than_a_year_is_old() {
        const NOW: u64 = 1_800_000_000;
        const DAY: u64 = 86_400;
        let dated = |name: &str, value: &str, modified: Option<u64>| s(name, value, "General").with_history(None, modified);
        let secrets = [
            dated("fresh", "t7#Kq9!vWz2@Lp", Some(NOW - 10 * DAY)),
            dated("year", "x9#Kq9!vWz2@Lp", Some(NOW - OLD_AFTER_SECS)),
            dated("older", "y8#Kq9!vWz2@Lp", Some(NOW - OLD_AFTER_SECS - 1)),
            dated("ancient weak", "abc", Some(NOW - 800 * DAY)),
            dated("undated", "z7#Kq9!vWz2@Lp", None),
            dated("future", "w6#Kq9!vWz2@Lp", Some(NOW + DAY)),
            dated("old key", "ssh-ed25519 AAAA x", Some(NOW - 800 * DAY)),
            dated("old empty", "", Some(NOW - 800 * DAY)),
        ];
        let r = audit_at(&secrets, Some(NOW));
        let old: Vec<(&str, u64)> = r.old.iter().map(|o| (o.item.name.as_str(), o.days)).collect();
        // Exactly a year is not more than a year; a weak one is listed in
        // both sections; a key or an empty value is not a password to renew.
        assert_eq!(old, [("older", 365), ("ancient weak", 800)]);
        assert_eq!(r.old[0].item, Item { index: 2, name: "older".into(), category: "General".into() });
        assert_eq!(r.weak.iter().map(|w| w.item.name.as_str()).collect::<Vec<_>>(), ["ancient weak"]);
        // No clock, no age: nothing is old.
        assert!(audit_at(&secrets, None).old.is_empty());
        assert!(audit(&secrets).old.is_empty());
        assert_eq!(is_old(Some(0), Some(OLD_AFTER_SECS + 1)), Some(365));
        assert_eq!(is_old(None, Some(NOW)), None);
        assert_eq!(is_old(Some(NOW), None), None);
        assert_eq!(is_old(Some(NOW + 1), Some(NOW)), None);
    }

    #[test]
    fn an_empty_vault_gives_an_empty_report() {
        let r = audit(&[]);
        assert_eq!(r, Report::default());
        assert_eq!(r.duplicate_count(), 0);
    }

    #[test]
    fn a_strong_unique_value_is_not_flagged() {
        let r = audit(&[s("Bank", "t7#Kq9!vWz2@Lp", "Finance")]);
        assert_eq!(r.total, 1);
        assert!(r.duplicates.is_empty() && r.weak.is_empty() && r.skipped.is_empty(), "{r:?}");
    }

    #[test]
    fn same_values_are_grouped_by_first_index() {
        let secrets = [
            s("A", "Shared-Value-42!x", "General"),
            s("B", "other#Strong-99xy", "Email"),
            s("C", "Shared-Value-42!x", "Cloud"),
            s("D", "other#Strong-99xy", "General"),
            s("E", "Shared-Value-42!x", "Finance"),
            s("F", "unique!Strong-77z", "General"),
        ];
        let r = audit(&secrets);
        assert_eq!(r.duplicates.len(), 2, "{r:?}");
        assert_eq!(names(&r.duplicates[0]), ["A", "C", "E"]);
        assert_eq!(names(&r.duplicates[1]), ["B", "D"]);
        assert_eq!(r.duplicates[0][1], Item { index: 2, name: "C".into(), category: "Cloud".into() });
        assert_eq!(r.duplicate_count(), 5);
        assert!(r.weak.is_empty());
    }

    #[test]
    fn groups_follow_the_first_secret_not_the_order_of_the_values() {
        // The value of secret 0 sorts after the value of secret 1: the
        // groups still come in the order of their first secret, so the list
        // does not tell how the values compare.
        let r = audit(&[
            s("Z", "zzz-Value-42!xQ", "General"),
            s("A", "aaa-Value-42!xQ", "General"),
            s("A2", "aaa-Value-42!xQ", "General"),
            s("Z2", "zzz-Value-42!xQ", "General"),
        ]);
        assert_eq!(r.duplicates.len(), 2, "{r:?}");
        assert_eq!(names(&r.duplicates[0]), ["Z", "Z2"]);
        assert_eq!(names(&r.duplicates[1]), ["A", "A2"]);
    }

    #[test]
    fn duplicates_are_exact_case_and_spaces_count() {
        let r = audit(&[
            s("A", "Shared-Value-42!x", "General"),
            s("B", "shared-value-42!x", "General"),
            s("C", "Shared-Value-42!x ", "General"),
        ]);
        assert!(r.duplicates.is_empty(), "{r:?}");
    }

    #[test]
    fn empty_values_are_not_duplicates_but_listed_as_not_checked() {
        let r = audit(&[s("A", "", "General"), s("B", "", "General")]);
        assert!(r.duplicates.is_empty());
        assert!(r.weak.is_empty());
        assert_eq!(r.skipped.len(), 2);
        assert_eq!(r.skipped[0].why, Skip::Empty);
    }

    #[test]
    fn unicode_values_are_compared_and_counted_in_characters() {
        // 12 characters, 4 kinds, 24+ bytes: not short.
        let strong = "Été-日本語-Ωμ9!Zk";
        assert!(weak_reasons(strong).is_empty(), "{:?}", weak_reasons(strong));
        // 6 characters but 12+ bytes: short.
        assert!(weak_reasons("日本語日本語").contains(&WeakReason::TooShort));
        let r = audit(&[s("A", strong, "General"), s("B", strong, "General"), s("C", "Ete-日本語-Ωμ9!Zk", "General")]);
        assert_eq!(r.duplicates.len(), 1);
        assert_eq!(names(&r.duplicates[0]), ["A", "B"]);
    }

    #[test]
    fn short_values_are_weak() {
        assert!(weak_reasons("aB3$xY7&kL0").contains(&WeakReason::TooShort)); // 11
        assert!(!weak_reasons("aB3$xY7&kL0!").contains(&WeakReason::TooShort)); // 12
    }

    #[test]
    fn one_kind_of_character_is_weak() {
        assert!(weak_reasons("correcthorsebatterystaple").contains(&WeakReason::OneClass));
        assert!(weak_reasons("CORRECTHORSEBATTERY").contains(&WeakReason::OneClass));
        assert!(weak_reasons("982374619283746").contains(&WeakReason::OneClass));
        assert!(!weak_reasons("correcthorseBattery").contains(&WeakReason::OneClass));
        // Unicode lower case letters are one kind too.
        assert!(weak_reasons("éàüöçñœæßøåîôûë").contains(&WeakReason::OneClass));
    }

    /// Digits are their own kind: digits with symbols are two kinds.
    #[test]
    fn digits_and_symbols_are_two_kinds() {
        assert!(!weak_reasons("1234-5678-9012").contains(&WeakReason::OneClass));
        assert!(!weak_reasons("9823/7461/9283").contains(&WeakReason::OneClass));
        assert!(weak_reasons("98237461928374").contains(&WeakReason::OneClass));
    }

    /// The working copies are allocated once at their final size: a buffer
    /// that grows leaves its old, unwiped copy of the secret in freed memory.
    #[test]
    fn working_copies_are_allocated_once_at_their_final_size() {
        for value in ["Password123!", "t7#Kq9!vWz2@Lp", "éàüöçñœæßøåîôûë", "\u{130}\u{130}\u{130}\u{130}", "\u{23A}x\u{10FFFF}", ""] {
            let chars = working_chars(value);
            assert_eq!(chars.len(), value.chars().count(), "{value:?}");
            assert_eq!(chars.capacity(), chars.len(), "chars of {value:?} grew");
            let lower = working_lower(value);
            let expected: String = value.chars().flat_map(char::to_lowercase).collect();
            assert_eq!(lower.as_str(), expected, "{value:?}");
            assert_eq!(lower.capacity(), lower.len(), "lower case of {value:?} grew");
        }
    }

    #[test]
    fn sequences_and_repetitions_are_weak() {
        assert!(weak_reasons("abcdefghijklmnop").contains(&WeakReason::Sequence));
        assert!(weak_reasons("9876543210").contains(&WeakReason::Sequence));
        assert!(weak_reasons("aaaaaaaaaaaaaa").contains(&WeakReason::Repetition));
        assert!(weak_reasons("Ab1!Ab1!Ab1!Ab1!").contains(&WeakReason::Repetition));
        // A unit exactly half the value long is a repetition too.
        assert!(weak_reasons("abab").contains(&WeakReason::Repetition));
        assert!(weak_reasons("MyPass!MyPass!").contains(&WeakReason::Repetition));
        assert!(!weak_reasons("MyPass!MyPass?").contains(&WeakReason::Repetition));
        let fine = weak_reasons("t7#Kq9!vWz2@Lp");
        assert!(!fine.contains(&WeakReason::Sequence) && !fine.contains(&WeakReason::Repetition));
        // Two characters are not a sequence worth reporting on their own.
        assert!(!weak_reasons("ab").contains(&WeakReason::Sequence));
    }

    #[test]
    fn common_passwords_are_weak_alone_or_with_a_suffix() {
        assert!(weak_reasons("password").contains(&WeakReason::Common));
        assert!(weak_reasons("Password123!").contains(&WeakReason::Common));
        assert!(weak_reasons("AZERTY2024!!").contains(&WeakReason::Common));
        assert!(weak_reasons("123456").contains(&WeakReason::Common));
        assert!(weak_reasons("Contraseña1!").contains(&WeakReason::Common));
        // A common password made of digits, followed by symbols.
        assert!(weak_reasons("123456!!").contains(&WeakReason::Common));
        assert!(weak_reasons("1234567890-*").contains(&WeakReason::Common));
        assert!(!weak_reasons("mypassword-is-long-42!").contains(&WeakReason::Common));
        assert!(COMMON.len() <= 50, "the list stays short");
    }

    #[test]
    fn keys_links_and_multi_line_values_are_not_checked_for_strength() {
        assert_eq!(not_a_password("-----BEGIN OPENSSH PRIVATE KEY-----\nb3Bl\n-----END OPENSSH PRIVATE KEY-----", "General"), Some(Skip::MultiLine));
        assert_eq!(not_a_password("ssh-ed25519 AAAAC3Nza me@host", "General"), Some(Skip::SshKey));
        assert_eq!(not_a_password("ecdsa-sha2-nistp256 AAAA me", "General"), Some(Skip::SshKey));
        assert_eq!(not_a_password("-----BEGIN RSA PRIVATE KEY-----", "General"), Some(Skip::SshKey));
        assert_eq!(not_a_password("otpauth://totp/Mail?secret=JBSW", "General"), Some(Skip::OtpAuth));
        assert_eq!(not_a_password("short", crate::features::ssh_keys::VAULT_CATEGORY), Some(Skip::SshKey));
        assert_eq!(not_a_password("", "General"), Some(Skip::Empty));
        assert_eq!(not_a_password("line1\r\nline2", "General"), Some(Skip::MultiLine));
        assert_eq!(not_a_password("line1\rline2", "General"), Some(Skip::MultiLine));
        assert_eq!(not_a_password("short", "General"), None);
        let r = audit(&[s("id", "ssh-ed25519 AAAA x", "General"), s("weak", "abc", "General")]);
        assert_eq!(r.skipped.len(), 1);
        assert_eq!(r.skipped[0].item.name, "id");
        assert_eq!(names(&r.weak.iter().map(|w| w.item.clone()).collect::<Vec<_>>()), ["weak"]);
    }

    #[test]
    fn values_not_checked_are_still_compared() {
        let key = "ssh-ed25519 AAAAC3Nza me@host";
        let r = audit(&[s("a", key, "General"), s("b", key, "SSH Keys")]);
        assert_eq!(r.duplicates.len(), 1);
        assert_eq!(r.skipped.len(), 2);
    }

    #[test]
    fn a_weak_value_lists_every_rule_it_breaks_in_order() {
        let r = audit(&[s("Mail", "aaaa", "Email")]);
        assert_eq!(r.weak.len(), 1);
        assert_eq!(r.weak[0].item, Item { index: 0, name: "Mail".into(), category: "Email".into() });
        assert_eq!(r.weak[0].reasons, [WeakReason::TooShort, WeakReason::OneClass, WeakReason::Repetition]);
    }

    /// Limits: the largest value the vault reads (1 MiB on one line), the
    /// last code points, lone combining marks and many secrets audit
    /// without a panic.
    #[test]
    fn large_odd_and_many_values_are_audited() {
        let big = "x".repeat(1024 * 1024);
        assert_eq!(weak_reasons(&big), [WeakReason::OneClass, WeakReason::Repetition]);
        let edge: String = ['\u{10FFFD}', '\u{10FFFE}', '\u{10FFFF}'].iter().collect();
        assert!(weak_reasons(&edge).contains(&WeakReason::Sequence));
        assert!(!weak_reasons("\u{0301}\u{0301}").is_empty());
        let secrets: Vec<SecretEntry> =
            (0..5000).map(|i| s(&format!("n{i}"), &format!("Strong-Value-{}!x", i % 2500), "General")).collect();
        let r = audit(&secrets);
        assert_eq!(r.duplicates.len(), 2500);
        assert_eq!(r.duplicate_count(), 5000);
        assert_eq!(names(&r.duplicates[0]), ["n0", "n2500"]);
    }

    /// The report never carries a value: its types have no value field
    /// (a compile-time fact, checked here on the source).
    #[test]
    fn the_report_carries_no_value() {
        let src = crate::read_source("src/features/vault/audit.rs");
        let types = &src[src.find("pub struct Item").expect("Item")..src.find("impl Report").expect("impl Report")];
        assert!(!types.contains("value:"), "a report type holds a value");
    }
}
