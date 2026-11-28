// Tools > Steganography > Extract from Image, behind a trait: choose an
// image, read it, ask the password used to hide the notes, decrypt them and
// open them in a new tab named after the image. The text never goes into a
// tab that already exists: with MAX_TABS tabs open the extraction is refused
// before anything is read or asked, and the count is read again after the
// password dialog. A lock while a dialog is open drops the result
// (editor-window rules, CONTRIBUTING). `FormStegoExtractSteps`
// (stego_ops.rs) implements the steps on the window; the tests below drive
// the sequence with a recording fake.

use std::path::{Path, PathBuf};

use crate::features::stego::StegoError;
use crate::ui::editor_text::EditorTextError;
use crate::ui::tab_bar::MAX_TABS;
use zeroize::Zeroizing;

/// What the sequence needs from the window.
pub(super) trait StegoExtractSteps {
    /// Number of open tabs, read now (never a copy from before a dialog).
    fn tab_count(&self) -> usize;
    fn lock_epoch(&self) -> u64;
    /// The file dialog; `None` if cancelled.
    fn choose_image(&mut self) -> Option<PathBuf>;
    fn read_image(&mut self, path: &Path) -> std::io::Result<Vec<u8>>;
    fn has_hidden_data(&self, data: &[u8]) -> bool;
    /// The password dialog; `None` if cancelled.
    fn ask_password(&mut self) -> Option<Zeroizing<String>>;
    fn still_valid(&self, epoch: u64) -> bool;
    /// `features::stego::extract`, its text wrapped to be wiped.
    fn extract(&self, data: &[u8], password: &str) -> Result<Zeroizing<String>, StegoError>;
    /// Add a tab named `name` holding `text` and switch to it.
    fn open_in_new_tab(&mut self, name: &str, text: &str) -> Result<(), EditorTextError>;
    /// A message of the main window (`inform`).
    fn inform(&mut self, title: &str, message: &str);
}

/// When the tab limit refused the extraction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LimitStage {
    /// Before the file dialog: nothing read, nothing asked.
    BeforeDialogs,
    /// After the password dialog: nothing decrypted.
    AfterPassword,
}

/// How a run ended (logged by the caller). Carries no note text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum StegoExtractOutcome {
    TabLimit { count: usize, stage: LimitStage },
    Cancelled,
    /// The note locked while a dialog was open: nothing done, nothing said.
    DroppedLocked,
    ReadFailed(std::io::ErrorKind),
    NoData,
    DecryptFailed,
    ExtractFailed(String),
    /// The active tab's text could not be read to switch tabs: no tab was
    /// added, the caller tells the user.
    OpenRefused(EditorTextError),
    Opened,
}

fn t(key: &str) -> String {
    crate::features::i18n::get(key).to_string()
}

/// Room for one more tab.
pub(super) fn has_room(count: usize) -> bool {
    count < MAX_TABS
}

/// The new tab's name: the image's file name without its extension.
fn tab_name(path: &Path) -> String {
    path.file_stem()
        .and_then(|s| s.to_str())
        .map(str::to_string)
        .unwrap_or_else(|| t("stego.extracted_tab"))
}

fn refuse<S: StegoExtractSteps>(s: &mut S, count: usize, stage: LimitStage) -> StegoExtractOutcome {
    s.inform(&t("tab.limit.title"), &t("stego.error.tab_limit"));
    StegoExtractOutcome::TabLimit { count, stage }
}

