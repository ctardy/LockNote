// The lock-screen unlock after a successful decryption, behind a trait:
// the decrypted text of the slot that opened (duress password: only this
// session's own) is decoded by `duress::decode_opened` (decompressed,
// settings parsed, the claim on a second slot reconciled) before anything
// is restored. A note that cannot be decoded is not a wrong
// password and never an empty note: the lock screen stays with an error,
// the attempts, the password, the pending wipe and the curtain stay as
// they are, nothing is loaded (so nothing can be saved over the real note).
//
// `FormUnlock` implements the steps on the window; the tests below drive
// the decision with a recording fake.

#[allow(unused_imports)]
use super::*;
use crate::ui::lock_card::Tone;

/// What the unlock needs from the window once the password decrypted.
pub(super) trait UnlockSteps {
    /// Restore the editor from the decoded note and the slots of the
    /// content that opened.
    fn restore(
        &mut self,
        password: Zeroizing<String>,
        settings: crate::settings::Settings,
        note_text: Zeroizing<String>,
        slots: Option<crate::features::duress::SlotContext>,
    );
    /// Stay on the lock screen and show `message` as an error.
    fn refuse(&mut self, message: &str);
}

/// Decode the decrypted text, then restore or refuse. Returns whether the
/// editor was restored. The decrypted text (a wrapper) is wiped on drop on
/// both ways out.
pub(super) fn apply_decrypted<S: UnlockSteps>(
    s: &mut S,
    password: Zeroizing<String>,
    opened: crate::features::duress::Opened,
    exe: &std::path::Path,
) -> bool {
    let slots = opened.slots;
    let decoded = crate::features::duress::decode_opened(&opened.text, slots.as_ref());
    drop(opened.text);
    match decoded {
        Ok((settings, note_text)) => {
            s.restore(password, settings, note_text, slots);
            true
        }
        Err(e) => {
            eprintln!(
                "ERROR unlock: refused stage=decompress reason={} err={} exe={}",
                e.reason(),
                e,
                exe.display()
            );
            s.refuse(&t("decompress.error.session").replace("{msg}", &crate::ui::decompress_error_message(&e)));
            false
        }
    }
}

/// The steps on the real window.
pub(super) struct FormUnlock<'a> {
    pub(super) form: &'a EditorForm,
}

