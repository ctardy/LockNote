// Tools > Sync with OpenBao...: the steps after the dialog, behind a trait
// so the sequence is tested with a fake (CONTRIBUTING, "Test the sequence").
//
//   1. the dialog (configuration, token, fetch off the UI thread) returns
//      what the server holds, or nothing (Close, Cancel, a lock);
//   2. nothing is applied if a lock happened while it was open
//      (`still_valid(epoch)`);
//   3. the import plan is made against the vault's "OpenBao" category
//      (found case- and accent-insensitively, created only on import);
//   4. nothing to change: the configuration is stored, the user told;
//   5. otherwise the preview (names only, never a value) is confirmed
//      through `confirm()`; No keeps the note as it was, configuration
//      included;
//   6. Yes: category created if missing, plan applied to the vault as it is
//      now, configuration (and the token if remembered) stored.
//
// `FormOpenBaoSteps` (openbao_ops.rs) implements the steps on the window.

use crate::features::openbao::{apply_plan, plan_import, FetchReport, ImportPlan, SyncConfig, VAULT_CATEGORY};
use crate::features::vault::categories::CategoryError;
use crate::features::vault::SecretEntry;
use zeroize::Zeroizing;

/// Names listed per group in the preview; the rest is counted.
pub(super) const PREVIEW_NAMES: usize = 15;

/// What the dialog returns after a successful fetch.
pub(super) struct DialogResult {
    pub(super) config: SyncConfig,
    /// The token used (typed, or the stored one).
    pub(super) token: Zeroizing<String>,
    /// Keep the token in the note; false forgets a stored one.
    pub(super) remember: bool,
    pub(super) report: FetchReport,
}

/// What the window does for the flow.
pub(super) trait OpenBaoSteps {
    /// The stored configuration and token (copied, no borrow kept).
    fn stored(&self) -> (SyncConfig, Zeroizing<String>);
    fn show_dialog(&mut self, config: &SyncConfig, stored_token: &Zeroizing<String>) -> Option<DialogResult>;
    fn still_valid(&self, epoch: u64) -> bool;
    fn secrets(&self) -> Vec<SecretEntry>;
    /// The user's category matching `VAULT_CATEGORY`, if there is one.
    fn find_category(&self) -> Result<Option<String>, CategoryError>;
    /// Add `VAULT_CATEGORY` to the user's list; returns its name.
    fn create_category(&mut self) -> Result<String, CategoryError>;
    fn category_error(&mut self, e: &CategoryError);
    /// A Yes/No question through `confirm()` (Yes only if still valid).
    fn confirm(&mut self, text: &str) -> bool;
    /// Replace the vault's secrets (refresh, mark modified).
    fn set_secrets(&mut self, secrets: Vec<SecretEntry>);
    /// Now, for the date of a change of value (`None`: clock unreadable,
    /// logged by the window).
    fn now(&self) -> Option<u64>;
    /// Store the configuration; `token` None forgets the stored one.
    fn store_settings(&mut self, config: &SyncConfig, token: Option<&str>);
    fn inform(&mut self, text: &str);
}

/// How a run ended (for the log and the tests).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Outcome {
    Closed,
    Stale,
    UpToDate,
    Declined,
    Imported { added: usize, updated: usize },
    Failed,
}

