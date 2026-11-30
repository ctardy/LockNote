// Acceptance tests of docs/SPEC.md §10f "Name and category" and
// "Application closed" step 5: the change of a decrypted note.

use super::*;
use crate::features::attachments::Attachment;
use crate::features::cli::NameError;
use crate::features::payload::{compose, parse_payload};
use crate::features::prompts::PromptEntry;
use crate::features::session_state::SessionState;
use crate::features::tabs::NoteTab;
use crate::features::vault::categories::{effective, CategoryError};
use crate::features::vault::SecretEntry;
use crate::settings::Settings;

/// The real comparison of the UI (user locale, case and accents ignored).
fn same(a: &str, b: &str) -> Result<bool, CategoryError> {
    crate::ui::vault_panel::same_category_name(a, b)
}

fn given(v: &str) -> impl FnOnce(&Settings) -> Result<Zeroizing<String>, Refusal> + '_ {
    move |_| Ok(Zeroizing::new(v.to_string()))
}

/// A note with every block: two tabs (one holding a marker line), a
/// prompt, two secrets (one with history), an attachment and a session
/// state, plus settings that are not the defaults.
fn full_note() -> (Settings, String) {
    let mut settings = Settings::default();
    settings.vault_categories = vec!["General".into(), "Cloud".into(), "Équipe".into()];
    settings.totp_2fa = true;
    settings.totp_2fa_secret = "JBSWY3DPEHPK3PXP".into();
    let tabs = vec![
        NoteTab::with_content("Notes", "first tab\n[/SECRET]\nend", Some("blue")),
        NoteTab::with_content("Todo", "second", None),
    ];
    let prompts = vec![PromptEntry::new("review", "Review this", "General")];
    let secrets = vec![
        SecretEntry::in_category("gmail", "pw1", "General"),
        SecretEntry::in_category("aws", "key\nline2", "Cloud").with_history(Some("old".into()), Some(1_764_000_000)),
    ];
    let attachments = vec![Attachment::new("a.bin", vec![0, 1, 2, 255])];
    let state = SessionState { active_tab: 1, cursor_line: 3, vault_collapsed: vec!["Cloud".into()], ..Default::default() };
    let text = compose(&tabs, &prompts, &secrets, &attachments, &state);
    (settings, text)
}

fn tab_fields(t: &[NoteTab]) -> Vec<(String, String, Option<String>)> {
    t.iter().map(|t| (t.name.clone(), t.content.clone(), t.color.clone())).collect()
}

#[test]
fn a_secret_is_added_and_everything_else_is_kept() {
    let (settings, note) = full_note();
    let before = parse_payload(&note, &effective(&settings.vault_categories));
    let out = add_to_note(&settings, &note, "  vm_example_pwd ", "general", given("s3cret"), Some(1_800_000_000), &same).unwrap();
    assert_eq!((out.name.as_str(), out.category.as_str()), ("vm_example_pwd", "General"));

    let (settings_after, note_after) = Settings::parse(&out.text);
    assert_eq!(settings_after.serialize(""), settings.serialize(""), "settings unchanged");
    let after = parse_payload(&note_after, &effective(&settings_after.vault_categories));
    assert_eq!(tab_fields(&after.tabs), tab_fields(&before.tabs));
    assert_eq!(after.prompts, before.prompts);
    assert_eq!(after.attachments, before.attachments);
    assert_eq!(after.session, before.session);
    assert_eq!(after.secrets.len(), before.secrets.len() + 1);
    assert_eq!(after.secrets[..before.secrets.len()], before.secrets[..], "existing secrets as they were, history included");
    let added = after.secrets.last().unwrap();
    // Trimmed name, the note's spelling of the category, dated, no previous value.
    assert_eq!((added.name.as_str(), added.value.as_str(), added.category.as_str()), ("vm_example_pwd", "s3cret", "General"));
    assert_eq!((added.previous.as_deref(), added.modified), (None, Some(1_800_000_000)));
}

#[test]
fn the_category_is_matched_ignoring_case_and_accents() {
    let (settings, note) = full_note();
    let out = add_to_note(&settings, &note, "k", "equipe", given("v"), None, &same).unwrap();
    let (s, n) = Settings::parse(&out.text);
    let after = parse_payload(&n, &effective(&s.vault_categories));
    assert_eq!(after.secrets.last().unwrap().category, "Équipe");
}

#[test]
fn a_secret_can_go_into_an_empty_vault_of_a_plain_note() {
    let settings = Settings::default();
    let out = add_to_note(&settings, "just text", "k", "General", given("v"), None, &same).unwrap();
    let (s, n) = Settings::parse(&out.text);
    let after = parse_payload(&n, &effective(&s.vault_categories));
    assert_eq!(tab_fields(&after.tabs), vec![("Note 1".into(), "just text".into(), None)]);
    assert_eq!(after.secrets.len(), 1);
}