impl UnlockSteps for FormUnlock<'_> {
    fn restore(
        &mut self,
        password: Zeroizing<String>,
        settings: crate::settings::Settings,
        note_text: Zeroizing<String>,
        slots: Option<crate::features::duress::SlotContext>,
    ) {
        self.form.restore_after_unlock(password, settings, note_text, slots);
    }

    fn refuse(&mut self, message: &str) {
        self.form.lock_input.set_text("");
        self.form.lock_status_msg.set(Tone::Error, message);
        self.form.focus_lock_input();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::compression::DecompressError;

    /// The window, recorded.
    #[derive(Default)]
    struct Fake {
        log: Vec<String>,
        restored: Option<(String, bool, String)>,
        refused: Option<String>,
    }

    impl UnlockSteps for Fake {
        fn restore(
            &mut self,
            password: Zeroizing<String>,
            settings: crate::settings::Settings,
            note_text: Zeroizing<String>,
            slots: Option<crate::features::duress::SlotContext>,
        ) {
            assert!(slots.is_none(), "a single blob has no slots");
            self.log.push("restore".into());
            self.restored = Some((password.to_string(), settings.totp_2fa, note_text.to_string()));
        }
        fn refuse(&mut self, message: &str) {
            self.log.push("refuse".into());
            self.refused = Some(message.to_string());
        }
    }

    fn exe() -> std::path::PathBuf {
        std::path::PathBuf::from("LockNote.exe")
    }

    /// The decrypted text of a single blob, as `duress::open_expecting`
    /// hands it over.
    fn single(text: &str) -> crate::features::duress::Opened {
        crate::features::duress::Opened { text: Zeroizing::new(text.to_string()), slots: None }
    }

    fn saved_with_2fa(note: &str) -> String {
        let mut s = crate::settings::Settings::default();
        s.totp_2fa = true;
        s.totp_2fa_secret = "JBSWY3DPEHPK3PXP".into();
        s.serialize(note)
    }

    /// A decrypted text that cannot be decompressed: the lock screen stays
    /// with the error, nothing is restored (no empty note with default
    /// settings, which would also drop the 2FA).
    #[test]
    fn a_note_that_cannot_be_decoded_stays_locked_with_an_error() {
        // Both messages come from t(): hold the language still.
        let _g = crate::features::i18n::test_support::lang_guard();
        for (bad, err) in [
            ("LNGZ:H4sIAAAAAAAA/!!!!", DecompressError::Corrupt("base64")),
            ("LNGZ:", DecompressError::Corrupt("gzip")),
        ] {
            let mut f = Fake::default();
            let restored = apply_decrypted(&mut f, Zeroizing::new("pw".into()), single(bad), &exe());
            assert!(!restored, "{bad}");
            assert_eq!(f.log, ["refuse"], "{bad}: nothing restored, refused once");
            assert!(f.restored.is_none());
            let expected = t("decompress.error.session").replace("{msg}", &crate::ui::decompress_error_message(&err));
            assert_eq!(f.refused.as_deref(), Some(expected.as_str()), "{bad}");
        }
    }

    /// Up to 2.2.0 an unreadable "LNGZ:" text was handed back raw and shown
    /// as the note: refused here. (The read cap is tested in compression.)
    #[test]
    fn a_compressed_note_that_reads_as_raw_text_is_never_the_note() {
        let mut f = Fake::default();
        let raw = "LNGZ:!!!not-valid-base64!!!";
        assert!(!apply_decrypted(&mut f, Zeroizing::new("pw".into()), single(raw), &exe()));
        assert_eq!(f.log, ["refuse"]);
    }

    /// A sound note is restored once, with its settings (2FA kept), its
    /// text and the password; compressed or legacy uncompressed.
    #[test]
    fn a_sound_note_is_restored_once() {
        let saved = saved_with_2fa("the note");
        let compressed = crate::features::compression::compress(&saved).unwrap();
        for text in [compressed.as_str(), saved.as_str()] {
            let mut f = Fake::default();
            assert!(apply_decrypted(&mut f, Zeroizing::new("pw".into()), single(text), &exe()));
            assert_eq!(f.log, ["restore"]);
            assert_eq!(f.restored, Some(("pw".to_string(), true, "the note".to_string())));
            assert!(f.refused.is_none());
        }
    }

    /// Wiring (what a fake cannot see): the inline unlock hands the
    /// decrypted text to `apply_decrypted` on the real window, and the
    /// window's refusal only shows the error on the lock card.
    #[test]
    fn the_inline_unlock_goes_through_the_flow() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("ui").join("editor");
        let lock = crate::read_source(dir.join("lock_ops.rs"));
        let start = lock.find("    pub(super) fn on_unlock_overlay(&self) {").expect("on_unlock_overlay");
        let body = &lock[start..start + lock[start..].find("\n    }\n").expect("end of on_unlock_overlay")];
        assert!(body.contains(
            "            Ok(opened) => {\n                unlock_flow::apply_decrypted(&mut unlock_flow::FormUnlock { form: self }, pw, opened, &self.exe_path);\n            }\n"
        ), "{body}");
        assert!(!body.contains("restore_after_unlock(") && !body.contains("decode_opened("), "a restore outside the flow");
        // Only this session's slot lifts the lock (duress password).
        assert!(body.contains("crate::features::duress::expect_at(crate::features::duress::UnlockAt::Locked(own))"), "{body}");

        let flow = crate::read_source(dir.join("unlock_flow.rs"));
        let start = flow.find("    fn refuse(&mut self, message: &str) {\n        self.form.").expect("window refusal");
        let refuse = &flow[start..start + flow[start..].find("\n    }\n").expect("end of refuse")];
        assert!(refuse.contains("self.form.lock_status_msg.set(Tone::Error, message);"), "{refuse}");
        for banned in ["restore_after_unlock", "load_payload", "editor.", "mark_clean", "lock_attempts", "wipe_pending", "password", "settings"] {
            assert!(!refuse.contains(banned), "the refusal touches {banned}: {refuse}");
        }
        let start = flow.find("    ) {\n        self.form.restore_after_unlock(").expect("window restore");
        let restore = &flow[start..start + flow[start..].find("\n    }\n").expect("end of restore")];
        assert!(restore.ends_with("        self.form.restore_after_unlock(password, settings, note_text, slots);"), "{restore}");
        // The decoding is the strict one of every unlock path.
        let apply = &flow[flow.find("pub(super) fn apply_decrypted<").expect("apply_decrypted")..];
        let apply = &apply[..apply.find("\n}\n").expect("end of apply_decrypted")];
        assert!(apply.contains("let decoded = crate::features::duress::decode_opened(&opened.text, slots.as_ref());"), "{apply}");
        assert!(!apply.contains("Settings::parse(") && !apply.contains("compression::"), "{apply}");
    }
}
