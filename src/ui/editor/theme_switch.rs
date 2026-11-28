// Live theme switch: re-apply everything that is themed at build time or
// cached, without restarting.
//
// `theme::set_mode` alone changes nothing on screen: the title bar, the popup
// menu mode, the RichEdit colours and scrollbar theme, the tooltip theme and
// the panels' brushes are all set once, and the owner-painted parts (gutter,
// tab strip, status bar, toolbar buttons) only read the palette when they
// paint. `refresh_plan` is the pure list of what a change must refresh;
// `EditorForm::apply_theme_live` performs each step (an exhaustive `match`, so
// a new `ThemeRefresh` variant cannot be forgotten).

#[allow(unused_imports)]
use super::*;

use crate::theme::{Appearance, SystemColors, ThemeMode};

/// One thing a theme change must refresh.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ThemeRefresh {
    /// DWM immersive dark flag and caption / text / border colours.
    TitleBar,
    /// Preferred app mode of the popup menus (+ FlushMenuThemes).
    PopupMenus,
    /// Owner-painted menu bar (DrawMenuBar + frame repaint).
    MenuBar,
    /// RichEdit background and default text colour.
    EditorColors,
    /// RichEdit scrollbar visual theme.
    EditorScrollbars,
    /// Tooltip control of the toolbar buttons.
    Tooltips,
    /// Vault tree colours (the other panels read the palette per message).
    SidePanels,
    Gutter,
    TabStrip,
    StatusBar,
    ToolbarButtons,
    /// Every child window (lock overlay, panels), erased and repainted.
    AllWindows,
}

/// What a switch from `old` to `new` must refresh, in execution order.
/// Nothing when the mode does not change.
#[cfg(test)]
pub(super) fn refresh_plan(old: ThemeMode, new: ThemeMode) -> Vec<ThemeRefresh> {
    appearance_refresh_plan(Appearance::plain(old), Appearance::plain(new))
}

/// What a change of appearance (mode, Windows high contrast on / off, new
/// contrast theme colours) must refresh, in execution order. Nothing when
/// nothing visible changes.
pub(super) fn appearance_refresh_plan(old: Appearance, new: Appearance) -> Vec<ThemeRefresh> {
    use ThemeRefresh::*;
    if old == new {
        return Vec::new();
    }
    // Order matters: the popup mode is set before the bar is redrawn, the
    // controls take their colours before every window is repainted, and the
    // owner-painted surfaces (which draw straight to a DC) come last.
    vec![
        TitleBar, PopupMenus, MenuBar, EditorColors, EditorScrollbars, Tooltips, SidePanels,
        AllWindows, Gutter, TabStrip, StatusBar, ToolbarButtons,
    ]
}

/// The steps of a Windows colour change (WM_SETTINGCHANGE, WM_THEMECHANGED,
/// WM_SYSCOLORCHANGE) and of a Dark / Light choice, behind a trait so both
/// sequences are tested with a fake.
pub(super) trait SystemColourSteps {
    /// High contrast as Windows reports it now: `Some(colours)` when on.
    fn read_high_contrast(&mut self) -> Result<Option<SystemColors>, String>;
    /// The appearance in force.
    fn appearance(&self) -> Appearance;
    /// Record the new high contrast state (`theme::set_high_contrast`).
    fn set_high_contrast(&mut self, sys: Option<SystemColors>);
    /// Record the user's Dark / Light choice (`theme::set_mode`).
    fn set_mode(&mut self, mode: ThemeMode);
    /// Repaint what `plan` lists.
    fn refresh(&mut self, plan: Vec<ThemeRefresh>);
}

/// What a system colour change did.
#[derive(Debug, PartialEq)]
pub(super) enum SystemColourOutcome {
    /// Windows could not be asked: the current look is kept.
    Unread(String),
    /// Nothing visible changed.
    Unchanged,
    /// The window was repainted with that many steps.
    Repainted(usize),
}

/// Read high contrast, record it, and repaint only when the appearance
/// changed. Nothing is saved: the note keeps its Dark / Light choice.
pub(super) fn on_system_colours(steps: &mut dyn SystemColourSteps) -> SystemColourOutcome {
    let sys = match steps.read_high_contrast() {
        Ok(sys) => sys,
        Err(e) => return SystemColourOutcome::Unread(e),
    };
    let before = steps.appearance();
    steps.set_high_contrast(sys);
    let plan = appearance_refresh_plan(before, steps.appearance());
    if plan.is_empty() {
        return SystemColourOutcome::Unchanged;
    }
    let n = plan.len();
    steps.refresh(plan);
    SystemColourOutcome::Repainted(n)
}

