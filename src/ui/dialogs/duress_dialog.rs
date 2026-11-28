// DuressDialog — Security > Duress password...
//
// A second password that opens a decoy instead of the notes
// (`features::duress`). Fields: duress password, confirmation (masked), and
// the decoy text (one tab). Buttons: Save the decoy (enable, or replace it),
// Disable (when a decoy exists), Cancel.
// Validation (`features::duress::validate`): not empty, the minimum length
// of the note, typed twice the same, different from the note's password and
// at least `MIN_DISTANCE` characters away from it; the decoy text not empty.
// Explicit message, nothing filled in silently.
// Returns Option<DuressRequest>: what to do, or None if cancelled.

use native_windows_gui as nwg;
use std::cell::RefCell;
use std::rc::Rc;
use zeroize::Zeroizing;

use crate::features::duress::{Entry, Refusal};

fn t(key: &str) -> String {
    crate::features::i18n::get(key).to_string()
}

/// What the user asked for.
pub enum DuressRequest {
    /// Write a decoy holding `text` under `password` (enable, or replace the
    /// current decoy).
    Set { password: Zeroizing<String>, text: Zeroizing<String> },
    /// Replace the decoy by random bytes.
    Disable,
}

/// The request for what was typed, or the i18n key of the refusal.
fn request_from_fields(
    duress: Zeroizing<String>,
    confirm: &str,
    text: Zeroizing<String>,
    password: &str,
    min_len: u32,
) -> Result<DuressRequest, &'static str> {
    crate::features::duress::validate(&duress, confirm, password, min_len).map_err(Refusal::key)?;
    if text.trim().is_empty() {
        return Err("duress.err.text");
    }
    Ok(DuressRequest::Set { password: duress, text })
}

/// The status line of the dialog.
fn state_key(entry: Entry) -> &'static str {
    match entry {
        Entry::Owner { enabled: true } => "duress.state.on",
        Entry::Owner { enabled: false } => "duress.state.off",
        Entry::Offer | Entry::Hidden => "duress.state.none",
    }
}

pub struct DuressDialog;

