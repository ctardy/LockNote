// File operations: save and plain-text export.
// Part of the EditorForm implementation, split out of the former editor.rs.

#[allow(unused_imports)]
use super::*;

/// Why `save_note` did not write the note; both carry the translated text.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum SaveFailure {
    /// Refused before anything was done (empty password).
    Refused(String),
    /// The note is over the compression cap (nothing written), or the
    /// encryption or the write failed.
    Failed(String),
}

impl SaveFailure {
    pub(super) fn message(&self) -> &str {
        match self {
            SaveFailure::Refused(m) | SaveFailure::Failed(m) => m,
        }
    }
}

/// The compression step of `save_note`: the compressed text, wiped on drop,
/// or the failure shown to the user. A plaintext over the write cap
/// (256 MiB, the read cap of LockNote 2.2.0 and older, so the note still
/// opens there) is refused here, before anything is encrypted or written
/// (up to 2.2.0 a note over their read cap was written, then opened empty).
pub(super) fn compress_for_save(combined: &str) -> Result<Zeroizing<String>, SaveFailure> {
    compress_for_save_bounded(combined, crate::features::compression::MAX_WRITE_PLAINTEXT_BYTES)
}

/// `compress_for_save` with the cap as a parameter (tests use a small one).
pub(super) fn compress_for_save_bounded(combined: &str, limit: usize) -> Result<Zeroizing<String>, SaveFailure> {
    match crate::features::compression::compress_bounded(combined, limit) {
        Ok(compressed) => Ok(Zeroizing::new(compressed)),
        Err(e) => Err(save_refused_too_large(e)),
    }
}

/// Log a save refused by the compression cap and build its message.
pub(super) fn save_refused_too_large(err: crate::features::compression::CompressError) -> SaveFailure {
    let crate::features::compression::CompressError::TooLarge { size, limit } = err;
    eprintln!("WARN save: refused stage=compress reason=too_large size={} limit={}", size, limit);
    const MIB: usize = 1024 * 1024;
    SaveFailure::Failed(
        t("save.error.too_large")
            .replace("{size}", &size.div_ceil(MIB).to_string())
            .replace("{limit}", &(limit / MIB).to_string()),
    )
}

impl EditorForm {
    // =====================================================================
    // File operations
    // =====================================================================

    /// Save the current note.
    ///
    /// Returns `Ok(())` when the file was written successfully, or
    /// `Err(msg)` with a human-readable error. Callers that do not care about
    /// the outcome can discard the result with `let _ = ...`; callers that
    /// need to act on failure (e.g. the autolock timer's `SaveThenLock`
    /// branch) inspect it. A write or encryption failure is shown in a
    /// "Save Error" box; `save_note` is the same save without that box.
    pub(super) fn on_save(&self) -> Result<(), String> {
        match self.save_note() {
            Ok(()) => {
                // The note is written: the cloud backup (§10g) never changes
                // that outcome, it reports its own failure.
                self.cloud_backup_after_save();
                Ok(())
            }
            // No modal here, the caller (possibly the autolock timer, see
            // issue 049) gets the Err.
            Err(SaveFailure::Refused(msg)) => Err(msg),
            Err(SaveFailure::Failed(msg)) => {
                self.inform(&t("save.error.title"), &msg);
                Err(msg)
            }
        }
    }

