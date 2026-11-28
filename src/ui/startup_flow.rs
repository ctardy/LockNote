// The startup decision once the unlock dialog decrypted the notes: the
// decrypted text of the slot that opened (duress password: either) is
// decoded by `duress::decode_opened` (decompressed, settings parsed, the
// claim on a second slot reconciled) before the editor opens. A note that cannot be decoded is never opened (no empty
// note with default settings, which a save would write over the real one
// and which would also skip the 2FA check, nor the raw compressed text):
// the refusal is logged and shown, then the session ends the way a cancel
// does, nothing written.
//
// `run_session` passes the two outcomes as closures: `open` (language,
// 2FA check, theme, editor) owns the password, so the refusal cannot open
// the editor. The tests below drive the decision with recording fakes.

use zeroize::Zeroizing;

/// Decode `opened`, then call `open` with the note and the slots of the
/// content that opened, or `refuse` with a line for the persistent log and
/// the message to show. Exactly one of the two is called. Returns whether
/// the note was opened. The decrypted text (a wrapper) is wiped on drop.
pub(super) fn open_decrypted<O, R>(opened: crate::features::duress::Opened, exe: &str, open: O, refuse: R) -> bool
where
    O: FnOnce(crate::settings::Settings, Zeroizing<String>, Option<crate::features::duress::SlotContext>),
    R: FnOnce(&str, &str),
{
    let slots = opened.slots;
    let decoded = crate::features::duress::decode_opened(&opened.text, slots.as_ref());
    drop(opened.text);
    match decoded {
        Ok((settings, note_text)) => {
            open(settings, note_text, slots);
            true
        }
        Err(e) => {
            eprintln!("ERROR startup: refused stage=decompress reason={} err={}", e.reason(), e);
            let log = format!("startup stopped (decompress): exe={} reason={} err={}", exe, e.reason(), e);
            let message = super::open_failed_message(&super::decompress_error_message(&e));
            refuse(&log, &message);
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::compression::DecompressError;
    use std::cell::RefCell;

    /// What the session did, recorded.
    #[derive(Default)]
    struct Fake {
        log: Vec<&'static str>,
        opened: Option<(bool, String)>,
        refused: Option<(String, String)>,
    }

    fn run(decrypted: &str) -> (bool, Fake) {
        let fake = RefCell::new(Fake::default());
        let opened = open_decrypted(
            crate::features::duress::Opened { text: Zeroizing::new(decrypted.to_string()), slots: None },
            r"X:\notes\LockNote.exe",
            |settings, note_text, slots| {
                assert!(slots.is_none(), "a single blob has no slots");
                let mut f = fake.borrow_mut();
                f.log.push("open");
                f.opened = Some((settings.totp_2fa, note_text.to_string()));
            },
            |log, message| {
                let mut f = fake.borrow_mut();
                f.log.push("refuse");
                f.refused = Some((log.to_string(), message.to_string()));
            },
        );
        (opened, fake.into_inner())
    }

    fn saved_with_2fa(note: &str) -> String {
        let mut s = crate::settings::Settings::default();
        s.totp_2fa = true;
        s.totp_2fa_secret = "JBSWY3DPEHPK3PXP".into();
        s.serialize(note)
    }

    /// A decrypted text that cannot be decompressed: refused once, never
    /// opened (no empty note with default settings and no 2FA).
    #[test]
    fn a_note_that_cannot_be_decoded_is_never_opened_at_startup() {
        let _g = crate::features::i18n::test_support::lang_guard();
        crate::features::i18n::set_language(crate::features::i18n::Language::English);
        for (bad, err) in [
            ("LNGZ:H4sIAAAAAAAA/!!!!", DecompressError::Corrupt("base64")),
            ("LNGZ:", DecompressError::Corrupt("gzip")),
        ] {
            let (opened, f) = run(bad);
            assert!(!opened, "{bad}");
            assert_eq!(f.log, ["refuse"], "{bad}: refused once, nothing opened");
            assert!(f.opened.is_none(), "{bad}");
            let (log, message) = f.refused.unwrap();
            assert_eq!(
                log,
                format!(r"startup stopped (decompress): exe=X:\notes\LockNote.exe reason={} err={}", err.reason(), err),
                "{bad}"
            );
            assert_eq!(message, crate::ui::open_failed_message(&crate::ui::decompress_error_message(&err)), "{bad}");
        }
    }

    /// Up to 2.2.0 an unreadable "LNGZ:" text was handed back raw and
    /// opened as the note: it is refused now, its raw text never shown.
    #[test]
    fn a_compressed_note_that_reads_as_raw_text_is_never_opened_at_startup() {
        let (opened, f) = run("LNGZ:!!!not-valid-base64!!!");
        assert!(!opened);
        assert_eq!(f.log, ["refuse"]);
        assert!(f.opened.is_none());
    }

    /// A real two-slot file: the real notes (with their claim on the other
    /// slot) under `REAL_PW`, a decoy under `DECOY_PW`, both compressed as a
    /// save writes them. Returns the payload and the real session's slots.
    fn two_slot_file() -> (Vec<u8>, crate::features::duress::SlotContext) {
        use crate::features::{compression, duress};
        let mut real = crate::settings::Settings::default();
        real.duress = crate::settings::DuressRole::Enabled;
        let real_body = compression::compress(&real.serialize("the real notes")).unwrap();
        let decoy_body = compression::compress(&crate::settings::Settings::default().serialize("milk")).unwrap();
        duress::enable(&real_body, REAL_PW, &decoy_body, DECOY_PW, None, FAST).unwrap()
    }
    const FAST: crate::features::duress::Kdf = (8, 1, 1);
    const REAL_PW: &str = "real password 1";
    const DECOY_PW: &str = "groceries-2026";

    /// The cases of `two_slot_file`: password, slot that opens, note, claim.
    fn two_slot_cases(
        ctx: &crate::features::duress::SlotContext,
    ) -> [(&'static str, usize, &'static str, crate::settings::DuressRole); 2] {
        use crate::settings::DuressRole;
        [(REAL_PW, ctx.own(), "the real notes", DuressRole::Enabled), (DECOY_PW, 1 - ctx.own(), "milk", DuressRole::None)]
    }

    /// The slots of the content that opened reach the editor, its own slot
    /// and the other one as read: without them a duress session would save
    /// a single blob under its password over the whole file, the real notes
    /// lost (`seal_with_change` with no slots).
    #[test]
    fn the_slots_of_the_slot_that_opened_reach_the_editor_at_startup() {
        let (payload, ctx) = two_slot_file();
        let [first, second] = crate::features::duress::split(&payload).unwrap();
        for (password, own, note, claim) in two_slot_cases(&ctx) {
            let opened = crate::features::duress::open(&payload, password).unwrap();
            let mut got = None;
            let ok = open_decrypted(
                opened,
                r"X:\notes\LockNote.exe",
                |settings, note_text, slots| got = Some((settings.duress, note_text.to_string(), slots)),
                |log, _| panic!("{password}: refused {log}"),
            );
            assert!(ok, "{password}");
            let (role, text, slots) = got.expect("opened");
            let slots = slots.unwrap_or_else(|| panic!("{password}: the editor got no slots"));
            assert_eq!(slots.own(), own, "{password}");
            assert_eq!(slots.other(), if own == 0 { second } else { first }, "{password}: the other slot as read");
            assert_eq!(text, note, "{password}");
            assert_eq!(role, claim, "{password}: the claim, reconciled with the file");
        }
    }

    /// A sound note (compressed, or legacy plain text without the prefix)
    /// is opened once with its own settings, the 2FA kept.
    #[test]
    fn a_sound_note_is_opened_once_at_startup() {
        let saved = saved_with_2fa("hello");
        for decrypted in [crate::features::compression::compress(&saved).unwrap(), saved.clone()] {
            let (opened, f) = run(&decrypted);
            assert!(opened);
            assert_eq!(f.log, ["open"]);
            assert!(f.refused.is_none());
            let (totp, note) = f.opened.unwrap();
            assert!(totp, "the note's 2FA is kept");
            assert_eq!(note, crate::settings::Settings::parse(&saved).1);
        }
    }
}
