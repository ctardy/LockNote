// Attachments and TOTP panels.
// Part of the EditorForm implementation, split out of the former editor.rs.

#[allow(unused_imports)]
use super::*;

impl EditorForm {
    // =====================================================================
    // Attachments panel
    // =====================================================================

    /// Toggle the attachments panel.
    pub(super) fn on_toggle_attachments(&self) {
        self.attach_panel.toggle_visible();
        let visible = self.attach_panel.is_visible();
        self.menu_tools_attachments.set_checked(visible);
        if visible {
            self.close_other_panels("attachments");
            self.refresh_attach_list();
        }
        self.layout_controls();
        self.repaint_toolbar_buttons();
    }

    /// Apply the current theme to the attachments panel frame and controls.
    pub(super) fn theme_attach_panel(&self) {
        // The palette is read on every message (and the brush comes from the
        // colour-keyed cache), so a theme switch needs no re-binding.
        let handler = nwg::bind_raw_event_handler(
            &self.attach_frame.handle,
            0x40001,
            move |_hwnd, msg, wparam, _lparam| {
                let pal = crate::theme::current();
                let bg_colorref = pal.background.to_colorref();
                let text_colorref = pal.text_primary.to_colorref();
                let bg_brush = windows::Win32::Graphics::Gdi::HBRUSH(
                    crate::ui::lock_card::cached_brush(pal.background) as *mut _,
                );
                match msg {
                    0x0138 | 0x0134 => { // WM_CTLCOLORSTATIC | WM_CTLCOLORLISTBOX
                        let hdc = windows::Win32::Graphics::Gdi::HDC(wparam as *mut _);
                        unsafe {
                            windows::Win32::Graphics::Gdi::SetTextColor(hdc, windows::Win32::Foundation::COLORREF(text_colorref));
                            windows::Win32::Graphics::Gdi::SetBkColor(hdc, windows::Win32::Foundation::COLORREF(bg_colorref));
                        }
                        Some(bg_brush.0 as isize)
                    }
                    0x0014 => { // WM_ERASEBKGND
                        let hdc = windows::Win32::Graphics::Gdi::HDC(wparam as *mut _);
                        unsafe {
                            let hwnd = windows::Win32::Foundation::HWND(_hwnd as *mut _);
                            let mut rect = std::mem::zeroed();
                            let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut rect);
                            windows::Win32::Graphics::Gdi::FillRect(hdc, &rect, bg_brush);
                        }
                        Some(1)
                    }
                    _ => None,
                }
            },
        );
        std::mem::forget(handler);
    }

    /// Refresh the attachments list box.
    pub(super) fn refresh_attach_list(&self) {
        let attachments = self.attachments.borrow();
        let items = crate::ui::attachments_panel::AttachmentsPanel::formatted_list(&attachments);
        let status = crate::ui::attachments_panel::AttachmentsPanel::status_text(&attachments);
        self.attach_list.set_collection(items);
        self.attach_lbl_status.set_text(&status);
    }

    /// Get the currently selected attachment index.
    pub(super) fn selected_attach_index(&self) -> Option<usize> {
        self.attach_list.selection()
    }

    /// Add a file attachment via file dialog.
    pub(super) fn on_attach_add(&self) {
        let mut dialog = nwg::FileDialog::default();
        nwg::FileDialog::builder()
            .title(&t("attach.add.title"))
            .action(nwg::FileDialogAction::Open)
            .build(&mut dialog)
            .expect("Failed to build file dialog");

        if !dialog.run(Some(&self.window)) {
            return;
        }

        let path = match dialog.get_selected_item() {
            Ok(p) => p,
            Err(_) => return,
        };

        self.attach_file_from_path(std::path::Path::new(&path));
    }

    /// Attach a file from a given path (shared by file-dialog and drag-drop flows).
    /// Reads, checks size limits, and appends to the attachments panel.
    /// Shows a modal error on failure.
    pub(super) fn attach_file_from_path(&self, path: &std::path::Path) {
        let file_name = path.file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "file".to_string());

        let settings = self.settings.borrow();
        let max_file = (settings.max_attachment_size_mb as u64) * 1024 * 1024;
        let max_total = (settings.max_total_attachments_mb as u64) * 1024 * 1024;
        drop(settings);

        // Size check BEFORE reading so a dropped 10 GB file doesn't allocate
        // 10 GB of RAM just to be rejected. We still have to read the data
        // to compute SHA-256, but only after the size is known to fit.
        let file_size = match std::fs::metadata(path) {
            Ok(m) => m.len(),
            Err(e) => {
                let msg = t("attach.error.read").replace("{}", &e.to_string());
                self.inform(&t("attach.error.title"), &msg);
                return;
            }
        };
        // The Ref ends before the message: no borrow of a wiped store across
        // a dialog (pass 4).
        let limits = {
            let attachments = self.attachments.borrow();
            crate::features::attachments::check_limits(&attachments, file_size, max_file, max_total)
        };
        if let Err(e) = limits {
            self.inform(&t("attach.limit.title"), &attach_limit_message(&e));
            return;
        }

        let data = match std::fs::read(path) {
            Ok(d) => d,
            Err(e) => {
                let msg = t("attach.error.read").replace("{}", &e.to_string());
                self.inform(&t("attach.error.title"), &msg);
                return;
            }
        };

        let att = crate::features::attachments::Attachment::new(&file_name, data);
        self.attachments.borrow_mut().push(att);
        self.refresh_attach_list();
        self.mark_modified();
    }

    /// Show a save-file dialog with pre-filled filename and extension filter.
    /// Returns the chosen path, or None if cancelled.
    pub(super) fn show_save_dialog(&self, filename: &str, title: &str) -> Option<String> {
        let ext = std::path::Path::new(filename)
            .extension()
            .map(|e| e.to_string_lossy().to_string())
            .unwrap_or_default();

        // Build filter string: "Extension Files (*.ext)\0*.ext\0All Files (*.*)\0*.*\0\0"
        let filter = if ext.is_empty() {
            format!("{}\0*.*\0\0", t("filter.all"))
        } else {
            let label = t("filter.ext")
                .replace("{EXT}", &ext.to_uppercase())
                .replace("{ext}", &ext);
            format!("{}\0*.{}\0{}\0*.*\0\0", label, ext, t("filter.all"))
        };
        let filter_wide: Vec<u16> = filter.encode_utf16().collect();

        // Pre-fill filename in a buffer (MAX_PATH)
        let mut file_buf = [0u16; 260];
        let name_wide: Vec<u16> = filename.encode_utf16().collect();
        let copy_len = name_wide.len().min(file_buf.len() - 1);
        file_buf[..copy_len].copy_from_slice(&name_wide[..copy_len]);

        let title_wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();

        let hwnd = if let nwg::ControlHandle::Hwnd(h) = self.window.handle {
            windows::Win32::Foundation::HWND(h as *mut _)
        } else {
            windows::Win32::Foundation::HWND::default()
        };

        let mut ofn = windows::Win32::UI::Controls::Dialogs::OPENFILENAMEW {
            lStructSize: std::mem::size_of::<windows::Win32::UI::Controls::Dialogs::OPENFILENAMEW>() as u32,
            hwndOwner: hwnd,
            lpstrFilter: windows::core::PCWSTR(filter_wide.as_ptr()),
            lpstrFile: windows::core::PWSTR(file_buf.as_mut_ptr()),
            nMaxFile: file_buf.len() as u32,
            lpstrTitle: windows::core::PCWSTR(title_wide.as_ptr()),
            Flags: windows::Win32::UI::Controls::Dialogs::OFN_OVERWRITEPROMPT
                | windows::Win32::UI::Controls::Dialogs::OFN_PATHMUSTEXIST,
            ..Default::default()
        };

        let result = unsafe {
            windows::Win32::UI::Controls::Dialogs::GetSaveFileNameW(&mut ofn)
        };

        if result.0 != 0 {
            let path = String::from_utf16_lossy(
                &file_buf[..file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len())]
            );
            Some(path)
        } else {
            None
        }
    }

    /// Extract the selected attachment to a chosen location and open it.
    pub(super) fn on_attach_open(&self) {
        let idx = match self.selected_attach_index() {
            Some(i) => i,
            None => return,
        };

        // A copy (wiped on drop) instead of a Ref held across the dialogs
        // below, which a lock or WM_ENDSESSION would find borrowed (pass 4).
        let Some((name, data, intact)) = self.attachment_copy(idx) else { return };

        if !intact {
            self.inform(&t("attach.error.title"), &t("attach.error.corrupt"));
            return;
        }

        let epoch = self.lock_epoch();
        let title = t("attach.save.title").replace("{}", &name);
        let path = match self.show_save_dialog(&name, &title) {
            Some(p) => p,
            None => return,
        };
        if !self.still_valid(epoch) {
            eprintln!("INFO attach: open dropped, the note locked meanwhile");
            return;
        }

        if let Err(e) = std::fs::write(&path, &data[..]) {
            let msg = t("attach.error.save").replace("{}", &e.to_string());
            self.inform(&t("attach.error.title"), &msg);
            return;
        }

        // Ask the user to confirm before we ShellExecute an executable
        // extension. A vault shared by a third party could otherwise ship
        // a ".exe"/".bat"/".lnk" and earn arbitrary code execution with a
        // single click. We never refuse outright — mature apps (PDF, DOCX,
        // ZIP) are safe — but exe-like extensions get an explicit prompt.
        let ext_lower = std::path::Path::new(&path)
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        const RISKY_EXTS: &[&str] = &[
            "exe", "bat", "cmd", "com", "scr", "pif",
            "ps1", "psm1", "vbs", "vbe", "js", "jse",
            "wsf", "wsh", "hta", "lnk", "url", "msi",
            "msp", "mst", "cpl", "reg",
        ];
        if RISKY_EXTS.contains(&ext_lower.as_str()) {
            let params = nwg::MessageParams {
                title: &t("attach.risky.title"),
                content: &t("attach.risky.body"),
                buttons: nwg::MessageButtons::YesNo,
                icons: nwg::MessageIcons::Warning,
            };
            if !self.confirm(&params) {
                return;
            }
        }

        // Open the saved file with the default app
        let wide_path: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        let wide_open: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            windows::Win32::UI::Shell::ShellExecuteW(
                None,
                windows::core::PCWSTR(wide_open.as_ptr()),
                windows::core::PCWSTR(wide_path.as_ptr()),
                None,
                None,
                windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
            );
        }
    }

    /// Name, bytes (wiped on drop) and SHA-256 check of an attachment, so no
    /// `Ref` of the attachments is held across a dialog.
    fn attachment_copy(&self, idx: usize) -> Option<(String, Zeroizing<Vec<u8>>, bool)> {
        let attachments = self.attachments.borrow();
        let att = attachments.get(idx)?;
        Some((att.name.clone(), Zeroizing::new(att.data.to_vec()), att.verify()))
    }

    /// Save the selected attachment to disk.
    pub(super) fn on_attach_save(&self) {
        let idx = match self.selected_attach_index() {
            Some(i) => i,
            None => return,
        };

        let Some((name, data, _intact)) = self.attachment_copy(idx) else { return };

        let epoch = self.lock_epoch();
        let title = t("attach.save.title").replace("{}", &name);
        let path = match self.show_save_dialog(&name, &title) {
            Some(p) => p,
            None => return,
        };
        if !self.still_valid(epoch) {
            eprintln!("INFO attach: save dropped, the note locked meanwhile");
            return;
        }

        if let Err(e) = std::fs::write(&path, &data[..]) {
            let msg = t("attach.error.save").replace("{}", &e.to_string());
            self.inform(&t("attach.error.title"), &msg);
        }
    }

    /// Delete the selected attachment.
    pub(super) fn on_attach_delete(&self) {
        let idx = match self.selected_attach_index() {
            Some(i) => i,
            None => return,
        };

        let name = {
            let attachments = self.attachments.borrow();
            match attachments.get(idx) {
                Some(a) => a.name.clone(),
                None => return,
            }
        };

        let msg = t("attach.confirm.delete").replace("{}", &name);
        let title = t("attach.confirm.title");
        let confirmed = self.confirm(&nwg::MessageParams {
            title: &title,
            content: &msg,
            buttons: nwg::MessageButtons::YesNo,
            icons: nwg::MessageIcons::Question,
        });

        // The index was read before the question: never trust it blindly
        // (pass 4: `remove` on a list cleared by a lock panicked).
        if confirmed && remove_checked(&mut self.attachments.borrow_mut(), idx, "attachment") {
            self.refresh_attach_list();
            self.mark_modified();
        }
    }

    /// Toggle TOTP panel visibility.
    pub(super) fn on_toggle_totp(&self) {
        self.totp_panel.toggle_visible();
        let visible = self.totp_panel.is_visible();
        self.menu_tools_totp.set_checked(visible);
        if visible {
            self.close_other_panels("totp");
            self.refresh_totp_list();
            self.totp_timer.start();
        } else {
            self.totp_timer.stop();
        }
        self.layout_controls();
        self.repaint_toolbar_buttons();
    }

    /// Apply the current theme to the TOTP panel frame.
    pub(super) fn theme_totp_panel(&self) {
        // The palette is read on every message (and the brush comes from the
        // colour-keyed cache), so a theme switch needs no re-binding.
        let handler = nwg::bind_raw_event_handler(
            &self.totp_frame.handle,
            0x40006,
            move |_hwnd, msg, wparam, _lparam| {
                let pal = crate::theme::current();
                let bg_colorref = pal.background.to_colorref();
                let text_colorref = pal.text_primary.to_colorref();
                let bg_brush = windows::Win32::Graphics::Gdi::HBRUSH(
                    crate::ui::lock_card::cached_brush(pal.background) as *mut _,
                );
                match msg {
                    0x0138 | 0x0134 => { // WM_CTLCOLORSTATIC | WM_CTLCOLORLISTBOX
                        let hdc = windows::Win32::Graphics::Gdi::HDC(wparam as *mut _);
                        unsafe {
                            windows::Win32::Graphics::Gdi::SetTextColor(hdc, windows::Win32::Foundation::COLORREF(text_colorref));
                            windows::Win32::Graphics::Gdi::SetBkColor(hdc, windows::Win32::Foundation::COLORREF(bg_colorref));
                        }
                        Some(bg_brush.0 as isize)
                    }
                    0x0014 => { // WM_ERASEBKGND
                        let hdc = windows::Win32::Graphics::Gdi::HDC(wparam as *mut _);
                        unsafe {
                            let hwnd = windows::Win32::Foundation::HWND(_hwnd as *mut _);
                            let mut rect = std::mem::zeroed();
                            let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut rect);
                            windows::Win32::Graphics::Gdi::FillRect(hdc, &rect, bg_brush);
                        }
                        Some(1)
                    }
                    _ => None,
                }
            },
        );
        std::mem::forget(handler);
    }

    /// Refresh the TOTP list box with current codes.
    pub(super) fn refresh_totp_list(&self) {
        // Sync entries from settings into the panel
        let settings_entries = self.settings.borrow().totp_entries.clone();
        let entries: Vec<crate::features::totp::TotpEntry> = settings_entries
            .iter()
            .map(|e| crate::features::totp::TotpEntry { name: e.name.clone(), secret: e.secret.clone() })
            .collect();
        self.totp_panel.set_entries(entries);

        let sel = self.totp_list.selection();
        let items = self.totp_panel.formatted_list();
        self.totp_list.set_collection(items);
        if let Some(idx) = sel {
            self.totp_list.set_selection(Some(idx));
        }
        self.totp_lbl_countdown.set_text(&self.totp_panel.countdown_text());
    }

    /// Handle TOTP timer tick — refresh codes every second.
    pub(super) fn on_totp_timer_tick(&self) {
        if !self.totp_panel.is_visible() {
            return;
        }
        let sel = self.totp_list.selection();
        let items = self.totp_panel.formatted_list();
        self.totp_list.set_collection(items);
        if let Some(idx) = sel {
            self.totp_list.set_selection(Some(idx));
        }
        self.totp_lbl_countdown.set_text(&self.totp_panel.countdown_text());
    }

    /// Copy the selected TOTP code to the clipboard.
    pub(super) fn on_totp_copy(&self) {
        if let Some(idx) = self.totp_list.selection() {
            if let Some((name, result)) = self.totp_panel.copy_code(idx) {
                let copied = t("totp.copied").replace("{name}", &name);
                self.totp_lbl_status.set_text(&crate::ui::copy_feedback(&result, &copied));
            }
        } else {
            self.totp_lbl_status.set_text(&t("totp.select_first"));
        }
    }

    /// Add a new TOTP entry.
    pub(super) fn on_totp_add(&self) {
        let epoch = self.lock_epoch();
        // Use the existing TotpSetupDialog for adding
        if let Some(name) = crate::ui::dialogs::totp_manager::simple_input_dialog(
            &self.window.handle, &t("totp.add.title"), &t("totp.add.prompt"),
        ) {
            if !name.is_empty() {
                let mut copied = None;
                let added = crate::ui::dialogs::totp_setup::TotpSetupDialog::show_add_key(&name, &mut copied);
                // A secret copied with the dialog's Copy button is cleared
                // like any other copy (pass 3).
                self.arm_clipboard_guard(copied);
                if added.is_some() && !self.still_valid(epoch) {
                    eprintln!("INFO totp: add dropped, the note locked meanwhile");
                    return;
                }
                if let Some(entry) = added {
                    // Add to settings
                    let settings_entry = crate::settings::TotpEntry {
                        name: entry.name.clone(),
                        secret: entry.secret.clone(),
                    };
                    self.settings.borrow_mut().totp_entries.push(settings_entry);
                    self.mark_modified();
                    self.refresh_totp_list();
                    self.totp_lbl_status.set_text(&t("totp.added"));
                }
            }
        }
    }

    /// Remove the selected TOTP entry.
    pub(super) fn on_totp_remove(&self) {
        if let Some(idx) = self.totp_list.selection() {
            let name = {
                let entries = self.settings.borrow().totp_entries.clone();
                entries.get(idx).map(|e| e.name.clone())
            };
            if let Some(name) = name {
                let confirmed = self.confirm(&nwg::MessageParams {
                    title: &t("totp.remove.title"),
                    content: &t("totp.remove.msg").replace("{name}", &name),
                    buttons: nwg::MessageButtons::YesNo,
                    icons: nwg::MessageIcons::Warning,
                });
                if confirmed && remove_checked(&mut self.settings.borrow_mut().totp_entries, idx, "totp entry") {
                    self.mark_modified();
                    self.refresh_totp_list();
                    self.totp_lbl_status.set_text(&t("totp.removed"));
                }
            }
        } else {
            self.totp_lbl_status.set_text(&t("totp.select_first"));
        }
    }

    // =====================================================================
    // Show as QR code (issue 031)
    // =====================================================================

    /// QR button of the TOTP panel: the selected key as an `otpauth://` link.
    pub(super) fn on_totp_qr(&self) {
        let Some(idx) = self.totp_list.selection() else {
            self.totp_lbl_status.set_text(&t("totp.select_first"));
            return;
        };
        let out = super::qr_flow::show_qr(&mut FormQrSteps { form: self }, QrSource::Totp(idx));
        log_qr_outcome(QrSource::Totp(idx), &out);
    }

    /// Vault tree menu, on a secret: its value as a plain-text QR code.
    pub(super) fn on_vault_secret_qr(&self, index: usize) {
        let out = super::qr_flow::show_qr(&mut FormQrSteps { form: self }, QrSource::Secret(index));
        log_qr_outcome(QrSource::Secret(index), &out);
    }
}