    /// The save of `on_save`, without any message box: for the callers that
    /// tell the user themselves (the close flow asks one question that holds
    /// the reason) or on purpose not at all (the ssh-agent list, see
    /// `unload_agent_keys`). The failure is logged here, in English, before
    /// the translated text is built.
    pub(super) fn save_note(&self) -> Result<(), SaveFailure> {
        // Locked or the Windows session ended: the stores are wiped, nothing
        // is saved (pass 5: a deferred password wipe must not let wiped tabs
        // be encrypted over the notes).
        if let Err(reason) = save_allowed(*self.is_locked.borrow(), self.exiting.get()) {
            eprintln!("INFO save: refused reason={}", reason);
            return Err(SaveFailure::Refused(reason.to_string()));
        }
        // Fail fast before touching the payload.
        let precondition = save_precondition(&self.password.borrow());
        if let Err(msg) = precondition {
            eprintln!("save: refused reason=empty_password");
            return Err(SaveFailure::Refused(msg));
        }

        // Read strictly before anything is synced or written: a text that is
        // not valid UTF-16 (a lone surrogate) is refused, never saved as a
        // substitute (nwg's "Decoding error" replaced the note before).
        // Nothing is written, nothing is marked clean; the caller tells the
        // user (on_save, the close question, the lock retry, session end).
        // The text and the payload composed from it are wiped on drop, like
        // `combined` below (issue #41).
        let note_text = match self.get_content() {
            Ok(text) => Zeroizing::new(text),
            Err(e) => {
                eprintln!("WARN save: refused stage=read_editor err={:?}", e);
                return Err(SaveFailure::Failed(e.user_message()));
            }
        };
        let state = match self.capture_session_state() {
            Ok(state) => state,
            Err(e) => {
                eprintln!("WARN save: refused stage=session_state err={:?}", e);
                return Err(SaveFailure::Failed(e.user_message()));
            }
        };

        // The payload is every tab, the prompts, the vault, the
        // attachments and the session state, assembled by
        // `features::payload::compose` (the session state last, so it is the first
        // thing parsed on reload).
        let note_text = {
            // Sync current editor content into the active tab
            let tb = self.tab_bar.borrow_mut();
            let active = tb.active_index();
            tb.set_tab_content(active, &note_text);
            // One copy of each tab text, wiped once composed (issue #42).
            let mut note_tabs: Zeroizing<Vec<crate::features::tabs::NoteTab>> = Zeroizing::new(tb.note_tabs());
            drop(tb);

            if note_tabs.is_empty() {
                // The tab bar always holds one tab; without any, the editor
                // text is saved as the default single tab (`compose` decides
                // between plain text and the tabs block).
                note_tabs.push(crate::features::tabs::NoteTab::with_content(
                    crate::features::payload::DEFAULT_TAB_NAME,
                    &note_text,
                    None,
                ));
            }

            // Copies of entries that wipe themselves on drop (ZeroizeOnDrop).
            let prompts = self.prompts_panel.get_prompts();
            let secrets = self.vault_panel.get_secrets();
            let attachments = self.attachments.borrow();
            Zeroizing::new(crate::features::payload::compose(&note_tabs, &prompts, &secrets, &attachments, &state))
        };

        let settings = self.settings.borrow();
        // The `combined` buffer holds the full plaintext being encrypted:
        // settings + tabs + vault + attachments + state. It's
        // the single most sensitive string in the save path. Wrapping in
        // Zeroizing guarantees the buffer is wiped when this scope exits,
        // instead of staying in the allocator's free list after save.
        let combined: Zeroizing<String> = Zeroizing::new(settings.serialize(&note_text));
        // Compress before encryption. Over the cap nothing is written (it
        // could not be read back): the note stays modified.
        let combined = compress_for_save(&combined)?;
        let password = self.password.borrow();

        // A single blob as in every version (`crypto::encrypt`), or, once a
        // duress password exists, this session's slot beside the other one
        // written back unchanged (`features::duress`, `duress_ops`).
        let (encrypted, new_slots) = match self.seal_for_save(&combined, &password) {
            Ok(sealed) => sealed,
            Err(e) => {
                eprintln!("WARN save: failed stage=encrypt err={}", e);
                return Err(SaveFailure::Failed(t("save.error.encrypt").replace("{}", &e.to_string())));
            }
        };

        match crate::storage::write_data(&self.exe_path, &encrypted) {
            Ok(()) => {
                // A duress change is the session's from now on (written).
                if new_slots.is_some() {
                    *self.slots.borrow_mut() = new_slots;
                }
                self.mark_clean();
                // Tab > Compare with Last Save compares with what was just
                // written (the tabs were synced above, nothing ran since).
                self.tab_bar.borrow().mark_all_saved();
                // A shutdown blocked by an earlier failed save may go on now.
                self.clear_shutdown_block();
                Ok(())
            }
            Err(e) => {
                eprintln!("WARN save: failed stage=write err={}", e);
                Err(SaveFailure::Failed(t("save.error.msg").replace("{}", &e.to_string())))
            }
        }
    }

