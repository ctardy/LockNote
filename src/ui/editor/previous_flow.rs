// Vault panel > right click on a secret > Restore / Clear previous value,
// behind a trait: confirm, then change the secret only if no lock happened
// while the question was open (`still_valid`) and the secret is still the
// one asked about (an import may have replaced the vault meanwhile).
// `FormPreviousSteps` (vault_ops.rs) implements the steps on the window; the
// tests below drive the sequence with a recording fake.

use crate::features::vault::SecretEntry;

/// What is done to the previous value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PreviousAction {
    /// Value and previous value swapped, dated now.
    Restore,
    /// Previous value deleted; value and date kept.
    Clear,
}

/// What the sequence needs from the window.
pub(super) trait PreviousSteps {
    /// A copy of the secret (wiped on drop): no borrow crosses the question.
    fn secret(&self, index: usize) -> Option<SecretEntry>;
    fn lock_epoch(&self) -> u64;
    /// The Yes/No question (`EditorForm::confirm`), naming the secret.
    fn confirm(&mut self, action: PreviousAction, name: &str) -> bool;
    fn still_valid(&self, epoch: u64) -> bool;
    /// Now in Unix seconds; `None` when the clock is unreadable.
    fn now(&self) -> Option<u64>;
    /// Replace the secret at `index` only if it is still `original`.
    fn replace_if_unchanged(&mut self, index: usize, original: &SecretEntry, entry: SecretEntry) -> bool;
    /// The tree rebuilt with the secret selected, the note marked modified.
    fn show_changed(&mut self, index: usize);
    /// Tell the user the secret changed meanwhile: nothing was saved.
    fn tell_gone(&mut self);
}

/// How a run ended (logged by the caller).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PreviousOutcome {
    /// No secret at that index (a bug or a stale selection): nothing asked.
    NoSecret,
    /// The secret has no previous value (the menu item is greyed): nothing asked.
    NoPrevious,
    Cancelled,
    /// The note locked while the question was open: nothing done.
    DroppedLocked,
    /// The secret changed meanwhile (import): nothing done, the user told.
    Gone,
    Restored,
    Cleared,
}

