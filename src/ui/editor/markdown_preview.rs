// View > Markdown Preview (Ctrl+Shift+M): the active tab shown formatted,
// read-only. Part of the EditorForm implementation.
//
// The preview is a second, read-only RichEdit laid over the editor (the
// editor is hidden meanwhile, the gutter too). The tab's text stays in the
// editor, untouched: never rewritten, never marked modified, its undo
// history kept. Rendering is `features::markdown` (pure, tested).
//
// Back to editing: Ctrl+Shift+M again, Esc, or any other shortcut or menu
// command (it then acts on the editor, shown again first); and whenever the
// editor's text is replaced or edited (tab switch, import, unlock, a prompt
// inserted...), and before the lock screen or the curtain hides the window.
// Closing empties the preview control and forgets its links: nothing of the
// note is kept outside the tab.
//
// Logs: `markdown_preview: opened tab=N units=N runs=N links=N`,
// `markdown_preview: closed reason=...`, refusals; never the text or a URL.

#[allow(unused_imports)]
use super::*;

use crate::features::markdown::{self, RenderError, Rendered, MAX_LINKS, MAX_RUNS, MAX_SOURCE_BYTES};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::SendMessageW;

/// What the toggle needs from the window (a fake in the sequence tests).
pub(super) trait PreviewSteps {
    /// Locked or under the curtain: nothing of the note may be read or shown.
    fn blocked(&self) -> bool;
    fn is_open(&self) -> bool;
    /// The active tab's text, for display only.
    fn source(&mut self) -> Result<Zeroizing<String>, EditorTextError>;
    /// Show `rendered` over the editor; `Err` (why) when the control
    /// refused the text: the editor stays shown.
    fn show(&mut self, rendered: &Rendered) -> Result<(), String>;
    /// Hide the preview, empty it, show the editor again.
    fn close(&mut self);
    /// A message of the main window (`inform`).
    fn inform(&mut self, message: &str);
    /// The text could not be read (`tell_unreadable`).
    fn tell_unreadable(&mut self, e: &EditorTextError);
}

/// How a toggle ended (logged by the caller).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PreviewOutcome {
    /// Locked or under the curtain: nothing read, nothing shown or closed.
    Blocked,
    Opened { units: usize, runs: usize, links: usize },
    Closed,
    Refused(RenderError),
    Unreadable(EditorTextError),
    /// The preview control refused the text (the user is told).
    Failed(String),
}

fn t(key: &str) -> String {
    crate::features::i18n::get(key).to_string()
}

/// Open the preview of the active tab, or close it when it is open.
/// Locked or under the curtain, it does nothing: the lock screen already
/// closed the preview, and the note must not be read or shown above it.
pub(super) fn toggle_preview<S: PreviewSteps>(s: &mut S) -> PreviewOutcome {
    if s.blocked() {
        return PreviewOutcome::Blocked;
    }
    if s.is_open() {
        s.close();
        return PreviewOutcome::Closed;
    }
    let text = match s.source() {
        Ok(text) => text,
        Err(e) => {
            s.tell_unreadable(&e);
            return PreviewOutcome::Unreadable(e);
        }
    };
    let rendered = match markdown::render(&text) {
        Ok(rendered) => rendered,
        Err(e) => {
            s.inform(&too_large_message());
            return PreviewOutcome::Refused(e);
        }
    };
    drop(text);
    match s.show(&rendered) {
        Ok(()) => PreviewOutcome::Opened {
            units: rendered.text.encode_utf16().count(),
            runs: rendered.runs(),
            links: rendered.links.len(),
        },
        Err(e) => {
            s.inform(&t("markdown.failed").replace("{detail}", &e));
            PreviewOutcome::Failed(e)
        }
    }
}

/// The message for a tab the preview refuses (too large).
pub(super) fn too_large_message() -> String {
    t("markdown.too_large")
        .replace("{kb}", &(MAX_SOURCE_BYTES / 1024).to_string())
        .replace("{runs}", &MAX_RUNS.to_string())
        .replace("{links}", &MAX_LINKS.to_string())
}

/// A key pressed while the preview is open that leaves it before acting:
/// Esc, and every shortcut (Ctrl, Alt or a function key). Plain keys
/// (arrows, Page Up/Down, letters) stay in the read-only preview, and so
/// does a modifier pressed alone (the start of Ctrl+C).
pub(super) fn preview_closing_key(vk: u32, ctrl: bool, alt: bool) -> bool {
    // Shift, Ctrl, Alt (either side) and the Windows keys.
    let modifier = matches!(vk, 0x10 | 0x11 | 0x12 | 0x5B | 0x5C | 0xA0..=0xA5);
    !modifier && (vk == 0x1B || ctrl || alt || (0x70..=0x87).contains(&vk))
}

/// What the preview does with a key (WM_KEYDOWN).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PreviewKey {
    /// Locked or under the curtain: the key is swallowed, nothing runs.
    Blocked,
    /// Ctrl+C, Ctrl+A, Ctrl+Insert: the read-only control copies or
    /// selects all itself (native copy of the shown text).
    Native,
    /// Esc and the other shortcuts: `handle_shortcut`, which leaves the
    /// preview before acting.
    Shortcut,
    /// Plain keys: they scroll or move in the read-only text.
    Scroll,
}

/// The decision for a key of the preview (`bind_markdown_preview`).
pub(super) fn preview_key(vk: u32, ctrl: bool, shift: bool, alt: bool, blocked: bool) -> PreviewKey {
    if blocked {
        PreviewKey::Blocked
    } else if ctrl && !shift && !alt && matches!(vk, 0x43 | 0x41 | 0x2D) {
        PreviewKey::Native
    } else if preview_closing_key(vk, ctrl, alt) {
        PreviewKey::Shortcut
    } else {
        PreviewKey::Scroll
    }
}

/// The URL of the link at RichEdit position `pos` (EN_LINK), the list
/// kept as it was for the next click.
pub(super) fn link_in(links: &Cell<Vec<markdown::Link>>, pos: i32) -> Option<Zeroizing<String>> {
    let list = links.take();
    let url = usize::try_from(pos)
        .ok()
        .and_then(|p| markdown::link_at(&list, p))
        .map(|url| Zeroizing::new(url.to_string()));
    links.set(list);
    url
}

// ── Win32 ──

const WM_SETTEXT: u32 = 0x000C;
const WM_SETREDRAW: u32 = 0x000B;
const EM_EXSETSEL: u32 = 0x0437;
const EM_SETBKGNDCOLOR: u32 = 0x0443;
const EM_SETCHARFORMAT: u32 = 0x0444;
const EM_SETEVENTMASK: u32 = 0x0445;
const EM_SETUNDOLIMIT: u32 = 0x0452;
const EM_GETTEXTLENGTHEX: u32 = 0x045F;
const EM_SETTEXTEX: u32 = 0x0461;
const EM_SETMARGINS: u32 = 0x00D3;
const ENM_LINK: isize = 0x0400_0000;
const SCF_SELECTION: usize = 1;
/// GETTEXTLENGTHEX: GTL_PRECISE | GTL_NUMCHARS, UTF-16 (a paragraph end
/// counts 1, as a RichEdit position).
const GTL_PRECISE_NUMCHARS: u32 = 2 | 8;
const CP_UTF16: u32 = 1200;