    /// A copy of the password for a dialog, wiped on drop: a `Ref` held
    /// across the dialog's nested loop made the wipe of WM_ENDSESSION or of
    /// the lock panic (pass 3).
    pub(super) fn password_copy(&self) -> Zeroizing<String> {
        self.password.borrow().clone()
    }

    /// Wipe the password now, or on the next tick if it is borrowed.
    pub(super) fn wipe_password(&self) {
        wipe_or_defer(&self.password, &self.wipe_pending, "password");
    }

    /// Export the current note as a text file with encoding selection.
    pub(super) fn on_export(&self) {
        use crate::ui::dialogs::export_encoding::ExportEncodingDialog;
        use crate::ui::dialogs::confirm_password::ConfirmPasswordDialog;

        let epoch = self.lock_epoch();
        // Require password confirmation before export
        if !ConfirmPasswordDialog::show(&self.password_copy(), &t("confirmpwd.export")) {
            return;
        }

        // Step 1: Choose encoding
        let encoding = match ExportEncodingDialog::show() {
            Some(enc) => enc,
            None => return,
        };

        // Step 2: File save dialog
        let mut dialog = nwg::FileDialog::default();
        nwg::FileDialog::builder()
            .title(&t("export.dlg.title"))
            .action(nwg::FileDialogAction::Save)
            .filters(&format!("{}|{}", t("filter.text"), t("filter.all")))
            .build(&mut dialog)
            .expect("Failed to build export dialog");

        if dialog.run(Some(&self.window)) {
            if let Ok(path) = dialog.get_selected_item() {
                // Warn if some characters would be replaced. The check reads
                // the text in a buffer wiped right away (pass 4).
                let lossy = {
                    let content = match self.get_content() {
                        Ok(text) => Zeroizing::new(text),
                        Err(e) => {
                            self.tell_unreadable("export", &e);
                            return;
                        }
                    };
                    let (bytes, had_replacements) = encoding.encode(&content);
                    let _wiped = Zeroizing::new(bytes);
                    had_replacements
                };
                if lossy {
                    let params = nwg::MessageParams {
                        title: &t("export.warning_title"),
                        content: &t("export.warning_lossy"),
                        buttons: nwg::MessageButtons::YesNo,
                        icons: nwg::MessageIcons::Warning,
                    };
                    if !self.confirm(&params) {
                        return;
                    }
                }
                // Nothing is written if a lock came during any dialog above;
                // the text is read now, after the last question.
                if !self.still_valid(epoch) {
                    eprintln!("INFO export: dropped, the note locked meanwhile");
                    return;
                }
                let content = match self.get_content() {
                    Ok(text) => Zeroizing::new(text),
                    Err(e) => {
                        self.tell_unreadable("export", &e);
                        return;
                    }
                };
                let bytes = Zeroizing::new(encoding.encode(&content).0);

                match std::fs::write(&path, &bytes[..]) {
                    Ok(_) => {
                        self.inform(&t("export.success.title"),
                            &t("export.success.encoding")
                                .replace("{encoding}", encoding.label())
                                .replace("{path}", &path.to_string_lossy()),
                        );
                    }
                    Err(e) => {
                        self.inform(&t("export.error.title"),
                            &t("export.error.msg").replace("{}", &e.to_string()),
                        );
                    }
                }
            }
        }
    }
}