pub(super) fn run<S: OpenBaoSteps>(s: &mut S, epoch: u64) -> Outcome {
    let (config, stored_token) = s.stored();
    let Some(result) = s.show_dialog(&config, &stored_token) else {
        eprintln!("INFO openbao: dialog closed without a fetch");
        return Outcome::Closed;
    };
    drop(stored_token);
    if !s.still_valid(epoch) {
        // Locked or curtain while the dialog was open (issue 049, #30).
        eprintln!("INFO openbao: fetched secrets dropped, the note locked meanwhile");
        return Outcome::Stale;
    }
    let DialogResult { config, token, remember, report } = result;
    let token_to_store: Option<&str> = if remember { Some(token.as_str()) } else { None };

    let found = match s.find_category() {
        Ok(found) => found,
        Err(e) => {
            s.category_error(&e);
            return Outcome::Failed;
        }
    };
    let category = found.clone().unwrap_or_else(|| VAULT_CATEGORY.to_string());
    let FetchReport { secrets: fetched, skipped_folders, skipped_deleted, skipped_invalid, skipped_too_large } = report;
    let counts = FetchReport { secrets: Vec::new(), skipped_folders, skipped_deleted, skipped_invalid, skipped_too_large };
    let plan = plan_import(&s.secrets(), &category, fetched);
    eprintln!(
        "INFO openbao: plan adds={} updates={} unchanged={} ambiguous={}",
        plan.adds.len(),
        plan.updates.len(),
        plan.unchanged,
        plan.ambiguous.len()
    );

    if plan.is_empty() {
        s.store_settings(&config, token_to_store);
        let mut text = crate::features::i18n::get("openbao.uptodate").to_string();
        text.push_str("\n\n");
        text.push_str(&details_text(&plan, &counts));
        s.inform(&text);
        return Outcome::UpToDate;
    }

    if !s.confirm(&preview_text(&plan, &counts, &category)) {
        eprintln!("INFO openbao: import declined");
        return Outcome::Declined;
    }
    let category = match found {
        Some(c) => c,
        None => match s.create_category() {
            Ok(c) => c,
            Err(e) => {
                s.category_error(&e);
                return Outcome::Failed;
            }
        },
    };
    let mut secrets = s.secrets();
    let (added, updated) = apply_plan(&mut secrets, &category, &plan, s.now());
    s.set_secrets(secrets);
    s.store_settings(&config, token_to_store);
    eprintln!("INFO openbao: imported added={} updated={} token_remembered={}", added, updated, remember);
    s.inform(
        &crate::features::i18n::get("openbao.done")
            .replace("{added}", &added.to_string())
            .replace("{updated}", &updated.to_string())
            .replace("{category}", &category),
    );
    Outcome::Imported { added, updated }
}

/// `names` joined with ", ", at most `PREVIEW_NAMES`, the rest counted
/// with the `more` template (`{n}`).
pub(super) fn name_list(names: &[&str], more: &str) -> String {
    let mut out = names.iter().take(PREVIEW_NAMES).copied().collect::<Vec<_>>().join(", ");
    if names.len() > PREVIEW_NAMES {
        out.push(' ');
        out.push_str(&more.replace("{n}", &(names.len() - PREVIEW_NAMES).to_string()));
    }
    out
}

/// What is left alone and what the server side skipped.
fn details_text(plan: &ImportPlan, report: &FetchReport) -> String {
    use crate::features::i18n::get;
    let more = get("openbao.preview.more");
    let mut out = String::new();
    if !plan.ambiguous.is_empty() {
        let names: Vec<&str> = plan.ambiguous.iter().map(String::as_str).collect();
        out.push_str(&get("openbao.preview.ambiguous").replace("{names}", &name_list(&names, more)));
        out.push('\n');
    }
    out.push_str(
        &get("openbao.preview.skipped")
            .replace("{unchanged}", &plan.unchanged.to_string())
            .replace("{folders}", &report.skipped_folders.to_string())
            .replace("{deleted}", &report.skipped_deleted.to_string())
            .replace("{invalid}", &report.skipped_invalid.to_string())
            .replace("{large}", &report.skipped_too_large.to_string()),
    );
    out
}

