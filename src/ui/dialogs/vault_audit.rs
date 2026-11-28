// VaultAuditDialog — Tools > Vault Audit...: the secrets that share a value
// and the weak ones, read only.
//
// Layout:
//   [summary: "12 secrets checked on this computer, nothing sent: ..."]
//   [list ..........................................................]
//   [                                          [Open in vault] [Close]]
//
// The window shows the report it is given (`features::vault::audit`):
// names, categories and the rules broken, never a value (the report has no
// value field). Enter, a double click or Open in vault on a secret's row
// returns that secret; the caller opens the vault panel on it after its own
// checks (lock epoch, input not blocked). A heading row opens nothing. A
// lock closes the window like Close (WM_CLOSE, no choice).

use native_windows_gui as nwg;
use std::cell::RefCell;
use std::rc::Rc;

use crate::features::vault::audit::{Item, Report, Skip, WeakReason};

fn t(key: &str) -> String {
    crate::features::i18n::get(key).to_string()
}

/// One line of the list and the secret it opens (`None`: a heading).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Row {
    pub text: String,
    pub target: Option<Item>,
}

/// The text of a weak rule (`t`: the i18n lookup).
fn reason_text(r: WeakReason, t: &dyn Fn(&str) -> String) -> String {
    match r {
        WeakReason::TooShort => t("audit.reason.short"),
        WeakReason::OneClass => t("audit.reason.oneclass"),
        WeakReason::Sequence => t("audit.reason.sequence"),
        WeakReason::Repetition => t("audit.reason.repetition"),
        WeakReason::Common => t("audit.reason.common"),
    }
}

/// Why a value was not checked, as text.
fn skip_text(s: Skip, t: &dyn Fn(&str) -> String) -> String {
    match s {
        Skip::Empty => t("audit.skip.empty"),
        Skip::MultiLine => t("audit.skip.multiline"),
        Skip::SshKey => t("audit.skip.ssh"),
        Skip::OtpAuth => t("audit.skip.otpauth"),
    }
}

/// The list rows of `report`, texts through `t` (the i18n lookup): one
/// section per kind found (duplicates, weak, not checked), a heading row
/// then one row per secret.
pub(crate) fn rows(report: &Report, t: &dyn Fn(&str) -> String) -> Vec<Row> {
    // One pass: a name holding "{category}" is shown as it is.
    let label = |item: &Item| {
        crate::ui::search_all::fill(&t("audit.row"), &[("{name}", &item.name), ("{category}", &item.category)])
    };
    let heading = |text: String| Row { text, target: None };
    let mut out = Vec::new();
    if !report.duplicates.is_empty() {
        out.push(heading(t("audit.section.duplicates").replace("{n}", &report.duplicates.len().to_string())));
        for (k, group) in report.duplicates.iter().enumerate() {
            out.push(heading(format!("    {}", t("audit.group").replace("{n}", &(k + 1).to_string()))));
            for item in group {
                out.push(Row { text: format!("        {}", label(item)), target: Some(item.clone()) });
            }
        }
    }
    if !report.weak.is_empty() {
        out.push(heading(t("audit.section.weak").replace("{n}", &report.weak.len().to_string())));
        for w in &report.weak {
            let reasons: Vec<String> = w.reasons.iter().map(|&r| reason_text(r, t)).collect();
            out.push(Row { text: format!("    {}: {}", label(&w.item), reasons.join(", ")), target: Some(w.item.clone()) });
        }
    }
    if !report.old.is_empty() {
        out.push(heading(t("audit.section.old").replace("{n}", &report.old.len().to_string())));
        for o in &report.old {
            let age = t("audit.old.age").replace("{days}", &o.days.to_string());
            out.push(Row { text: format!("    {}: {}", label(&o.item), age), target: Some(o.item.clone()) });
        }
    }
    if !report.skipped.is_empty() {
        out.push(heading(t("audit.section.skipped").replace("{n}", &report.skipped.len().to_string())));
        for s in &report.skipped {
            out.push(Row { text: format!("    {}: {}", label(&s.item), skip_text(s.why, t)), target: Some(s.item.clone()) });
        }
    }
    out
}

