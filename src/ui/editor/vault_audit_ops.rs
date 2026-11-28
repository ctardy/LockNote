// Vault audit (Tools > Vault Audit..., command palette).
// Part of the EditorForm implementation. The checks are
// `features::vault::audit`, the window `ui::dialogs::vault_audit`.
//
// Editor-window rules: nothing while the input is blocked; the report is
// made from the vault panel's borrow (names, categories, indexes: no value)
// and the borrow is dropped before the window opens; a lock answers the
// window harmlessly (WM_CLOSE, no choice) and a choice is applied only if
// `still_valid(epoch)` and the input is not blocked. The sequence is behind
// `AuditSteps`, driven by a recording fake in the tests below.
//
// Logs: counts only (`vault_audit: report total=.. duplicates=.. weak=..
// skipped=.. old=..`), never a name or a value.

#[allow(unused_imports)]
use super::*;

use crate::features::vault::audit::{Item, Report};

/// What the sequence needs from the window.
pub(super) trait AuditSteps {
    fn input_blocked(&self) -> bool;
    fn epoch(&self) -> u64;
    fn still_valid(&self, epoch: u64) -> bool;
    /// The report on the vault as it is now (no borrow kept).
    fn collect_report(&self) -> Report;
    /// Show the window; the secret the user chose to open, if any.
    fn show_dialog(&self, report: Report) -> Option<Item>;
    /// Open the vault panel on the secret, or with its name searched.
    fn open_vault(&self, index: usize, name: &str, category: &str);
}

/// The whole sequence: report, window, open the chosen secret.
pub(super) fn run<S: AuditSteps>(s: &S) {
    if s.input_blocked() {
        return;
    }
    let epoch = s.epoch();
    let report = s.collect_report();
    eprintln!(
        "INFO vault_audit: report total={} duplicate_groups={} duplicates={} weak={} skipped={} old={}",
        report.total,
        report.duplicates.len(),
        report.duplicate_count(),
        report.weak.len(),
        report.skipped.len(),
        report.old.len()
    );
    let Some(item) = s.show_dialog(report) else { return };
    // A lock (curtain) while the window was open: the choice is dropped.
    if !s.still_valid(epoch) || s.input_blocked() {
        eprintln!("INFO vault_audit: choice dropped, the note locked meanwhile");
        return;
    }
    eprintln!("INFO vault_audit: open vault");
    s.open_vault(item.index, &item.name, &item.category);
}

/// `AuditSteps` on the real window.
pub(super) struct FormAuditSteps<'a> {
    pub(super) form: &'a EditorForm,
}

impl AuditSteps for FormAuditSteps<'_> {
    fn input_blocked(&self) -> bool {
        self.form.input_blocked()
    }
    fn epoch(&self) -> u64 {
        self.form.lock_epoch()
    }
    fn still_valid(&self, epoch: u64) -> bool {
        self.form.still_valid(epoch)
    }
    fn collect_report(&self) -> Report {
        // An unreadable clock is logged (vault_now) and lists nothing as old.
        self.form.vault_panel.audit(self.form.vault_now())
    }
    fn show_dialog(&self, report: Report) -> Option<Item> {
        crate::ui::dialogs::vault_audit::VaultAuditDialog::show(report, Some(self.form.window.handle))
    }
    fn open_vault(&self, index: usize, name: &str, category: &str) {
        self.form.open_vault_on_secret(index, name, category);
    }
}

