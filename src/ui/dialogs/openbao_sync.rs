// Tools > Sync with OpenBao...: server URL, KV v2 mount, path and token,
// Fetch (worker thread, like the SSH key generation: the network never runs
// on the UI thread), Cancel (the request in flight is abandoned, its answer
// ignored), Close.
//
// A successful fetch closes the dialog and hands the result to the editor
// (`ui::editor::openbao_flow`), which shows the preview and asks before
// anything changes. Close, the window's X and a lock (WM_CLOSE from
// `cancel_open_dialogs`) all return None: the request in flight is
// cancelled, its answer dropped when it comes (the worker's copies of the
// token and of the values wipe themselves).
//
// The stored token is never put into the field: an empty field means "use
// the stored token".

use native_windows_gui as nwg;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use zeroize::Zeroizing;

use crate::features::openbao::{self, FetchLimits, FetchReport, OpenBaoError, SyncConfig};

fn t(key: &str) -> String {
    crate::features::i18n::get(key).to_string()
}

/// User-facing message of an OpenBao error.
pub fn error_message(e: &OpenBaoError) -> String {
    match e {
        OpenBaoError::InvalidUrl => t("openbao.err.invalid_url"),
        OpenBaoError::InsecureUrl => t("openbao.err.insecure_url"),
        OpenBaoError::InvalidMount => t("openbao.err.invalid_mount"),
        OpenBaoError::InvalidPath => t("openbao.err.invalid_path"),
        OpenBaoError::EmptyToken => t("openbao.err.empty_token"),
        OpenBaoError::InvalidToken => t("openbao.err.invalid_token"),
        OpenBaoError::Forbidden => t("openbao.err.forbidden"),
        OpenBaoError::NotFound => t("openbao.err.not_found"),
        OpenBaoError::Status(s) => t("openbao.err.status").replace("{status}", &s.to_string()),
        OpenBaoError::Network(d) => t("openbao.err.network").replace("{detail}", d),
        OpenBaoError::Timeout => t("openbao.err.timeout"),
        OpenBaoError::InvalidResponse(d) => t("openbao.err.invalid_response").replace("{detail}", d),
        OpenBaoError::TooLarge => t("openbao.err.too_large"),
        OpenBaoError::TooManyKeys(n) => t("openbao.err.too_many_keys")
            .replace("{count}", &n.to_string())
            .replace("{max}", &openbao::MAX_KEYS.to_string()),
        OpenBaoError::Cancelled => t("openbao.err.cancelled"),
    }
}

/// The token a fetch uses: the typed one, else the stored one.
pub fn token_to_use(typed: Zeroizing<String>, stored: &str) -> Zeroizing<String> {
    if typed.is_empty() {
        Zeroizing::new(stored.to_string())
    } else {
        typed
    }
}

/// What the dialog returns after a successful fetch.
pub struct Fetched {
    pub config: SyncConfig,
    pub token: Zeroizing<String>,
    pub remember: bool,
    pub report: FetchReport,
}

/// The answer of the fetch in flight, tagged with its number: a cancelled
/// fetch's answer arrives with an old number and is dropped.
type Slot = Arc<Mutex<Option<(u64, Result<FetchReport, OpenBaoError>)>>>;

fn font() -> nwg::Font {
    let mut font = Default::default();
    nwg::Font::builder()
        .family("Segoe UI")
        .size(16)
        .build(&mut font)
        .expect("Failed to build font");
    font
}

fn label(window: &nwg::Window, font: &nwg::Font, text: &str, pos: (i32, i32), size: (i32, i32)) -> nwg::Label {
    let mut lbl = Default::default();
    nwg::Label::builder()
        .text(text)
        .parent(window)
        .position(pos)
        .size(size)
        .font(Some(font))
        .build(&mut lbl)
        .expect("Failed to build label");
    lbl
}

fn button(window: &nwg::Window, font: &nwg::Font, text: &str, pos: (i32, i32), size: (i32, i32)) -> nwg::Button {
    let mut btn = Default::default();
    nwg::Button::builder()
        .text(text)
        .parent(window)
        .position(pos)
        .size(size)
        .font(Some(font))
        .build(&mut btn)
        .expect("Failed to build button");
    btn
}

