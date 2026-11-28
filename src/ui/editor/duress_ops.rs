// Duress password (Security > Duress password...): enable, replace or
// disable the decoy, and the rules a save and a password change follow once
// the note has two slots (`features::duress`).
// Part of the EditorForm implementation.
//
// The flow is `run_duress` over `DuressSteps` (sequence tests with a fake
// below); `EditorForm` implements the steps. No log line names the duress
// password: a log is written in clear and would prove what the feature
// hides.

#[allow(unused_imports)]
use super::*;
use crate::features::duress::{self, Entry, SlotContext};
use crate::settings::DuressRole;
use crate::ui::dialogs::duress_dialog::DuressRequest;

/// A change of the other slot, applied by the next save (`seal_for_save`).
pub(super) enum SlotChange {
    /// Write a new decoy (`body`: its note text) under `password`, beside the
    /// note's own slot (kept in place when the file already has two).
    Enable { body: Zeroizing<String>, password: Zeroizing<String> },
    /// Replace the decoy by random bytes of the same size.
    Noise,
}

/// How the flow ended (told to the user by `DuressSteps::tell`, except the
/// silent ones).
#[derive(Debug, Clone, PartialEq)]
pub(super) enum DuressOutcome {
    /// The session of the decoy: nothing offered.
    Hidden,
    /// Cancelled at the password check or in the dialog (silent).
    Cancelled,
    /// A lock happened while a dialog was open: nothing applied (silent).
    Dropped,
    /// The safety backup could not be written: nothing changed.
    BackupFailed(String),
    /// The save failed: the note is as before, in memory and on disk.
    SaveFailed(String),
    /// The decoy is written (enabled or replaced).
    Enabled,
    /// The decoy is replaced by random bytes.
    Disabled,
}

/// The steps of the duress flow, in the order `run_duress` calls them.
pub(super) trait DuressSteps {
    /// What the Security dialog offers in this session.
    fn entry(&self) -> Entry;
    /// The note's password asked again.
    fn confirm_password(&self) -> bool;
    /// The duress dialog.
    fn ask(&self, entry: Entry) -> Option<DuressRequest>;
    /// No lock happened since the flow started (#30).
    fn still_valid(&self) -> bool;
    /// A safety backup of the note as it is (auto_backup, kind manual).
    fn safety_backup(&self) -> Result<(), String>;
    /// Put the change in place for the next save; returns the setting it
    /// replaced.
    fn stage(&self, request: DuressRequest) -> DuressRole;
    /// The usual save.
    fn save(&self) -> Result<(), String>;
    /// Undo `stage` after a failed save.
    fn unstage(&self, previous: DuressRole);
    /// Tell the user how it ended.
    fn tell(&self, outcome: &DuressOutcome);
}

/// The duress flow: password check, dialog, lock check, safety backup, then
/// one save that writes both slots. A failure at any step leaves the note
/// as it was: nothing is staged before the backup exists, and a failed save
/// is unstaged (the write itself is atomic).
pub(super) fn run_duress(steps: &impl DuressSteps) -> DuressOutcome {
    let entry = steps.entry();
    if entry == Entry::Hidden {
        return DuressOutcome::Hidden;
    }
    if !steps.confirm_password() {
        return DuressOutcome::Cancelled;
    }
    let Some(request) = steps.ask(entry) else {
        return DuressOutcome::Cancelled;
    };
    if !steps.still_valid() {
        return DuressOutcome::Dropped;
    }
    let disabling = matches!(request, DuressRequest::Disable);
    if disabling && entry != (Entry::Owner { enabled: true }) {
        // The dialog offers Disable only then; anything else is a bug.
        eprintln!("ERROR security: refused reason=nothing_to_disable");
        return DuressOutcome::Cancelled;
    }
    if let Err(e) = steps.safety_backup() {
        let outcome = DuressOutcome::BackupFailed(e);
        steps.tell(&outcome);
        return outcome;
    }
    let previous = steps.stage(request);
    let outcome = match steps.save() {
        Ok(()) if disabling => DuressOutcome::Disabled,
        Ok(()) => DuressOutcome::Enabled,
        Err(e) => {
            steps.unstage(previous);
            DuressOutcome::SaveFailed(e)
        }
    };
    steps.tell(&outcome);
    outcome
}

/// `DuressSteps` of the editor window.
struct EditorDuress<'a> {
    form: &'a EditorForm,
    epoch: u64,
}