impl DuressDialog {
    /// Show the dialog. `entry` is what this session may do (never
    /// `Hidden`: the button is not shown then), `min_len` the note's minimum
    /// password length, `password` a copy of the note's password (refused
    /// as duress password, and too close variants of it).
    pub fn show(entry: Entry, min_len: u32, password: &str) -> Option<DuressRequest> {
        let mut window = Default::default();
        nwg::Window::builder()
            .size((540, 560))
            .position((260, 140))
            .title(&t("duress.title"))
            .flags(nwg::WindowFlags::WINDOW | nwg::WindowFlags::VISIBLE)
            .build(&mut window)
            .expect("Failed to build DuressDialog window");

        super::apply_dialog_theme(&window);

        let mut font = Default::default();
        nwg::Font::builder().family("Segoe UI").size(16).build(&mut font).expect("Failed to build font");

        let mut lbl_intro = Default::default();
        nwg::Label::builder()
            .text(&t("duress.intro"))
            .parent(&window)
            .position((20, 12))
            .size((500, 84))
            .font(Some(&font))
            .build(&mut lbl_intro)
            .expect("Failed to build intro label");

        let mut lbl_state = Default::default();
        nwg::Label::builder()
            .text(&t(state_key(entry)))
            .parent(&window)
            .position((20, 100))
            .size((500, 20))
            .font(Some(&font))
            .build(&mut lbl_state)
            .expect("Failed to build state label");

        let mut lbl_pw = Default::default();
        nwg::Label::builder()
            .text(&t("duress.password"))
            .parent(&window)
            .position((20, 130))
            .size((500, 20))
            .font(Some(&font))
            .build(&mut lbl_pw)
            .expect("Failed to build password label");

        let mut txt_pw = Default::default();
        nwg::TextInput::builder()
            .parent(&window)
            .position((20, 152))
            .size((300, 25))
            .password(Some('*'))
            .font(Some(&font))
            .focus(true)
            .build(&mut txt_pw)
            .expect("Failed to build password input");

        let mut lbl_confirm = Default::default();
        nwg::Label::builder()
            .text(&t("duress.confirm"))
            .parent(&window)
            .position((20, 185))
            .size((500, 20))
            .font(Some(&font))
            .build(&mut lbl_confirm)
            .expect("Failed to build confirm label");

        let mut txt_confirm = Default::default();
        nwg::TextInput::builder()
            .parent(&window)
            .position((20, 207))
            .size((300, 25))
            .password(Some('*'))
            .font(Some(&font))
            .build(&mut txt_confirm)
            .expect("Failed to build confirm input");

        let mut lbl_text = Default::default();
        nwg::Label::builder()
            .text(&t("duress.text"))
            .parent(&window)
            .position((20, 242))
            .size((500, 20))
            .font(Some(&font))
            .build(&mut lbl_text)
            .expect("Failed to build text label");

        let mut txt_text = Default::default();
        nwg::TextBox::builder()
            .text("")
            .parent(&window)
            .position((20, 264))
            .size((500, 150))
            .font(Some(&font))
            .flags(nwg::TextBoxFlags::VISIBLE | nwg::TextBoxFlags::VSCROLL | nwg::TextBoxFlags::AUTOVSCROLL | nwg::TextBoxFlags::TAB_STOP)
            .build(&mut txt_text)
            .expect("Failed to build text box");

        let mut lbl_note = Default::default();
        nwg::Label::builder()
            .text(&t("duress.note"))
            .parent(&window)
            .position((20, 420))
            .size((500, 40))
            .font(Some(&font))
            .build(&mut lbl_note)
            .expect("Failed to build note label");

        let mut lbl_error = Default::default();
        nwg::Label::builder()
            .text("")
            .parent(&window)
            .position((20, 465))
            .size((500, 20))
            .font(Some(&font))
            .build(&mut lbl_error)
            .expect("Failed to build error label");
        super::mark_error(window.handle, lbl_error.handle);

        let mut btn_save = Default::default();
        nwg::Button::builder()
            .text(&t(if entry == (Entry::Owner { enabled: true }) { "duress.replace" } else { "duress.enable" }))
            .parent(&window)
            .position((20, 500))
            .size((170, 30))
            .font(Some(&font))
            .build(&mut btn_save)
            .expect("Failed to build save button");

        // Disable only when a decoy exists.
        let can_disable = entry == (Entry::Owner { enabled: true });
        let mut btn_disable = nwg::Button::default();
        if can_disable {
            nwg::Button::builder()
                .text(&t("duress.disable"))
                .parent(&window)
                .position((200, 500))
                .size((150, 30))
                .font(Some(&font))
                .build(&mut btn_disable)
                .expect("Failed to build disable button");
        }

        let mut btn_cancel = Default::default();
        nwg::Button::builder()
            .text(&t("settings.cancel"))
            .parent(&window)
            .position((435, 500))
            .size((85, 30))
            .font(Some(&font))
            .build(&mut btn_cancel)
            .expect("Failed to build Cancel button");

        let result: Rc<RefCell<Option<DuressRequest>>> = Rc::new(RefCell::new(None));
        let result_clone = result.clone();
        let password: Zeroizing<String> = Zeroizing::new(password.to_string());

        let handler = nwg::full_bind_event_handler(&window.handle, move |evt, _evt_data, handle| match evt {
            nwg::Event::OnButtonClick => {
                if handle == btn_save.handle {
                    // Each field read strictly; nothing is kept on a refusal.
                    use crate::ui::field_text::{read_masked, read_visible};
                    let tell = |m: &str| lbl_error.set_text(m);
                    let Some(duress) = read_masked(txt_pw.handle, "duress.password", tell) else { return };
                    let Some(confirm) = read_masked(txt_confirm.handle, "duress.confirm", tell) else { return };
                    let Some(text) = read_visible(txt_text.handle, "duress.text", tell) else { return };
                    match request_from_fields(duress, &confirm, text, &password, min_len) {
                        Ok(request) => {
                            *result_clone.borrow_mut() = Some(request);
                            txt_pw.set_text("");
                            txt_confirm.set_text("");
                            txt_text.set_text("");
                            nwg::stop_thread_dispatch();
                        }
                        Err(key) => lbl_error.set_text(&t(key)),
                    }
                } else if can_disable && handle == btn_disable.handle {
                    *result_clone.borrow_mut() = Some(DuressRequest::Disable);
                    txt_pw.set_text("");
                    txt_confirm.set_text("");
                    txt_text.set_text("");
                    nwg::stop_thread_dispatch();
                } else if handle == btn_cancel.handle {
                    txt_pw.set_text("");
                    txt_confirm.set_text("");
                    txt_text.set_text("");
                    nwg::stop_thread_dispatch();
                }
            }
            nwg::Event::OnWindowClose => {
                txt_pw.set_text("");
                txt_confirm.set_text("");
                txt_text.set_text("");
                nwg::stop_thread_dispatch();
            }
            _ => {}
        });

        nwg::dispatch_thread_events();
        nwg::unbind_event_handler(&handler);

        // Keep labels alive until the dialog closes.
        drop((lbl_intro, lbl_state, lbl_pw, lbl_confirm, lbl_text, lbl_note));

        let val = result.borrow_mut().take();
        val
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn z(s: &str) -> Zeroizing<String> {
        Zeroizing::new(s.to_string())
    }

    #[test]
    fn fields_become_a_request_or_an_explicit_refusal() {
        let pw = "note password";
        match request_from_fields(z("groceries 1"), "groceries 1", z("milk\r\neggs"), pw, 4) {
            Ok(DuressRequest::Set { password, text }) => {
                assert_eq!(password.as_str(), "groceries 1");
                assert_eq!(text.as_str(), "milk\r\neggs", "the text is kept as typed");
            }
            _ => panic!("refused"),
        }
        let refused = |d: &str, c: &str, text: &str| request_from_fields(z(d), c, z(text), pw, 4).err();
        assert_eq!(refused("", "", "x"), Some("duress.err.empty"));
        assert_eq!(refused("abc", "abc", "x"), Some("duress.err.short"));
        assert_eq!(refused("groceries 1", "groceries 2", "x"), Some("duress.err.mismatch"));
        assert_eq!(refused(pw, pw, "x"), Some("duress.err.same"));
        assert_eq!(refused("note password!", "note password!", "x"), Some("duress.err.close"));
        assert_eq!(refused("groceries 1", "groceries 1", " \r\n "), Some("duress.err.text"));
    }

    #[test]
    fn every_message_and_label_exists_in_every_language() {
        let _g = crate::features::i18n::test_support::lang_guard();
        let keys = [
            "duress.title", "duress.button", "duress.intro", "duress.password", "duress.confirm", "duress.text",
            "duress.note", "duress.enable", "duress.replace", "duress.disable", "duress.state.on",
            "duress.state.off", "duress.state.none", "duress.err.empty", "duress.err.short", "duress.err.mismatch",
            "duress.err.same", "duress.err.close", "duress.err.text", "duress.enabled", "duress.disabled",
            "duress.backup_failed", "duress.save_failed", "confirmpwd.duress", "security.pw_unusable",
        ];
        use crate::features::i18n::Language;
        for lang in [Language::English, Language::French, Language::Spanish, Language::German] {
            crate::features::i18n::set_language(lang);
            for key in keys {
                let text = t(key);
                assert!(!text.is_empty() && text != key, "{key} missing in {lang:?}");
            }
        }
        crate::features::i18n::set_language(Language::English);
        assert!(t("duress.backup_failed").contains("{}") && t("duress.save_failed").contains("{}"));
    }

    #[test]
    fn the_status_follows_the_entry() {
        assert_eq!(state_key(Entry::Offer), "duress.state.none");
        assert_eq!(state_key(Entry::Owner { enabled: true }), "duress.state.on");
        assert_eq!(state_key(Entry::Owner { enabled: false }), "duress.state.off");
    }
}