// CHARFORMAT2W (116 bytes, pack(4)); offsets as in highlight.rs / surface.rs.
const CF_SIZE: usize = 116;
const CF_MASK: usize = 4;
const CF_EFFECTS: usize = 8;
const CFM_LINK: u32 = 0x0020;
const CFE_LINK: u32 = 0x0020;

fn send(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> isize {
    unsafe { SendMessageW(hwnd, msg, Some(WPARAM(wparam)), Some(LPARAM(lparam))).0 }
}

/// A CHARFORMAT2W with `mask` and `effects`.
fn charformat(mask: u32, effects: u32) -> [u8; CF_SIZE] {
    let mut cf = [0u8; CF_SIZE];
    cf[0..4].copy_from_slice(&(CF_SIZE as u32).to_le_bytes());
    cf[CF_MASK..CF_MASK + 4].copy_from_slice(&mask.to_le_bytes());
    cf[CF_EFFECTS..CF_EFFECTS + 4].copy_from_slice(&effects.to_le_bytes());
    cf
}

/// The look of the preview: body size (half-points) and the theme's colours.
pub(super) struct PreviewLook {
    pub body_half_points: i32,
    pub pal: &'static crate::theme::ThemePalette,
}

impl PreviewLook {
    fn rtf(&self) -> markdown::RtfLook {
        markdown::RtfLook {
            body_half_points: self.body_half_points,
            text: self.pal.editor_text.to_colorref(),
            muted: self.pal.text_muted.to_colorref(),
            accent: self.pal.accent.to_colorref(),
            code_back: self.pal.surface_light.to_colorref(),
        }
    }
}

fn select(hwnd: HWND, start: usize, end: usize) {
    // CHARRANGE { cpMin, cpMax }; the text is bounded (MAX_SOURCE_BYTES).
    let range: [i32; 2] = [start.min(i32::MAX as usize) as i32, end.min(i32::MAX as usize) as i32];
    send(hwnd, EM_EXSETSEL, 0, range.as_ptr() as isize);
}

/// Put `r` into the preview control `hwnd`, formatted. `Err` when the
/// control refused the text or shows another length (the link positions
/// would be wrong); a link that could not be marked is counted and logged.
pub(super) fn apply_rendered(hwnd: HWND, r: &Rendered, look: &PreviewLook) -> Result<(), String> {
    apply_rendered_expecting(hwnd, r, look, r.text.encode_utf16().count())
}

/// `apply_rendered`, the control having to show `expected` positions
/// (the tests hand it another length to prove the check).
fn apply_rendered_expecting(hwnd: HWND, r: &Rendered, look: &PreviewLook, expected: usize) -> Result<(), String> {
    send(hwnd, WM_SETREDRAW, 0, 0);
    let result = fill(hwnd, r, look, expected);
    send(hwnd, WM_SETREDRAW, 1, 0);
    unsafe {
        let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(hwnd), None, true);
    }
    result
}

fn fill(hwnd: HWND, r: &Rendered, look: &PreviewLook, expected: usize) -> Result<(), String> {
    send(hwnd, EM_SETBKGNDCOLOR, 0, look.pal.editor_background.to_colorref() as isize);
    // One RTF document (ASCII), read in one pass: SETTEXTEX { ST_DEFAULT, CP_ACP }.
    let rtf = markdown::to_rtf(r, &look.rtf());
    let mut bytes = Zeroizing::new(rtf.as_bytes().to_vec());
    drop(rtf);
    bytes.push(0);
    let settext: [u32; 2] = [0, 0];
    let set = send(hwnd, EM_SETTEXTEX, settext.as_ptr() as usize, bytes.as_ptr() as isize);
    drop(bytes);
    if set == 0 {
        return Err("the preview control refused the text (EM_SETTEXTEX)".to_string());
    }
    let shown = shown_length(hwnd);
    if usize::try_from(shown).ok() != Some(expected) {
        return Err(format!("the preview shows {} characters instead of {}", shown, expected));
    }
    let mut refused = 0usize;
    for link in &r.links {
        let mut cf = charformat(CFM_LINK, CFE_LINK);
        select(hwnd, link.start, link.end);
        if send(hwnd, EM_SETCHARFORMAT, SCF_SELECTION, cf.as_mut_ptr() as isize) == 0 {
            refused += 1;
        }
    }
    select(hwnd, 0, 0);
    if refused > 0 {
        eprintln!("WARN markdown_preview: links not clickable count={} of={}", refused, r.links.len());
    }
    Ok(())
}

/// The number of RichEdit positions the control `hwnd` shows.
fn shown_length(hwnd: HWND) -> isize {
    let length: [u32; 2] = [GTL_PRECISE_NUMCHARS, CP_UTF16];
    send(hwnd, EM_GETTEXTLENGTHEX, length.as_ptr() as usize, 0)
}

/// Empty the preview control `hwnd`: nothing of the note stays in it.
pub(super) fn empty_preview(hwnd: HWND) {
    send(hwnd, WM_SETTEXT, 0, [0u16].as_ptr() as isize);
    let left = shown_length(hwnd);
    if left != 0 {
        eprintln!("ERROR markdown_preview: the control was not emptied units={}", left);
    }
}

/// The window steps of opening and closing the preview (a fake in the
/// sequence tests; `FormPreviewWindow` on the real window).
pub(super) trait PreviewWindow {
    /// Format `r` into the preview control; `Err` (why) when refused.
    fn fill(&mut self, r: &Rendered) -> Result<(), String>;
    /// Keep the links of `r` (for EN_LINK).
    fn keep_links(&mut self, r: &Rendered);
    /// Note the gutter state, mark the preview open, check the menu item.
    fn mark_open(&mut self);
    /// Lay the preview over the editor, hide the editor, focus the preview.
    fn cover_editor(&mut self);
    /// Mark the preview closed; `false` when it was not open.
    fn mark_closed(&mut self) -> bool;
    fn preview_has_focus(&self) -> bool;
    fn hide_preview(&mut self);
    /// Empty the preview control.
    fn empty_preview(&mut self);
    /// Drop the kept links (their URLs are wiped).
    fn forget_links(&mut self);
    fn show_editor(&mut self);
    /// Show the gutter again if the preview hid it.
    fn restore_gutter(&mut self);
    fn uncheck_menu(&mut self);
    /// Post the deferred gutter repaint.
    fn post_gutter_repaint(&mut self);
    fn focus_editor(&mut self);
}

/// Open steps: fill the control, then show it in place of the editor. A
/// refused fill empties the control and leaves the editor shown.
pub(super) fn show_steps<W: PreviewWindow>(w: &mut W, r: &Rendered) -> Result<(), String> {
    if let Err(e) = w.fill(r) {
        w.empty_preview();
        return Err(e);
    }
    w.keep_links(r);
    w.mark_open();
    w.cover_editor();
    Ok(())
}