#[test]
fn an_unknown_category_is_refused_never_created() {
    let (settings, note) = full_note();
    let r = add_to_note(&settings, &note, "k", "Finance", given("v"), None, &same);
    assert_eq!(r.err(), Some(Refusal::UnknownCategory));
}

#[test]
fn a_duplicate_in_the_category_is_refused() {
    let (settings, note) = full_note();
    for name in ["gmail", "GMAIL", " Gmail "] {
        let r = add_to_note(&settings, &note, name, "General", given("v"), None, &same);
        assert_eq!(r.err().expect("refused"), Refusal::Duplicate, "{name}");
    }
    // The same name in another category is not a duplicate.
    assert!(add_to_note(&settings, &note, "gmail", "Cloud", given("v"), None, &same).is_ok());
}

#[test]
fn a_bad_name_is_refused_before_anything_else() {
    let (settings, note) = full_note();
    let r = add_to_note(&settings, &note, "a]b", "Nowhere", given("v"), None, &same);
    assert_eq!(r.err().expect("refused"), Refusal::Name(NameError::Forbidden(']')));
}

#[test]
fn the_value_is_only_drawn_once_every_rule_passed() {
    let (settings, note) = full_note();
    let mut drawn = false;
    let r = add_to_note(&settings, &note, "gmail", "General", |_| { drawn = true; Ok(Zeroizing::new("v".into())) }, None, &same);
    assert_eq!(r.err().expect("refused"), Refusal::Duplicate);
    assert!(!drawn, "no value drawn for a refused request");
}

#[test]
fn a_generated_value_follows_the_notes_generator_options() {
    let (mut settings, note) = full_note();
    settings.passgen.length = 33;
    let out = add_to_note(&settings, &note, "k", "General", generate_value, None, &same).unwrap();
    let (s, n) = Settings::parse(&out.text);
    let after = parse_payload(&n, &effective(&s.vault_categories));
    assert_eq!(after.secrets.last().unwrap().value.chars().count(), 33);
}

#[test]
fn a_note_with_a_legacy_history_block_is_refused() {
    let (settings, _) = full_note();
    // As the versions with snapshots wrote it: tabs, history, then vault
    // (`payload::tests::legacy_payload_with_history`).
    let snap = crate::features::snapshots::Snapshot { timestamp: 1, name: "s".into(), content: "old".into() };
    let text = crate::features::tabs::serialize(&[NoteTab::with_content("Notes", "text", None)]);
    let text = crate::features::snapshots::combine(&text, &[snap]);
    let legacy = crate::features::vault::combine(&text, &[SecretEntry::in_category("gmail", "pw1", "General")]);
    let cats = effective(&settings.vault_categories);
    assert_eq!(parse_payload(&legacy, &cats).snapshots.len(), 1, "the fixture holds a history block");
    let r = add_to_note(&settings, &legacy, "k", "General", given("v"), None, &same);
    assert_eq!(r.err().expect("refused"), Refusal::LegacySnapshots);
}

#[test]
fn a_failed_comparison_is_an_error_not_a_match() {
    let (settings, note) = full_note();
    let broken = |_: &str, _: &str| -> Result<bool, CategoryError> { Err(CategoryError::Compare("CompareStringEx failed".into())) };
    let r = add_to_note(&settings, &note, "k", "General", given("v"), None, &broken);
    let r = r.err().expect("refused");
    assert!(matches!(r, Refusal::Compare(_)));
    assert!(r.log_detail().contains("CompareStringEx failed"), "the detail is logged");
}

#[test]
fn check_new_sees_the_vault_as_it_is() {
    let cats = vec!["General".to_string()];
    let secrets = vec![SecretEntry::in_category("a", "v", "General")];
    assert_eq!(check_new(&secrets, &cats, " b ", "GENERAL", &same), Ok(("b".to_string(), "General".to_string())));
    assert_eq!(check_new(&secrets, &cats, "A", "General", &same), Err(Refusal::Duplicate));
}

#[test]
fn every_refusal_has_its_status_and_a_message() {
    use crate::features::cli::protocol::Status;
    let _g = crate::features::i18n::test_support::lang_guard();
    let all = [
        (Refusal::Name(NameError::Empty), Status::InvalidName),
        (Refusal::UnknownCategory, Status::UnknownCategory),
        (Refusal::Duplicate, Status::Duplicate),
        (Refusal::LegacySnapshots, Status::LegacySnapshots),
        (Refusal::Compare("x".into()), Status::Failed),
        (Refusal::Generate("x".into()), Status::Failed),
    ];
    for lang in [crate::features::i18n::Language::English, crate::features::i18n::Language::French] {
        crate::features::i18n::set_language(lang);
        for (r, status) in &all {
            assert_eq!(r.status(), *status, "{r:?}");
            let m = r.message("vm_example_pwd", "General");
            assert!(!m.contains("[cli.") && !m.contains('{'), "{lang:?} {r:?}: {m}");
        }
    }
}
