// CloudBackupDialog — File > Cloud backup... (docs/SPEC.md §10g).
//
// Three parts: the folder (field, Open the folder, Choose..., Turn off), the
// settings (interval, backups kept, daily history) and the state of the
// folder, then how it works. Choosing a folder, turning off, backing up now
// and the cleanup of the 2.6.0 files are returned to the caller with the
// settings as typed; the caller checks them, owns the note and reopens the
// window to show the result. Opening the folder is done here.
//
// Every text longer than a line is in a read-only text box: an nwg Label
// only shows as many lines as its text has line breaks (the 2.6.0 window
// cut its explanation after the first line).

use crate::features::cloud_backup::Prefs;
use native_windows_gui as nwg;
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

fn t(key: &str) -> String {
    crate::features::i18n::get(key).to_string()
}

/// What the window shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudView {
    /// The setting; empty = off.
    pub folder: String,
    pub prefs: Prefs,
    /// The name a backup made now would have (in the explanation).
    pub example: String,
    /// The folder's backups of this note: count, total size, newest (as
    /// shown); or why the folder cannot be read.
    pub state: Result<(usize, u64, Option<String>), String>,
    /// Files of the 2.6.0 format still in the folder.
    pub legacy: usize,
    /// An automatic backup is running.
    pub running: bool,
}

/// What the user chose when the window closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloudAction {
    Close,
    /// A folder picked in the folder dialog, not yet checked.
    Choose(String),
    TurnOff,
    BackUpNow,
    /// Delete the files of the 2.6.0 format.
    CleanLegacy,
}

/// The settings as typed, checked by the caller.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Typed {
    pub interval: String,
    pub keep: String,
    pub daily: String,
}

/// Windows line breaks for a text box.
fn crlf(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\n', "\r\n")
}

/// The state part: off, unreadable, empty, or newest/count/size; then a
/// running backup and the 2.6.0 files, each on its own line.
fn state_text(view: &CloudView) -> String {
    let mut lines = vec![if view.folder.is_empty() {
        t("cloud_backup.dlg.state.off")
    } else {
        match &view.state {
            Err(msg) => t("cloud_backup.dlg.state.error").replace("{msg}", msg),
            Ok((0, _, _)) => t("cloud_backup.dlg.state.none"),
            Ok((n, bytes, newest)) => t("cloud_backup.dlg.state.some")
                .replace("{last}", newest.as_deref().unwrap_or("-"))
                .replace("{n}", &n.to_string())
                .replace("{size}", &crate::features::auto_backup::format_size(*bytes)),
        }
    }];
    if view.running {
        lines.push(t("cloud_backup.dlg.state.running"));
    }
    if view.legacy > 0 {
        lines.push(t("cloud_backup.dlg.legacy").replace("{n}", &view.legacy.to_string()));
    }
    crlf(&lines.join("\n"))
}

fn help_text(view: &CloudView) -> String {
    crlf(&t("cloud_backup.dlg.help").replace("{example}", &view.example))
}

fn folder_text(view: &CloudView) -> String {
    if view.folder.is_empty() {
        t("cloud_backup.dlg.off")
    } else {
        view.folder.clone()
    }
}

/// Open the folder in the Explorer; a missing folder is told, never created.
fn open_folder(dir: &Path, owner: &nwg::Window) {
    let fail = |msg: String| {
        eprintln!("WARN cloud_backup: cannot open the folder err={}", msg);
        nwg::modal_error_message(owner, "LockNote", &t("cloud_backup.dlg.open.failed").replace("{msg}", &msg));
    };
    match std::fs::metadata(dir) {
        Ok(m) if m.is_dir() => {
            if let Err(e) = std::process::Command::new("explorer").arg(dir).spawn() {
                fail(e.to_string());
            }
        }
        Ok(_) => fail("not a folder".to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            nwg::modal_info_message(owner, "LockNote", &t("cloud_backup.dlg.open.absent"));
        }
        Err(e) => fail(e.to_string()),
    }
}

pub struct CloudBackupDialog;

