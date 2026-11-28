// Show as QR code (issue 031), behind a trait: a TOTP key of the TOTP panel
// (QR button) or a secret of the vault (right click on the secret). The
// steps: copy the entry (no borrow kept), build the QR code (refused with a
// message when it cannot be made, before any question), ask (the QR code
// shows the secret to anyone who sees the screen), show. The text encoded
// is wiped before the dialog opens; the matrix when the dialog closes.
// `FormQrSteps` (attach_ops.rs) implements the steps on the window; the
// tests below drive the sequence with a recording fake.

use crate::features::qr_export::{self, QrError, QrMatrix};
use zeroize::Zeroizing;

/// What is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum QrSource {
    /// Entry `n` of the TOTP panel: its `otpauth://totp/` link.
    Totp(usize),
    /// Secret `n` of the vault (storage index): its value, in plain text.
    Secret(usize),
}

impl QrSource {
    /// For the logs (never the name or the value).
    pub(super) fn kind(self) -> &'static str {
        match self {
            QrSource::Totp(_) => "totp",
            QrSource::Secret(_) => "secret",
        }
    }
}

/// What the sequence needs from the window.
pub(super) trait QrSteps {
    /// The entry's name and a copy of its secret (TOTP key or value); the
    /// borrow of the panel is dropped before this returns. `None` when the
    /// index no longer exists.
    fn entry(&self, source: QrSource) -> Option<(String, Zeroizing<String>)>;
    /// The warning question (`confirm()`: Yes only, no lock meanwhile).
    fn confirm(&mut self, source: QrSource, name: &str) -> bool;
    /// Why no QR code (`inform()`).
    fn refuse(&mut self, error: &QrError);
    /// The QR code dialog; the matrix is dropped (wiped) when it closes.
    fn show(&mut self, source: QrSource, name: &str, matrix: QrMatrix);
}

/// How a run ended (logged by the caller).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum QrOutcome {
    /// The entry is gone (a bug or a race): nothing shown, logged.
    NoEntry,
    Refused(QrError),
    /// No (or a lock during the question): nothing shown.
    Declined,
    Shown { version: i16 },
}

/// The i18n key of the warning asked before showing `source`.
pub(super) fn confirm_key(source: QrSource) -> &'static str {
    match source {
        QrSource::Totp(_) => "qr.confirm.totp",
        QrSource::Secret(_) => "qr.confirm.secret",
    }
}

/// The i18n key of the caption above the code.
pub(super) fn caption_key(source: QrSource) -> &'static str {
    match source {
        QrSource::Totp(_) => "qr.caption.totp",
        QrSource::Secret(_) => "qr.caption.secret",
    }
}

/// The log line of a run: the kind and the result, never the name, the
/// value, its length, or the QR version of a vault secret (the version
/// tells roughly how long the secret is).
pub(super) fn outcome_line(source: QrSource, out: &QrOutcome) -> String {
    let kind = source.kind();
    match (out, source) {
        (QrOutcome::Shown { version }, QrSource::Totp(_)) => format!("INFO qr: shown kind={kind} version={version}"),
        (QrOutcome::Shown { .. }, QrSource::Secret(_)) => format!("INFO qr: shown kind={kind}"),
        (QrOutcome::Declined, _) => format!("INFO qr: declined kind={kind}"),
        (QrOutcome::Refused(e), _) => format!("WARN qr: refused kind={kind} reason={}", e.code()),
        (QrOutcome::NoEntry, _) => format!("ERROR qr: entry not found kind={kind}"),
    }
}