/// Close steps, when open: hidden, emptied, links forgotten, the editor
/// and the gutter shown again, the menu unchecked; the focus goes back to
/// the editor if the preview had it. `false` when it was not open.
pub(super) fn close_steps<W: PreviewWindow>(w: &mut W) -> bool {
    if !w.mark_closed() {
        return false;
    }
    let had_focus = w.preview_has_focus();
    w.hide_preview();
    w.empty_preview();
    w.forget_links();
    w.show_editor();
    w.restore_gutter();
    w.uncheck_menu();
    w.post_gutter_repaint();
    if had_focus {
        w.focus_editor();
    }
    true
}

/// Set up the preview control once (build): no frame, no undo history,
/// link notifications, the editor's left margin.
pub(super) fn install(preview: &nwg::RichTextBox) {
    crate::ui::lock_card::flatten_edit(&preview.handle);
    let Some(hwnd) = super::tom::hwnd_of(preview.handle) else {
        panic!("markdown preview: the control has no window handle");
    };
    send(hwnd, EM_SETUNDOLIMIT, 0, 0);
    send(hwnd, EM_SETEVENTMASK, 0, ENM_LINK);
    send(hwnd, EM_SETMARGINS, 1, EDITOR_LEFT_MARGIN as isize);
}

impl EditorForm {
    /// View > Markdown Preview / Ctrl+Shift+M: open or close the preview.
    /// Locked or under the curtain: `toggle_preview` does nothing.
    pub(super) fn on_toggle_markdown_preview(&self) {
        let tab = self.tab_bar.borrow().active_index();
        match toggle_preview(&mut FormPreviewSteps { form: self }) {
            PreviewOutcome::Opened { units, runs, links } => {
                eprintln!("INFO markdown_preview: opened tab={} units={} runs={} links={}", tab, units, runs, links)
            }
            PreviewOutcome::Closed => {}
            PreviewOutcome::Blocked => eprintln!("INFO markdown_preview: ignored tab={} reason=locked_or_curtain", tab),
            PreviewOutcome::Refused(e) => eprintln!("WARN markdown_preview: refused tab={} err={:?}", tab, e),
            PreviewOutcome::Unreadable(e) => eprintln!("WARN markdown_preview: tab={} unreadable err={:?}", tab, e),
            PreviewOutcome::Failed(e) => eprintln!("ERROR markdown_preview: not shown tab={} err={}", tab, e),
        }
    }

    /// Show `r` over the editor (`show_steps`). The editor is not touched.
    fn show_markdown_preview(&self, r: &Rendered) -> Result<(), String> {
        show_steps(&mut FormPreviewWindow::new(self), r)
    }

    /// Leave the preview, if open (`close_steps`): hidden, emptied, its
    /// links forgotten, the editor and the gutter shown again. Runs inside
    /// the editor's own messages (WM_SETTEXT...): only `Cell`s and window
    /// calls, no borrow held, no layout (the gutter repaint is posted).
    pub(super) fn close_markdown_preview(&self, reason: &str) {
        if close_steps(&mut FormPreviewWindow::new(self)) {
            eprintln!("INFO markdown_preview: closed reason={}", reason);
        }
    }

    /// The preview control's window, to tell its notifications (0: none).
    pub(super) fn markdown_preview_hwnd(&self) -> isize {
        match self.markdown_preview.handle {
            nwg::ControlHandle::Hwnd(h) => h as isize,
            _ => 0,
        }
    }

    /// The URL of the preview link at RichEdit position `pos` (EN_LINK).
    pub(super) fn markdown_preview_link(&self, pos: i32) -> Option<Zeroizing<String>> {
        link_in(&self.markdown_preview_links, pos)
    }

    /// Keys of the preview (`preview_key`): swallowed while locked or
    /// under the curtain; Ctrl+C, Ctrl+A and Ctrl+Insert stay its own
    /// (copy, select all); Esc and the other shortcuts go to
    /// `handle_shortcut`, which leaves the preview first; plain keys
    /// scroll the read-only text.
    pub(super) fn bind_markdown_preview(form: std::rc::Rc<EditorForm>) {
        let f = form.clone();
        let handler = nwg::bind_raw_event_handler(&form.markdown_preview.handle, 0x40090, move |_h, msg, w, _l| {
            match msg {
                // WM_GETDLGCODE: every key reaches the preview (Esc is not
                // taken by the dialog navigation), as for the editor.
                0x0087 => return Some(0x8F),
                // WM_KEYDOWN
                0x0100 => {
                    let vk = w as u32;
                    let key = |k: i32| unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(k) } < 0;
                    match preview_key(vk, key(0x11), key(0x10), key(0x12), f.input_blocked()) {
                        PreviewKey::Blocked => return Some(0),
                        PreviewKey::Native | PreviewKey::Scroll => {}
                        PreviewKey::Shortcut => {
                            f.handle_shortcut(vk);
                            return Some(0);
                        }
                    }
                }
                _ => {}
            }
            None
        });
        match handler {
            Ok(h) => std::mem::forget(h),
            Err(e) => panic!("markdown preview key handler: {e:?}"),
        }
    }
}

/// `PreviewSteps` on the real window.
struct FormPreviewSteps<'a> {
    form: &'a EditorForm,
}

impl PreviewSteps for FormPreviewSteps<'_> {
    fn blocked(&self) -> bool {
        self.form.input_blocked()
    }

    fn is_open(&self) -> bool {
        self.form.markdown_preview_open.get()
    }

    /// Display only, never written back: the display text.
    fn source(&mut self) -> Result<Zeroizing<String>, EditorTextError> {
        self.form.display_content().map(Zeroizing::new)
    }

    fn show(&mut self, rendered: &Rendered) -> Result<(), String> {
        self.form.show_markdown_preview(rendered)
    }

    fn close(&mut self) {
        self.form.close_markdown_preview("toggle");
    }

    fn inform(&mut self, message: &str) {
        self.form.inform(&t("markdown.title"), message)
    }

    fn tell_unreadable(&mut self, e: &EditorTextError) {
        self.form.tell_unreadable("markdown_preview", e);
    }
}

/// `PreviewWindow` on the real window.
struct FormPreviewWindow<'a> {
    form: &'a EditorForm,
    hwnd: Option<HWND>,
}

impl<'a> FormPreviewWindow<'a> {
    fn new(form: &'a EditorForm) -> Self {
        FormPreviewWindow { form, hwnd: super::tom::hwnd_of(form.markdown_preview.handle) }
    }
}

