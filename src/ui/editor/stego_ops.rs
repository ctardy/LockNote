// Steganography: hide and extract.
// Part of the EditorForm implementation, split out of the former editor.rs.

#[allow(unused_imports)]
use super::*;

impl EditorForm {
    /// Hide the current note content inside a carrier image.
    pub(super) fn on_stego_hide(&self) {
        let epoch = self.lock_epoch();
        // Step 1: Choose carrier image
        let mut open_dialog = nwg::FileDialog::default();
        nwg::FileDialog::builder()
            .title(&t("stego.dlg.open_carrier"))
            .action(nwg::FileDialogAction::Open)
            .filters(&format!("{}|{}", t("filter.images"), t("filter.all")))
            .build(&mut open_dialog)
            .expect("Failed to build file open dialog");

        if !open_dialog.run(Some(&self.window)) {
            return;
        }
        let carrier_path = match open_dialog.get_selected_item() {
            Ok(p) => std::path::PathBuf::from(p),
            Err(_) => return,
        };

        // Read carrier and validate format
        let image_data = match std::fs::read(&carrier_path) {
            Ok(data) => data,
            Err(e) => {
                self.inform(&t("stego.error"),
                    &format!("{}: {}", t("stego.error.read_image"), e),
                );
                return;
            }
        };
        // Detect format by magic bytes, fallback to file extension
        if crate::features::stego::detect_format(&image_data).is_none()
            && crate::features::stego::detect_format_by_extension(&carrier_path).is_none()
        {
            self.inform(&t("stego.error.format_title"),
                &t("stego.error.format"),
            );
            return;
        }

        // Step 2: Choose output path
        let ext = carrier_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("jpg");
        let filter = format!("{}|{}", t("filter.image").replace("{ext}", ext), t("filter.all"));

        let mut save_dialog = nwg::FileDialog::default();
        nwg::FileDialog::builder()
            .title(&t("stego.dlg.save"))
            .action(nwg::FileDialogAction::Save)
            .filters(&filter)
            .build(&mut save_dialog)
            .expect("Failed to build file save dialog");

        if !save_dialog.run(Some(&self.window)) {
            return;
        }
        let output_path = match save_dialog.get_selected_item() {
            Ok(p) => p,
            Err(_) => return,
        };

        // Step 3: Ask for a dedicated password for this image
        let password = match stego_password_dialog(&self.window.handle, false) {
            Some(pw) => pw,
            None => return,
        };

        // Nothing is read nor written if a lock came during the dialogs.
        if !self.still_valid(epoch) {
            eprintln!("INFO stego: hide dropped, the note locked meanwhile");
            return;
        }
        // Step 4: Encrypt current tab content and embed
        let content = match self.get_content() {
            Ok(text) => Zeroizing::new(text),
            Err(e) => return self.tell_unreadable("stego_hide", &e),
        };
        let encrypted = match crate::crypto::encrypt(
            &content,
            &password,
            crate::crypto::DEFAULT_M_COST,
            crate::crypto::DEFAULT_T_COST,
            crate::crypto::DEFAULT_P_LANES,
        ) {
            Ok(bytes) => bytes,
            Err(e) => {
                self.inform(&t("stego.error"),
                    &format!("{}: {}", t("stego.error.encrypt"), e),
                );
                return;
            }
        };

        match crate::features::stego::embed_with_path(&image_data, &encrypted, Some(&carrier_path)) {
            Ok(result) => {
                match std::fs::write(&output_path, &result) {
                    Ok(_) => {
                        let image_kb = image_data.len() / 1024;
                        let result_kb = result.len() / 1024;
                        let msg = format!(
                            "{}\n{}: {} KB \u{2192} {} KB\n\n{}",
                            t("stego.success"),
                            t("stego.size"),
                            image_kb,
                            result_kb,
                            t("stego.warning_recompress"),
                        );
                        self.inform(&t("stego.title"),
                            &msg,
                        );
                    }
                    Err(e) => {
                        self.inform(&t("stego.error"),
                            &format!("{}: {}", t("stego.error.write"), e),
                        );
                    }
                }
            }
            Err(crate::features::stego::StegoError::PayloadTooLarge { ratio_percent }) => {
                self.inform(&t("stego.error.toolarge_title"),
                    &format!(
                        "{} ({}%)\n{}",
                        t("stego.error.toolarge"),
                        ratio_percent,
                        t("stego.error.toolarge_hint"),
                    ),
                );
            }
            Err(e) => {
                self.inform(&t("stego.error"),
                    &format!("{}: {}", t("stego.error.embed"), e),
                );
            }
        }
    }