impl DuressSteps for EditorDuress<'_> {
    fn entry(&self) -> Entry {
        self.form.duress_entry()
    }

    fn confirm_password(&self) -> bool {
        crate::ui::dialogs::confirm_password::ConfirmPasswordDialog::show(&self.form.password_copy(), &t("confirmpwd.duress"))
    }

    fn ask(&self, entry: Entry) -> Option<DuressRequest> {
        // Copies, no borrow held across the dialog's loop.
        let min_len = self.form.settings.borrow().min_password_length;
        let password = self.form.password_copy();
        let _modal = self.form.modal();
        crate::ui::dialogs::duress_dialog::DuressDialog::show(entry, min_len, &password)
    }

    fn still_valid(&self) -> bool {
        self.form.still_valid(self.epoch)
    }

    fn safety_backup(&self) -> Result<(), String> {
        // Kind manual on purpose: its file name says nothing of a duress
        // password, and it is never purged by the retention policy.
        self.form.write_auto_backup(crate::features::auto_backup::Kind::Manual)
    }

    fn stage(&self, request: DuressRequest) -> DuressRole {
        let mut settings = self.form.settings.borrow_mut();
        let previous = settings.duress;
        let change = match request {
            DuressRequest::Set { password, text } => {
                settings.duress = DuressRole::Enabled;
                SlotChange::Enable { body: duress::decoy_body(&settings, &text), password }
            }
            DuressRequest::Disable => {
                settings.duress = DuressRole::Disabled;
                SlotChange::Noise
            }
        };
        drop(settings);
        *self.form.slot_change.borrow_mut() = Some(change);
        previous
    }

    fn save(&self) -> Result<(), String> {
        self.form.save_note().map_err(|e| e.message().to_string())
    }

    fn unstage(&self, previous: DuressRole) {
        self.form.settings.borrow_mut().duress = previous;
        *self.form.slot_change.borrow_mut() = None;
    }

    fn tell(&self, outcome: &DuressOutcome) {
        let title = t("duress.title");
        match outcome {
            DuressOutcome::BackupFailed(e) => self.form.inform(&title, &t("duress.backup_failed").replace("{}", e)),
            DuressOutcome::SaveFailed(e) => self.form.inform(&title, &t("duress.save_failed").replace("{}", e)),
            DuressOutcome::Enabled => self.form.inform(&title, &t("duress.enabled")),
            DuressOutcome::Disabled => self.form.inform(&title, &t("duress.disabled")),
            DuressOutcome::Hidden | DuressOutcome::Cancelled | DuressOutcome::Dropped => {}
        }
    }
}

impl EditorForm {
    /// What the Security dialog offers for the duress password here.
    pub(super) fn duress_entry(&self) -> Entry {
        duress::entry(self.slots.borrow().as_ref(), self.settings.borrow().duress)
    }

    /// Security > Duress password...
    pub(super) fn on_duress(&self) {
        let steps = EditorDuress { form: self, epoch: self.lock_epoch() };
        match run_duress(&steps) {
            DuressOutcome::Dropped => eprintln!("INFO security: changes dropped, the note locked meanwhile"),
            DuressOutcome::BackupFailed(_) => eprintln!("WARN security: refused stage=auto_backup"),
            DuressOutcome::SaveFailed(_) => eprintln!("WARN security: refused stage=save"),
            _ => {}
        }
    }

    /// The payload of a save: the note's text sealed as before (a single
    /// blob without slots), or its slot beside the other one, with the
    /// change staged by the duress flow if any. The second value is the
    /// session's new slots, installed by the caller once written.
    pub(super) fn seal_for_save(
        &self,
        body: &str,
        password: &str,
    ) -> Result<(Vec<u8>, Option<SlotContext>), crate::crypto::CryptoError> {
        let change = self.slot_change.borrow_mut().take();
        let slots = self.slots.borrow();
        match change {
            None => duress::seal_payload(body, password, slots.as_ref(), duress::DEFAULT_KDF).map(|p| (p, None)),
            Some(SlotChange::Enable { body: decoy, password: decoy_password }) => {
                let own = slots.as_ref().map(|s| s.own());
                duress::enable(body, password, &decoy, &decoy_password, own, duress::DEFAULT_KDF)
                    .map(|(p, ctx)| (p, Some(ctx)))
            }
            Some(SlotChange::Noise) => {
                let Some(current) = slots.as_ref() else {
                    return Err(crate::crypto::CryptoError::InvalidInput("no second slot to disable".into()));
                };
                let ctx = current.with_noise();
                duress::seal_payload(body, password, Some(&ctx), duress::DEFAULT_KDF).map(|p| (p, Some(ctx)))
            }
        }
    }