/// The user chose Dark or Light (Preferences, settings import): record the
/// choice, then repaint only when the appearance changed. Under Windows high
/// contrast nothing changes on screen, and the choice recorded here is the
/// one shown when high contrast is turned off. Returns the number of steps
/// repainted (`None`: nothing visible changed).
pub(super) fn on_theme_choice(steps: &mut dyn SystemColourSteps, new: ThemeMode) -> Option<usize> {
    let before = steps.appearance();
    steps.set_mode(new);
    let plan = appearance_refresh_plan(before, steps.appearance());
    if plan.is_empty() {
        return None;
    }
    let n = plan.len();
    steps.refresh(plan);
    Some(n)
}

/// WM_SETTINGCHANGE = 0x001A, WM_SYSCOLORCHANGE = 0x0015, WM_THEMECHANGED =
/// 0x031A: the messages after which high contrast may have changed.
pub(super) fn is_system_colour_message(msg: u32) -> bool {
    matches!(msg, 0x001A | 0x0015 | 0x031A)
}

/// The real steps: the Windows settings and the editor window.
struct WindowColourSteps<'a> {
    form: &'a EditorForm,
}

impl SystemColourSteps for WindowColourSteps<'_> {
    fn read_high_contrast(&mut self) -> Result<Option<SystemColors>, String> {
        crate::ui::high_contrast::read_system()
    }
    fn appearance(&self) -> Appearance {
        crate::theme::appearance()
    }
    fn set_high_contrast(&mut self, sys: Option<SystemColors>) {
        crate::theme::set_high_contrast(sys);
    }
    fn set_mode(&mut self, mode: ThemeMode) {
        crate::theme::set_mode(mode);
    }
    fn refresh(&mut self, plan: Vec<ThemeRefresh>) {
        // The Markdown preview was drawn in the old colours: closed before
        // the repaint, for a Dark / Light choice as for Windows high
        // contrast turned on or off.
        self.form.close_markdown_preview("theme change");
        self.form.run_refresh_plan(plan);
    }
}

impl EditorForm {
    /// Windows changed a setting or its colours (WM_SETTINGCHANGE,
    /// WM_THEMECHANGED, WM_SYSCOLORCHANGE = `msg`): follow high contrast
    /// on / off and a new contrast theme at once, without a restart.
    pub(super) fn on_system_colours_changed(&self, msg: u32) {
        let before = crate::theme::appearance();
        match on_system_colours(&mut WindowColourSteps { form: self }) {
            SystemColourOutcome::Unread(e) => {
                eprintln!("WARN theme: high contrast not read msg={msg:#06x} err={e}; the current look is kept");
            }
            SystemColourOutcome::Unchanged => {}
            SystemColourOutcome::Repainted(steps) => {
                let after = crate::theme::appearance();
                eprintln!(
                    "INFO theme: system colours msg={msg:#06x} high_contrast={}->{} mode={:?}->{:?} steps={steps}",
                    before.high_contrast.is_some(),
                    after.high_contrast.is_some(),
                    before.mode,
                    after.mode
                );
            }
        }
    }

    /// Switch the whole window to `new` without a restart: set the global
    /// mode, then run every step of the refresh plan. No text, modified flag,
    /// undo stack or selection is touched. A no-op on screen when nothing
    /// visible changes (same mode, or Windows high contrast in force: the
    /// choice is still recorded for when it is turned off).
    pub(super) fn apply_theme_live(&self, new: ThemeMode) {
        let before = crate::theme::appearance();
        match on_theme_choice(&mut WindowColourSteps { form: self }, new) {
            Some(steps) => {
                eprintln!("INFO theme: live switch {:?} -> {:?} steps={steps}", before.mode, crate::theme::current_mode());
            }
            None if before.high_contrast.is_some() => {
                eprintln!("INFO theme: choice {new:?} recorded; Windows high contrast stays on screen");
            }
            None => {}
        }
    }