/// The preview of a plan: what is added and replaced (names only), what is
/// left alone or skipped, and the question.
pub(super) fn preview_text(plan: &ImportPlan, report: &FetchReport, category: &str) -> String {
    use crate::features::i18n::get;
    let more = get("openbao.preview.more");
    let mut details = String::new();
    if !plan.adds.is_empty() {
        let names: Vec<&str> = plan.adds.iter().map(|s| s.name.as_str()).collect();
        details.push_str(&get("openbao.preview.add").replace("{names}", &name_list(&names, more)));
        details.push('\n');
    }
    if !plan.updates.is_empty() {
        let names: Vec<&str> = plan.updates.iter().map(|s| s.name.as_str()).collect();
        details.push_str(&get("openbao.preview.update").replace("{names}", &name_list(&names, more)));
        details.push('\n');
    }
    details.push_str(&details_text(plan, report));
    get("openbao.preview")
        .replace("{category}", category)
        .replace("{adds}", &plan.adds.len().to_string())
        .replace("{updates}", &plan.updates.len().to_string())
        .replace("{details}", &details)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::openbao::RemoteSecret;

    fn t(key: &str) -> String {
        crate::features::i18n::get(key).to_string()
    }

    const FAKE_NOW: u64 = 1_800_000_000;

    #[derive(Default)]
    struct Fake {
        log: Vec<String>,
        result: Option<DialogResult>,
        valid: bool,
        secrets: Vec<SecretEntry>,
        category: Option<String>,
        create_fails: bool,
        answer: bool,
        stored_token: String,
        stored: Option<(SyncConfig, Option<String>)>,
        confirm_text: String,
        informed: Vec<String>,
    }

    impl OpenBaoSteps for Fake {
        fn stored(&self) -> (SyncConfig, Zeroizing<String>) {
            (SyncConfig { url: "https://h".into(), mount: "secret".into(), path: "team".into() }, Zeroizing::new(self.stored_token.clone()))
        }
        fn show_dialog(&mut self, config: &SyncConfig, stored_token: &Zeroizing<String>) -> Option<DialogResult> {
            self.log.push(format!("dialog {} token={}", config.url, !stored_token.is_empty()));
            self.result.take()
        }
        fn still_valid(&self, _epoch: u64) -> bool {
            self.valid
        }
        fn secrets(&self) -> Vec<SecretEntry> {
            self.secrets.clone()
        }
        fn find_category(&self) -> Result<Option<String>, CategoryError> {
            Ok(self.category.clone())
        }
        fn create_category(&mut self) -> Result<String, CategoryError> {
            self.log.push("create".into());
            if self.create_fails {
                return Err(CategoryError::TooMany);
            }
            self.category = Some(VAULT_CATEGORY.into());
            Ok(VAULT_CATEGORY.into())
        }
        fn category_error(&mut self, e: &CategoryError) {
            self.log.push(format!("category_error {:?}", e));
        }
        fn confirm(&mut self, text: &str) -> bool {
            self.log.push("confirm".into());
            self.confirm_text = text.to_string();
            self.answer
        }
        fn set_secrets(&mut self, secrets: Vec<SecretEntry>) {
            self.log.push(format!("set_secrets {}", secrets.len()));
            self.secrets = secrets;
        }
        fn now(&self) -> Option<u64> {
            Some(FAKE_NOW)
        }
        fn store_settings(&mut self, config: &SyncConfig, token: Option<&str>) {
            self.log.push("store".into());
            self.stored = Some((config.clone(), token.map(str::to_string)));
        }
        fn inform(&mut self, text: &str) {
            self.log.push("inform".into());
            self.informed.push(text.to_string());
        }
    }

    fn fetched(fields: &[(&str, &str)], remember: bool) -> DialogResult {
        DialogResult {
            config: SyncConfig { url: "https://vault.example.com".into(), mount: "kv".into(), path: "team".into() },
            token: Zeroizing::new("hvs.TYPED".into()),
            remember,
            report: FetchReport {
                secrets: fields.iter().map(|(n, v)| RemoteSecret { name: n.to_string(), value: v.to_string() }).collect(),
                ..FetchReport::default()
            },
        }
    }

    fn fake(result: Option<DialogResult>) -> Fake {
        Fake { result, valid: true, answer: true, ..Fake::default() }
    }

    #[test]
    fn closing_the_dialog_changes_nothing() {
        let mut f = fake(None);
        assert_eq!(run(&mut f, 1), Outcome::Closed);
        assert_eq!(f.log, ["dialog https://h token=false"]);
        assert!(f.stored.is_none());
    }

    #[test]
    fn the_stored_token_is_offered_to_the_dialog() {
        let mut f = fake(None);
        f.stored_token = "hvs.STORED".into();
        run(&mut f, 1);
        assert_eq!(f.log, ["dialog https://h token=true"]);
    }

    #[test]
    fn a_lock_while_the_dialog_was_open_drops_the_result() {
        let mut f = fake(Some(fetched(&[("db/pw", "x")], true)));
        f.valid = false;
        assert_eq!(run(&mut f, 1), Outcome::Stale);
        assert_eq!(f.log, ["dialog https://h token=false"], "no question, no change");
        assert!(f.stored.is_none() && f.secrets.is_empty());
    }

    #[test]
    fn a_confirmed_import_creates_the_category_then_applies_and_stores() {
        let mut f = fake(Some(fetched(&[("db/pw", "x"), ("db/user", "u")], true)));
        assert_eq!(run(&mut f, 1), Outcome::Imported { added: 2, updated: 0 });
        assert_eq!(f.log, ["dialog https://h token=false", "confirm", "create", "set_secrets 2", "store", "inform"]);
        assert!(f.secrets.iter().all(|s| s.category == VAULT_CATEGORY));
        let (config, token) = f.stored.clone().unwrap();
        assert_eq!(config.url, "https://vault.example.com");
        assert_eq!(token.as_deref(), Some("hvs.TYPED"));
    }

    #[test]
    fn declining_the_preview_keeps_the_note_as_it_was() {
        let mut f = fake(Some(fetched(&[("db/pw", "x")], true)));
        f.answer = false;
        assert_eq!(run(&mut f, 1), Outcome::Declined);
        assert_eq!(f.log, ["dialog https://h token=false", "confirm"]);
        assert!(f.stored.is_none() && f.secrets.is_empty() && f.category.is_none());
    }

    #[test]
    fn an_update_needs_the_confirmation_and_replaces_only_in_the_category() {
        let mut f = fake(Some(fetched(&[("db/pw", "NEWVALUE")], false)));
        f.category = Some("openbao".into()); // the user's own spelling
        f.secrets = vec![
            SecretEntry::in_category("db/pw", "OLDVALUE", "openbao"),
            SecretEntry::in_category("db/pw", "mine", "General"),
        ];
        assert_eq!(run(&mut f, 1), Outcome::Imported { added: 0, updated: 1 });
        assert_eq!(f.log, ["dialog https://h token=false", "confirm", "set_secrets 2", "store", "inform"], "no category created");
        assert_eq!(f.secrets[0].value, "NEWVALUE");
        // Dated with the window's clock, the replaced value kept as previous.
        assert_eq!((f.secrets[0].previous.as_deref(), f.secrets[0].modified), (Some("OLDVALUE"), Some(FAKE_NOW)));
        assert_eq!(f.secrets[1].value, "mine");
        assert_eq!(f.secrets[1].modified, None, "same name in another category untouched");
        assert!(f.confirm_text.contains("db/pw") && !f.confirm_text.contains("NEWVALUE") && !f.confirm_text.contains("OLDVALUE"), "{}", f.confirm_text);
        assert_eq!(f.stored.clone().unwrap().1, None, "not remembered: the stored token is forgotten");
    }

    #[test]
    fn nothing_to_change_stores_the_configuration_without_a_question() {
        let _g = crate::features::i18n::test_support::lang_guard();
        let mut f = fake(Some(fetched(&[("db/pw", "same")], true)));
        f.category = Some(VAULT_CATEGORY.into());
        f.secrets = vec![SecretEntry::in_category("db/pw", "same", VAULT_CATEGORY)];
        assert_eq!(run(&mut f, 1), Outcome::UpToDate);
        assert_eq!(f.log, ["dialog https://h token=false", "store", "inform"]);
        assert!(f.informed[0].starts_with(&t("openbao.uptodate")), "{}", f.informed[0]);
    }

    #[test]
    fn a_category_that_cannot_be_created_stops_before_any_change() {
        let mut f = fake(Some(fetched(&[("db/pw", "x")], true)));
        f.create_fails = true;
        assert_eq!(run(&mut f, 1), Outcome::Failed);
        assert_eq!(f.log, ["dialog https://h token=false", "confirm", "create", "category_error TooMany"]);
        assert!(f.stored.is_none() && f.secrets.is_empty());
    }

    #[test]
    fn the_plan_is_applied_to_the_vault_as_it_is_after_the_question() {
        // A secret added to the category while the question was open is
        // neither duplicated nor overwritten.
        struct Racing(Fake);
        impl OpenBaoSteps for Racing {
            fn stored(&self) -> (SyncConfig, Zeroizing<String>) { self.0.stored() }
            fn show_dialog(&mut self, c: &SyncConfig, t: &Zeroizing<String>) -> Option<DialogResult> { self.0.show_dialog(c, t) }
            fn still_valid(&self, e: u64) -> bool { self.0.still_valid(e) }
            fn secrets(&self) -> Vec<SecretEntry> { self.0.secrets() }
            fn find_category(&self) -> Result<Option<String>, CategoryError> { self.0.find_category() }
            fn create_category(&mut self) -> Result<String, CategoryError> { self.0.create_category() }
            fn category_error(&mut self, e: &CategoryError) { self.0.category_error(e) }
            fn confirm(&mut self, text: &str) -> bool {
                self.0.secrets.push(SecretEntry::in_category("db/pw", "typed meanwhile", VAULT_CATEGORY));
                self.0.confirm(text)
            }
            fn set_secrets(&mut self, s: Vec<SecretEntry>) { self.0.set_secrets(s) }
            fn now(&self) -> Option<u64> { self.0.now() }
            fn store_settings(&mut self, c: &SyncConfig, t: Option<&str>) { self.0.store_settings(c, t) }
            fn inform(&mut self, text: &str) { self.0.inform(text) }
        }
        let mut f = Racing(fake(Some(fetched(&[("db/pw", "x")], true))));
        f.0.category = Some(VAULT_CATEGORY.into());
        assert_eq!(run(&mut f, 1), Outcome::Imported { added: 0, updated: 0 });
        assert_eq!(f.0.secrets.len(), 1);
        assert_eq!(f.0.secrets[0].value, "typed meanwhile");
    }

    #[test]
    fn the_preview_lists_names_counts_and_skips_but_no_value() {
        let _g = crate::features::i18n::test_support::lang_guard();
        crate::features::i18n::set_language(crate::features::i18n::Language::English);
        let plan = ImportPlan {
            adds: (0..20).map(|i| RemoteSecret { name: format!("n{i}/f"), value: format!("VALUE{i}") }).collect(),
            updates: vec![RemoteSecret { name: "u/f".into(), value: "UPDATED".into() }],
            unchanged: 3,
            ambiguous: vec!["dup/f".into()],
        };
        let report = FetchReport { skipped_folders: 2, skipped_deleted: 1, skipped_invalid: 4, skipped_too_large: 7, ..FetchReport::default() };
        let text = preview_text(&plan, &report, "OpenBao");
        for needle in ["\"OpenBao\"", "20", "n0/f", "n14/f", "u/f", "dup/f", "(+5", "3", "2", "4", "7"] {
            assert!(text.contains(needle), "{needle} missing in {text}");
        }
        assert!(!text.contains("n15/f"), "{text}");
        assert!(!text.contains("VALUE") && !text.contains("UPDATED"), "{text}");
    }

    #[test]
    fn name_list_counts_what_it_does_not_show() {
        let names: Vec<String> = (0..PREVIEW_NAMES + 2).map(|i| format!("k{i}")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let shown = name_list(&refs, "(+{n} more)");
        assert!(shown.starts_with("k0, k1") && shown.ends_with("(+2 more)"), "{shown}");
        assert_eq!(name_list(&["a"], "(+{n})"), "a");
        assert_eq!(name_list(&[], "(+{n})"), "");
    }

    /// Wiring the fake cannot see: the menu runs the flow with the epoch
    /// read before the dialog, and the window's steps use the shared
    /// checks (`still_valid`, `confirm`, `inform`).
    #[test]
    fn the_window_runs_the_flow_with_the_shared_checks() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("ui").join("editor");
        let ops = crate::read_source(dir.join("openbao_ops.rs"));
        let entry = &ops[ops.find("pub(super) fn on_openbao_sync(").unwrap()..];
        let entry = &entry[..entry.find("\n    }\n").unwrap()];
        assert!(entry.contains("let epoch = self.lock_epoch();"), "{entry}");
        assert!(entry.contains("super::openbao_flow::run(&mut FormOpenBaoSteps { form: self }, epoch)"), "{entry}");
        for wire in ["self.form.still_valid(epoch)", "self.form.confirm(&nwg::MessageParams", "self.form.inform(&t(\"openbao.title\"), text)"] {
            assert!(ops.contains(wire), "{wire}");
        }
        let palette = crate::read_source(dir.join("palette_ops.rs"));
        assert!(palette.contains("OpenBaoSync => self.on_openbao_sync(),") && palette.contains("OpenBaoSync => &self.menu_tools_openbao,"));
        let build = crate::read_source(dir.join("build.rs"));
        assert!(build.contains(".text(&t(\"menu.tools.openbao\"))\n            .parent(&menu_tools)"), "under Tools, greyed with it while locked");
    }

    /// The window stores the configuration through the tested function
    /// (`openbao::store_in_settings`: token replaced in place or forgotten).
    #[test]
    fn the_window_stores_through_the_tested_function() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("ui").join("editor");
        let ops = crate::read_source(dir.join("openbao_ops.rs"));
        let store = &ops[ops.find("fn store_settings(").unwrap()..];
        let store = &store[..store.find("\n    }\n").unwrap()];
        assert!(store.contains("crate::features::openbao::store_in_settings(&mut self.form.settings.borrow_mut(), config, token);"), "{store}");
        assert!(store.contains("self.form.mark_modified();"), "{store}");
    }

    /// A backup or exe import keeps this note's token only through
    /// `keep_local_secrets` (same server only), applied before the imported
    /// settings replace the current ones.
    #[test]
    fn an_import_applies_keep_local_secrets_before_replacing_the_settings() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("ui").join("editor");
        let ops = crate::read_source(dir.join("backup_ops.rs"));
        let apply = &ops[ops.find("pub(super) fn apply_backup(").unwrap()..];
        let apply = &apply[..apply.find("\n    }\n").unwrap()];
        let keep = apply.find("crate::features::backup::keep_local_secrets(&current, &mut settings);").expect("keep_local_secrets called");
        let replace = apply.find("*self.settings.borrow_mut() = settings;").expect("settings replaced");
        assert!(keep < replace, "{apply}");
    }

    #[test]
    fn every_openbao_text_exists_in_every_language() {
        use crate::features::i18n::{get, set_language, Language};
        let _g = crate::features::i18n::test_support::lang_guard();
        let keys = [
            "menu.tools.openbao", "openbao.title", "openbao.url", "openbao.mount", "openbao.path", "openbao.token",
            "openbao.token.stored", "openbao.remember", "openbao.fetch", "openbao.cancel_request", "openbao.close",
            "openbao.fetching", "openbao.cancelled", "openbao.preview", "openbao.preview.add", "openbao.preview.update",
            "openbao.preview.more", "openbao.preview.ambiguous", "openbao.preview.skipped", "openbao.uptodate", "openbao.done",
            "openbao.err.invalid_url", "openbao.err.insecure_url", "openbao.err.invalid_mount", "openbao.err.invalid_path",
            "openbao.err.empty_token", "openbao.err.invalid_token", "openbao.err.forbidden", "openbao.err.not_found",
            "openbao.err.status", "openbao.err.network", "openbao.err.timeout", "openbao.err.invalid_response",
            "openbao.err.too_large", "openbao.err.too_many_keys", "openbao.err.cancelled",
            "openbao.err.too_much_data", "openbao.err.token_other_server",
        ];
        for lang in [Language::English, Language::French, Language::Spanish, Language::German] {
            set_language(lang);
            for key in keys {
                assert!(!get(key).starts_with('['), "{key} missing in {lang:?}");
            }
            for (key, vars) in [
                ("openbao.preview", &["{category}", "{adds}", "{updates}", "{details}"][..]),
                ("openbao.preview.add", &["{names}"][..]),
                ("openbao.preview.update", &["{names}"][..]),
                ("openbao.preview.more", &["{n}"][..]),
                ("openbao.preview.ambiguous", &["{names}"][..]),
                ("openbao.preview.skipped", &["{unchanged}", "{folders}", "{deleted}", "{invalid}", "{large}"][..]),
                ("openbao.err.too_much_data", &["{max}", "{fields}"][..]),
                ("openbao.done", &["{added}", "{updated}", "{category}"][..]),
                ("openbao.fetching", &["{host}"][..]),
                ("openbao.err.status", &["{status}"][..]),
                ("openbao.err.network", &["{detail}"][..]),
                ("openbao.err.invalid_response", &["{detail}"][..]),
                ("openbao.err.too_many_keys", &["{count}", "{max}"][..]),
            ] {
                for v in vars {
                    assert!(get(key).contains(v), "{key} of {lang:?} lacks {v}");
                }
            }
        }
        set_language(Language::English);
    }
}
