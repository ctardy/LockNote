// A request of locknote-cli in an open session (docs/SPEC.md §10f
// "Application open"): the window's steps of `command_flow::run_command`.
// Runs on the UI thread (`WM_COMMAND_REQUEST`).

#[allow(unused_imports)]
use super::*;

use crate::features::cli::protocol::{Answer, Request, Status};
use crate::ui::command_server::answer;

/// stderr and the command channel's log (stderr is lost in release builds).
fn log(line: &str) {
    eprintln!("{}", line);
    crate::storage::log_cli_event(line);
}

/// Whether this thread is inside a menu or a move/size loop: their message
/// loops dispatch the posted request, but are not counted by `modal_open`.
fn in_system_loop() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetGUIThreadInfo, GUITHREADINFO, GUI_INMENUMODE, GUI_INMOVESIZE, GUI_POPUPMENUMODE, GUI_SYSTEMMENUMODE,
    };
    let mut info = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    let thread = unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
    match unsafe { GetGUIThreadInfo(thread, &mut info) } {
        Ok(()) => (info.flags.0 & (GUI_INMENUMODE.0 | GUI_INMOVESIZE.0 | GUI_POPUPMENUMODE.0 | GUI_SYSTEMMENUMODE.0)) != 0,
        // Unknown: taken as busy, the request is refused, never run in a
        // loop that may hold the window's state.
        Err(_) => true,
    }
}

/// The calling program as the question shows it: `<file> (PID <pid>)`
/// from the client's PID, or "unknown".
pub(super) fn program_label(client_pid: Option<u32>) -> String {
    client_pid
        .and_then(|pid| {
            let image = crate::features::cli::win::process_image(pid).ok()?;
            let file = image.file_name()?.to_string_lossy().to_string();
            Some(format!("{} (PID {})", file, pid))
        })
        .unwrap_or_else(|| t("cli.confirm.program_unknown"))
}

struct FormCommandSteps<'a> {
    form: &'a EditorForm,
    client_pid: Option<u32>,
}

impl super::command_flow::CommandSteps for FormCommandSteps<'_> {
    fn unavailable(&self) -> Option<Answer> {
        let f = self.form;
        if f.exiting.get() || *f.is_locked.borrow() || f.curtain.get() != super::modal_guard::Curtain::None {
            log("WARN cli: refused reason=locked mode=session");
            return Some(answer(Status::Locked, t("cli.answer.locked")));
        }
        // The question of this request is not shown any more when this is
        // asked again after it (`confirm` returned): any modal now is another.
        if f.modal_open() || f.lock_pending.get().is_some() || f.close_pending.get().is_some() || f.close_box_open.get() || in_system_loop() {
            log("WARN cli: refused reason=busy mode=session");
            return Some(answer(Status::Busy, t("cli.answer.busy")));
        }
        None
    }

    fn check(&self, request: &Request) -> Result<(String, String), Answer> {
        crate::features::vault_add::check_new(
            &self.form.vault_panel.get_secrets(),
            &self.form.vault_categories(),
            &request.name,
            &request.category,
            &crate::ui::vault_panel::same_category_name,
        )
        .map_err(|r| {
            log(&format!("WARN cli: refused {} mode=session", r.log_detail()));
            answer(r.status(), r.message(request.name.trim(), request.category.trim()))
        })
    }

    fn program(&self) -> String {
        program_label(self.client_pid)
    }

    fn confirm(&mut self, name: &str, category: &str, program: &str) -> bool {
        self.form.command_to_front();
        let body = t("cli.confirm.body").replace("{name}", name).replace("{category}", category).replace("{program}", program);
        let title = t("cli.confirm.title");
        // `confirm`: counted as a modal, Yes only with no lock meanwhile.
        self.form.confirm(&nwg::MessageParams {
            title: &title,
            content: &body,
            buttons: nwg::MessageButtons::YesNo,
            icons: nwg::MessageIcons::Question,
        })
    }

    fn generate(&self, name: &str, category: &str) -> Result<Zeroizing<String>, Answer> {
        crate::features::vault_add::generate_value(&self.form.settings.borrow()).map_err(|r| {
            log(&format!("WARN cli: refused {} mode=session", r.log_detail()));
            answer(r.status(), r.message(name, category))
        })
    }

    fn add(&mut self, name: &str, category: &str, value: &str) {
        // A new secret, as by Add: dated now, no previous value.
        let entry = crate::features::vault::SecretEntry::in_category(name, value, category).with_history(None, self.form.vault_now());
        self.form.vault_panel.add_secret(entry);
        match self.form.vault_panel.count().checked_sub(1) {
            Some(new_idx) => self.form.show_vault_secret(new_idx),
            None => self.form.refresh_vault_tree(None),
        }
        self.form.mark_modified();
    }

    fn save(&mut self) -> Result<(), String> {
        self.form.save_note().map_err(|e| {
            log("WARN cli: added but not saved mode=session");
            e.message().to_string()
        })
    }
}

impl EditorForm {
    /// Bring the main window to the front for the question (allowed by the
    /// client's `AllowSetForegroundWindow`).
    fn command_to_front(&self) {
        if let nwg::ControlHandle::Hwnd(h) = self.window.handle {
            use windows::Win32::UI::WindowsAndMessaging::{IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE};
            let hwnd = windows::Win32::Foundation::HWND(h as *mut _);
            unsafe {
                if IsIconic(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                }
                if !SetForegroundWindow(hwnd).as_bool() {
                    eprintln!("INFO cli: window not brought to the front");
                }
            }
        }
    }

    pub(super) fn on_command_request(&self, request: &Request, client_pid: Option<u32>) -> Answer {
        super::command_flow::run_command(&mut FormCommandSteps { form: self, client_pid }, request)
    }
}