pub(super) fn extract_from_image<S: StegoExtractSteps>(s: &mut S) -> StegoExtractOutcome {
    let epoch = s.lock_epoch();
    let count = s.tab_count();
    if !has_room(count) {
        return refuse(s, count, LimitStage::BeforeDialogs);
    }
    let Some(path) = s.choose_image() else {
        return StegoExtractOutcome::Cancelled;
    };
    let data = match s.read_image(&path) {
        Ok(data) => data,
        Err(e) => {
            s.inform(&t("stego.error"), &format!("{}: {}", t("stego.error.read_image"), e));
            return StegoExtractOutcome::ReadFailed(e.kind());
        }
    };
    if !s.has_hidden_data(&data) {
        s.inform(&t("stego.nodata_title"), &t("stego.nodata"));
        return StegoExtractOutcome::NoData;
    }
    let Some(password) = s.ask_password() else {
        return StegoExtractOutcome::Cancelled;
    };
    if !s.still_valid(epoch) {
        return StegoExtractOutcome::DroppedLocked;
    }
    // Defense in depth: no current path adds a tab while these modal
    // dialogs are open, but the count is read again rather than trusted.
    let count = s.tab_count();
    if !has_room(count) {
        return refuse(s, count, LimitStage::AfterPassword);
    }
    let plaintext = match s.extract(&data, &password) {
        Ok(text) => text,
        Err(StegoError::DecryptionFailed) => {
            s.inform(&t("stego.error.decrypt_title"), &t("stego.error.decrypt"));
            return StegoExtractOutcome::DecryptFailed;
        }
        Err(e) => {
            s.inform(&t("stego.error"), &format!("{}: {}", t("stego.error.extract"), e));
            return StegoExtractOutcome::ExtractFailed(e.to_string());
        }
    };
    if let Err(e) = s.open_in_new_tab(&tab_name(&path), &plaintext) {
        // No tab was added: the user can extract the text again.
        return StegoExtractOutcome::OpenRefused(e);
    }
    s.inform(&t("stego.title"), &t("stego.extracted"));
    StegoExtractOutcome::Opened
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// Records the steps in order. `counts` is what `tab_count` returns,
    /// one value per call (the last one repeats). The `&self` steps log
    /// through the RefCell, so the order of every step is kept.
    struct Fake {
        counts: RefCell<Vec<usize>>,
        image: Option<PathBuf>,
        read: Result<Vec<u8>, std::io::ErrorKind>,
        hidden: bool,
        password: Option<&'static str>,
        lock_during_password: bool,
        extracted: Result<&'static str, fn() -> StegoError>,
        open: Result<(), EditorTextError>,
        epoch: u64,
        log: RefCell<Vec<String>>,
    }

    impl Fake {
        fn new(count: usize) -> Self {
            Fake {
                counts: RefCell::new(vec![count]),
                image: Some(PathBuf::from(r"C:\pics\holiday.png")),
                read: Ok(b"image".to_vec()),
                hidden: true,
                password: Some("pw"),
                lock_during_password: false,
                extracted: Ok("secret notes"),
                open: Ok(()),
                epoch: 3,
                log: RefCell::new(Vec::new()),
            }
        }
        fn push(&self, step: String) {
            self.log.borrow_mut().push(step);
        }
        fn log(&self) -> Vec<String> {
            self.log.borrow().clone()
        }
    }

    impl StegoExtractSteps for Fake {
        fn tab_count(&self) -> usize {
            let mut counts = self.counts.borrow_mut();
            let n = if counts.len() > 1 { counts.remove(0) } else { counts[0] };
            self.push(format!("tab_count {}", n));
            n
        }
        fn lock_epoch(&self) -> u64 {
            self.epoch
        }
        fn choose_image(&mut self) -> Option<PathBuf> {
            self.push("choose_image".into());
            self.image.clone()
        }
        fn read_image(&mut self, path: &Path) -> std::io::Result<Vec<u8>> {
            self.push(format!("read_image {}", path.display()));
            self.read.clone().map_err(std::io::Error::from)
        }
        fn has_hidden_data(&self, _data: &[u8]) -> bool {
            self.push("has_hidden_data".into());
            self.hidden
        }
        fn ask_password(&mut self) -> Option<Zeroizing<String>> {
            self.push("ask_password".into());
            if self.lock_during_password {
                self.epoch += 1;
            }
            self.password.map(|p| Zeroizing::new(p.to_string()))
        }
        fn still_valid(&self, epoch: u64) -> bool {
            self.push("still_valid".into());
            epoch == self.epoch
        }
        fn extract(&self, _data: &[u8], password: &str) -> Result<Zeroizing<String>, StegoError> {
            self.push(format!("extract {}", password));
            match self.extracted {
                Ok(text) => Ok(Zeroizing::new(text.to_string())),
                Err(make) => Err(make()),
            }
        }
        fn open_in_new_tab(&mut self, name: &str, text: &str) -> Result<(), EditorTextError> {
            self.push(format!("open_in_new_tab {} {}", name, text));
            self.open.clone()
        }
        fn inform(&mut self, title: &str, message: &str) {
            self.push(format!("inform {} | {}", title, message));
        }
    }

    fn limit_message() -> String {
        format!("inform {} | {}", t("tab.limit.title"), t("stego.error.tab_limit"))
    }

    #[test]
    fn has_room_boundary() {
        assert!(has_room(0));
        assert!(has_room(MAX_TABS - 1));
        assert!(!has_room(MAX_TABS));
        assert!(!has_room(MAX_TABS + 1));
    }

    /// The bug: at the limit the text replaced the active tab. Now nothing
    /// is chosen, read, asked, decrypted nor opened; the user is told why.
    #[test]
    fn at_the_tab_limit_nothing_is_asked_nor_read() {
        let mut s = Fake::new(MAX_TABS);
        assert_eq!(
            extract_from_image(&mut s),
            StegoExtractOutcome::TabLimit { count: MAX_TABS, stage: LimitStage::BeforeDialogs }
        );
        assert_eq!(s.log(), [format!("tab_count {}", MAX_TABS), limit_message()]);
    }

    /// Defense in depth: the count is read again after the password dialog
    /// (no current path adds a tab during these modal dialogs). A copy
    /// taken before the dialogs would let the text in.
    #[test]
    fn tab_count_is_read_again_after_the_password() {
        let mut f = Fake::new(MAX_TABS - 1);
        f.counts = RefCell::new(vec![MAX_TABS - 1, MAX_TABS]);
        let mut s = f;
        assert_eq!(
            extract_from_image(&mut s),
            StegoExtractOutcome::TabLimit { count: MAX_TABS, stage: LimitStage::AfterPassword }
        );
        assert_eq!(
            s.log(),
            [
                format!("tab_count {}", MAX_TABS - 1),
                "choose_image".to_string(),
                r"read_image C:\pics\holiday.png".to_string(),
                "has_hidden_data".to_string(),
                "ask_password".to_string(),
                "still_valid".to_string(),
                format!("tab_count {}", MAX_TABS),
                limit_message(),
            ]
        );
    }

    #[test]
    fn below_the_limit_the_text_opens_in_a_new_tab() {
        let mut s = Fake::new(MAX_TABS - 1);
        assert_eq!(extract_from_image(&mut s), StegoExtractOutcome::Opened);
        assert_eq!(
            s.log(),
            [
                format!("tab_count {}", MAX_TABS - 1),
                "choose_image".to_string(),
                r"read_image C:\pics\holiday.png".to_string(),
                "has_hidden_data".to_string(),
                "ask_password".to_string(),
                "still_valid".to_string(),
                format!("tab_count {}", MAX_TABS - 1),
                "extract pw".to_string(),
                "open_in_new_tab holiday secret notes".to_string(),
                format!("inform {} | {}", t("stego.title"), t("stego.extracted")),
            ]
        );
    }

    #[test]
    fn a_lock_during_the_password_dialog_drops_everything() {
        let mut f = Fake::new(1);
        f.lock_during_password = true;
        let mut s = f;
        assert_eq!(extract_from_image(&mut s), StegoExtractOutcome::DroppedLocked);
        let log = s.log();
        assert_eq!(log.last().map(String::as_str), Some("still_valid"), "{:?}", log);
        assert_eq!(log.iter().filter(|l| l.starts_with("tab_count")).count(), 1, "{:?}", log);
    }

    #[test]
    fn open_refused_adds_no_tab_and_claims_nothing() {
        let mut f = Fake::new(1);
        f.open = Err(EditorTextError::NoWindow);
        let mut s = f;
        assert_eq!(extract_from_image(&mut s), StegoExtractOutcome::OpenRefused(EditorTextError::NoWindow));
        let log = s.log();
        assert!(log.last().unwrap().starts_with("open_in_new_tab"), "{:?}", log);
        assert!(!log.iter().any(|l| l.contains(&t("stego.extracted"))), "{:?}", log);
    }

    #[test]
    fn cancelling_a_dialog_does_nothing() {
        let mut f = Fake::new(1);
        f.image = None;
        let mut s = f;
        assert_eq!(extract_from_image(&mut s), StegoExtractOutcome::Cancelled);
        assert_eq!(s.log(), ["tab_count 1", "choose_image"]);

        let mut f = Fake::new(1);
        f.password = None;
        let mut s = f;
        assert_eq!(extract_from_image(&mut s), StegoExtractOutcome::Cancelled);
        assert_eq!(s.log().last().map(String::as_str), Some("ask_password"));
    }

    #[test]
    fn errors_are_told_and_open_nothing() {
        let mut f = Fake::new(1);
        f.read = Err(std::io::ErrorKind::NotFound);
        let mut s = f;
        assert_eq!(extract_from_image(&mut s), StegoExtractOutcome::ReadFailed(std::io::ErrorKind::NotFound));
        assert!(s.log().last().unwrap().starts_with(&format!("inform {} | {}: ", t("stego.error"), t("stego.error.read_image"))));

        let mut f = Fake::new(1);
        f.hidden = false;
        let mut s = f;
        assert_eq!(extract_from_image(&mut s), StegoExtractOutcome::NoData);
        assert_eq!(s.log().last().unwrap(), &format!("inform {} | {}", t("stego.nodata_title"), t("stego.nodata")));
        assert!(!s.log().iter().any(|l| l == "ask_password"));

        let mut f = Fake::new(1);
        f.extracted = Err(|| StegoError::DecryptionFailed);
        let mut s = f;
        assert_eq!(extract_from_image(&mut s), StegoExtractOutcome::DecryptFailed);
        assert_eq!(s.log().last().unwrap(), &format!("inform {} | {}", t("stego.error.decrypt_title"), t("stego.error.decrypt")));

        let mut f = Fake::new(1);
        f.extracted = Err(|| StegoError::NoHiddenData);
        let mut s = f;
        assert!(matches!(extract_from_image(&mut s), StegoExtractOutcome::ExtractFailed(_)));
        assert!(!s.log().iter().any(|l| l.starts_with("open_in_new_tab")));
    }

    /// An image without a file stem still gets a name.
    #[test]
    fn the_tab_is_named_after_the_image() {
        assert_eq!(tab_name(Path::new(r"C:\a\b\notes.jpg")), "notes");
        assert_eq!(tab_name(Path::new("")), t("stego.extracted_tab"));
    }

    /// The new message exists, translated, in the four languages.
    #[test]
    fn the_tab_limit_message_is_translated() {
        use crate::features::i18n::{self, Language};
        let en = i18n::get_for(Language::English, "stego.error.tab_limit").to_string();
        assert!(en.contains("Close a tab"), "{}", en);
        for lang in [Language::French, Language::Spanish, Language::German] {
            let text = i18n::get_for(lang, "stego.error.tab_limit");
            assert_ne!(text, en, "{:?}", lang);
            assert_ne!(text, "stego.error.tab_limit", "{:?}", lang);
        }
    }

    /// Tools > Steganography > Extract (menu and command palette) runs this
    /// flow, and no line of the window writes the extracted text into the
    /// tab that is open: the extraction and its steps never call
    /// `set_content`. The steps themselves are pinned by
    /// `the_window_steps_feed_the_flow_unchanged`.
    #[test]
    fn the_menu_runs_the_flow_and_never_writes_the_active_tab() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("ui").join("editor");
        let ops = crate::read_source(dir.join("stego_ops.rs"));
        let code = ops.split("#[cfg(test)]").next().expect("code part");
        let extract = &code[code.find("fn on_stego_extract").expect("on_stego_extract")..];
        assert!(!extract.contains("set_content("), "extract writes into the active tab at the tab limit");
        assert!(extract.contains("extract_from_image(&mut FormStegoExtractSteps"), "extract bypasses stego_flow");
        let palette = crate::read_source(dir.join("palette_ops.rs"));
        assert!(palette.contains("StegoExtract => self.on_stego_extract(),"));
    }

    /// The text of one `fn` of the window steps, from its signature line to
    /// its closing brace, as written in stego_ops.rs.
    fn window_step(name: &str) -> String {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("ui").join("editor");
        let ops = crate::read_source(dir.join("stego_ops.rs"));
        let code = ops.split("#[cfg(test)]").next().expect("code part").to_string();
        let imp = &code[code.find("impl super::stego_flow::StegoExtractSteps for FormStegoExtractSteps").expect("steps impl")..];
        let at = imp.find(&format!("    fn {}(", name)).unwrap_or_else(|| panic!("step {} not found", name));
        let rest = &imp[at..];
        let end = rest.find("\n    }\n").unwrap_or_else(|| panic!("end of step {}", name));
        rest[..end + "\n    }".len()].to_string()
    }

    /// The fake cannot see the window's steps, and a step that bends what it
    /// returns (a count capped below MAX_TABS, a lock check that always
    /// passes, a tab added without being marked modified) defeats the flow.
    /// Each step that feeds a decision or applies the text is pinned whole,
    /// not by a substring that a wrapped call would still contain.
    #[test]
    fn the_window_steps_feed_the_flow_unchanged() {
        assert_eq!(window_step("tab_count"), "    fn tab_count(&self) -> usize {\n        self.form.tab_bar.borrow().count()\n    }");
        assert_eq!(window_step("lock_epoch"), "    fn lock_epoch(&self) -> u64 {\n        self.form.lock_epoch()\n    }");
        assert_eq!(window_step("still_valid"), "    fn still_valid(&self, epoch: u64) -> bool {\n        self.form.still_valid(epoch)\n    }");
        assert_eq!(window_step("has_hidden_data"), "    fn has_hidden_data(&self, data: &[u8]) -> bool {\n        crate::features::stego::has_hidden_data(data)\n    }");
        assert_eq!(window_step("extract"), "    fn extract(&self, data: &[u8], password: &str) -> Result<Zeroizing<String>, crate::features::stego::StegoError> {\n        crate::features::stego::extract(data, password).map(Zeroizing::new)\n    }");
        assert_eq!(window_step("inform"), "    fn inform(&mut self, title: &str, message: &str) {\n        self.form.inform(title, message);\n    }");
        assert_eq!(
            window_step("open_in_new_tab"),
            "    fn open_in_new_tab(&mut self, name: &str, text: &str) -> Result<(), EditorTextError> {\n\
             \x20       // Save current tab content, switch to the new tab\n\
             \x20       super::tab_ops::switch_editor_tab(&self.form.editor, &self.form.tab_bar, |tb| {\n\
             \x20           let idx = tb.add_tab(name);\n\
             \x20           tb.set_tab_content(idx, text);\n\
             \x20           tb.set_active(idx);\n\
             \x20       })?;\n\
             \x20       self.form.mark_modified();\n\
             \x20       self.form.update_title();\n\
             \x20       self.form.update_status_bar();\n\
             \x20       self.form.paint_tab_bar();\n\
             \x20       self.form.layout_controls();\n\
             \x20       Ok(())\n\
             \x20   }"
        );
    }

    /// on_stego_extract handles every outcome by name: no catch-all arm can
    /// swallow a new or removed one (an `OpenRefused` logged at INFO with no
    /// message would be a silent failure), so dropping an arm does not
    /// compile. A refused open goes to tell_unreadable (WARN + message).
    #[test]
    fn every_outcome_is_handled_by_name() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("ui").join("editor");
        let ops = crate::read_source(dir.join("stego_ops.rs"));
        let start = ops.find("    pub(super) fn on_stego_extract(&self) {").expect("on_stego_extract");
        let rest = &ops[start..];
        let body = &rest[..rest.find("\n    }\n").expect("end of on_stego_extract")];
        assert!(
            body.contains("StegoExtractOutcome::OpenRefused(e) => self.tell_unreadable(\"stego_open\", &e),"),
            "a refused open must reach tell_unreadable"
        );
        // Every arm names the variants it takes: `x =>` or `_ =>` would let
        // a forgotten outcome through without a compile error.
        for line in body.lines().filter(|l| l.contains(" => ")) {
            let pattern = &line[..line.find(" => ").expect("arm")];
            assert!(
                pattern.contains("StegoExtractOutcome::") || pattern.contains("LimitStage::"),
                "catch-all arm in on_stego_extract: {}",
                line
            );
        }
    }
}
