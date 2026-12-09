// CloudBackupDialog — File > Cloud backup... (docs/SPEC.md §10g).
//
// Shows the folder, the date of the newest file of each kind and a reminder
// that LockNote cannot tell whether the sync client sent them. Choosing a
// folder (picker), turning the backup off and backing up now are returned to
// the caller, which owns the note and reopens the window to show the result.

use native_windows_gui as nwg;
use std::cell::RefCell;
use std::rc::Rc;

fn t(key: &str) -> String {
    crate::features::i18n::get(key).to_string()
}

/// What the window shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudView {
    /// The setting; empty = off.
    pub folder: String,
    /// Date of the newest daily, weekly and monthly file, already formatted.
    pub newest: [Option<String>; 3],
}

/// What the user chose when the window closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloudAction {
    Close,
    /// A folder picked in the folder dialog, not yet checked.
    Choose(String),
    TurnOff,
    BackUpNow,
}

/// The text under the folder: the newest file of each kind, or "none".
fn status_text(view: &CloudView) -> String {
    let date = |i: usize| view.newest[i].clone().unwrap_or_else(|| t("cloud_backup.dlg.none"));
    t("cloud_backup.dlg.newest")
        .replace("{daily}", &date(0))
        .replace("{weekly}", &date(1))
        .replace("{monthly}", &date(2))
        .replace('\n', "\r\n")
}

fn folder_text(view: &CloudView) -> String {
    if view.folder.is_empty() {
        t("cloud_backup.dlg.off")
    } else {
        view.folder.clone()
    }
}

pub struct CloudBackupDialog;

impl CloudBackupDialog {
    pub fn show(view: &CloudView) -> CloudAction {
        let mut window = Default::default();
        nwg::Window::builder()
            .size((640, 400))
            .position((260, 210))
            .title(&t("cloud_backup.dlg.title"))
            .flags(nwg::WindowFlags::WINDOW | nwg::WindowFlags::VISIBLE)
            .build(&mut window)
            .expect("Failed to build CloudBackupDialog window");

        super::apply_dialog_theme(&window);

        let mut font = Default::default();
        nwg::Font::builder()
            .family("Segoe UI")
            .size(16)
            .build(&mut font)
            .expect("Failed to build font");

        let label = |text: String, y: i32, h: i32| {
            let mut l = Default::default();
            nwg::Label::builder()
                .text(&text)
                .parent(&window)
                .position((15, y))
                .size((610, h))
                .font(Some(&font))
                .build(&mut l)
                .expect("Failed to build label");
            l
        };
        let _lbl_folder: nwg::Label = label(t("cloud_backup.dlg.folder"), 12, 22);

        let mut txt_folder = Default::default();
        nwg::TextInput::builder()
            .text(&folder_text(view))
            .parent(&window)
            .position((15, 38))
            .size((610, 26))
            .font(Some(&font))
            .readonly(true)
            .build(&mut txt_folder)
            .expect("Failed to build folder field");

        let button = |text: String, x: i32, y: i32, w: i32| {
            let mut b = Default::default();
            nwg::Button::builder()
                .text(&text)
                .parent(&window)
                .position((x, y))
                .size((w, 32))
                .font(Some(&font))
                .build(&mut b)
                .expect("Failed to build button");
            b
        };
        let btn_choose: nwg::Button = button(t("cloud_backup.dlg.choose"), 15, 72, 140);
        let btn_off: nwg::Button = button(t("cloud_backup.dlg.turn_off"), 165, 72, 140);
        btn_off.set_enabled(!view.folder.is_empty());

        let _lbl_status: nwg::Label = label(status_text(view), 120, 90);
        let _lbl_reminder: nwg::Label = label(t("cloud_backup.dlg.reminder").replace('\n', "\r\n"), 215, 110);

        let btn_now: nwg::Button = button(t("cloud_backup.dlg.now"), 15, 345, 200);
        btn_now.set_enabled(!view.folder.is_empty());
        let btn_close: nwg::Button = button(t("cloud_backup.dlg.close"), 525, 345, 100);

        let action: Rc<RefCell<CloudAction>> = Rc::new(RefCell::new(CloudAction::Close));
        let action_h = action.clone();
        let window_handle = window.handle;
        let start_folder = view.folder.clone();

        let handler = nwg::full_bind_event_handler(&window_handle, move |evt, _evt_data, handle| match evt {
            nwg::Event::OnButtonClick => {
                if handle == btn_choose.handle {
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
                            Ok(path) => {
                                *action_h.borrow_mut() = CloudAction::Choose(path.to_string_lossy().into_owned());
                                nwg::stop_thread_dispatch();
                            }
                            Err(e) => eprintln!("WARN cloud_backup: folder dialog gave no folder err={:?}", e),
                        }
                    }
                } else if handle == btn_off.handle {
                    *action_h.borrow_mut() = CloudAction::TurnOff;
                    nwg::stop_thread_dispatch();
                } else if handle == btn_now.handle {
                    *action_h.borrow_mut() = CloudAction::BackUpNow;
                    nwg::stop_thread_dispatch();
                } else if handle == btn_close.handle {
                    nwg::stop_thread_dispatch();
                }
            }
            nwg::Event::OnWindowClose => {
                nwg::stop_thread_dispatch();
            }
            _ => {}
        });

        nwg::dispatch_thread_events();
        nwg::unbind_event_handler(&handler);

        let chosen = action.borrow().clone();
        chosen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_status_shows_each_kind_or_none_with_windows_line_breaks() {
        let view = CloudView {
            folder: r"C:\Sync".into(),
            newest: [Some("2026-12-09 10:00:00".into()), None, Some("2026-12-01 09:00:00".into())],
        };
        let s = status_text(&view);
        assert!(s.contains("2026-12-09 10:00:00") && s.contains("2026-12-01 09:00:00"), "{s}");
        assert!(s.contains(&t("cloud_backup.dlg.none")), "{s}");
        assert!(!s.replace("\r\n", "").contains('\n'));
    }

    #[test]
    fn an_empty_folder_reads_as_off() {
        let off = CloudView { folder: String::new(), newest: [None, None, None] };
        assert_eq!(folder_text(&off), t("cloud_backup.dlg.off"));
        let on = CloudView { folder: r"C:\Sync".into(), newest: [None, None, None] };
        assert_eq!(folder_text(&on), r"C:\Sync");
    }
}