    /// A new password must not open the other slot: both contents would then
    /// answer to it and one could never be opened again. Runs one key
    /// derivation when the note has two slots; no borrow is held after.
    pub(super) fn password_fits_slots(&self, new_password: &str) -> bool {
        // No dialog in between: the borrow ends with this function.
        match self.slots.borrow().as_ref() {
            None => true,
            Some(ctx) => !duress::other_opens_with(ctx, new_password),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// A fake that records the calls and answers as told.
    struct Fake {
        entry: Entry,
        confirm: bool,
        answer: RefCell<Option<DuressRequest>>,
        valid: bool,
        backup: Result<(), String>,
        save: Result<(), String>,
        role: RefCell<DuressRole>,
        staged: RefCell<bool>,
        calls: RefCell<Vec<String>>,
    }

    fn fake(entry: Entry, answer: Option<DuressRequest>) -> Fake {
        Fake {
            entry,
            confirm: true,
            answer: RefCell::new(answer),
            valid: true,
            backup: Ok(()),
            save: Ok(()),
            role: RefCell::new(DuressRole::None),
            staged: RefCell::new(false),
            calls: RefCell::new(Vec::new()),
        }
    }

    fn set() -> Option<DuressRequest> {
        Some(DuressRequest::Set { password: Zeroizing::new("decoy pw".into()), text: Zeroizing::new("milk".into()) })
    }

    impl DuressSteps for Fake {
        fn entry(&self) -> Entry {
            self.calls.borrow_mut().push("entry".into());
            self.entry
        }
        fn confirm_password(&self) -> bool {
            self.calls.borrow_mut().push("confirm".into());
            self.confirm
        }
        fn ask(&self, entry: Entry) -> Option<DuressRequest> {
            self.calls.borrow_mut().push(format!("ask {:?}", entry));
            self.answer.borrow_mut().take()
        }
        fn still_valid(&self) -> bool {
            self.calls.borrow_mut().push("valid".into());
            self.valid
        }
        fn safety_backup(&self) -> Result<(), String> {
            self.calls.borrow_mut().push("backup".into());
            self.backup.clone()
        }
        fn stage(&self, request: DuressRequest) -> DuressRole {
            self.calls.borrow_mut().push("stage".into());
            *self.staged.borrow_mut() = true;
            let previous = *self.role.borrow();
            *self.role.borrow_mut() = match request {
                DuressRequest::Set { .. } => DuressRole::Enabled,
                DuressRequest::Disable => DuressRole::Disabled,
            };
            previous
        }
        fn save(&self) -> Result<(), String> {
            self.calls.borrow_mut().push("save".into());
            self.save.clone()
        }
        fn unstage(&self, previous: DuressRole) {
            self.calls.borrow_mut().push("unstage".into());
            *self.staged.borrow_mut() = false;
            *self.role.borrow_mut() = previous;
        }
        fn tell(&self, outcome: &DuressOutcome) {
            self.calls.borrow_mut().push(format!("tell {:?}", outcome));
        }
    }

    fn calls(f: &Fake) -> Vec<String> {
        f.calls.borrow().clone()
    }

    #[test]
    fn enabling_backs_up_before_staging_then_saves_once() {
        let f = fake(Entry::Offer, set());
        assert_eq!(run_duress(&f), DuressOutcome::Enabled);
        assert_eq!(calls(&f), ["entry", "confirm", "ask Offer", "valid", "backup", "stage", "save", "tell Enabled"]);
        assert_eq!(*f.role.borrow(), DuressRole::Enabled);
    }

    #[test]
    fn nothing_is_offered_in_the_session_of_the_decoy() {
        let f = fake(Entry::Hidden, set());
        assert_eq!(run_duress(&f), DuressOutcome::Hidden);
        assert_eq!(calls(&f), ["entry"]);
    }

    #[test]
    fn a_wrong_password_or_a_cancel_changes_nothing() {
        let mut f = fake(Entry::Offer, set());
        f.confirm = false;
        assert_eq!(run_duress(&f), DuressOutcome::Cancelled);
        assert_eq!(calls(&f), ["entry", "confirm"]);
        let f = fake(Entry::Offer, None);
        assert_eq!(run_duress(&f), DuressOutcome::Cancelled);
        assert_eq!(calls(&f), ["entry", "confirm", "ask Offer"]);
        assert!(!*f.staged.borrow());
    }

    #[test]
    fn a_lock_during_the_dialog_drops_the_answer() {
        let mut f = fake(Entry::Offer, set());
        f.valid = false;
        assert_eq!(run_duress(&f), DuressOutcome::Dropped);
        assert_eq!(calls(&f), ["entry", "confirm", "ask Offer", "valid"]);
        assert!(!*f.staged.borrow());
    }

    #[test]
    fn no_backup_no_change() {
        let mut f = fake(Entry::Offer, set());
        f.backup = Err("disk full".into());
        assert_eq!(run_duress(&f), DuressOutcome::BackupFailed("disk full".into()));
        assert_eq!(calls(&f), ["entry", "confirm", "ask Offer", "valid", "backup", "tell BackupFailed(\"disk full\")"]);
        assert!(!*f.staged.borrow());
        assert_eq!(*f.role.borrow(), DuressRole::None);
    }

    #[test]
    fn a_failed_save_is_unstaged() {
        let mut f = fake(Entry::Owner { enabled: true }, Some(DuressRequest::Disable));
        *f.role.borrow_mut() = DuressRole::Enabled;
        f.save = Err("write failed".into());
        assert_eq!(run_duress(&f), DuressOutcome::SaveFailed("write failed".into()));
        assert_eq!(
            calls(&f),
            ["entry", "confirm", "ask Owner { enabled: true }", "valid", "backup", "stage", "save", "unstage", "tell SaveFailed(\"write failed\")"]
        );
        assert!(!*f.staged.borrow());
        assert_eq!(*f.role.borrow(), DuressRole::Enabled);
    }

    #[test]
    fn disabling_writes_noise_through_one_save() {
        let f = fake(Entry::Owner { enabled: true }, Some(DuressRequest::Disable));
        assert_eq!(run_duress(&f), DuressOutcome::Disabled);
        assert_eq!(*f.role.borrow(), DuressRole::Disabled);
        // Disable without a decoy is refused before anything is written.
        for entry in [Entry::Offer, Entry::Owner { enabled: false }] {
            let f = fake(entry, Some(DuressRequest::Disable));
            assert_eq!(run_duress(&f), DuressOutcome::Cancelled);
            assert!(!calls(&f).contains(&"backup".to_string()));
        }
    }

    /// The window wiring the fakes cannot see: the save path seals through
    /// `seal_for_save` and installs the new slots only once written; the
    /// lock screen and the unlock dialog after a lock only accept the
    /// session's own slot; both password changes check the other slot.
    #[test]
    fn the_window_wires_the_slots_into_save_unlock_and_password_change() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("ui").join("editor");
        let file_ops = crate::read_source(dir.join("file_ops.rs"));
        let save = &file_ops[file_ops.find("pub(super) fn save_note(&self)").expect("save_note")..];
        let seal = save.find("self.seal_for_save(&combined, &password)").expect("seal_for_save");
        let write = save.find("crate::storage::write_data(&self.exe_path, &encrypted)").expect("write");
        let install = save.find("*self.slots.borrow_mut() = new_slots;").expect("slots installed");
        assert!(seal < write && write < install);
        assert!(!save[..write].contains("crypto::encrypt("), "the save seals through seal_for_save only");

        let lock_ops = crate::read_source(dir.join("lock_ops.rs"));
        assert!(lock_ops.contains("crate::ui::dialogs::unlock::show_with_parent(&encrypted, parent, own)"));
        let overlay = &lock_ops[lock_ops.find("pub(super) fn on_unlock_overlay(&self)").expect("overlay")..];
        assert!(overlay.contains("crate::features::duress::open_expecting(&encrypted, pw.as_str(), crate::features::duress::Expect::Session(own))"));

        let prefs = crate::read_source(dir.join("prefs_ops.rs"));
        assert_eq!(prefs.matches("self.password_fits_slots(").count(), 2, "both password changes");

        // An import (.lnbak or another exe) keeps the claim on the other slot.
        let backup = crate::read_source(dir.join("backup_ops.rs"));
        let apply = &backup[backup.find("pub(super) fn apply_backup(").expect("apply_backup")..];
        let keep = apply.find("settings.duress = current.duress;").expect("duress kept by an import");
        assert!(keep < apply.find("*self.settings.borrow_mut() = settings;").expect("settings installed"));
    }
}