    /// Tools > Steganography > Extract from Image: the sequence of
    /// stego_flow. The text opens in a new tab, never in the active one.
    pub(super) fn on_stego_extract(&self) {
        use super::stego_flow::{extract_from_image, LimitStage, StegoExtractOutcome};
        match extract_from_image(&mut FormStegoExtractSteps { form: self }) {
            StegoExtractOutcome::TabLimit { count, stage } => {
                let stage = match stage {
                    LimitStage::BeforeDialogs => "before_dialogs",
                    LimitStage::AfterPassword => "after_password",
                };
                eprintln!(
                    "INFO stego: extract refused, tab limit count={} max={} stage={}",
                    count,
                    crate::ui::tab_bar::MAX_TABS,
                    stage
                );
            }
            StegoExtractOutcome::DroppedLocked => {
                eprintln!("INFO stego: extract dropped, the note locked meanwhile");
            }
            StegoExtractOutcome::OpenRefused(e) => self.tell_unreadable("stego_open", &e),
            StegoExtractOutcome::ReadFailed(kind) => {
                eprintln!("WARN stego: extract could not read the image kind={:?}", kind);
            }
            StegoExtractOutcome::ExtractFailed(error) => {
                eprintln!("WARN stego: extract failed error={}", error);
            }
            // Named one by one, no catch-all: an outcome added to stego_flow
            // or an arm removed here does not compile.
            outcome @ (StegoExtractOutcome::Cancelled
            | StegoExtractOutcome::NoData
            | StegoExtractOutcome::DecryptFailed
            | StegoExtractOutcome::Opened) => eprintln!("INFO stego: extract outcome={:?}", outcome),
        }
    }
}

/// The steps of `stego_flow` on the window.
struct FormStegoExtractSteps<'a> {
    form: &'a EditorForm,
}

impl super::stego_flow::StegoExtractSteps for FormStegoExtractSteps<'_> {
    /// A temporary borrow: no `Ref` of the tab bar lives across a dialog.
    fn tab_count(&self) -> usize {
        self.form.tab_bar.borrow().count()
    }
    fn lock_epoch(&self) -> u64 {
        self.form.lock_epoch()
    }
    fn choose_image(&mut self) -> Option<std::path::PathBuf> {
        let mut open_dialog = nwg::FileDialog::default();
        nwg::FileDialog::builder()
            .title(&t("stego.dlg.open_extract"))
            .action(nwg::FileDialogAction::Open)
            .filters(&format!("{}|{}", t("filter.images"), t("filter.all")))
            .build(&mut open_dialog)
            .expect("Failed to build file open dialog");

        if !open_dialog.run(Some(&self.form.window)) {
            return None;
        }
        open_dialog.get_selected_item().ok().map(std::path::PathBuf::from)
    }
    fn read_image(&mut self, path: &std::path::Path) -> std::io::Result<Vec<u8>> {
        std::fs::read(path)
    }
    fn has_hidden_data(&self, data: &[u8]) -> bool {
        crate::features::stego::has_hidden_data(data)
    }
    fn ask_password(&mut self) -> Option<Zeroizing<String>> {
        stego_password_dialog(&self.form.window.handle, true)
    }
    fn still_valid(&self, epoch: u64) -> bool {
        self.form.still_valid(epoch)
    }
    fn extract(&self, data: &[u8], password: &str) -> Result<Zeroizing<String>, crate::features::stego::StegoError> {
        crate::features::stego::extract(data, password).map(Zeroizing::new)
    }
    fn open_in_new_tab(&mut self, name: &str, text: &str) -> Result<(), EditorTextError> {
        // Save current tab content, switch to the new tab
        super::tab_ops::switch_editor_tab(&self.form.editor, &self.form.tab_bar, |tb| {
            let idx = tb.add_tab(name);
            tb.set_tab_content(idx, text);
            tb.set_active(idx);
        })?;
        self.form.mark_modified();
        self.form.update_title();
        self.form.update_status_bar();
        self.form.paint_tab_bar();
        self.form.layout_controls();
        Ok(())
    }
    fn inform(&mut self, title: &str, message: &str) {
        self.form.inform(title, message);
    }
}
