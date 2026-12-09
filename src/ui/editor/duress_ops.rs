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
    /// Disable or replace: the current decoy is lost for good (the safety
    /// backup holds the real notes only), asked once.
    fn confirm_discard(&self) -> bool;
    /// No lock happened since the flow started (#30).
    fn still_valid(&self) -> bool;
    /// A safety backup of the note as it is (auto_backup, kind manual).
    fn safety_backup(&self) -> Result<(), String>;
    /// Put the change in place for the next save; returns the setting it
    /// replaced, or the message of a refusal (nothing staged).
    fn stage(&self, request: DuressRequest) -> Result<DuressRole, String>;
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
    let disabling = matches!(request, DuressRequest::Disable);
    let has_decoy = entry == (Entry::Owner { enabled: true });
    if disabling && !has_decoy {
        // The dialog offers Disable only then; anything else is a bug.
        eprintln!("ERROR security: refused reason=nothing_to_disable");
        return DuressOutcome::Cancelled;
    }
    // Disable and Replace both destroy the current decoy.
    if has_decoy && !steps.confirm_discard() {
        return DuressOutcome::Cancelled;
    }
    // After the last dialog of the flow (#30).
    if !steps.still_valid() {
        return DuressOutcome::Dropped;
    }
    if let Err(e) = steps.safety_backup() {
        let outcome = DuressOutcome::BackupFailed(e);
        steps.tell(&outcome);
        return outcome;
    }
    // A decoy that cannot be compressed is refused as a save would be:
    // nothing staged, nothing written, the note as it was.
    let previous = match steps.stage(request) {
        Ok(previous) => previous,
        Err(e) => {
            let outcome = DuressOutcome::SaveFailed(e);
            steps.tell(&outcome);
            return outcome;
        }
    };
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

    fn confirm_discard(&self) -> bool {
        let title = t("duress.title");
        let content = t("duress.confirm_discard");
        self.form.confirm(&nwg::MessageParams {
            title: &title,
            content: &content,
            buttons: nwg::MessageButtons::YesNo,
            icons: nwg::MessageIcons::Warning,
        })
    }

    fn still_valid(&self) -> bool {
        self.form.still_valid(self.epoch)
    }

    fn safety_backup(&self) -> Result<(), String> {
        // Kind manual on purpose: its file name says nothing of a duress
        // password, and it is never purged by the retention policy.
        self.form.write_auto_backup(crate::features::auto_backup::Kind::Manual)
    }

    fn stage(&self, request: DuressRequest) -> Result<DuressRole, String> {
        // No dialog in between: both borrows end with this call.
        stage_request(&mut self.form.settings.borrow_mut(), &mut self.form.slot_change.borrow_mut(), request)
    }

    fn save(&self) -> Result<(), String> {
        self.form.save_note().map_err(|e| e.message().to_string())
    }

    fn unstage(&self, previous: DuressRole) {
        unstage_request(&mut self.form.settings.borrow_mut(), &mut self.form.slot_change.borrow_mut(), previous);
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

/// Put a request in place for the next save: the claim on the other slot
/// in the note's own (encrypted) settings, saved with it, and the change of
/// the other slot. Returns the setting it replaced, for `unstage_request`;
/// a decoy over the compression cap is refused with the message of a save
/// refused for its size, and nothing is changed.
/// Without `Enabled` here the real notes would be saved without their
/// claim, and their next session could neither replace nor disable the
/// decoy (it would look like the decoy's).
pub(super) fn stage_request(
    settings: &mut crate::settings::Settings,
    pending: &mut Option<SlotChange>,
    request: DuressRequest,
) -> Result<DuressRole, String> {
    stage_request_bounded(settings, pending, request, crate::features::compression::MAX_WRITE_PLAINTEXT_BYTES)
}

/// `stage_request` with the compression cap as a parameter (tests use a
/// small one, as `compress_for_save_bounded` does).
pub(super) fn stage_request_bounded(
    settings: &mut crate::settings::Settings,
    pending: &mut Option<SlotChange>,
    request: DuressRequest,
    limit: usize,
) -> Result<DuressRole, String> {
    let previous = settings.duress;
    let change = match request {
        DuressRequest::Set { password, text } => {
            settings.duress = DuressRole::Enabled;
            match duress::decoy_body(settings, &text, limit) {
                Ok(body) => SlotChange::Enable { body, password },
                Err(e) => {
                    settings.duress = previous;
                    eprintln!("WARN security: refused stage=decoy_compress err={}", e);
                    return Err(super::file_ops::save_refused_too_large(e).message().to_string());
                }
            }
        }
        DuressRequest::Disable => {
            settings.duress = DuressRole::Disabled;
            SlotChange::Noise
        }
    };
    *pending = Some(change);
    Ok(previous)
}

/// Undo `stage_request` after a failed save: the setting it replaced comes
/// back and nothing stays pending (a single-blob note never keeps a claim,
/// whose `duress_slot` line would change the 2.2.0 format).
pub(super) fn unstage_request(
    settings: &mut crate::settings::Settings,
    pending: &mut Option<SlotChange>,
    previous: DuressRole,
) {
    settings.duress = previous;
    *pending = None;
}

/// The payload of a save (`seal_for_save`): the note's text sealed as
/// before (a single blob without slots), or its slot beside the other one,
/// with `change` applied if any. The second value is the session's new
/// slots, installed by the caller once written.
pub(super) fn seal_with_change(
    body: &str,
    password: &str,
    slots: Option<&SlotContext>,
    change: Option<SlotChange>,
    kdf: duress::Kdf,
) -> Result<(Vec<u8>, Option<SlotContext>), crate::crypto::CryptoError> {
    match change {
        None => duress::seal_payload(body, password, slots, kdf).map(|p| (p, None)),
        Some(SlotChange::Enable { body: decoy, password: decoy_password }) => {
            let own = slots.map(|s| s.own());
            // Never smaller than the slot it replaces (decoy or noise).
            let keep = slots.map_or(0, |s| s.other().len());
            duress::enable_at_least(body, password, &decoy, &decoy_password, own, keep, kdf).map(|(p, ctx)| (p, Some(ctx)))
        }
        Some(SlotChange::Noise) => {
            let Some(current) = slots else {
                return Err(crate::crypto::CryptoError::InvalidInput("no second slot to disable".into()));
            };
            let ctx = current.with_noise(duress::slot_len_for(body.len()));
            duress::seal_payload(body, password, Some(&ctx), kdf).map(|p| (p, Some(ctx)))
        }
    }
}

/// The steps of a password change (Security > Change password, File >
/// Change password), in the order `apply_new_password` calls them.
pub(super) trait PasswordSteps {
    /// The new password does not open the other slot (`duress::password_fits`).
    fn fits(&self, new_password: &str) -> bool;
    /// Tell the user the password was refused.
    fn refuse(&self);
    /// Make it the session's password.
    fn assign(&self, new_password: Zeroizing<String>);
    /// The note has changes to save.
    fn mark_modified(&self);
    /// Offer to purge the backups made with the old password.
    fn offer_purge(&self);
}

/// A new password: refused (and nothing changed) when it opens the other
/// slot, else assigned, marked to save, then the purge offered. Returns
/// whether it was applied.
pub(super) fn apply_new_password(steps: &impl PasswordSteps, new_password: Zeroizing<String>) -> bool {
    if !steps.fits(&new_password) {
        eprintln!("INFO security: password change refused reason=unusable");
        steps.refuse();
        return false;
    }
    steps.assign(new_password);
    steps.mark_modified();
    steps.offer_purge();
    true
}

/// `PasswordSteps` of the editor window.
pub(super) struct EditorPassword<'a> {
    pub(super) form: &'a EditorForm,
}