impl PreviewWindow for FormPreviewWindow<'_> {
    fn fill(&mut self, r: &Rendered) -> Result<(), String> {
        let Some(hwnd) = self.hwnd else {
            return Err("the preview control has no window handle".to_string());
        };
        let body_half_points = (self.form.editor_font_state.borrow().size_pt * 2.0).round() as i32;
        let look = PreviewLook { body_half_points, pal: crate::theme::current() };
        surface::theme_scrollbars(hwnd);
        apply_rendered(hwnd, r, &look)
    }

    /// Copies that wipe their URL when dropped (markdown::Link).
    fn keep_links(&mut self, r: &Rendered) {
        self.form.markdown_preview_links.set(r.links.clone());
    }

    fn mark_open(&mut self) {
        let gutter = *self.form.gutter_hwnd.borrow();
        let gutter_shown = gutter != 0
            && unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(HWND(gutter as *mut _)) }.as_bool();
        self.form.markdown_preview_hid_gutter.set(gutter_shown);
        self.form.markdown_preview_open.set(true);
        self.form.menu_view_markdown_preview.set_checked(true);
    }

    fn cover_editor(&mut self) {
        // Places the preview and hides the gutter.
        self.form.layout_controls();
        self.form.editor.set_visible(false);
        self.form.markdown_preview.set_visible(true);
        self.form.markdown_preview.set_focus();
    }

    fn mark_closed(&mut self) -> bool {
        self.form.markdown_preview_open.replace(false)
    }

    fn preview_has_focus(&self) -> bool {
        self.hwnd.is_some_and(|h| unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetFocus() } == h)
    }

    fn hide_preview(&mut self) {
        self.form.markdown_preview.set_visible(false);
    }

    fn empty_preview(&mut self) {
        match self.hwnd {
            Some(h) => empty_preview(h),
            None => eprintln!("WARN markdown_preview: no window handle, nothing to empty"),
        }
    }

    fn forget_links(&mut self) {
        drop(self.form.markdown_preview_links.take());
    }

    fn show_editor(&mut self) {
        self.form.editor.set_visible(true);
    }

    fn restore_gutter(&mut self) {
        if self.form.markdown_preview_hid_gutter.replace(false) {
            match self.form.gutter_hwnd.try_borrow().map(|g| *g) {
                Ok(gutter) if gutter != 0 => unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(
                        HWND(gutter as *mut _),
                        windows::Win32::UI::WindowsAndMessaging::SW_SHOWNA,
                    );
                },
                Ok(_) => {}
                Err(_) => eprintln!("WARN markdown_preview: gutter handle borrowed, shown at the next layout"),
            }
        }
    }

    fn uncheck_menu(&mut self) {
        self.form.menu_view_markdown_preview.set_checked(false);
    }

    fn post_gutter_repaint(&mut self) {
        if let nwg::ControlHandle::Hwnd(win) = self.form.window.handle {
            let posted = unsafe {
                windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                    Some(HWND(win as *mut _)),
                    0x8003, // WM_APP+3: deferred gutter repaint
                    WPARAM(0),
                    LPARAM(0),
                )
            };
            if let Err(e) = posted {
                eprintln!("WARN markdown_preview: gutter repaint not posted err={e:?}, shown at the next layout");
            }
        }
    }

    fn focus_editor(&mut self) {
        self.form.editor.set_focus();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake {
        open: bool,
        text: Result<String, EditorTextError>,
        log: Vec<String>,
        shown: Option<String>,
        refuse: Option<String>,
        blocked: bool,
    }

    impl Fake {
        fn new(open: bool, text: &str) -> Self {
            Fake { open, text: Ok(text.to_string()), log: Vec::new(), shown: None, refuse: None, blocked: false }
        }
    }

    impl PreviewSteps for Fake {
        fn blocked(&self) -> bool {
            self.blocked
        }
        fn is_open(&self) -> bool {
            self.open
        }
        fn source(&mut self) -> Result<Zeroizing<String>, EditorTextError> {
            self.log.push("source".into());
            self.text.clone().map(Zeroizing::new)
        }
        fn show(&mut self, rendered: &Rendered) -> Result<(), String> {
            self.log.push("show".into());
            if let Some(why) = &self.refuse {
                return Err(why.clone());
            }
            self.shown = Some(rendered.text.clone());
            self.open = true;
            Ok(())
        }
        fn close(&mut self) {
            self.log.push("close".into());
            self.open = false;
        }
        fn inform(&mut self, message: &str) {
            self.log.push(format!("inform {message}"));
        }
        fn tell_unreadable(&mut self, _e: &EditorTextError) {
            self.log.push("unreadable".into());
        }
    }

    fn t(key: &str) -> String {
        crate::features::i18n::get(key).to_string()
    }

    #[test]
    fn a_closed_preview_opens_on_the_rendered_tab() {
        let mut f = Fake::new(false, "# Title\n[a](https://e.com)");
        assert_eq!(toggle_preview(&mut f), PreviewOutcome::Opened { units: 7, runs: 4, links: 1 });
        assert_eq!(f.log, ["source", "show"]);
        assert_eq!(f.shown.as_deref(), Some("Title\ra"));
    }

    #[test]
    fn an_open_preview_closes_without_reading_the_tab() {
        let mut f = Fake::new(true, "x");
        assert_eq!(toggle_preview(&mut f), PreviewOutcome::Closed);
        assert_eq!(f.log, ["close"]);
    }

    #[test]
    fn a_tab_too_large_says_so_and_stays_in_edit_mode() {
        let _g = crate::features::i18n::test_support::lang_guard();
        let big = "x".repeat(crate::features::markdown::MAX_SOURCE_BYTES + 1);
        let mut f = Fake::new(false, &big);
        let outcome = toggle_preview(&mut f);
        assert_eq!(outcome, PreviewOutcome::Refused(RenderError::TooLarge { bytes: big.len() }));
        let msg = too_large_message();
        assert!(msg.contains("512") && msg.contains("50000") && msg.contains("1000"), "{msg}");
        assert_eq!(f.log, ["source".to_string(), format!("inform {msg}")]);
        assert!(!f.open);
    }

    #[test]
    fn an_unreadable_tab_is_told_and_nothing_is_shown() {
        let mut f = Fake::new(false, "");
        let err = EditorTextError::ReadFailed { expected: 3, copied: 0 };
        f.text = Err(err.clone());
        assert_eq!(toggle_preview(&mut f), PreviewOutcome::Unreadable(err));
        assert_eq!(f.log, ["source", "unreadable"]);
    }

    #[test]
    fn a_refused_text_is_told_and_the_editor_stays() {
        let _g = crate::features::i18n::test_support::lang_guard();
        let mut f = Fake::new(false, "x");
        f.refuse = Some("WM_SETTEXT".into());
        assert_eq!(toggle_preview(&mut f), PreviewOutcome::Failed("WM_SETTEXT".into()));
        let msg = t("markdown.failed").replace("{detail}", "WM_SETTEXT");
        assert!(msg.contains("WM_SETTEXT"), "{msg}");
        assert_eq!(f.log, ["source".to_string(), "show".to_string(), format!("inform {msg}")]);
        assert!(!f.open);
    }

    /// Open, close, open again: each toggle reads the tab anew.
    #[test]
    fn toggling_twice_reopens_on_the_current_text() {
        let mut f = Fake::new(false, "**a**");
        toggle_preview(&mut f);
        toggle_preview(&mut f);
        f.text = Ok("*b*".into());
        toggle_preview(&mut f);
        assert_eq!(f.log, ["source", "show", "close", "source", "show"]);
        assert_eq!(f.shown.as_deref(), Some("b"));
        let _ = t("markdown.title");
    }

    #[test]
    fn shortcuts_and_escape_leave_the_preview_plain_keys_do_not() {
        assert!(preview_closing_key(0x1B, false, false), "Esc");
        assert!(preview_closing_key(0x56, true, false), "Ctrl+V");
        assert!(preview_closing_key(0x26, false, true), "Alt+Up");
        assert!(preview_closing_key(0x74, false, false), "F5");
        assert!(preview_closing_key(0x71, false, false), "F2");
        for vk in [0x26, 0x28, 0x21, 0x22, 0x24, 0x23, 0x41, 0x20, 0x0D, 0x09] {
            assert!(!preview_closing_key(vk, false, false), "plain key {vk:#x}");
        }
        // A modifier pressed alone is the start of Ctrl+C, not a shortcut.
        for vk in [0x10, 0x11, 0x12, 0xA2, 0xA3, 0x5B] {
            assert!(!preview_closing_key(vk, true, false), "modifier {vk:#x}");
        }
    }

    #[test]
    fn locked_or_curtained_the_toggle_reads_and_shows_nothing() {
        for open in [false, true] {
            let mut f = Fake::new(open, "# secret");
            f.blocked = true;
            assert_eq!(toggle_preview(&mut f), PreviewOutcome::Blocked, "open={open}");
            assert!(f.log.is_empty(), "open={open}: {:?}", f.log);
            assert_eq!(f.shown, None);
            assert_eq!(f.open, open);
        }
    }

    #[test]
    fn copy_and_select_all_stay_in_the_preview() {
        for vk in [0x43, 0x41, 0x2D] {
            assert_eq!(preview_key(vk, true, false, false, false), PreviewKey::Native, "Ctrl+{vk:#x}");
        }
        // Other Ctrl keys, or Ctrl+C with Shift or Alt, are shortcuts.
        assert_eq!(preview_key(0x56, true, false, false, false), PreviewKey::Shortcut, "Ctrl+V");
        assert_eq!(preview_key(0x43, true, true, false, false), PreviewKey::Shortcut, "Ctrl+Shift+C");
        assert_eq!(preview_key(0x41, true, false, true, false), PreviewKey::Shortcut, "Ctrl+Alt+A");
        assert_eq!(preview_key(0x4D, true, true, false, false), PreviewKey::Shortcut, "Ctrl+Shift+M");
        assert_eq!(preview_key(0x1B, false, false, false, false), PreviewKey::Shortcut, "Esc");
        assert_eq!(preview_key(0x74, false, false, false, false), PreviewKey::Shortcut, "F5");
        // Without Ctrl, C and A are plain keys.
        for vk in [0x43, 0x41, 0x2D, 0x28, 0x22] {
            assert_eq!(preview_key(vk, false, false, false, false), PreviewKey::Scroll, "plain {vk:#x}");
        }
        assert_eq!(preview_key(0x11, true, false, false, false), PreviewKey::Scroll, "Ctrl alone");
    }

    #[test]
    fn locked_or_curtained_every_key_of_the_preview_is_swallowed() {
        for (vk, ctrl, shift, alt) in [
            (0x43, true, false, false),
            (0x41, true, false, false),
            (0x53, true, false, false),
            (0x4D, true, true, false),
            (0x1B, false, false, false),
            (0x74, false, false, false),
            (0x28, false, false, false),
        ] {
            assert_eq!(preview_key(vk, ctrl, shift, alt, true), PreviewKey::Blocked, "{vk:#x}");
        }
    }

    #[test]
    fn a_link_click_keeps_the_links_for_the_next_one() {
        let links = Cell::new(rendered("[a](https://a.com) and [b](http://b.org)").links.clone());
        let before = links.take();
        links.set(before.clone());
        assert_eq!(link_in(&links, 0).as_deref().map(String::as_str), Some("https://a.com"));
        assert_eq!(link_in(&links, 0).as_deref().map(String::as_str), Some("https://a.com"), "second click");
        let b = before[1].start as i32;
        assert_eq!(link_in(&links, b).as_deref().map(String::as_str), Some("http://b.org"));
        assert_eq!(link_in(&links, 2), None, "between the links");
        assert_eq!(link_in(&links, -1), None, "negative position");
        assert_eq!(link_in(&links, i32::MAX), None, "past the end");
        assert_eq!(links.take(), before, "the list is unchanged");
    }

    #[test]
    fn the_guards_and_the_link_lookup_are_wired() {
        let me = source("markdown_preview.rs");
        let steps = &me[me.find("impl PreviewSteps for FormPreviewSteps").expect("steps")..];
        assert!(body(steps, "    fn blocked(&self").contains("self.form.input_blocked()"));
        let toggle = body(&me, "    pub(super) fn on_toggle_markdown_preview(");
        assert!(toggle.contains("toggle_preview(&mut FormPreviewSteps { form: self })"), "{toggle}");
        let link = body(&me, "    pub(super) fn markdown_preview_link(");
        assert!(link.contains("link_in(&self.markdown_preview_links, pos)"), "{link}");
        let keys = body(&me, "    pub(super) fn bind_markdown_preview(");
        assert!(keys.contains("match preview_key(vk, key(0x11), key(0x10), key(0x12), f.input_blocked()) {"), "{keys}");
        assert!(keys.contains("PreviewKey::Blocked => return Some(0),"), "{keys}");
        assert!(keys.contains("PreviewKey::Native | PreviewKey::Scroll => {}"), "{keys}");
        assert!(keys.contains("PreviewKey::Shortcut => {
                            f.handle_shortcut(vk);
                            return Some(0);"), "{keys}");
        assert_eq!(keys.matches("handle_shortcut").count(), 1, "only the Shortcut arm runs a shortcut");
    }

    // ── Open and close steps (a fake window, see CONTRIBUTING) ──

    /// A window that records each step and keeps what the real one keeps:
    /// the control's text, the links, the editor's visibility.
    #[derive(Default)]
    struct FakeWindow {
        log: Vec<&'static str>,
        open: bool,
        focused: bool,
        control: String,
        links: Vec<crate::features::markdown::Link>,
        editor_shown: bool,
        /// `fill` writes part of the text, then fails (the shown length).
        fail: bool,
    }

    impl PreviewWindow for FakeWindow {
        fn fill(&mut self, r: &Rendered) -> Result<(), String> {
            self.log.push("fill");
            self.control = r.text.clone();
            if self.fail {
                return Err("the preview shows 3 characters instead of 4".into());
            }
            Ok(())
        }
        fn keep_links(&mut self, r: &Rendered) {
            self.log.push("keep_links");
            self.links = r.links.clone();
        }
        fn mark_open(&mut self) {
            self.log.push("mark_open");
            self.open = true;
        }
        fn cover_editor(&mut self) {
            self.log.push("cover_editor");
            self.editor_shown = false;
            self.focused = true;
        }
        fn mark_closed(&mut self) -> bool {
            self.log.push("mark_closed");
            std::mem::replace(&mut self.open, false)
        }
        fn preview_has_focus(&self) -> bool {
            self.focused
        }
        fn hide_preview(&mut self) {
            self.log.push("hide_preview");
        }
        fn empty_preview(&mut self) {
            self.log.push("empty_preview");
            self.control.clear();
        }
        fn forget_links(&mut self) {
            self.log.push("forget_links");
            self.links.clear();
        }
        fn show_editor(&mut self) {
            self.log.push("show_editor");
            self.editor_shown = true;
        }
        fn restore_gutter(&mut self) {
            self.log.push("restore_gutter");
        }
        fn uncheck_menu(&mut self) {
            self.log.push("uncheck_menu");
        }
        fn post_gutter_repaint(&mut self) {
            self.log.push("post_gutter_repaint");
        }
        fn focus_editor(&mut self) {
            self.log.push("focus_editor");
            self.focused = false;
        }
    }

    fn rendered(src: &str) -> Rendered {
        crate::features::markdown::render(src).expect("rendered")
    }

    #[test]
    fn opening_fills_keeps_the_links_then_covers_the_editor() {
        let mut w = FakeWindow { editor_shown: true, ..FakeWindow::default() };
        assert_eq!(show_steps(&mut w, &rendered("[a](https://e.com)")), Ok(()));
        assert_eq!(w.log, ["fill", "keep_links", "mark_open", "cover_editor"]);
        assert_eq!(w.links.len(), 1);
        assert!(w.open && !w.editor_shown);
    }

    /// A refused fill (wrong length...) leaves nothing in the control, no
    /// link kept, the preview closed and the editor shown.
    #[test]
    fn a_refused_fill_empties_the_control_and_keeps_the_editor() {
        let mut w = FakeWindow { editor_shown: true, fail: true, ..FakeWindow::default() };
        let r = rendered("secret [a](https://e.com)");
        assert!(show_steps(&mut w, &r).is_err());
        assert_eq!(w.log, ["fill", "empty_preview"]);
        assert!(w.control.is_empty(), "{}", w.control);
        assert!(w.links.is_empty() && !w.open && w.editor_shown);
    }

    /// Open then close: nothing of the note stays outside the tab (control
    /// emptied, links dropped), the editor is shown and focused again.
    #[test]
    fn closing_empties_forgets_the_links_and_shows_the_editor() {
        let mut w = FakeWindow { editor_shown: true, ..FakeWindow::default() };
        show_steps(&mut w, &rendered("**secret** [a](https://e.com)")).expect("opened");
        w.log.clear();
        assert!(close_steps(&mut w));
        assert_eq!(
            w.log,
            [
                "mark_closed", "hide_preview", "empty_preview", "forget_links", "show_editor",
                "restore_gutter", "uncheck_menu", "post_gutter_repaint", "focus_editor",
            ]
        );
        assert!(w.control.is_empty() && w.links.is_empty());
        assert!(w.editor_shown && !w.open);
    }

    #[test]
    fn closing_without_the_focus_leaves_the_focus_alone() {
        let mut w = FakeWindow { open: true, focused: false, control: "x".into(), ..FakeWindow::default() };
        assert!(close_steps(&mut w));
        assert!(!w.log.contains(&"focus_editor"), "{:?}", w.log);
        assert!(w.control.is_empty() && w.editor_shown);
    }

    #[test]
    fn closing_a_closed_preview_does_nothing() {
        let mut w = FakeWindow::default();
        assert!(!close_steps(&mut w));
        assert_eq!(w.log, ["mark_closed"]);
    }

    /// Each step of the real window does what its name says (the fake
    /// above cannot see these lines).
    #[test]
    fn the_real_window_steps_do_their_work() {
        let me = source("markdown_preview.rs");
        let real = &me[me.find("impl PreviewWindow for FormPreviewWindow<'_> {").expect("real window")..];
        let step = |head: &str, needle: &str| {
            let b = body(real, head);
            assert!(b.contains(needle), "{head} must contain {needle}: {b}");
        };
        step("    fn fill(&mut self", "apply_rendered(hwnd, r, &look)");
        step("    fn keep_links(&mut self", "self.form.markdown_preview_links.set(r.links.clone());");
        step("    fn mark_open(&mut self", "self.form.markdown_preview_open.set(true);");
        step("    fn mark_open(&mut self", "self.form.markdown_preview_hid_gutter.set(gutter_shown);");
        step("    fn mark_open(&mut self", "self.form.menu_view_markdown_preview.set_checked(true);");
        step("    fn cover_editor(&mut self", "self.form.layout_controls();");
        step("    fn cover_editor(&mut self", "self.form.editor.set_visible(false);");
        step("    fn cover_editor(&mut self", "self.form.markdown_preview.set_visible(true);");
        step("    fn mark_closed(&mut self", "self.form.markdown_preview_open.replace(false)");
        step("    fn preview_has_focus(&self", "GetFocus() } == h");
        step("    fn hide_preview(&mut self", "self.form.markdown_preview.set_visible(false);");
        step("    fn empty_preview(&mut self", "Some(h) => empty_preview(h),");
        step("    fn forget_links(&mut self", "drop(self.form.markdown_preview_links.take());");
        step("    fn show_editor(&mut self", "self.form.editor.set_visible(true);");
        step("    fn restore_gutter(&mut self", "SW_SHOWNA");
        step("    fn uncheck_menu(&mut self", "self.form.menu_view_markdown_preview.set_checked(false);");
        step("    fn post_gutter_repaint(&mut self", "0x8003");
        step("    fn focus_editor(&mut self", "self.form.editor.set_focus();");
        let form = body(&me, "    fn show_markdown_preview(");
        assert!(form.contains("show_steps(&mut FormPreviewWindow::new(self), r)"), "{form}");
        let close = body(&me, "    pub(super) fn close_markdown_preview(");
        assert!(close.contains("if close_steps(&mut FormPreviewWindow::new(self)) {"), "{close}");
        let steps = &me[me.find("impl PreviewSteps for FormPreviewSteps").expect("steps")..];
        assert!(body(steps, "    fn show(&mut self").contains("self.form.show_markdown_preview(rendered)"));
        assert!(body(steps, "    fn close(&mut self").contains("self.form.close_markdown_preview(\"toggle\");"));
        let empty = body(&me, "pub(super) fn empty_preview(hwnd: HWND) {");
        assert!(empty.contains("send(hwnd, WM_SETTEXT, 0, [0u16].as_ptr() as isize);"), "{empty}");
    }

    // ── Wiring (the lines of the real window, see CONTRIBUTING) ──

    fn source(file: &str) -> String {
        crate::read_source(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("ui").join("editor").join(file))
    }

    fn body<'a>(src: &'a str, head: &str) -> &'a str {
        let start = src.find(head).unwrap_or_else(|| panic!("{head}"));
        let end = src[start..].find("\n    }\n").unwrap_or_else(|| panic!("end of {head}"));
        &src[start..start + end]
    }

    #[test]
    fn ctrl_shift_m_toggles_and_other_shortcuts_close_first() {
        let ops = source("edit_ops.rs");
        let shortcut = body(&ops, "pub(super) fn handle_shortcut(");
        let shifted = &shortcut[shortcut.find("} else if ctrl && shift {").expect("ctrl+shift branch")..];
        assert!(shifted.contains("0x4D => { self.on_toggle_markdown_preview(); return true; } // Ctrl+Shift+M"));
        let close = shortcut
            .find("if preview_closing_key(vk, ctrl, alt) && !(ctrl && shift && !alt && vk == 0x4D) {\n            self.close_markdown_preview(\"shortcut\");")
            .expect("other shortcuts close the preview");
        let save = shortcut.find("let _ = self.on_save();").expect("save");
        assert!(close < save, "closed before any shortcut acts");
    }

    #[test]
    fn the_menu_and_palette_run_the_toggle_and_other_commands_close_first() {
        let table = source("palette_ops.rs");
        assert!(table.contains("MarkdownPreview => &self.menu_view_markdown_preview,"));
        assert!(table.contains("MarkdownPreview => self.on_toggle_markdown_preview(),"));
        let run = body(&table, "pub(super) fn run_command(");
        let close = run.find("if id != MarkdownPreview {\n            self.close_markdown_preview(\"command\");\n        }").expect("closes");
        assert!(close < run.find("match id {").expect("dispatch"));
        let build = source("build.rs");
        assert!(build.contains(".text(&t(\"menu.view.markdown_preview\"))\n            .parent(&menu_view)"));
        let palette = crate::read_source(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("ui").join("command_palette.rs"));
        assert!(palette.contains("Command { id: CommandId::MarkdownPreview, label_key: \"menu.view.markdown_preview\" },"));
    }

    #[test]
    fn the_toggle_runs_the_flow_and_never_writes_the_editor() {
        let me = source("markdown_preview.rs");
        let toggle = body(&me, "pub(super) fn on_toggle_markdown_preview(");
        assert!(toggle.contains("toggle_preview(&mut FormPreviewSteps { form: self })"));
        let code = &me[..me.find("#[cfg(test)]").expect("tests")];
        for forbidden in ["editor.set_text(", "0x00C2", "EM_REPLACESEL", "mark_modified", "is_modified.store", "load_tab_text"] {
            assert!(!code.contains(forbidden), "the preview must not write the tab: {forbidden}");
        }
        let steps = &me[me.find("impl PreviewSteps for FormPreviewSteps").expect("steps")..];
        let src = body(steps, "    fn source(&mut self)");
        assert!(src.contains("self.form.display_content()"), "{src}");
        let inform = body(steps, "    fn inform(&mut self");
        assert!(inform.contains("self.form.inform(&t(\"markdown.title\"), message)"), "{inform}");
    }

    #[test]
    fn the_preview_control_is_read_only() {
        let build = source("build.rs");
        let at = build.find("let mut markdown_preview = nwg::RichTextBox::default();").expect("control");
        let rest = &build[at..at + build[at..].find(".expect(").expect("built")];
        assert!(rest.contains(".readonly(true)"), "{rest}");
        assert!(!rest.contains("RichTextBoxFlags::VISIBLE"), "built hidden: {rest}");
    }

    /// Whatever replaces or edits the editor's text closes the preview
    /// first: a tab switch, an import, the unlock, a prompt inserted.
    #[test]
    fn a_text_change_of_the_editor_closes_the_preview() {
        let ev = source("events.rs");
        let arm = ev
            .find("0x000C | 0x00C2 | 0x0300 | 0x0302 | 0x0303 | 0x0461 => {\n                        f_ed.close_markdown_preview(\"editor text change\");")
            .expect("editor handler closes on a text change");
        let handler = ev.find("let editor_key_handler = nwg::bind_raw_event_handler(").expect("editor handler");
        assert!(handler < arm);
        assert!(ev.contains("Self::bind_markdown_preview(form.clone());"));
        let handler_src = &ev[handler..];
        let typed = handler_src.find("f_ed.close_markdown_preview(\"editor key\");").expect("a key in the hidden editor closes the preview");
        assert!(typed < handler_src.find("f_ed.handle_enter_bullet()").expect("enter"));
    }

    /// The lock screen and the curtain never hide a preview: it is closed
    /// before the siblings are hidden (they come back at unlock).
    #[test]
    fn the_lock_closes_the_preview_before_hiding_the_window() {
        let lock = source("lock_ops.rs");
        let show = body(&lock, "pub(super) fn show_lock_overlay(");
        let close = show.find("self.close_markdown_preview(\"lock\");").expect("closed");
        assert!(close < show.find("lock_hidden_siblings").expect("hides siblings"));
        let theme = source("theme_switch.rs");
        // Every repaint of a theme change (Dark / Light choice, Windows high
        // contrast) goes through WindowColourSteps::refresh.
        let refresh = body(&theme, "    fn refresh(&mut self, plan: Vec<ThemeRefresh>) {");
        let close = refresh.find("self.form.close_markdown_preview(\"theme change\");").expect("closed on a theme change");
        assert!(close < refresh.find("self.form.run_refresh_plan(plan);").expect("repaint"), "{refresh}");
    }

    #[test]
    fn a_link_click_in_the_preview_opens_its_url() {
        let ev = source("events.rs");
        let link = &ev[ev.find("if nmhdr.code == 0x070B {").expect("EN_LINK")..];
        let link = &link[..link.find("// WM_APP+4").expect("end")];
        assert!(link.contains("let url = if nmhdr.hwnd_from == f2.markdown_preview_hwnd() {"), "{link}");
        assert!(link.contains("f2.markdown_preview_link(en_min)"), "{link}");
        assert!(link.contains("open_web_link(&url)"), "{link}");
    }

    #[test]
    fn the_layout_places_the_preview_over_the_editor_and_gutter() {
        let layout = source("layout.rs");
        assert!(layout.contains("self.markdown_preview.set_position(0, editor_y);"));
        assert!(layout.contains("self.markdown_preview.set_size(editor_x as u32 + editor_w, editor_h);"));
        assert!(layout.contains("let show_gutter = show_line_numbers && !self.markdown_preview_open.get();"));
    }

    /// The menu item's access key is free in the View menu of every
    /// language and it shows Ctrl+Shift+M.
    #[test]
    fn the_menu_access_key_is_free_in_every_language() {
        use crate::features::i18n::{get_for, Language};
        let key_of = |label: &str| -> Option<char> {
            let i = label.find('&')?;
            label[i + 1..].chars().next().map(|c| c.to_lowercase().next().unwrap_or(c))
        };
        for lang in [Language::English, Language::French, Language::Spanish, Language::German] {
            let label = get_for(lang, "menu.view.markdown_preview");
            let mine = key_of(label).unwrap_or_else(|| panic!("no access key {lang:?}"));
            for item in ["menu.view.ontop", "menu.view.wordwrap", "menu.view.linenumbers"] {
                assert_ne!(key_of(get_for(lang, item)), Some(mine), "{item} of {lang:?}");
            }
            assert!(label.ends_with("+M"), "{label}");
            let too_large = get_for(lang, "markdown.too_large");
            assert!(["{kb}", "{runs}", "{links}"].iter().all(|p| too_large.contains(p)), "{too_large}");
            assert!(get_for(lang, "markdown.failed").contains("{detail}"));
        }
    }

    /// The rendering on a real read-only RICHEDIT50W (never the application):
    /// the text shown, the bold, heading and link runs, no undo history.
    mod live {
        use super::super::*;
        use windows::core::w;
        use windows::Win32::System::LibraryLoader::LoadLibraryW;
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WINDOW_STYLE, WS_CHILD, WS_POPUP, WS_VISIBLE,
        };

        struct Rich {
            top: HWND,
            ed: HWND,
            _live: crate::ui::editor::live_rich_edit::LiveRichEdit,
        }

        impl Drop for Rich {
            fn drop(&mut self) {
                unsafe {
                    let _ = DestroyWindow(self.top);
                }
            }
        }

        fn make() -> Rich {
            let live = crate::ui::editor::live_rich_edit::guard();
            unsafe {
                LoadLibraryW(w!("msftedit.dll")).expect("msftedit.dll");
                let top = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), None, WS_POPUP, 0, 0, 400, 300, None, None, None, None)
                    .expect("host window");
                // ES_MULTILINE | ES_AUTOVSCROLL | ES_READONLY, as the preview.
                let ed = CreateWindowExW(
                    WINDOW_EX_STYLE(0), w!("RICHEDIT50W"), None,
                    WS_CHILD | WS_VISIBLE | WINDOW_STYLE(0x0004 | 0x0040 | 0x0800), 0, 0, 380, 280, Some(top), None, None, None,
                )
                .expect("RICHEDIT50W");
                send(ed, EM_SETUNDOLIMIT, 0, 0);
                Rich { top, ed, _live: live }
            }
        }

        fn text_of(ed: HWND) -> String {
            let mut buf = vec![0u16; 4096];
            let n = send(ed, 0x000D, buf.len(), buf.as_mut_ptr() as isize) as usize; // WM_GETTEXT
            String::from_utf16_lossy(&buf[..n])
        }

        const CF_HEIGHT: usize = 12;
        const CFM_BOLD: u32 = 0x0001;
        const CFE_BOLD: u32 = 0x0001;

        /// (mask, effects, height) of the characters `start..end`.
        fn format_of(ed: HWND, start: usize, end: usize) -> (u32, u32, i32) {
            select(ed, start, end);
            let mut cf = charformat(0, 0);
            send(ed, 0x043A, SCF_SELECTION, cf.as_mut_ptr() as isize); // EM_GETCHARFORMAT
            let u32_at = |o: usize| u32::from_le_bytes(cf[o..o + 4].try_into().expect("4 bytes"));
            (u32_at(CF_MASK), u32_at(CF_EFFECTS), u32_at(CF_HEIGHT) as i32)
        }

        /// A preview at the bounds (almost `MAX_RUNS` runs, almost
        /// `MAX_LINKS` links) fills in bounded time: one RTF load, then one
        /// call per link. Measured on the debug test build: about 0.2 s; the
        /// bound below only catches a return to one call per run (18 s).
        #[test]
        fn live_a_preview_at_the_bounds_fills_in_bounded_time() {
            let r = make();
            let links = "**a** [d](https://e.com) ".repeat(10);
            let filler = "**a** *b* `c` d x ".repeat(10);
            let mut lines = vec![links; (markdown::MAX_LINKS / 10) - 1];
            lines.extend(std::iter::repeat(filler).take(1450));
            let src = lines.join("\n");
            let rendered = markdown::render(&src).expect("rendered");
            assert!(rendered.runs() > markdown::MAX_RUNS * 9 / 10, "runs={}", rendered.runs());
            assert!(rendered.links.len() > markdown::MAX_LINKS * 9 / 10, "links={}", rendered.links.len());
            let look = PreviewLook { body_half_points: 22, pal: crate::theme::current() };
            let start = std::time::Instant::now();
            apply_rendered(r.ed, &rendered, &look).expect("shown");
            let took = start.elapsed();
            eprintln!("INFO test: preview at the bounds runs={} links={} apply={:?}", rendered.runs(), rendered.links.len(), took);
            assert!(took < std::time::Duration::from_secs(8), "{took:?}");
        }

        /// Emptying leaves nothing of the note in the control.
        #[test]
        fn live_emptying_leaves_nothing_in_the_preview() {
            let r = make();
            let rendered = markdown::render("# Secret\n**pin** 1234 [a](https://e.com)").expect("rendered");
            let look = PreviewLook { body_half_points: 22, pal: crate::theme::current() };
            apply_rendered(r.ed, &rendered, &look).expect("shown");
            assert!(!text_of(r.ed).is_empty());
            empty_preview(r.ed);
            assert_eq!(text_of(r.ed), "");
            assert_eq!(shown_length(r.ed), 0);
        }

        /// A control that shows another length than the rendered text is
        /// refused (the link positions would be wrong), not shown.
        #[test]
        fn live_a_shown_length_other_than_the_rendered_text_is_refused() {
            let r = make();
            let rendered = markdown::render("ab [c](https://e.com)").expect("rendered");
            let look = PreviewLook { body_half_points: 22, pal: crate::theme::current() };
            let units = rendered.text.encode_utf16().count();
            let err = apply_rendered_expecting(r.ed, &rendered, &look, units + 1).expect_err("refused");
            assert_eq!(err, format!("the preview shows {} characters instead of {}", units, units + 1));
            // No link is marked on a refused fill.
            let (_, effects, _) = format_of(r.ed, 3, 4);
            assert_eq!(effects & CFE_LINK, 0, "no link on a refused fill");
            assert_eq!(apply_rendered_expecting(r.ed, &rendered, &look, units), Ok(()));
        }

        #[test]
        fn live_the_rendering_is_formatted_in_a_read_only_richedit() {
            let r = make();
            let rendered = markdown::render("# Title\n**bold** and [link](https://e.com) `c` \u{1F600}").expect("rendered");
            let look = PreviewLook { body_half_points: 22, pal: crate::theme::current() };
            apply_rendered(r.ed, &rendered, &look).expect("shown");
            // WM_GETTEXT gives the paragraph ends back as "\r\n".
            assert_eq!(text_of(r.ed), "Title\r\nbold and link c \u{1F600}");
            let (mask, effects, height) = format_of(r.ed, 0, 5);
            assert!(mask & CFM_BOLD != 0 && effects & CFE_BOLD != 0, "heading bold");
            assert_eq!(height, 440, "heading 1 at 200 %");
            let (mask, effects, _) = format_of(r.ed, 6, 10);
            assert!(mask & CFM_BOLD != 0 && effects & CFE_BOLD != 0, "bold run");
            let (_, effects, height) = format_of(r.ed, 11, 14);
            assert_eq!(effects & CFE_BOLD, 0, "plain text");
            assert_eq!(height, 220, "body size");
            let (mask, effects, _) = format_of(r.ed, 15, 19);
            assert!(mask & CFM_LINK != 0 && effects & CFE_LINK != 0, "link run");
            assert_eq!(markdown::link_at(&rendered.links, 15), Some("https://e.com"));
            // Code on the tinted background (RTF \highlight), link in the accent colour.
            select(r.ed, 20, 21);
            let mut cf = charformat(0, 0);
            send(r.ed, 0x043A, SCF_SELECTION, cf.as_mut_ptr() as isize);
            let u32_at = |o: usize| u32::from_le_bytes(cf[o..o + 4].try_into().expect("4 bytes"));
            assert_ne!(u32_at(CF_MASK) & 0x0400_0000, 0, "one background over the code");
            assert_eq!(u32_at(96), look.pal.surface_light.to_colorref(), "code background");
            select(r.ed, 15, 19);
            let mut cf = charformat(0, 0);
            send(r.ed, 0x043A, SCF_SELECTION, cf.as_mut_ptr() as isize);
            let u32_at = |o: usize| u32::from_le_bytes(cf[o..o + 4].try_into().expect("4 bytes"));
            assert_eq!(u32_at(20), look.pal.accent.to_colorref(), "link colour");
            assert_eq!(send(r.ed, 0x00C6, 0, 0), 0, "no undo history (EM_CANUNDO)");
        }
    }
}