/// The line above the list: the duplicates and weak values, then the
/// passwords unchanged for more than a year when there are some.
pub(crate) fn summary(report: &Report, t: &dyn Fn(&str) -> String) -> String {
    if report.total == 0 {
        return t("audit.summary.empty");
    }
    let mut out = if report.duplicates.is_empty() && report.weak.is_empty() {
        t("audit.summary.clean").replace("{total}", &report.total.to_string())
    } else {
        t("audit.summary.found")
            .replace("{total}", &report.total.to_string())
            .replace("{dup}", &report.duplicate_count().to_string())
            .replace("{weak}", &report.weak.len().to_string())
    };
    if !report.old.is_empty() {
        out.push(' ');
        out.push_str(&t("audit.summary.old").replace("{old}", &report.old.len().to_string()));
    }
    out
}

pub struct VaultAuditDialog;

impl VaultAuditDialog {
    /// Show `report`. `owner` is disabled while the window is open. `None`:
    /// closed (or by a lock) without a choice.
    pub fn show(report: Report, owner: Option<nwg::ControlHandle>) -> Option<Item> {
        let _owner_disabled = super::disable_owner(owner, true);

        let mut window = Default::default();
        nwg::Window::builder()
            .size((680, 460))
            .position((300, 200))
            .title(&t("audit.title"))
            .flags(nwg::WindowFlags::WINDOW | nwg::WindowFlags::VISIBLE)
            .build(&mut window)
            .expect("Failed to build VaultAuditDialog window");

        super::apply_dialog_theme(&window);

        let mut font = Default::default();
        nwg::Font::builder().family("Segoe UI").size(16).build(&mut font).expect("Failed to build font");

        let mut lbl_summary = Default::default();
        nwg::Label::builder()
            .text(&summary(&report, &t))
            .parent(&window)
            .position((15, 12))
            .size((650, 36))
            .font(Some(&font))
            .build(&mut lbl_summary)
            .expect("lbl_summary");

        let rows = rows(&report, &t);
        let mut list: nwg::ListBox<String> = Default::default();
        nwg::ListBox::builder()
            .parent(&window)
            .position((15, 52))
            .size((650, 330))
            .font(Some(&font))
            .collection(rows.iter().map(|r| r.text.clone()).collect())
            .focus(true)
            .build(&mut list)
            .expect("audit list");

        let mut btn_open = Default::default();
        nwg::Button::builder()
            .text(&t("audit.open"))
            .parent(&window)
            .position((420, 395))
            .size((145, 30))
            .font(Some(&font))
            .build(&mut btn_open)
            .expect("btn_open");

        let mut btn_close = Default::default();
        nwg::Button::builder()
            .text(&t("search.close"))
            .parent(&window)
            .position((570, 395))
            .size((95, 30))
            .font(Some(&font))
            .build(&mut btn_close)
            .expect("btn_close");

        // Enter = Open in vault (a heading row opens nothing).
        super::bind_enter_to_button(window.handle, btn_open.handle);

        let window_handle = window.handle;
        let list_h = list.handle;
        let open_h = btn_open.handle;
        let close_h = btn_close.handle;

        let chosen: Rc<RefCell<Option<Item>>> = Rc::new(RefCell::new(None));
        let chosen_h = chosen.clone();
        let activate = move |row: Option<usize>| {
            if let Some(item) = row.and_then(|r| rows.get(r)).and_then(|r| r.target.clone()) {
                *chosen_h.borrow_mut() = Some(item);
                nwg::stop_thread_dispatch();
            }
        };

        let handler = nwg::full_bind_event_handler(&window_handle, move |evt, _data, handle| match evt {
            nwg::Event::OnListBoxDoubleClick if handle == list_h => activate(list.selection()),
            nwg::Event::OnButtonClick if handle == open_h => activate(list.selection()),
            nwg::Event::OnButtonClick if handle == close_h => nwg::stop_thread_dispatch(),
            // Also the lock's harmless answer (WM_CLOSE): no choice.
            nwg::Event::OnWindowClose => nwg::stop_thread_dispatch(),
            _ => {}
        });

        nwg::dispatch_thread_events();
        nwg::unbind_event_handler(&handler);

        let item = chosen.borrow_mut().take();
        item
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::vault::audit::{audit, audit_at, Old, Skipped, Weak, OLD_AFTER_SECS};
    use crate::features::vault::SecretEntry;

    fn tr(key: &str) -> String {
        match key {
            "audit.row" => "{name} ({category})".into(),
            k => format!("<{k}>"),
        }
    }

    fn item(i: usize, name: &str) -> Item {
        Item { index: i, name: name.into(), category: "C".into() }
    }

    #[test]
    fn rows_have_a_heading_per_section_and_one_row_per_secret() {
        let report = Report {
            total: 5,
            duplicates: vec![vec![item(0, "A"), item(2, "B")]],
            weak: vec![Weak { item: item(1, "W"), reasons: vec![WeakReason::TooShort, WeakReason::Common] }],
            skipped: vec![Skipped { item: item(3, "K"), why: Skip::SshKey }],
            old: vec![Old { item: item(4, "O"), days: 400 }],
        };
        let r = rows(&report, &tr);
        let texts: Vec<&str> = r.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "<audit.section.duplicates>",
                "    <audit.group>",
                "        A (C)",
                "        B (C)",
                "<audit.section.weak>",
                "    W (C): <audit.reason.short>, <audit.reason.common>",
                "<audit.section.old>",
                "    O (C): <audit.old.age>",
                "<audit.section.skipped>",
                "    K (C): <audit.skip.ssh>",
            ]
        );
        let targets: Vec<Option<usize>> = r.iter().map(|r| r.target.as_ref().map(|i| i.index)).collect();
        assert_eq!(targets, [None, None, Some(0), Some(2), None, Some(1), None, Some(4), None, Some(3)]);
    }

    /// A name or category holding a placeholder is shown as it is: the row
    /// is filled in one pass.
    #[test]
    fn a_placeholder_in_a_name_is_not_filled_again() {
        let odd = Item { index: 0, name: "x {category}".into(), category: "{name}".into() };
        let report = Report { total: 1, weak: vec![Weak { item: odd, reasons: vec![WeakReason::TooShort] }], ..Report::default() };
        let r = rows(&report, &tr);
        assert_eq!(r[1].text, "    x {category} ({name}): <audit.reason.short>");
    }

    #[test]
    fn an_empty_or_clean_vault_has_no_rows_and_says_so() {
        let empty = Report::default();
        assert!(rows(&empty, &tr).is_empty());
        assert_eq!(summary(&empty, &tr), "<audit.summary.empty>");
        let clean = audit(&[SecretEntry::in_category("Bank", "t7#Kq9!vWz2@Lp", "Finance")]);
        assert!(rows(&clean, &tr).is_empty());
        assert_eq!(summary(&clean, &tr), "<audit.summary.clean>");
    }

    #[test]
    fn one_kind_of_finding_alone_is_still_reported() {
        let dup_only = audit(&[
            SecretEntry::in_category("A", "same-Value-42!x", "General"),
            SecretEntry::in_category("B", "same-Value-42!x", "General"),
        ]);
        assert!(dup_only.weak.is_empty() && !dup_only.duplicates.is_empty(), "{dup_only:?}");
        assert_eq!(summary(&dup_only, &tr), "<audit.summary.found>");
        let weak_only = audit(&[SecretEntry::in_category("A", "aaaa", "General")]);
        assert!(weak_only.duplicates.is_empty() && !weak_only.weak.is_empty(), "{weak_only:?}");
        assert_eq!(summary(&weak_only, &tr), "<audit.summary.found>");
        // Old passwords alone: the clean line, then the old one.
        let now = 1_800_000_000;
        let old_only = audit_at(&[SecretEntry::in_category("A", "t7#Kq9!vWz2@Lp", "General").with_history(None, Some(now - OLD_AFTER_SECS - 1))], Some(now));
        assert!(old_only.duplicates.is_empty() && old_only.weak.is_empty() && old_only.old.len() == 1, "{old_only:?}");
        assert_eq!(summary(&old_only, &tr), "<audit.summary.clean> <audit.summary.old>");
        assert_eq!(rows(&old_only, &tr).len(), 2);
    }

    #[test]
    fn the_lock_close_ends_the_window_loop() {
        // The lock closes the window with WM_CLOSE (cancel_open_dialogs):
        // only this arm ends its modal loop, without a choice.
        let src = crate::read_source("src/ui/dialogs/vault_audit.rs");
        let code = &src[..src.find("#[cfg(test)]").expect("test module")];
        let code: String = code.split_whitespace().collect();
        assert!(code.contains("nwg::Event::OnWindowClose=>nwg::stop_thread_dispatch(),"), "OnWindowClose arm missing");
    }

    #[test]
    fn the_texts_exist_in_every_language_with_their_placeholders() {
        use crate::features::i18n::{get, set_language, Language};
        let _g = crate::features::i18n::test_support::lang_guard();
        let now = 1_800_000_000;
        let report = audit_at(
            &[
                SecretEntry::in_category("A", "same-Value-42!x", "General"),
                SecretEntry::in_category("B", "same-Value-42!x", "General"),
                SecretEntry::in_category("C", "aaaa", "General"),
                SecretEntry::in_category("D", "t7#Kq9!vWz2@Lp", "General").with_history(None, Some(now - 500 * 86_400)),
            ],
            Some(now),
        );
        assert_eq!(report.old.len(), 1);
        for lang in [Language::English, Language::French, Language::Spanish, Language::German] {
            set_language(lang);
            let tr = |k: &str| get(k).to_string();
            let s = summary(&report, &tr);
            assert!(s.contains('4') && s.contains('2') && s.contains('1') && !s.contains('{'), "{lang:?}: {s}");
            assert!(rows(&report, &tr).iter().any(|r| r.text.contains("500")), "{lang:?}: the age in days");
            for row in rows(&report, &tr) {
                assert!(!row.text.contains('{') && !row.text.contains("audit."), "{lang:?}: {}", row.text);
            }
            for key in [
                "audit.reason.short", "audit.reason.oneclass", "audit.reason.sequence", "audit.reason.repetition",
                "audit.reason.common", "audit.skip.empty", "audit.skip.multiline", "audit.skip.ssh",
                "audit.skip.otpauth", "audit.title", "audit.open", "audit.section.skipped",
                "audit.section.old", "audit.old.age", "audit.summary.old",
            ] {
                assert!(!get(key).starts_with('['), "{key} missing for {lang:?}");
            }
            let clean = summary(&Report { total: 7, ..Report::default() }, &tr);
            assert!(clean.contains('7') && !clean.contains('{'), "{lang:?}: {clean}");
            assert!(!summary(&Report::default(), &tr).is_empty());
        }
        set_language(Language::English);
    }

    /// Tools > Vault Audit has an access key no other Tools item uses, in
    /// every language.
    #[test]
    fn menu_access_key_is_free_in_the_tools_menu() {
        use crate::features::i18n::{get, set_language, Language};
        let key_of = |label: &str| -> Option<char> {
            let i = label.find('&')?;
            label[i + 1..].chars().next().and_then(|c| c.to_lowercase().next())
        };
        let tools = [
            "menu.view.vault", "menu.tools.prompts", "menu.tools.totp", "menu.tools.attachments",
            "menu.tools.passgen", "menu.tools.stego", "menu.tools.ssh",
        ];
        let _g = crate::features::i18n::test_support::lang_guard();
        for lang in [Language::English, Language::French, Language::Spanish, Language::German] {
            set_language(lang);
            let mine = key_of(get("menu.tools.vault_audit")).unwrap_or_else(|| panic!("no access key {lang:?}"));
            for item in tools {
                assert_ne!(key_of(get(item)), Some(mine), "{item} of {lang:?}");
            }
        }
        set_language(Language::English);
    }

    /// No secret value reaches the window: it never reads one.
    #[test]
    fn no_secret_value_reaches_the_dialog() {
        let src = crate::read_source("src/ui/dialogs/vault_audit.rs");
        let code = &src[..src.find("#[cfg(test)]").expect("test module")];
        for needle in [".value", "get_secrets", "copy_secret_value", "SecretEntry"] {
            assert!(!code.contains(needle), "{needle}");
        }
    }
}