    /// Perform each step of a refresh plan (exhaustive `match`).
    fn run_refresh_plan(&self, plan: Vec<ThemeRefresh>) {
        for step in plan {
            match step {
                // Also resets the class background brush shared by every nwg window.
                ThemeRefresh::TitleBar => crate::ui::dialogs::apply_window_chrome(&self.window),
                ThemeRefresh::PopupMenus => crate::ui::dark_chrome::apply_popup_menu_theme(),
                ThemeRefresh::MenuBar => crate::ui::dark_chrome::redraw_menu_bar(&self.window.handle),
                ThemeRefresh::EditorColors | ThemeRefresh::EditorScrollbars => {
                    // One pass sets both (colours and scrollbar class); run it
                    // once, at the first of the two steps.
                    if step == ThemeRefresh::EditorColors {
                        // Noted only: the highlight tick tells the user if
                        // the undo history stayed suspended (undo_watch).
                        let colours = surface::retheme(&self.editor);
                        self.note_undo(colours, "a colour change");
                        // Occurrence highlights carry the old theme's back
                        // colour in the text runs: force a recompute.
                        *self.last_highlighted.borrow_mut() = "\0".to_string();
                        self.update_occurrence_highlights();
                    }
                }
                ThemeRefresh::Tooltips => {
                    super::toolbar::retheme_tooltips();
                }
                ThemeRefresh::SidePanels => {
                    self.apply_vault_tree_colors();
                }
                ThemeRefresh::AllWindows => self.redraw_all_windows(),
                ThemeRefresh::Gutter => self.paint_gutter(),
                ThemeRefresh::TabStrip => {
                    self.paint_tab_bar();
                }
                ThemeRefresh::StatusBar => {
                    if let nwg::ControlHandle::Hwnd(h) = self.status_bar.handle {
                        unsafe {
                            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(
                                Some(windows::Win32::Foundation::HWND(h as *mut _)),
                                None,
                                true,
                            );
                        }
                    }
                }
                ThemeRefresh::ToolbarButtons => {
                    self.repaint_toolbar_buttons();
                }
            }
        }
    }