impl EditorForm {
    /// Tools > Vault Audit... (and the command palette).
    pub(super) fn on_vault_audit(&self) {
        run(&FormAuditSteps { form: self });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    /// Records the steps; `lock_in_dialog` simulates a lock (curtain) while
    /// the window is open, `answer` is what the window returns.
    struct Fake {
        log: RefCell<Vec<String>>,
        blocked: Cell<bool>,
        epoch: Cell<u64>,
        lock_in_dialog: bool,
        relock_in_dialog: bool,
        curtain_in_dialog: bool,
        answer: Option<Item>,
    }

    impl Fake {
        fn new(answer: Option<Item>) -> Self {
            Fake {
                log: RefCell::new(Vec::new()),
                blocked: Cell::new(false),
                epoch: Cell::new(3),
                lock_in_dialog: false,
                relock_in_dialog: false,
                curtain_in_dialog: false,
                answer,
            }
        }
        fn log(&self) -> Vec<String> {
            self.log.borrow().clone()
        }
        fn push(&self, s: impl Into<String>) {
            self.log.borrow_mut().push(s.into());
        }
    }

    impl AuditSteps for Fake {
        fn input_blocked(&self) -> bool {
            self.blocked.get()
        }
        fn epoch(&self) -> u64 {
            self.epoch.get()
        }
        fn still_valid(&self, epoch: u64) -> bool {
            epoch == self.epoch.get()
        }
        fn collect_report(&self) -> Report {
            self.push("report");
            Report { total: 2, ..Report::default() }
        }
        fn show_dialog(&self, report: Report) -> Option<Item> {
            self.push(format!("dialog total={}", report.total));
            if self.lock_in_dialog {
                self.epoch.set(self.epoch.get() + 1);
                self.blocked.set(true);
            }
            if self.relock_in_dialog {
                // Locked then unlocked while open: epoch moved, input free.
                self.epoch.set(self.epoch.get() + 1);
            }
            if self.curtain_in_dialog {
                // The curtain is up but the epoch has not moved yet.
                self.blocked.set(true);
            }
            self.answer.clone()
        }
        fn open_vault(&self, index: usize, name: &str, category: &str) {
            self.push(format!("vault {} {} {}", index, category, name));
        }
    }

    fn item() -> Item {
        Item { index: 4, name: "Bank".into(), category: "Finance".into() }
    }

    #[test]
    fn a_chosen_secret_opens_the_vault_on_it() {
        let f = Fake::new(Some(item()));
        run(&f);
        assert_eq!(f.log(), ["report", "dialog total=2", "vault 4 Finance Bank"]);
    }

    #[test]
    fn closing_the_window_changes_nothing() {
        let f = Fake::new(None);
        run(&f);
        assert_eq!(f.log(), ["report", "dialog total=2"]);
    }

    #[test]
    fn nothing_opens_while_the_input_is_blocked() {
        let f = Fake::new(Some(item()));
        f.blocked.set(true);
        run(&f);
        assert!(f.log().is_empty(), "{:?}", f.log());
    }

    #[test]
    fn a_lock_while_the_window_is_open_drops_the_choice() {
        let mut f = Fake::new(Some(item()));
        f.lock_in_dialog = true;
        run(&f);
        assert_eq!(f.log(), ["report", "dialog total=2"]);
    }

    #[test]
    fn a_lock_and_unlock_while_the_window_is_open_drops_the_choice() {
        let mut f = Fake::new(Some(item()));
        f.relock_in_dialog = true;
        run(&f);
        assert_eq!(f.log(), ["report", "dialog total=2"]);
    }

    #[test]
    fn a_curtain_up_while_the_window_is_open_drops_the_choice() {
        let mut f = Fake::new(Some(item()));
        f.curtain_in_dialog = true;
        run(&f);
        assert_eq!(f.log(), ["report", "dialog total=2"]);
    }

    /// The real steps use the window's own checks, the menu and the palette
    /// reach the flow, and the vault panel makes the report from its own
    /// borrow (no clone of the secrets, no value handed out).
    #[test]
    fn the_flow_is_wired_to_the_window() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("ui");
        let ops = crate::read_source(dir.join("editor").join("vault_audit_ops.rs"));
        let code = &ops[..ops.find("#[cfg(test)]").expect("test module")];
        assert!(code.contains("self.form.still_valid(epoch)"));
        assert!(code.contains("self.form.input_blocked()"));
        assert!(code.contains("self.form.vault_panel.audit(self.form.vault_now())"), "the audit is made at the window's clock");
        assert!(code.contains("run(&FormAuditSteps { form: self })"));
        let table = crate::read_source(dir.join("editor").join("palette_ops.rs"));
        assert!(table.contains("VaultAudit => &self.menu_tools_vault_audit,"));
        assert!(table.contains("VaultAudit => self.on_vault_audit(),"));
        let panel = crate::read_source(dir.join("vault_panel.rs"));
        assert!(panel.contains("crate::features::vault::audit::audit_at(&self.secrets.borrow(), now)"));
    }
}