use super::qr_flow::{QrOutcome, QrSource};

/// One line per QR request: the kind and the result, never the name, the
/// value or its length.
fn log_qr_outcome(source: QrSource, out: &QrOutcome) {
    match out {
        QrOutcome::Shown { version } => eprintln!("INFO qr: shown kind={} version={}", source.kind(), version),
        QrOutcome::Declined => eprintln!("INFO qr: declined kind={}", source.kind()),
        QrOutcome::Refused(e) => eprintln!("WARN qr: refused kind={} reason={}", source.kind(), e.code()),
        QrOutcome::NoEntry => eprintln!("ERROR qr: entry not found kind={}", source.kind()),
    }
}

/// The steps of `qr_flow` on the window. Every borrow is dropped before a
/// box or the dialog opens.
struct FormQrSteps<'a> {
    form: &'a EditorForm,
}

impl super::qr_flow::QrSteps for FormQrSteps<'_> {
    fn entry(&self, source: QrSource) -> Option<(String, Zeroizing<String>)> {
        match source {
            QrSource::Totp(i) => {
                let settings = self.form.settings.borrow();
                settings.totp_entries.get(i).map(|e| (e.name.clone(), Zeroizing::new(e.secret.clone())))
            }
            // The cloned entry wipes its value when dropped.
            QrSource::Secret(i) => self.form.vault_panel.get_secret(i).map(|e| (e.name.clone(), Zeroizing::new(e.value.clone()))),
        }
    }
    fn confirm(&mut self, source: QrSource, name: &str) -> bool {
        let key = match source {
            QrSource::Totp(_) => "qr.confirm.totp",
            QrSource::Secret(_) => "qr.confirm.secret",
        };
        self.form.confirm(&nwg::MessageParams {
            title: &t("qr.confirm.title"),
            content: &t(key).replace("{name}", name),
            buttons: nwg::MessageButtons::YesNo,
            icons: nwg::MessageIcons::Warning,
        })
    }
    fn refuse(&mut self, error: &crate::features::qr_export::QrError) {
        self.form.inform(&t("qr.err.title"), &crate::features::qr_export::error_text(error));
    }
    fn show(&mut self, source: QrSource, name: &str, matrix: crate::features::qr_export::QrMatrix) {
        let caption = match source {
            QrSource::Totp(_) => t("qr.caption.totp"),
            QrSource::Secret(_) => t("qr.caption.secret"),
        };
        let shown = {
            let _modal = self.form.modal();
            crate::ui::dialogs::qr_code::QrCodeDialog::show(
                Some(self.form.window.handle),
                &t("qr.title").replace("{name}", name),
                &caption,
                matrix,
            )
        };
        if let Err(e) = shown {
            eprintln!("ERROR qr: dialog failed kind={} err={}", source.kind(), e);
            self.form.inform(&t("qr.err.title"), &t("qr.err.dialog"));
        }
    }
}