    /// Erase and repaint the main window and all its children.
    fn redraw_all_windows(&self) {
        use windows::Win32::Graphics::Gdi::{RedrawWindow, RDW_ALLCHILDREN, RDW_ERASE, RDW_FRAME, RDW_INVALIDATE};
        let nwg::ControlHandle::Hwnd(h) = self.window.handle else {
            eprintln!("WARN theme: the main window has no handle; children were not repainted");
            return;
        };
        let ok = unsafe {
            RedrawWindow(
                Some(windows::Win32::Foundation::HWND(h as *mut _)),
                None,
                None,
                RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN,
            )
        };
        if !ok.as_bool() {
            eprintln!("WARN theme: RedrawWindow(ALLCHILDREN) failed; some surfaces repaint on their next event");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_change_refreshes_nothing() {
        for m in [ThemeMode::Dark, ThemeMode::Light] {
            assert!(refresh_plan(m, m).is_empty());
        }
    }

    #[test]
    fn a_change_refreshes_every_themed_surface_once_in_both_directions() {
        use ThemeRefresh::*;
        for (a, b) in [(ThemeMode::Dark, ThemeMode::Light), (ThemeMode::Light, ThemeMode::Dark)] {
            let plan = refresh_plan(a, b);
            for needed in [
                TitleBar, PopupMenus, MenuBar, EditorColors, EditorScrollbars, Tooltips, SidePanels,
                Gutter, TabStrip, StatusBar, ToolbarButtons, AllWindows,
            ] {
                assert_eq!(plan.iter().filter(|s| **s == needed).count(), 1, "{needed:?} {a:?}->{b:?}");
            }
        }
    }

    #[test]
    fn high_contrast_on_off_or_a_new_contrast_theme_refreshes_everything() {
        let fx = crate::theme::contrast_theme_fixtures();
        let (a, b) = (fx[0].1, fx[3].1);
        let full = refresh_plan(ThemeMode::Dark, ThemeMode::Light);
        let dark = Appearance::plain(ThemeMode::Dark);
        let hc = |sys| Appearance { mode: ThemeMode::Dark, high_contrast: Some(sys) };
        // Same mode, high contrast turned on / off: everything, not nothing.
        assert_eq!(appearance_refresh_plan(dark, hc(a)), full);
        assert_eq!(appearance_refresh_plan(hc(a), dark), full);
        // Another contrast theme.
        assert_eq!(appearance_refresh_plan(hc(a), hc(b)), full);
        assert!(appearance_refresh_plan(hc(a), hc(a)).is_empty());
    }

    /// Fake Windows + window for the system colour sequence.
    struct FakeSystem {
        reported: Result<Option<SystemColors>, String>,
        chosen: ThemeMode,
        hc: Option<SystemColors>,
        log: Vec<String>,
    }

    impl SystemColourSteps for FakeSystem {
        fn read_high_contrast(&mut self) -> Result<Option<SystemColors>, String> {
            self.log.push("read".into());
            self.reported.clone()
        }
        fn appearance(&self) -> Appearance {
            Appearance { mode: crate::theme::effective_mode(self.chosen, self.hc), high_contrast: self.hc }
        }
        fn set_high_contrast(&mut self, sys: Option<SystemColors>) {
            self.log.push(format!("set {}", sys.is_some()));
            self.hc = sys;
        }
        fn set_mode(&mut self, mode: ThemeMode) {
            self.log.push(format!("mode {mode:?}"));
            self.chosen = mode;
        }
        fn refresh(&mut self, plan: Vec<ThemeRefresh>) {
            self.log.push(format!("refresh {}", plan.len()));
        }
    }

    fn fake(reported: Result<Option<SystemColors>, String>, hc: Option<SystemColors>) -> FakeSystem {
        FakeSystem { reported, chosen: ThemeMode::Light, hc, log: Vec::new() }
    }

    #[test]
    fn turning_high_contrast_on_records_it_then_repaints() {
        let sys = crate::theme::contrast_theme_fixtures()[0].1;
        let mut f = fake(Ok(Some(sys)), None);
        let n = refresh_plan(ThemeMode::Dark, ThemeMode::Light).len();
        assert_eq!(on_system_colours(&mut f), SystemColourOutcome::Repainted(n));
        let refresh = format!("refresh {n}");
        assert_eq!(f.log, ["read", "set true", refresh.as_str()]);
        assert_eq!(f.hc, Some(sys));
        // The user's choice is untouched (nothing saved in the note).
        assert_eq!(f.chosen, ThemeMode::Light);
    }

    #[test]
    fn turning_high_contrast_off_repaints_with_the_users_choice() {
        let sys = crate::theme::contrast_theme_fixtures()[0].1;
        let mut f = fake(Ok(None), Some(sys));
        assert!(matches!(on_system_colours(&mut f), SystemColourOutcome::Repainted(_)));
        assert_eq!(f.hc, None);
        assert_eq!(f.appearance(), Appearance::plain(ThemeMode::Light));
    }

    #[test]
    fn an_unrelated_setting_change_repaints_nothing() {
        let sys = crate::theme::contrast_theme_fixtures()[1].1;
        for (reported, hc) in [(None, None), (Some(sys), Some(sys))] {
            let mut f = fake(Ok(reported), hc);
            assert_eq!(on_system_colours(&mut f), SystemColourOutcome::Unchanged);
            assert!(!f.log.iter().any(|l| l.starts_with("refresh")), "{:?}", f.log);
        }
    }

    #[test]
    fn an_unreadable_setting_keeps_the_current_look() {
        let sys = crate::theme::contrast_theme_fixtures()[1].1;
        let mut f = fake(Err("SystemParametersInfoW failed".into()), Some(sys));
        assert_eq!(on_system_colours(&mut f), SystemColourOutcome::Unread("SystemParametersInfoW failed".into()));
        assert_eq!(f.log, ["read"]);
        assert_eq!(f.hc, Some(sys));
    }

    #[test]
    fn a_choice_without_high_contrast_is_recorded_then_repainted() {
        let mut f = fake(Ok(None), None);
        let n = refresh_plan(ThemeMode::Dark, ThemeMode::Light).len();
        assert_eq!(on_theme_choice(&mut f, ThemeMode::Dark), Some(n));
        let refresh = format!("refresh {n}");
        assert_eq!(f.log, ["mode Dark", refresh.as_str()]);
        // The same choice again: nothing to repaint.
        assert_eq!(on_theme_choice(&mut f, ThemeMode::Dark), None);
    }

    /// Preferences under high contrast: the choice is kept, nothing is
    /// repainted; high contrast off then shows that choice.
    #[test]
    fn a_choice_made_under_high_contrast_is_kept_for_when_it_is_turned_off() {
        let sys = crate::theme::contrast_theme_fixtures()[0].1;
        let mut f = fake(Ok(Some(sys)), Some(sys));
        assert_eq!(f.chosen, ThemeMode::Light);
        assert_eq!(on_theme_choice(&mut f, ThemeMode::Dark), None);
        assert_eq!(f.log, ["mode Dark"]);
        assert_eq!(f.chosen, ThemeMode::Dark);
        assert_eq!(f.appearance().high_contrast, Some(sys), "high contrast stays on screen");
        // Windows turns high contrast off.
        f.reported = Ok(None);
        assert!(matches!(on_system_colours(&mut f), SystemColourOutcome::Repainted(_)));
        assert_eq!(f.appearance(), Appearance::plain(ThemeMode::Dark));
    }

    #[test]
    fn the_live_switch_goes_through_the_tested_sequence() {
        let src = crate::read_source(concat!(env!("CARGO_MANIFEST_DIR"), "/src/ui/editor/theme_switch.rs"));
        let body = &src[src.find("pub(super) fn apply_theme_live(").expect("apply_theme_live")..];
        let body = &body[..body.find("\n    }\n").expect("end")];
        assert!(body.contains("on_theme_choice(&mut WindowColourSteps { form: self }, new)"), "{body}");
        assert!(!body.contains("set_mode"), "the choice is recorded by the sequence only: {body}");
        let steps = &src[src.find("impl SystemColourSteps for WindowColourSteps").expect("real steps")..];
        let steps = &steps[..steps.find("\n}\n").expect("end")];
        assert!(steps.contains("fn set_mode(&mut self, mode: ThemeMode) {\n        crate::theme::set_mode(mode);"));
        assert!(steps.contains("self.form.run_refresh_plan(plan);"));
        // Windows is asked, and its answer is what the palette follows.
        assert!(
            steps.contains("fn read_high_contrast(&mut self) -> Result<Option<SystemColors>, String> {\n        crate::ui::high_contrast::read_system()\n    }"),
            "{steps}"
        );
        assert!(
            steps.contains("fn set_high_contrast(&mut self, sys: Option<SystemColors>) {\n        crate::theme::set_high_contrast(sys);\n    }"),
            "{steps}"
        );
        assert!(steps.contains("fn appearance(&self) -> Appearance {\n        crate::theme::appearance()\n    }"), "{steps}");
        // The window hook runs the sequence on these real steps.
        let hook = &src[src.find("pub(super) fn on_system_colours_changed(").expect("hook")..];
        assert!(hook.contains("on_system_colours(&mut WindowColourSteps { form: self })"));
    }

    #[test]
    fn only_the_colour_messages_are_followed() {
        for msg in [0x001Au32, 0x0015, 0x031A] {
            assert!(is_system_colour_message(msg), "{msg:#06x}");
        }
        // WM_PAINT, WM_SIZE, WM_ACTIVATE, WM_CLOSE, WM_DISPLAYCHANGE, WM_DPICHANGED
        for msg in [0x000Fu32, 0x0005, 0x0006, 0x0010, 0x007E, 0x02E0, 0] {
            assert!(!is_system_colour_message(msg), "{msg:#06x}");
        }
    }

    #[test]
    fn the_main_window_follows_windows_colour_changes() {
        let src = crate::read_source(concat!(env!("CARGO_MANIFEST_DIR"), "/src/ui/editor/events.rs"));
        let hook = src.find("f2.on_system_colours_changed(msg)").expect("main window hook");
        let before = &src[..hook];
        let cond = &before[before.rfind("if ").expect("condition")..];
        assert_eq!(cond.trim_end(), "if super::theme_switch::is_system_colour_message(msg) {", "{cond}");
        // Observed, never consumed: the default handling still runs.
        let rest = &src[hook..];
        let block = &rest[..rest.find('}').expect("end of the hook")];
        assert!(!block.contains("return"), "{block}");
    }

    #[test]
    fn popup_menu_mode_is_set_before_the_menu_bar_is_redrawn() {
        let plan = refresh_plan(ThemeMode::Dark, ThemeMode::Light);
        let pos = |s| plan.iter().position(|x| *x == s).expect("step in plan");
        assert!(pos(ThemeRefresh::PopupMenus) < pos(ThemeRefresh::MenuBar));
        assert!(pos(ThemeRefresh::TitleBar) < pos(ThemeRefresh::AllWindows));
        // The owner-painted windows repaint last, after the controls took their new colours.
        assert!(pos(ThemeRefresh::EditorColors) < pos(ThemeRefresh::AllWindows));
    }
}