fn input(window: &nwg::Window, font: &nwg::Font, text: &str, pos: (i32, i32), size: (i32, i32), password: bool) -> nwg::TextInput {
    let mut txt = Default::default();
    nwg::TextInput::builder()
        .text(text)
        .parent(window)
        .position(pos)
        .size(size)
        .password(if password { Some('*') } else { None })
        .font(Some(font))
        .build(&mut txt)
        .expect("Failed to build text input");
    txt
}

pub struct OpenBaoSyncDialog;

impl OpenBaoSyncDialog {
    /// `config`: the stored configuration (empty fields on a first use).
    /// `stored_token`: the token kept in the note, empty if none.
    pub fn show(config: &SyncConfig, stored_token: &Zeroizing<String>) -> Option<Fetched> {
        let mut window = Default::default();
        nwg::Window::builder()
            .size((520, 430))
            .position((260, 140))
            .title(&t("openbao.title"))
            .flags(nwg::WindowFlags::WINDOW | nwg::WindowFlags::VISIBLE)
            .build(&mut window)
            .expect("Failed to build OpenBaoSyncDialog window");
        super::apply_dialog_theme(&window);
        let font = font();
        let w = 480;

        let _l1 = label(&window, &font, &t("openbao.url"), (20, 15), (w, 20));
        let txt_url = input(&window, &font, &config.url, (20, 36), (w, 25), false);
        let _l2 = label(&window, &font, &t("openbao.mount"), (20, 70), (w, 20));
        let mount = if config.mount.is_empty() { openbao::DEFAULT_MOUNT } else { config.mount.as_str() };
        let txt_mount = input(&window, &font, mount, (20, 91), (w, 25), false);
        let _l3 = label(&window, &font, &t("openbao.path"), (20, 125), (w, 20));
        let txt_path = input(&window, &font, &config.path, (20, 146), (w, 25), false);
        let _l4 = label(&window, &font, &t("openbao.token"), (20, 180), (w, 20));
        let txt_token = input(&window, &font, "", (20, 201), (w, 25), true);
        let stored_hint = if stored_token.is_empty() { String::new() } else { t("openbao.token.stored") };
        let _l5 = label(&window, &font, &stored_hint, (20, 230), (w, 20));

        let mut chk_remember = Default::default();
        nwg::CheckBox::builder()
            .text(&t("openbao.remember"))
            .parent(&window)
            .position((20, 256))
            .size((w, 25))
            .font(Some(&font))
            // Kept as it was: on when a token is stored or none ever was.
            .check_state(nwg::CheckBoxState::Checked)
            .build(&mut chk_remember)
            .expect("Failed to build remember checkbox");

        let lbl_status = label(&window, &font, "", (20, 290), (w, 66));
        let btn_fetch = button(&window, &font, &t("openbao.fetch"), (20, 370), (140, 32));
        let btn_cancel = button(&window, &font, &t("openbao.cancel_request"), (170, 370), (140, 32));
        let btn_close = button(&window, &font, &t("openbao.close"), (w + 20 - 110, 370), (110, 32));
        btn_cancel.set_enabled(false);
        super::bind_enter_to_button(window.handle, btn_fetch.handle);
        if config.url.is_empty() {
            txt_url.set_focus();
        } else {
            txt_token.set_focus();
        }

        let mut notice = Default::default();
        nwg::Notice::builder()
            .parent(&window)
            .build(&mut notice)
            .expect("Failed to build notice");

        let slot: Slot = Arc::new(Mutex::new(None));
        // Number of the fetch whose answer is awaited (0: none).
        let current = Rc::new(Cell::new(0u64));
        let next = Rc::new(Cell::new(0u64));
        let cancel_flag: Rc<RefCell<Arc<AtomicBool>>> = Rc::new(RefCell::new(Arc::new(AtomicBool::new(false))));
        // What the fetch in flight was asked with, returned with its answer.
        let pending: Rc<RefCell<Option<(SyncConfig, Zeroizing<String>)>>> = Rc::new(RefCell::new(None));
        let result: Rc<RefCell<Option<Fetched>>> = Rc::new(RefCell::new(None));
        let stored = Zeroizing::new(stored_token.to_string());
        let window_handle = window.handle;

        let result_c = result.clone();
        let handler = nwg::full_bind_event_handler(&window_handle, move |evt, _data, handle| {
            // Abandon the fetch in flight: flagged for the worker (no new
            // request), and its answer will carry an old number.
            let abandon = || {
                cancel_flag.borrow().store(true, Ordering::SeqCst);
                current.set(0);
                pending.borrow_mut().take();
            };
            match evt {
                nwg::Event::OnButtonClick if handle == btn_fetch.handle => {
                    let tell = |m: &str| lbl_status.set_text(m);
                    let Some(url) = crate::ui::field_text::read_visible(txt_url.handle, "openbao.url", tell) else { return };
                    let Some(mount) = crate::ui::field_text::read_visible(txt_mount.handle, "openbao.mount", tell) else { return };
                    let Some(path) = crate::ui::field_text::read_visible(txt_path.handle, "openbao.path", tell) else { return };
                    let Some(typed) = crate::ui::field_text::read_masked(txt_token.handle, "openbao.token", tell) else { return };
                    let config = SyncConfig { url: url.trim().to_string(), mount: mount.trim().to_string(), path: path.trim().to_string() };
                    let endpoint = match openbao::validate(&config) {
                        Ok(e) => e,
                        Err(e) => {
                            eprintln!("INFO openbao: configuration refused err={}", e);
                            lbl_status.set_text(&error_message(&e));
                            return;
                        }
                    };
                    let token = token_to_use(typed, &stored);
                    if let Err(e) = openbao::validate_token(&token) {
                        eprintln!("INFO openbao: token refused err={}", e);
                        lbl_status.set_text(&error_message(&e));
                        return;
                    }
                    let id = next.get() + 1;
                    next.set(id);
                    current.set(id);
                    let flag = Arc::new(AtomicBool::new(false));
                    *cancel_flag.borrow_mut() = flag.clone();
                    *pending.borrow_mut() = Some((config, token.clone()));
                    btn_fetch.set_enabled(false);
                    btn_cancel.set_enabled(true);
                    lbl_status.set_text(&t("openbao.fetching").replace("{host}", endpoint.host()));
                    eprintln!("INFO openbao: fetch started host={} id={}", endpoint.host(), id);
                    let (slot, sender) = (slot.clone(), notice.sender());
                    std::thread::spawn(move || {
                        let r = openbao::fetch(&endpoint, &token, FetchLimits::default(), &flag);
                        drop(token);
                        match slot.lock() {
                            Ok(mut s) => *s = Some((id, r)),
                            Err(_) => eprintln!("ERROR openbao: result slot poisoned id={}", id),
                        }
                        sender.notice();
                    });
                }
                nwg::Event::OnNotice if handle == notice.handle => {
                    let taken = match slot.lock() {
                        Ok(mut s) => s.take(),
                        Err(_) => {
                            eprintln!("ERROR openbao: result slot poisoned");
                            None
                        }
                    };
                    let Some((id, r)) = taken else { return };
                    if id != current.get() {
                        eprintln!("INFO openbao: answer of an abandoned fetch dropped id={}", id);
                        return;
                    }
                    current.set(0);
                    btn_fetch.set_enabled(true);
                    btn_cancel.set_enabled(false);
                    match r {
                        Ok(report) => {
                            let Some((config, token)) = pending.borrow_mut().take() else {
                                eprintln!("ERROR openbao: answer without its request id={}", id);
                                return;
                            };
                            let remember = chk_remember.check_state() == nwg::CheckBoxState::Checked;
                            *result_c.borrow_mut() = Some(Fetched { config, token, remember, report });
                            txt_token.set_text("");
                            nwg::stop_thread_dispatch();
                        }
                        Err(e) => {
                            pending.borrow_mut().take();
                            eprintln!("WARN openbao: fetch failed id={} err={}", id, e);
                            lbl_status.set_text(&error_message(&e));
                        }
                    }
                }
                nwg::Event::OnButtonClick if handle == btn_cancel.handle => {
                    abandon();
                    eprintln!("INFO openbao: fetch cancelled by the user");
                    btn_fetch.set_enabled(true);
                    btn_cancel.set_enabled(false);
                    lbl_status.set_text(&t("openbao.cancelled"));
                }
                nwg::Event::OnButtonClick if handle == btn_close.handle => {
                    abandon();
                    txt_token.set_text("");
                    nwg::stop_thread_dispatch();
                }
                nwg::Event::OnWindowClose => {
                    // The X, or a lock (its harmless answer).
                    abandon();
                    txt_token.set_text("");
                    nwg::stop_thread_dispatch();
                }
                _ => {}
            }
        });

        nwg::dispatch_thread_events();
        nwg::unbind_event_handler(&handler);
        let out = result.borrow_mut().take();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_error_has_a_translated_message_without_the_token() {
        let _g = crate::features::i18n::test_support::lang_guard();
        let all = [
            OpenBaoError::InvalidUrl,
            OpenBaoError::InsecureUrl,
            OpenBaoError::InvalidMount,
            OpenBaoError::InvalidPath,
            OpenBaoError::EmptyToken,
            OpenBaoError::InvalidToken,
            OpenBaoError::Forbidden,
            OpenBaoError::NotFound,
            OpenBaoError::Status(503),
            OpenBaoError::Network("connection refused".into()),
            OpenBaoError::Timeout,
            OpenBaoError::InvalidResponse("syntax".into()),
            OpenBaoError::TooLarge,
            OpenBaoError::TooManyKeys(900),
            OpenBaoError::Cancelled,
        ];
        use crate::features::i18n::{set_language, Language};
        for lang in [Language::English, Language::French, Language::Spanish, Language::German] {
            set_language(lang);
            for e in &all {
                let m = error_message(e);
                assert!(!m.is_empty() && !m.starts_with('[') && !m.contains('{'), "{lang:?} {e:?}: {m}");
            }
            assert!(error_message(&OpenBaoError::Status(503)).contains("503"));
            assert!(error_message(&OpenBaoError::TooManyKeys(900)).contains("900"));
        }
        set_language(Language::English);
    }

    #[test]
    fn an_empty_field_uses_the_stored_token() {
        assert_eq!(token_to_use(Zeroizing::new(String::new()), "hvs.STORED").as_str(), "hvs.STORED");
        assert_eq!(token_to_use(Zeroizing::new("hvs.TYPED".into()), "hvs.STORED").as_str(), "hvs.TYPED");
        assert_eq!(token_to_use(Zeroizing::new(String::new()), "").as_str(), "");
    }

    /// The window rules of the dialog, read from its code: registered for
    /// the lock (`apply_dialog_theme`), network only on the worker thread,
    /// every way out abandons the fetch in flight, fields read strictly.
    #[test]
    fn the_dialog_follows_the_window_rules() {
        let src = crate::read_source(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui/dialogs/openbao_sync.rs"));
        let code = &src[..src.find("#[cfg(test)]").unwrap()];
        assert!(code.contains("super::apply_dialog_theme(&window);"));
        let spawn = code.find("std::thread::spawn(move || {").expect("worker thread");
        assert_eq!(code.matches("openbao::fetch(").count(), 1);
        assert!(code.find("openbao::fetch(").unwrap() > spawn, "the fetch runs on the worker thread");
        for exit in ["handle == btn_close.handle => {", "nwg::Event::OnWindowClose => {", "handle == btn_cancel.handle => {"] {
            let at = code.find(exit).unwrap_or_else(|| panic!("{exit}"));
            assert!(code[at..at + 200].contains("abandon();"), "{exit} must abandon the fetch");
        }
        assert!(!code.contains(".text()"), "fields are read with field_text, never nwg text()");
        assert!(code.contains("read_masked(txt_token.handle"));
    }
}