impl PasswordSteps for EditorPassword<'_> {
    fn fits(&self, new_password: &str) -> bool {
        // No dialog in between: the borrow ends with this call.
        duress::password_fits(self.form.slots.borrow().as_ref(), new_password)
    }

    fn refuse(&self) {
        self.form.inform(&t("security.title"), &t("security.pw_unusable"));
    }

    fn assign(&self, new_password: Zeroizing<String>) {
        *self.form.password.borrow_mut() = new_password;
    }

    fn mark_modified(&self) {
        self.form.mark_modified();
    }

    fn offer_purge(&self) {
        self.form.offer_purge_auto_backups();
        // The cloud backup files open with the previous password too (§10g).
        self.form.offer_purge_cloud_backups();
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

    /// The payload of a save (`seal_with_change`), with the change staged by
    /// the duress flow if any.
    pub(super) fn seal_for_save(
        &self,
        body: &str,
        password: &str,
    ) -> Result<(Vec<u8>, Option<SlotContext>), crate::crypto::CryptoError> {
        let change = self.slot_change.borrow_mut().take();
        seal_with_change(body, password, self.slots.borrow().as_ref(), change, duress::DEFAULT_KDF)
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
        discard: bool,
        valid: bool,
        backup: Result<(), String>,
        save: Result<(), String>,
        role: RefCell<DuressRole>,
        staged: RefCell<bool>,
        stage_refused: RefCell<Option<String>>,
        calls: RefCell<Vec<String>>,
    }

    fn fake(entry: Entry, answer: Option<DuressRequest>) -> Fake {
        Fake {
            entry,
            confirm: true,
            answer: RefCell::new(answer),
            discard: true,
            valid: true,
            backup: Ok(()),
            save: Ok(()),
            role: RefCell::new(DuressRole::None),
            staged: RefCell::new(false),
            stage_refused: RefCell::new(None),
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
        fn confirm_discard(&self) -> bool {
            self.calls.borrow_mut().push("discard".into());
            self.discard
        }
        fn still_valid(&self) -> bool {
            self.calls.borrow_mut().push("valid".into());
            self.valid
        }
        fn safety_backup(&self) -> Result<(), String> {
            self.calls.borrow_mut().push("backup".into());
            self.backup.clone()
        }
        fn stage(&self, request: DuressRequest) -> Result<DuressRole, String> {
            self.calls.borrow_mut().push("stage".into());
            if let Some(e) = self.stage_refused.borrow_mut().take() {
                return Err(e);
            }
            *self.staged.borrow_mut() = true;
            let previous = *self.role.borrow();
            *self.role.borrow_mut() = match request {
                DuressRequest::Set { .. } => DuressRole::Enabled,
                DuressRequest::Disable => DuressRole::Disabled,
            };
            Ok(previous)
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

    /// A decoy over the compression cap: told as a failed save, nothing
    /// saved, nothing to unstage, the claim unchanged.
    #[test]
    fn a_decoy_that_cannot_be_compressed_is_refused_before_the_save() {
        let f = fake(Entry::Offer, set());
        *f.stage_refused.borrow_mut() = Some("too large".into());
        assert_eq!(run_duress(&f), DuressOutcome::SaveFailed("too large".into()));
        assert_eq!(
            calls(&f),
            ["entry", "confirm", "ask Offer", "valid", "backup", "stage", "tell SaveFailed(\"too large\")"]
        );
        assert!(!*f.staged.borrow());
        assert_eq!(*f.role.borrow(), DuressRole::None);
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
            ["entry", "confirm", "ask Owner { enabled: true }", "discard", "valid", "backup", "stage", "save", "unstage", "tell SaveFailed(\"write failed\")"]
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

    /// Reviewer pass 1 (minor): Disable and Replace destroy the current decoy
    /// (the safety backup holds the real notes only): asked once, after the
    /// dialog and before the lock check; No changes nothing. Setting a first
    /// decoy, or one again after a disable, asks nothing.
    #[test]
    fn losing_the_current_decoy_is_confirmed_first() {
        for answer in [set(), Some(DuressRequest::Disable)] {
            let mut f = fake(Entry::Owner { enabled: true }, answer);
            f.discard = false;
            assert_eq!(run_duress(&f), DuressOutcome::Cancelled);
            assert_eq!(calls(&f), ["entry", "confirm", "ask Owner { enabled: true }", "discard"]);
            assert!(!*f.staged.borrow());
        }
        let f = fake(Entry::Owner { enabled: true }, set());
        assert_eq!(run_duress(&f), DuressOutcome::Enabled);
        assert_eq!(calls(&f), ["entry", "confirm", "ask Owner { enabled: true }", "discard", "valid", "backup", "stage", "save", "tell Enabled"]);
        for entry in [Entry::Offer, Entry::Owner { enabled: false }] {
            let f = fake(entry, set());
            assert_eq!(run_duress(&f), DuressOutcome::Enabled);
            assert!(!calls(&f).contains(&"discard".to_string()), "{entry:?}");
        }
    }

    // ── The real stage, unstage and seal (reviewer M3, refuter M15) ──

    const FAST: duress::Kdf = (8, 1, 1);
    const REAL_PW: &str = "real password 1";
    const DECOY_PW: &str = "groceries-2026";

    fn set_request() -> DuressRequest {
        DuressRequest::Set { password: Zeroizing::new(DECOY_PW.into()), text: Zeroizing::new("milk".into()) }
    }

    /// What `save_note` seals: the settings header over the note, compressed.
    fn body_of(settings: &crate::settings::Settings, note: &str) -> Zeroizing<String> {
        let combined = Zeroizing::new(settings.serialize(note));
        Zeroizing::new(crate::features::compression::compress(&combined).unwrap())
    }

    /// The settings and note text a session opened with `password` reads.
    fn open_settings(payload: &[u8], password: &str) -> (crate::settings::Settings, String, Option<SlotContext>) {
        let opened = duress::open(payload, password).expect("opens");
        let text = crate::features::compression::decompress(&opened.text).unwrap();
        let (settings, note) = crate::settings::Settings::parse(&text);
        (settings, note, opened.slots)
    }

    /// Reviewer pass 1 (M3): enabling claims the other slot in the real
    /// notes' own settings, saved with them: their next session owns the
    /// decoy (Replace / Disable offered), the decoy's session does not.
    #[test]
    fn enabling_saves_the_claim_on_the_other_slot_in_the_real_notes() {
        let mut settings = crate::settings::Settings::default();
        let mut pending = None;
        let previous = stage_request(&mut settings, &mut pending, set_request()).unwrap();
        assert_eq!(previous, DuressRole::None);
        assert_eq!(settings.duress, DuressRole::Enabled);
        assert!(matches!(&pending, Some(SlotChange::Enable { password, .. }) if password.as_str() == DECOY_PW));

        let body = body_of(&settings, "the real notes");
        let (payload, new_slots) = seal_with_change(&body, REAL_PW, None, pending.take(), FAST).unwrap();
        assert!(duress::is_two_slot(&payload));
        assert!(new_slots.is_some());

        let (real, note, slots) = open_settings(&payload, REAL_PW);
        assert_eq!(note, "the real notes");
        assert_eq!(real.duress, DuressRole::Enabled);
        let role = duress::reconcile(slots.as_ref(), real.duress);
        assert_eq!(duress::entry(slots.as_ref(), role), Entry::Owner { enabled: true });
        assert_eq!(slots.map(|s| s.own()), new_slots.map(|s| s.own()));

        let (decoy, _, slots) = open_settings(&payload, DECOY_PW);
        assert_eq!(decoy.duress, DuressRole::None);
        assert_eq!(duress::entry(slots.as_ref(), duress::reconcile(slots.as_ref(), decoy.duress)), Entry::Hidden);
    }

    /// Disabling keeps the claim (as Disabled) and replaces the decoy by
    /// noise: the real session can enable again, the duress password opens
    /// nothing.
    #[test]
    fn disabling_saves_a_disabled_claim_and_noise() {
        let mut settings = crate::settings::Settings::default();
        let mut pending = None;
        stage_request(&mut settings, &mut pending, set_request()).unwrap();
        let (payload, slots) = seal_with_change(&body_of(&settings, "notes"), REAL_PW, None, pending.take(), FAST).unwrap();
        let previous = stage_request(&mut settings, &mut pending, DuressRequest::Disable).unwrap();
        assert_eq!(previous, DuressRole::Enabled);
        assert_eq!(settings.duress, DuressRole::Disabled);
        assert!(matches!(pending, Some(SlotChange::Noise)));
        let (disabled, _) = seal_with_change(&body_of(&settings, "notes"), REAL_PW, slots.as_ref(), pending.take(), FAST).unwrap();
        assert_eq!(disabled.len(), payload.len());
        let (real, _, slots) = open_settings(&disabled, REAL_PW);
        assert_eq!(duress::entry(slots.as_ref(), real.duress), Entry::Owner { enabled: false });
        assert!(matches!(duress::open(&disabled, DECOY_PW), Err(crate::crypto::CryptoError::HmacMismatch)));
        // Noise without slots is an error, never a silent single blob.
        assert!(seal_with_change("notes", REAL_PW, None, Some(SlotChange::Noise), FAST).is_err());
    }

    /// Refuter pass 2 (minor): enabling again after Disable, or replacing
    /// the decoy, never makes the file smaller than the slot it replaces
    /// (a shrink would tell the noise or the old decoy was larger).
    #[test]
    fn enabling_again_or_replacing_never_shrinks_the_file() {
        // Incompressible notes (a fixed LCG), so the slot is really large.
        let mut seed: u32 = 12345;
        let big: String = (0..20_000)
            .map(|_| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                (b'!' + ((seed >> 16) % 90) as u8) as char
            })
            .collect();
        let mut settings = crate::settings::Settings::default();
        let mut pending = None;
        stage_request(&mut settings, &mut pending, set_request()).unwrap();
        let (_, slots) = seal_with_change(&body_of(&settings, &big), REAL_PW, None, pending.take(), FAST).unwrap();
        stage_request(&mut settings, &mut pending, DuressRequest::Disable).unwrap();
        let (disabled, slots) = seal_with_change(&body_of(&settings, &big), REAL_PW, slots.as_ref(), pending.take(), FAST).unwrap();
        // The notes shrink, then the decoy is set again with a short text.
        let (saved, _) = seal_with_change(&body_of(&settings, "notes"), REAL_PW, slots.as_ref(), None, FAST).unwrap();
        assert_eq!(saved.len(), disabled.len());
        stage_request(&mut settings, &mut pending, set_request()).unwrap();
        let (again, slots) = seal_with_change(&body_of(&settings, "notes"), REAL_PW, slots.as_ref(), pending.take(), FAST).unwrap();
        assert!(again.len() >= disabled.len(), "re-enable shrank {} -> {}", disabled.len(), again.len());
        let (a, b) = { let [a, b] = duress::split(&again).unwrap(); (a.len(), b.len()) };
        assert_eq!(a, b, "both slots keep one size");
        assert_eq!(duress::open(&again, DECOY_PW).unwrap().slots.is_some(), true);
        // Replace: same rule.
        stage_request(&mut settings, &mut pending, set_request()).unwrap();
        let (replaced, _) = seal_with_change(&body_of(&settings, "n"), REAL_PW, slots.as_ref(), pending.take(), FAST).unwrap();
        assert!(replaced.len() >= again.len());
        let (real, note, _) = open_settings(&replaced, REAL_PW);
        assert_eq!(real.duress, DuressRole::Enabled);
        assert!(!note.is_empty());
    }

    /// A decoy over the compression cap (a small one here) is refused with
    /// the message of a save refused for its size, and nothing is changed:
    /// the claim keeps its previous value (a replace keeps Enabled and the
    /// old decoy, never a false success) and nothing is staged.
    #[test]
    fn a_decoy_over_the_cap_is_refused_and_nothing_is_staged() {
        let _g = crate::features::i18n::test_support::lang_guard();
        crate::features::i18n::set_language(crate::features::i18n::Language::English);
        const MIB: usize = 1024 * 1024;
        let big = || DuressRequest::Set {
            password: Zeroizing::new(DECOY_PW.into()),
            text: Zeroizing::new("x".repeat(MIB + 1)),
        };
        for before in [DuressRole::None, DuressRole::Enabled, DuressRole::Disabled] {
            let mut settings = crate::settings::Settings::default();
            settings.duress = before;
            let mut pending = None;
            let refused = stage_request_bounded(&mut settings, &mut pending, big(), MIB);
            let Err(message) = refused else { panic!("{before:?}: a decoy over the cap was staged") };
            let expected = t("save.error.too_large").replace("{size}", "2").replace("{limit}", "1");
            assert_eq!(message, expected, "{before:?}");
            assert_eq!(settings.duress, before, "the claim is restored");
            assert!(pending.is_none(), "{before:?}: nothing staged");
        }
        // Under the cap, the same request is staged.
        let mut settings = crate::settings::Settings::default();
        let mut pending = None;
        assert_eq!(stage_request_bounded(&mut settings, &mut pending, set_request(), MIB), Ok(DuressRole::None));
        assert!(matches!(pending, Some(SlotChange::Enable { .. })));
        // The production stage is the bounded one with the save's cap.
        let src = crate::read_source(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui/editor/duress_ops.rs"));
        assert!(src.contains(
            "    request: DuressRequest,\n) -> Result<DuressRole, String> {\n    stage_request_bounded(settings, pending, request, crate::features::compression::MAX_WRITE_PLAINTEXT_BYTES)\n}"
        ));
    }

    /// Refuter pass 1 (M15): a failed save is undone for real. A failed
    /// enable on a single-blob note leaves no claim and nothing pending:
    /// the next save is the 2.2.0 single blob, without a `duress_slot`
    /// line. A failed disable keeps the decoy's claim as Enabled.
    #[test]
    fn unstaging_restores_the_setting_and_drops_the_change() {
        let mut settings = crate::settings::Settings::default();
        let mut pending = None;
        let previous = stage_request(&mut settings, &mut pending, set_request()).unwrap();
        unstage_request(&mut settings, &mut pending, previous);
        assert_eq!(settings.duress, DuressRole::None);
        assert!(pending.is_none());
        let body = body_of(&settings, "notes");
        assert!(!crate::features::compression::decompress(&body).unwrap().contains("duress_slot"));
        let (payload, new_slots) = seal_with_change(&body, REAL_PW, None, pending.take(), FAST).unwrap();
        assert!(!duress::is_two_slot(&payload) && new_slots.is_none());
        let plain = crate::crypto::decrypt(&payload, REAL_PW).expect("the reader of 2.2.0");
        assert!(!crate::features::compression::decompress(&plain).unwrap().contains("duress_slot"));

        settings.duress = DuressRole::Enabled;
        let previous = stage_request(&mut settings, &mut pending, DuressRequest::Disable).unwrap();
        unstage_request(&mut settings, &mut pending, previous);
        assert_eq!(settings.duress, DuressRole::Enabled);
        assert!(pending.is_none());
    }

    // ── Password change (reviewer M4, refuter M6) ──

    /// A fake whose check is the real rule over real slots.
    struct FakePassword {
        slots: Option<SlotContext>,
        password: RefCell<String>,
        modified: RefCell<bool>,
        calls: RefCell<Vec<&'static str>>,
    }

    impl PasswordSteps for FakePassword {
        fn fits(&self, new_password: &str) -> bool {
            self.calls.borrow_mut().push("fits");
            duress::password_fits(self.slots.as_ref(), new_password)
        }
        fn refuse(&self) {
            self.calls.borrow_mut().push("refuse");
        }
        fn assign(&self, new_password: Zeroizing<String>) {
            self.calls.borrow_mut().push("assign");
            *self.password.borrow_mut() = new_password.to_string();
        }
        fn mark_modified(&self) {
            self.calls.borrow_mut().push("modified");
            *self.modified.borrow_mut() = true;
        }
        fn offer_purge(&self) {
            self.calls.borrow_mut().push("purge");
        }
    }

    fn password_fake(own_pw: &str) -> FakePassword {
        let (payload, _) = duress::enable("real", REAL_PW, "decoy", DECOY_PW, None, FAST).unwrap();
        FakePassword {
            slots: duress::open(&payload, own_pw).unwrap().slots,
            password: RefCell::new(own_pw.into()),
            modified: RefCell::new(false),
            calls: RefCell::new(Vec::new()),
        }
    }

    /// A new password that opens the other slot is refused in both sessions:
    /// the session password and the modified flag stay as they were, and no
    /// purge is offered.
    #[test]
    fn a_password_that_opens_the_other_slot_changes_nothing() {
        for (own, other) in [(REAL_PW, DECOY_PW), (DECOY_PW, REAL_PW)] {
            let f = password_fake(own);
            assert!(!apply_new_password(&f, Zeroizing::new(other.into())));
            assert_eq!(*f.calls.borrow(), ["fits", "refuse"]);
            assert_eq!(f.password.borrow().as_str(), own);
            assert!(!*f.modified.borrow());
        }
    }

    #[test]
    fn another_password_is_assigned_marked_then_the_purge_offered() {
        let f = password_fake(REAL_PW);
        assert!(apply_new_password(&f, Zeroizing::new("a brand new one".into())));
        assert_eq!(*f.calls.borrow(), ["fits", "assign", "modified", "purge"]);
        assert_eq!(f.password.borrow().as_str(), "a brand new one");
        let mut single = password_fake(REAL_PW);
        single.slots = None;
        assert!(apply_new_password(&single, Zeroizing::new(DECOY_PW.into())), "a single blob takes any password");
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
        // Both unlocks of an open session expect its slot (`session_slot`,
        // tested in features::duress), computed nowhere else.
        assert_eq!(lock_ops.matches("let own = crate::features::duress::session_slot(self.slots.borrow().as_ref());").count(), 2);
        assert_eq!(lock_ops.matches("let own").count(), 2);
        let overlay = &lock_ops[lock_ops.find("pub(super) fn on_unlock_overlay(&self)").expect("overlay")..];
        assert!(overlay.contains("crate::features::duress::open_expecting(&encrypted, pw.as_str(), crate::features::duress::expect_at(crate::features::duress::UnlockAt::Locked(own)))"));

        // Both password changes go through `apply_new_password` with the
        // real steps, which check the other slot; nothing else assigns it.
        let prefs = crate::read_source(dir.join("prefs_ops.rs"));
        assert_eq!(
            prefs.matches("super::duress_ops::apply_new_password(&super::duress_ops::EditorPassword { form: self }, new_password);").count(),
            2,
            "both password changes"
        );
        assert!(!prefs.contains("self.password.borrow_mut()"));
        let ops = crate::read_source(dir.join("duress_ops.rs"));
        let steps = &ops[ops.find("impl PasswordSteps for EditorPassword<'_>").expect("steps")..];
        assert!(steps[..steps.find("fn refuse").unwrap()].contains("duress::password_fits(self.form.slots.borrow().as_ref(), new_password)"));
        let editor = &ops[ops.find("impl DuressSteps for EditorDuress<'_>").expect("duress steps")..];
        assert!(editor.contains("stage_request(&mut self.form.settings.borrow_mut(), &mut self.form.slot_change.borrow_mut(), request)"));
        assert!(editor.contains("unstage_request(&mut self.form.settings.borrow_mut(), &mut self.form.slot_change.borrow_mut(), previous);"));
        assert!(ops.contains("seal_with_change(body, password, self.slots.borrow().as_ref(), change, duress::DEFAULT_KDF)"));

        // An import (.lnbak or another exe) keeps the claim on the other slot.
        let backup = crate::read_source(dir.join("backup_ops.rs"));
        let apply = &backup[backup.find("pub(super) fn apply_backup(").expect("apply_backup")..];
        let keep = apply.find("settings.duress = current.duress;").expect("duress kept by an import");
        assert!(keep < apply.find("*self.settings.borrow_mut() = settings;").expect("settings installed"));
    }
}