pub(super) fn run_previous<S: PreviousSteps>(s: &mut S, index: usize, action: PreviousAction) -> PreviousOutcome {
    let Some(secret) = s.secret(index) else {
        return PreviousOutcome::NoSecret;
    };
    if secret.previous.is_none() {
        return PreviousOutcome::NoPrevious;
    }
    let epoch = s.lock_epoch();
    if !s.confirm(action, &secret.name) {
        return PreviousOutcome::Cancelled;
    }
    if !s.still_valid(epoch) {
        return PreviousOutcome::DroppedLocked;
    }
    let (entry, done) = match action {
        PreviousAction::Restore => match secret.restored(s.now()) {
            Some(e) => (e, PreviousOutcome::Restored),
            None => return PreviousOutcome::NoPrevious,
        },
        PreviousAction::Clear => (secret.without_previous(), PreviousOutcome::Cleared),
    };
    if !s.replace_if_unchanged(index, &secret, entry) {
        s.tell_gone();
        return PreviousOutcome::Gone;
    }
    s.show_changed(index);
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Records the steps in order; `vault` is the panel's list, `answer`
    /// what the question returns, `lock_during_question` moves the epoch
    /// and `import_during_question` replaces the vault while it is open.
    struct Fake {
        vault: Vec<SecretEntry>,
        answer: bool,
        lock_during_question: bool,
        import_during_question: bool,
        epoch: u64,
        now: Option<u64>,
        log: Vec<String>,
    }

    impl Fake {
        fn new(vault: Vec<SecretEntry>, answer: bool) -> Self {
            Fake { vault, answer, lock_during_question: false, import_during_question: false, epoch: 3, now: Some(500), log: Vec::new() }
        }
    }

    impl PreviousSteps for Fake {
        fn secret(&self, index: usize) -> Option<SecretEntry> {
            self.vault.get(index).cloned()
        }
        fn lock_epoch(&self) -> u64 {
            self.epoch
        }
        fn confirm(&mut self, action: PreviousAction, name: &str) -> bool {
            self.log.push(format!("confirm {:?} {}", action, name));
            if self.lock_during_question {
                self.epoch += 1;
            }
            if self.import_during_question {
                self.vault = vec![SecretEntry::in_category("imported", "x", "General")];
            }
            self.answer
        }
        fn still_valid(&self, epoch: u64) -> bool {
            epoch == self.epoch
        }
        fn now(&self) -> Option<u64> {
            self.now
        }
        fn replace_if_unchanged(&mut self, index: usize, original: &SecretEntry, entry: SecretEntry) -> bool {
            match self.vault.get_mut(index) {
                Some(slot) if slot == original => {
                    *slot = entry;
                    self.log.push(format!("replace {}", index));
                    true
                }
                _ => false,
            }
        }
        fn show_changed(&mut self, index: usize) {
            self.log.push(format!("show {}", index));
        }
        fn tell_gone(&mut self) {
            self.log.push("gone".into());
        }
    }

    fn with_previous() -> Vec<SecretEntry> {
        vec![
            SecretEntry::in_category("a", "1", "General"),
            SecretEntry::in_category("gmail", "new", "Email").with_history(Some("old".into()), Some(100)),
        ]
    }

    #[test]
    fn restore_swaps_after_yes_and_dates_the_change() {
        let mut f = Fake::new(with_previous(), true);
        assert_eq!(run_previous(&mut f, 1, PreviousAction::Restore), PreviousOutcome::Restored);
        assert_eq!(f.log, ["confirm Restore gmail", "replace 1", "show 1"]);
        assert_eq!(f.vault[1], SecretEntry::in_category("gmail", "old", "Email").with_history(Some("new".into()), Some(500)));
    }

    #[test]
    fn clear_drops_the_previous_value_only() {
        let mut f = Fake::new(with_previous(), true);
        assert_eq!(run_previous(&mut f, 1, PreviousAction::Clear), PreviousOutcome::Cleared);
        assert_eq!(f.log, ["confirm Clear gmail", "replace 1", "show 1"]);
        assert_eq!(f.vault[1], SecretEntry::in_category("gmail", "new", "Email").with_history(None, Some(100)));
    }

    #[test]
    fn no_changes_anything() {
        for action in [PreviousAction::Restore, PreviousAction::Clear] {
            let mut f = Fake::new(with_previous(), false);
            assert_eq!(run_previous(&mut f, 1, action), PreviousOutcome::Cancelled);
            assert_eq!(f.log.len(), 1, "{:?}", f.log);
            assert_eq!(f.vault, with_previous());
        }
    }

    #[test]
    fn a_lock_during_the_question_drops_the_answer() {
        let mut f = Fake::new(with_previous(), true);
        f.lock_during_question = true;
        assert_eq!(run_previous(&mut f, 1, PreviousAction::Restore), PreviousOutcome::DroppedLocked);
        assert_eq!(f.log, ["confirm Restore gmail"]);
        assert_eq!(f.vault, with_previous());
    }

    #[test]
    fn an_import_during_the_question_changes_nothing_and_says_so() {
        let mut f = Fake::new(with_previous(), true);
        f.import_during_question = true;
        assert_eq!(run_previous(&mut f, 1, PreviousAction::Clear), PreviousOutcome::Gone);
        assert_eq!(f.log, ["confirm Clear gmail", "gone"]);
        assert_eq!(f.vault, vec![SecretEntry::in_category("imported", "x", "General")]);
    }

    #[test]
    fn nothing_is_asked_without_a_previous_value_or_a_secret() {
        let mut f = Fake::new(with_previous(), true);
        assert_eq!(run_previous(&mut f, 0, PreviousAction::Restore), PreviousOutcome::NoPrevious);
        assert_eq!(run_previous(&mut f, 9, PreviousAction::Clear), PreviousOutcome::NoSecret);
        assert!(f.log.is_empty(), "{:?}", f.log);
    }

    /// Clock unreadable: restored with an unknown date, never the old one.
    #[test]
    fn restore_with_an_unreadable_clock_leaves_the_date_unknown() {
        let mut f = Fake::new(with_previous(), true);
        f.now = None;
        assert_eq!(run_previous(&mut f, 1, PreviousAction::Restore), PreviousOutcome::Restored);
        assert_eq!(f.vault[1].modified, None);
    }

    /// The date of a change is shown on the local clock: shaped like a
    /// timestamp, refused out of range, and converting it back to UTC with
    /// the machine's time zone gives the instant itself (a UTC date shown
    /// as local fails wherever the zone is not UTC at that date).
    #[test]
    fn local_date_of_a_change_is_shaped_like_a_timestamp_or_refused() {
        // Out of FILETIME range: an error (the caller shows UTC), no panic.
        assert!(crate::ui::editor::format_unix_local(u64::MAX).is_err());
        assert!(crate::ui::editor::format_unix_local(u64::MAX / 10_000_000).is_err());
        // A known date: "YYYY-MM-DD hh:mm:ss" in the machine's time zone,
        // which is at most 14 hours away from UTC (2025-11-28 11:06:40).
        let shown = crate::ui::editor::format_unix_local(1_764_328_000).unwrap();
        let b = shown.as_bytes();
        assert_eq!(b.len(), 19, "{}", shown);
        for (i, c) in b.iter().enumerate() {
            match i {
                4 | 7 => assert_eq!(*c, b'-', "{}", shown),
                10 => assert_eq!(*c, b' ', "{}", shown),
                13 | 16 => assert_eq!(*c, b':', "{}", shown),
                _ => assert!(c.is_ascii_digit(), "{}", shown),
            }
        }
        assert!(shown.starts_with("2025-11-2") && shown.ends_with(":40"), "{}", shown);
        // Winter and summer (daylight saving time), away from any change of
        // rule: 2025-01-15 12:00:00 and 2025-07-15 12:00:00 UTC.
        for secs in [1_736_942_400u64, 1_752_580_800] {
            let shown = crate::ui::editor::format_unix_local(secs).unwrap();
            assert_eq!(local_back_to_utc(&shown), crate::ui::editor::format_timestamp(secs), "local {}", shown);
        }
    }

    /// A local "YYYY-MM-DD hh:mm:ss" back to UTC with the machine's time
    /// zone (the inverse Windows call), shaped like `format_timestamp`.
    fn local_back_to_utc(local: &str) -> String {
        use windows::Win32::Foundation::SYSTEMTIME;
        use windows::Win32::System::Time::TzSpecificLocalTimeToSystemTime;
        let n = |r: std::ops::Range<usize>| local[r].parse::<u16>().unwrap();
        let st = SYSTEMTIME {
            wYear: n(0..4),
            wMonth: n(5..7),
            wDay: n(8..10),
            wHour: n(11..13),
            wMinute: n(14..16),
            wSecond: n(17..19),
            ..Default::default()
        };
        let mut utc = SYSTEMTIME::default();
        // SAFETY: the call only reads `st` and fills `utc`.
        unsafe { TzSpecificLocalTimeToSystemTime(None, &st, &mut utc) }.unwrap();
        crate::ui::editor::helpers::format_local(&utc)
    }

    /// Wiring of the real window: the menu items run these flows, the
    /// question goes through `confirm`, the change through
    /// `update_secret_if_unchanged`, and the edit / add / SSH paths date the
    /// change of value.
    #[test]
    fn the_window_runs_the_flows_and_dates_every_new_value() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("ui").join("editor");
        let ops = crate::read_source(dir.join("vault_ops.rs"));
        assert!(ops.contains("run_previous(&mut FormPreviousSteps { form: self }, index, action)"));
        assert!(ops.contains("(CMD_PREV_RESTORE, _, Some(i)) => self.on_vault_previous(i, PreviousAction::Restore),"));
        assert!(ops.contains("(CMD_PREV_CLEAR, _, Some(i)) => self.on_vault_previous(i, PreviousAction::Clear),"));
        assert!(ops.contains("(CMD_PREV_REVEAL, _, Some(i)) => self.on_vault_previous_reveal(i),"));
        assert!(ops.contains("(CMD_PREV_COPY, _, Some(i)) => self.on_vault_previous_copy(i),"));
        let confirm = &ops[ops.find("fn confirm(&mut self, action: super::previous_flow::PreviousAction").unwrap()..];
        let confirm = &confirm[..confirm.find("\n    }\n").unwrap()];
        assert!(confirm.contains("self.form.confirm(&params)"), "{}", confirm);
        let replace = &ops[ops.find("fn replace_if_unchanged(&mut self").unwrap()..];
        let replace = &replace[..replace.find("\n    }\n").unwrap()];
        assert!(replace.contains("self.form.vault_panel.update_secret_if_unchanged(index, original, entry)"), "{}", replace);
        let ssh = crate::read_source(dir.join("ssh_ops.rs"));
        let edit = &ssh[ssh.find("pub(super) fn on_vault_edit(&self)").unwrap()..];
        let edit = &edit[..edit.find("\n    }\n").unwrap()];
        assert!(edit.contains("secret.edited(&updated.name, &updated.value, &updated.category, self.vault_now())"), "{}", edit);
        let add = &ssh[ssh.find("pub(super) fn on_vault_add(&self)").unwrap()..];
        let add = &add[..add.find("\n    }\n").unwrap()];
        assert!(add.contains(".with_history(None, self.vault_now())"), "{}", add);
        let generate = &ssh[ssh.find("pub(super) fn on_ssh_generate(&self)").unwrap()..];
        let generate = &generate[..generate.find("\n    }\n").unwrap()];
        assert!(generate.contains("e.modified = now;"), "{}", generate);
        // Reveal previous shows the previous value, never the value.
        let reveal = &ops[ops.find("pub(super) fn on_vault_previous_reveal(&self, index: usize)").unwrap()..];
        let reveal = &reveal[..reveal.find("\n    }\n").unwrap()];
        assert!(reveal.contains("let Some(previous) = self.vault_panel.previous_value(index) else { return };"), "{}", reveal);
        assert!(reveal.contains("self.vault_reveal.set_text(&previous);"), "{}", reveal);
        assert!(!reveal.contains(".value"), "{}", reveal);
        // Copy previous arms the clipboard guard with what was copied.
        let copy = &ops[ops.find("pub(super) fn on_vault_previous_copy(&self, index: usize)").unwrap()..];
        let copy = &copy[..copy.find("\n    }\n").unwrap()];
        assert!(copy.contains("self.vault_panel.copy_previous_value(index)"), "{}", copy);
        assert!(copy.contains("self.clipboard_guard.borrow_mut().on_copy(&copied_text);"), "{}", copy);
        // A restored or cleared previous value is saved: the note is marked.
        let shown = &ops[ops.find("fn show_changed(&mut self, index: usize)").unwrap()..];
        let shown = &shown[..shown.find("\n    }\n").unwrap()];
        assert!(shown.contains("self.form.show_vault_secret(index);"), "{}", shown);
        assert!(shown.contains("self.form.mark_modified();"), "{}", shown);
        // The history line of the selected secret is shown.
        let buttons = &ops[ops.find("pub(super) fn update_vault_buttons(&self)").unwrap()..];
        let buttons = &buttons[..buttons.find("\n    }\n").unwrap()];
        assert!(buttons.contains("&crate::ui::editor::format_unix_local,"), "{}", buttons);
        assert!(buttons.contains("self.vault_info.set_text(&info);"), "{}", buttons);
        // The 4 items are greyed without a previous value.
        assert!(ops.contains("let flags = if has_previous { MF_STRING } else { MF_STRING | MF_GRAYED };"));
        assert!(ops.contains("let has_previous = leaf.is_some_and(|i| self.vault_panel.has_previous(i));"));
        // The lock clears the history line with the rest of the panel.
        let lock = crate::read_source(dir.join("lock_ops.rs"));
        assert!(lock.contains("self.vault_info.set_text(\"\");"));
    }
}