pub(super) fn show_qr<S: QrSteps>(s: &mut S, source: QrSource) -> QrOutcome {
    let Some((name, secret)) = s.entry(source) else {
        return QrOutcome::NoEntry;
    };
    let matrix = {
        let text = match source {
            QrSource::Totp(_) => qr_export::totp_uri(&name, &secret),
            QrSource::Secret(_) => Ok(secret),
        };
        // The text (and the copy of the secret) is wiped at the end of this
        // block: only the matrix crosses the dialogs.
        text.and_then(|text| qr_export::encode(&text))
    };
    let matrix = match matrix {
        Ok(matrix) => matrix,
        Err(e) => {
            s.refuse(&e);
            return QrOutcome::Refused(e);
        }
    };
    if !s.confirm(source, &name) {
        return QrOutcome::Declined;
    }
    let version = matrix.version();
    s.show(source, &name, matrix);
    QrOutcome::Shown { version }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake {
        entry: Option<(String, String)>,
        answer: bool,
        log: Vec<String>,
        shown: Option<(usize, i16)>,
    }

    impl Fake {
        fn new(name: &str, secret: &str, answer: bool) -> Self {
            Fake { entry: Some((name.into(), secret.into())), answer, log: Vec::new(), shown: None }
        }
    }

    impl QrSteps for Fake {
        fn entry(&self, _source: QrSource) -> Option<(String, Zeroizing<String>)> {
            self.entry.as_ref().map(|(n, v)| (n.clone(), Zeroizing::new(v.clone())))
        }
        fn confirm(&mut self, source: QrSource, name: &str) -> bool {
            self.log.push(format!("confirm {} {}", source.kind(), name));
            self.answer
        }
        fn refuse(&mut self, error: &QrError) {
            self.log.push(format!("refuse {:?}", error));
        }
        fn show(&mut self, source: QrSource, name: &str, matrix: QrMatrix) {
            self.log.push(format!("show {} {}", source.kind(), name));
            self.shown = Some((matrix.width(), matrix.version()));
        }
    }

    #[test]
    fn a_totp_key_is_asked_then_shown_as_its_otpauth_link() {
        let mut f = Fake::new("GitHub", "JBSWY3DPEHPK3PXP", true);
        let out = show_qr(&mut f, QrSource::Totp(0));
        // "otpauth://totp/GitHub?secret=JBSWY3DPEHPK3PXP": 44 bytes, version 3 at M.
        let expected = qr_export::encode("otpauth://totp/GitHub?secret=JBSWY3DPEHPK3PXP").unwrap();
        assert_eq!(out, QrOutcome::Shown { version: expected.version() });
        assert_eq!(f.shown, Some((expected.width(), expected.version())));
        assert_eq!(f.log, ["confirm totp GitHub", "show totp GitHub"]);
    }

    #[test]
    fn a_vault_secret_is_asked_then_shown_as_plain_text() {
        let mut f = Fake::new("Bank", "hunter2", true);
        let out = show_qr(&mut f, QrSource::Secret(3));
        let expected = qr_export::encode("hunter2").unwrap();
        assert_eq!(out, QrOutcome::Shown { version: expected.version() });
        assert_eq!(f.log, ["confirm secret Bank", "show secret Bank"]);
    }

    #[test]
    fn no_shows_nothing() {
        let mut f = Fake::new("Bank", "hunter2", false);
        assert_eq!(show_qr(&mut f, QrSource::Secret(0)), QrOutcome::Declined);
        assert_eq!(f.log, ["confirm secret Bank"]);
        assert_eq!(f.shown, None);
    }

    #[test]
    fn a_secret_too_long_is_refused_before_any_question() {
        let long = "x".repeat(qr_export::MAX_BYTES + 1);
        let mut f = Fake::new("Key", &long, true);
        let err = QrError::TooLong { bytes: qr_export::MAX_BYTES + 1 };
        assert_eq!(show_qr(&mut f, QrSource::Secret(0)), QrOutcome::Refused(err.clone()));
        assert_eq!(f.log, [format!("refuse {:?}", err)]);
    }

    #[test]
    fn an_empty_secret_or_a_bad_totp_key_is_refused() {
        let mut f = Fake::new("Empty", "", true);
        assert_eq!(show_qr(&mut f, QrSource::Secret(0)), QrOutcome::Refused(QrError::Empty));
        let mut f = Fake::new("Broken", "not base32!", true);
        assert_eq!(show_qr(&mut f, QrSource::Totp(0)), QrOutcome::Refused(QrError::InvalidTotpSecret));
        assert_eq!(f.log, ["refuse InvalidTotpSecret"]);
    }

    #[test]
    fn a_missing_entry_asks_nothing() {
        let mut f = Fake::new("x", "y", true);
        f.entry = None;
        assert_eq!(show_qr(&mut f, QrSource::Totp(9)), QrOutcome::NoEntry);
        assert!(f.log.is_empty());
    }

    #[test]
    fn each_source_has_its_own_warning_and_caption() {
        assert_eq!(confirm_key(QrSource::Totp(0)), "qr.confirm.totp");
        assert_eq!(confirm_key(QrSource::Secret(0)), "qr.confirm.secret");
        assert_eq!(caption_key(QrSource::Totp(2)), "qr.caption.totp");
        assert_eq!(caption_key(QrSource::Secret(2)), "qr.caption.secret");
        // The two warnings say different things in every language, and the
        // secret one says the code shows it in plain text.
        use crate::features::i18n::{get, set_language, Language};
        let _g = crate::features::i18n::test_support::lang_guard();
        for lang in [Language::English, Language::French, Language::Spanish, Language::German] {
            set_language(lang);
            assert_ne!(get("qr.confirm.totp"), get("qr.confirm.secret"), "{:?}", lang);
            assert!(get("qr.confirm.totp").contains("{name}") && get("qr.confirm.secret").contains("{name}"), "{:?}", lang);
        }
        set_language(Language::English);
    }

    #[test]
    fn the_log_line_never_tells_the_length_of_a_secret() {
        let shown = QrOutcome::Shown { version: 7 };
        assert_eq!(outcome_line(QrSource::Secret(4), &shown), "INFO qr: shown kind=secret");
        assert_eq!(outcome_line(QrSource::Totp(1), &shown), "INFO qr: shown kind=totp version=7");
        assert_eq!(outcome_line(QrSource::Secret(4), &QrOutcome::Declined), "INFO qr: declined kind=secret");
        assert_eq!(
            outcome_line(QrSource::Secret(4), &QrOutcome::Refused(QrError::TooLong { bytes: 900 })),
            "WARN qr: refused kind=secret reason=too_long"
        );
        assert_eq!(outcome_line(QrSource::Totp(9), &QrOutcome::NoEntry), "ERROR qr: entry not found kind=totp");
    }

    /// Wiring the fakes cannot see: the buttons and the menu reach the flow,
    /// the steps go through confirm() / inform() and the modal guard.
    #[test]
    fn the_window_wires_the_flow() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("ui").join("editor");
        let read = |f: &str| crate::read_source(dir.join(f));
        let events = read("events.rs");
        assert!(events.contains("} else if handle == f_totp.totp_btn_qr.handle {\n                            f_totp.on_totp_qr();"));
        let vault = read("vault_ops.rs");
        assert!(vault.contains("(CMD_QR, _, Some(index)) => self.on_vault_secret_qr(index),"), "vault menu");
        let ops = read("attach_ops.rs");
        let steps = &ops[ops.find("impl super::qr_flow::QrSteps for FormQrSteps").expect("steps")..];
        let steps = &steps[..steps.find("\n}\n").unwrap()];
        assert!(steps.contains("self.form.confirm(&nwg::MessageParams"), "{}", steps);
        assert!(steps.contains("self.form.inform(&t(\"qr.err.title\")"), "{}", steps);
        assert!(steps.contains("let _modal = self.form.modal();"), "{}", steps);
        assert!(steps.contains("QrCodeDialog::show("), "{}", steps);
        assert!(steps.contains("content: &t(super::qr_flow::confirm_key(source)).replace(\"{name}\", name),"), "{}", steps);
        assert!(steps.contains("let caption = t(super::qr_flow::caption_key(source));"), "{}", steps);
        assert!(ops.contains("eprintln!(\"{}\", super::qr_flow::outcome_line(source, out));"), "log line");
        assert!(ops.contains("super::qr_flow::show_qr(&mut FormQrSteps { form: self }, QrSource::Totp(idx))"));
        assert!(ops.contains("super::qr_flow::show_qr(&mut FormQrSteps { form: self }, QrSource::Secret(index))"));
        let layout = read("layout.rs");
        assert!(layout.contains("self.totp_btn_qr.set_position(194, btn_y);"));
    }
}