impl CloudBackupDialog {
    pub fn show(view: &CloudView) -> (CloudAction, Typed) {
        const W: i32 = 680;
        const INNER: i32 = W - 30;
        let mut window = Default::default();
        nwg::Window::builder()
            .size((W, 640))
            .position((240, 120))
            .title(&t("cloud_backup.dlg.title"))
            .flags(nwg::WindowFlags::WINDOW | nwg::WindowFlags::VISIBLE)
            .build(&mut window)
            .expect("Failed to build CloudBackupDialog window");

        super::apply_dialog_theme(&window);

        let mut font = Default::default();
        nwg::Font::builder().family("Segoe UI").size(16).build(&mut font).expect("Failed to build font");
        let mut bold = Default::default();
        nwg::Font::builder()
            .family("Segoe UI")
            .size(17)
            .weight(700)
            .build(&mut bold)
            .expect("Failed to build font");

        // One line each: an nwg Label shows no more than its line breaks.
        let label = |text: &str, x: i32, y: i32, w: i32, f: &nwg::Font| {
            let mut l = Default::default();
            nwg::Label::builder()
                .text(text)
                .parent(&window)
                .position((x, y))
                .size((w, 24))
                .font(Some(f))
                .build(&mut l)
                .expect("Failed to build label");
            l
        };
        // Several lines, wrapped, read-only, no frame.
        let text_box = |text: &str, y: i32, h: i32| {
            let mut b = Default::default();
            nwg::TextBox::builder()
                .text(text)
                .parent(&window)
                .position((15, y))
                .size((INNER, h))
                .font(Some(&font))
                .readonly(true)
                .flags(nwg::TextBoxFlags::VISIBLE | nwg::TextBoxFlags::VSCROLL)
                .ex_flags(0)
                .build(&mut b)
                .expect("Failed to build text box");
            b
        };
        let button = |text: &str, x: i32, y: i32, w: i32| {
            let mut b = Default::default();
            nwg::Button::builder()
                .text(text)
                .parent(&window)
                .position((x, y))
                .size((w, 32))
                .font(Some(&font))
                .build(&mut b)
                .expect("Failed to build button");
            b
        };
        let number = |value: u32, x: i32, y: i32| {
            let mut n = Default::default();
            nwg::TextInput::builder()
                .text(&value.to_string())
                .parent(&window)
                .position((x, y))
                .size((60, 26))
                .font(Some(&font))
                .limit(4)
                .flags(nwg::TextInputFlags::VISIBLE | nwg::TextInputFlags::NUMBER | nwg::TextInputFlags::TAB_STOP)
                .build(&mut n)
                .expect("Failed to build number field");
            n
        };
        let off = view.folder.is_empty();

        // ── Folder ──
        let _h_folder: nwg::Label = label(&t("cloud_backup.dlg.folder"), 15, 12, INNER, &bold);
        let mut txt_folder = Default::default();
        nwg::TextInput::builder()
            .text(&folder_text(view))
            .parent(&window)
            .position((15, 40))
            .size((INNER - 200, 28))
            .font(Some(&font))
            .readonly(true)
            .build(&mut txt_folder)
            .expect("Failed to build folder field");
        let btn_open: nwg::Button = button(&t("cloud_backup.dlg.open"), W - 205, 38, 190);
        btn_open.set_enabled(!off);
        let btn_choose: nwg::Button = button(&t("cloud_backup.dlg.choose"), 15, 76, 150);
        let btn_off: nwg::Button = button(&t("cloud_backup.dlg.turn_off"), 175, 76, 150);
        btn_off.set_enabled(!off);

        // ── Settings ── label, number, unit.
        let _h_settings: nwg::Label = label(&t("cloud_backup.dlg.settings"), 15, 126, INNER, &bold);
        let (lx, lw, nx, ux) = (15, 330, 350, 420);
        let uw = W - 15 - ux;
        let _l1: nwg::Label = label(&t("cloud_backup.dlg.interval.before"), lx, 158, lw, &font);
        let txt_interval: nwg::TextInput = number(view.prefs.interval_min, nx, 155);
        let _u1: nwg::Label = label(&t("cloud_backup.dlg.interval.after"), ux, 158, uw, &font);
        let _l2: nwg::Label = label(&t("cloud_backup.dlg.keep.before"), lx, 192, lw, &font);
        let txt_keep: nwg::TextInput = number(view.prefs.keep, nx, 189);
        let _u2: nwg::Label = label(&t("cloud_backup.dlg.keep.after"), ux, 192, uw, &font);
        let _l3: nwg::Label = label(&t("cloud_backup.dlg.daily.before"), lx, 226, lw, &font);
        let txt_daily: nwg::TextInput = number(view.prefs.daily_days, nx, 223);
        let _u3: nwg::Label = label(&t("cloud_backup.dlg.daily.after"), ux, 226, uw, &font);

        // ── State ──
        let _h_state: nwg::Label = label(&t("cloud_backup.dlg.state"), 15, 272, INNER, &bold);
        let _txt_state: nwg::TextBox = text_box(&state_text(view), 298, 66);
        let btn_legacy: nwg::Button = button(&t("cloud_backup.dlg.legacy.clean"), 15, 368, 330);
        btn_legacy.set_visible(view.legacy > 0);

        // ── How it works ──
        let _h_help: nwg::Label = label(&t("cloud_backup.dlg.how"), 15, 414, INNER, &bold);
        let _txt_help: nwg::TextBox = text_box(&help_text(view), 440, 140);

        let btn_now: nwg::Button = button(&t("cloud_backup.dlg.now"), 15, 592, 240);
        btn_now.set_enabled(!off);
        let btn_close: nwg::Button = button(&t("cloud_backup.dlg.close"), W - 135, 592, 120);

        let action: Rc<RefCell<CloudAction>> = Rc::new(RefCell::new(CloudAction::Close));
        let typed: Rc<RefCell<Typed>> = Rc::new(RefCell::new(Typed {
            interval: view.prefs.interval_min.to_string(),
            keep: view.prefs.keep.to_string(),
            daily: view.prefs.daily_days.to_string(),
        }));
        let action_h = action.clone();
        let typed_h = typed.clone();
        let window_handle = window.handle;
        let start_folder = view.folder.clone();
        let window = Rc::new(window);
        let window_h = window.clone();

        let handler = nwg::full_bind_event_handler(&window_handle, move |evt, _evt_data, handle| {
            // The settings as they stand, read before the window ends.
            // A field that cannot be read gives an empty value, which the
            // caller refuses with its message.
            let read = |field: &nwg::TextInput, name: &str| match crate::ui::field_text::read(field.handle) {
                Ok(text) => text.as_str().to_owned(),
                Err(e) => {
                    eprintln!("WARN cloud_backup: field {} unreadable err={:?}", name, e);
                    String::new()
                }
            };
            let finish = |chosen: CloudAction| {
                *typed_h.borrow_mut() = Typed {
                    interval: read(&txt_interval, "interval"),
                    keep: read(&txt_keep, "keep"),
                    daily: read(&txt_daily, "daily"),
                };
                *action_h.borrow_mut() = chosen;
                nwg::stop_thread_dispatch();
            };
            match evt {
                nwg::Event::OnButtonClick => {
                    if handle == btn_open.handle {
                        open_folder(Path::new(&start_folder), &window_h);
                    } else if handle == btn_choose.handle {
                        let mut dialog = nwg::FileDialog::default();
                        let built = nwg::FileDialog::builder()
                            .title(t("cloud_backup.choose.title").as_str())
                            .action(nwg::FileDialogAction::OpenDirectory)
                            .build(&mut dialog);
                        if let Err(e) = built {
                            eprintln!("WARN cloud_backup: folder dialog failed err={:?}", e);
                            return;
                        }
                        if !start_folder.is_empty() {
                            let _ = dialog.set_default_folder(&start_folder);
                        }
                        if dialog.run(Some(window_handle)) {
                            match dialog.get_selected_item() {
                                Ok(path) => finish(CloudAction::Choose(path.to_string_lossy().into_owned())),
                                Err(e) => eprintln!("WARN cloud_backup: folder dialog gave no folder err={:?}", e),
                            }
                        }
                    } else if handle == btn_off.handle {
                        finish(CloudAction::TurnOff);
                    } else if handle == btn_now.handle {
                        finish(CloudAction::BackUpNow);
                    } else if handle == btn_legacy.handle {
                        finish(CloudAction::CleanLegacy);
                    } else if handle == btn_close.handle {
                        finish(CloudAction::Close);
                    }
                }
                nwg::Event::OnWindowClose => finish(CloudAction::Close),
                _ => {}
            }
        });

        nwg::dispatch_thread_events();
        nwg::unbind_event_handler(&handler);
        drop(window);

        let chosen = (action.borrow().clone(), typed.borrow().clone());
        chosen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(folder: &str) -> CloudView {
        CloudView {
            folder: folder.into(),
            prefs: Prefs::default(),
            example: "LockNote-2026-12-09_14-32-05.lnbak".into(),
            state: Ok((0, 0, None)),
            legacy: 0,
            running: false,
        }
    }

    #[test]
    fn the_state_says_off_empty_unreadable_or_the_newest_with_count_and_size() {
        assert_eq!(state_text(&view("")), t("cloud_backup.dlg.state.off"));
        assert_eq!(state_text(&view(r"C:\Sync")), t("cloud_backup.dlg.state.none"));
        let mut v = view(r"C:\Sync");
        v.state = Err("access denied".into());
        assert!(state_text(&v).contains("access denied"));
        v.state = Ok((12, 3 * 1024 * 1024, Some("2026-12-09 14:32:05".into())));
        let s = state_text(&v);
        assert!(s.contains("2026-12-09 14:32:05") && s.contains("12") && s.contains("3.0 MiB"), "{s}");
    }

    #[test]
    fn a_running_backup_and_old_format_files_get_a_line_each() {
        let mut v = view(r"C:\Sync");
        v.running = true;
        v.legacy = 23;
        let s = state_text(&v);
        assert_eq!(s.matches("\r\n").count(), 2, "{s}");
        assert!(s.contains("23"));
        assert!(!s.replace("\r\n", "").contains('\n'), "Windows line breaks only");
    }

    #[test]
    fn the_explanation_names_the_example_file_with_windows_line_breaks() {
        let h = help_text(&view(r"C:\Sync"));
        assert!(h.contains("LockNote-2026-12-09_14-32-05.lnbak"), "{h}");
        assert!(!h.replace("\r\n", "").contains('\n'));
    }

    #[test]
    fn an_empty_folder_reads_as_off() {
        assert_eq!(folder_text(&view("")), t("cloud_backup.dlg.off"));
        assert_eq!(folder_text(&view(r"C:\Sync")), r"C:\Sync");
    }

    /// The 2.6.0 window put its explanation in an nwg Label, which shows
    /// only as many lines as the text has line breaks: cut after a line.
    /// The explanation and the state go through `text_box`; the labels
    /// hold the one-line texts only (checked in every language).
    #[test]
    fn no_text_longer_than_a_line_is_put_in_a_label() {
        let src = crate::read_source(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui/dialogs/cloud_backup_dialog.rs"));
        assert!(src.contains("text_box(&help_text(view)") && src.contains("text_box(&state_text(view)"));
        use crate::features::i18n::{get_for, Language};
        for key in [
            "cloud_backup.dlg.folder",
            "cloud_backup.dlg.settings",
            "cloud_backup.dlg.interval.before",
            "cloud_backup.dlg.interval.after",
            "cloud_backup.dlg.keep.before",
            "cloud_backup.dlg.keep.after",
            "cloud_backup.dlg.daily.before",
            "cloud_backup.dlg.daily.after",
            "cloud_backup.dlg.state",
            "cloud_backup.dlg.how",
        ] {
            assert!(src.contains(&format!("label(&t(\"{key}\")")), "{key} is a label");
            for lang in [Language::English, Language::French, Language::Spanish, Language::German] {
                let text = get_for(lang, key);
                assert!(!text.contains('\n') && text.chars().count() <= 48, "{lang:?} {key}: {text:?}");
            }
        }
    }
}
