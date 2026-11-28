// Hide LockNote from screenshots and screen sharing (option, Preferences).
//
// Windows draws a window whose display affinity is WDA_EXCLUDEFROMCAPTURE on
// the monitor only: screenshots, screen recorders and screen sharing (Teams,
// Zoom, ...) do not see it. The affinity belongs to each top-level window,
// so every window and dialog of LockNote needs it: the main window, the
// dialogs (nwg windows), the message boxes of `confirm()` / `inform()`, the
// file dialogs, popups.
//
// One point covers them all: a thread hook (WH_CALLWNDPROCRET, the UI thread
// only) sees the end of WM_CREATE of every window of the thread, whoever
// creates it (nwg, the system's message box, the common dialogs), before it
// is first shown, and gives each top-level window the affinity of the
// setting (`covers`, `affinity_for`). `set_enabled` stores the setting and
// applies it to the windows that already exist (on: hidden; off: shown
// again, WDA_NONE).
//
// The setting lives in the note: before the note is decrypted (the startup
// unlock window) it is not known, and nothing is hidden.
//
// A failure is never silent: logged as WARN, and the editor tells the user
// once per session (`should_tell`). Before Windows 10 version 2004,
// Microsoft documents that WDA_EXCLUDEFROMCAPTURE acts as WDA_MONITOR (a
// black rectangle in captures): the affinity is read back after each call,
// and one that differs from the one asked counts as a failure too.

use std::cell::Cell;

/// SetWindowDisplayAffinity values.
pub(crate) const WDA_NONE: u32 = 0x0;
pub(crate) const WDA_EXCLUDEFROMCAPTURE: u32 = 0x11;

/// WS_CHILD: a child window takes the affinity of its top-level window.
const WS_CHILD: u32 = 0x4000_0000;

/// The affinity of every LockNote window for the setting.
pub(crate) fn affinity_for(enabled: bool) -> u32 {
    if enabled { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE }
}

/// Whether a window (`style`, `parent`: its GA_PARENT ancestor, `desktop`:
/// the desktop window) is one the affinity applies to: a top-level window
/// (an owned popup or dialog is one: its parent is the desktop), not a
/// child, not a message-only window (its parent is the message root, and
/// the call refuses it).
pub(crate) fn covers(style: u32, parent: isize, desktop: isize) -> bool {
    style & WS_CHILD == 0 && parent == desktop
}

/// The result of a call that asked for `asked` when Windows now reports
/// `got`: anything else than what was asked is a failure (before Windows 10
/// version 2004, WDA_EXCLUDEFROMCAPTURE is taken as WDA_MONITOR).
pub(crate) fn outcome(asked: u32, got: u32) -> Result<(), String> {
    if got != asked {
        return Err(format!("display affinity {:#x} asked, {:#x} in force (not supported by this Windows)", asked, got));
    }
    Ok(())
}

/// Whether `set_enabled` walks the existing windows: always when on; off,
/// only once the option was turned on in this session (before, no window
/// has an affinity, and a refusal of WDA_NONE by some system window would
/// tell a user who never chose the option that hiding failed).
pub(crate) fn needs_walk(enabled: bool, ever_on: bool) -> bool {
    enabled || ever_on
}

/// Whether a failure is told to the user: once per session.
pub(crate) fn should_tell(failed: bool, already_told: bool) -> bool {
    failed && !already_told
}

thread_local! {
    /// The setting in force on this thread.
    static ENABLED: Cell<bool> = const { Cell::new(false) };
    /// The installed hook (0: none yet).
    static HOOK: Cell<isize> = const { Cell::new(0) };
    /// The option was turned on in this session (some window may have the
    /// affinity, even when the hook could not be installed).
    static EVER_ON: Cell<bool> = const { Cell::new(false) };
    /// A failure was already told to the user in this session.
    static TOLD: Cell<bool> = const { Cell::new(false) };
}

/// The class of a window, for the log.
fn class_of(hwnd: windows::Win32::Foundation::HWND) -> String {
    let mut buf = [0u16; 64];
    let n = unsafe { windows::Win32::UI::WindowsAndMessaging::GetClassNameW(hwnd, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..n.min(buf.len())])
}

/// Give `hwnd` the display affinity `affinity`, and read it back: before
/// Windows 10 version 2004 WDA_EXCLUDEFROMCAPTURE is taken as WDA_MONITOR
/// (a black rectangle), which is not what was asked.
fn apply(hwnd: windows::Win32::Foundation::HWND, affinity: u32) -> Result<(), String> {
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowDisplayAffinity, SetWindowDisplayAffinity, WINDOW_DISPLAY_AFFINITY};
    unsafe { SetWindowDisplayAffinity(hwnd, WINDOW_DISPLAY_AFFINITY(affinity)) }
        .map_err(|e| format!("SetWindowDisplayAffinity({:#x}) failed: {}", affinity, e))?;
    let mut got = 0u32;
    unsafe { GetWindowDisplayAffinity(hwnd, &mut got) }
        .map_err(|e| format!("GetWindowDisplayAffinity failed: {}", e))?;
    outcome(affinity, got)
}

/// `apply`, logged: WARN on a failure (with the window class, never its
/// title: a dialog title can name a secret).
fn apply_logged(hwnd: windows::Win32::Foundation::HWND, affinity: u32, when: &str) -> Result<(), String> {
    let result = apply(hwnd, affinity);
    if let Err(e) = &result {
        eprintln!("WARN capture: display affinity not applied when={} class={} err={}", when, class_of(hwnd), e);
    }
    result
}

/// A window that shows a secret in clear (the QR code dialog): kept out of
/// captures whatever the setting, through the same call, read-back and log
/// as the hook. Turning the setting off cannot undo it while the window is
/// open: the window is modal and closed by a lock, and the setting changes
/// only from Preferences, an unlock or an import.
pub(crate) fn exclude_always(hwnd: windows::Win32::Foundation::HWND, when: &str) -> Result<(), String> {
    apply_logged(hwnd, affinity_for(true), when)
}

/// `covers` for an existing window, from what Windows says of it now.
fn is_top_level(hwnd: windows::Win32::Foundation::HWND) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GetDesktopWindow, GetWindowLongPtrW, GA_PARENT, GWL_STYLE};
    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32;
    let parent = unsafe { GetAncestor(hwnd, GA_PARENT) };
    covers(style, parent.0 as isize, unsafe { GetDesktopWindow() }.0 as isize)
}

/// WM_CREATE.
const WM_CREATE: u32 = 0x0001;

/// WH_CALLWNDPROCRET: called after each message a window procedure of this
/// thread handled. On the return of WM_CREATE (the window is fully created
/// and not shown yet, even with WS_VISIBLE), while the setting is on, a
/// top-level window gets the affinity (off, a new window has none
/// already). Earlier, at HCBT_CREATEWND, the call is refused (invalid
/// parameter). Only reads: always passes on.
unsafe extern "system" fn hook_proc(code: i32, wparam: windows::Win32::Foundation::WPARAM, lparam: windows::Win32::Foundation::LPARAM) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::{CallNextHookEx, CWPRETSTRUCT};
    // HC_ACTION = 0.
    if code == 0 && lparam.0 != 0 && ENABLED.with(|e| e.get()) {
        let m = unsafe { &*(lparam.0 as *const CWPRETSTRUCT) };
        // -1: the creation failed, the window is being destroyed. The
        // window exists: its real parent is read (in the creation
        // parameters a message-only window's is not HWND_MESSAGE).
        if m.message == WM_CREATE && m.lResult.0 != -1 && is_top_level(m.hwnd) {
            let _logged = apply_logged(m.hwnd, affinity_for(true), "create");
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Install the hook on this thread (once).
fn install() -> Result<(), String> {
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::WindowsAndMessaging::{SetWindowsHookExW, WH_CALLWNDPROCRET};
    if HOOK.with(|h| h.get()) != 0 {
        return Ok(());
    }
    match unsafe { SetWindowsHookExW(WH_CALLWNDPROCRET, Some(hook_proc), None, GetCurrentThreadId()) } {
        Ok(h) => {
            HOOK.with(|c| c.set(h.0 as isize));
            eprintln!("INFO capture: window hook installed");
            Ok(())
        }
        Err(e) => {
            eprintln!("WARN capture: window hook not installed, new windows will not be hidden err={:?}", e);
            Err(format!("SetWindowsHookExW(WH_CALLWNDPROCRET) failed: {}", e))
        }
    }
}

/// The top-level windows of this thread.
fn thread_windows() -> Vec<windows::Win32::Foundation::HWND> {
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::EnumThreadWindows;
    unsafe extern "system" fn collect(h: HWND, out: LPARAM) -> windows::core::BOOL {
        let list = unsafe { &mut *(out.0 as *mut Vec<HWND>) };
        list.push(h);
        true.into()
    }
    let mut list: Vec<HWND> = Vec::new();
    let tid = unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
    // FALSE only when the thread has no window.
    let _walked = unsafe { EnumThreadWindows(tid, Some(collect), LPARAM(&mut list as *mut Vec<HWND> as isize)) };
    list.retain(|&h| is_top_level(h));
    list
}


/// Install the hook (once, when first turned on: off, it is not needed and
/// costs a call per message) and apply `enabled` to every top-level window
/// of this thread. Off while the option was never on in this session: no
/// window has an affinity, nothing is touched (`needs_walk`). `Err` names
/// the first failure (each is logged).
pub(crate) fn set_enabled(enabled: bool) -> Result<(), String> {
    let ever_on = EVER_ON.with(|e| e.get());
    ENABLED.with(|e| e.set(enabled));
    if !needs_walk(enabled, ever_on) {
        eprintln!("INFO capture: setting off, never on this session, windows untouched");
        return Ok(());
    }
    if enabled {
        EVER_ON.with(|e| e.set(true));
    }
    let installed = if enabled { install() } else { Ok(()) };
    let affinity = affinity_for(enabled);
    let windows = thread_windows();
    let mut first_err: Option<String> = installed.err();
    let mut failed = 0usize;
    for &h in &windows {
        if let Err(e) = apply_logged(h, affinity, "setting") {
            failed += 1;
            first_err.get_or_insert(e);
        }
    }
    match &first_err {
        None => eprintln!("INFO capture: setting applied enabled={} windows={}", enabled, windows.len()),
        Some(_) => eprintln!("WARN capture: setting applied with failures enabled={} windows={} failed={}", enabled, windows.len(), failed),
    }
    first_err.map_or(Ok(()), Err)
}

/// The text to tell the user after `set_enabled`, the first failure of the
/// session only.
pub(crate) fn failure_to_tell(result: &Result<(), String>) -> Option<String> {
    let err = result.as_ref().err()?;
    if !should_tell(true, TOLD.with(|t| t.get())) {
        eprintln!("INFO capture: failure already told this session");
        return None;
    }
    TOLD.with(|t| t.set(true));
    Some(err.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_windows_gui as nwg;

    #[test]
    fn the_setting_gives_the_affinity() {
        assert_eq!(affinity_for(true), WDA_EXCLUDEFROMCAPTURE);
        assert_eq!(affinity_for(false), WDA_NONE);
        assert_eq!(WDA_EXCLUDEFROMCAPTURE, 0x11);
    }

    #[test]
    fn only_top_level_windows_are_covered() {
        const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
        const WS_POPUP: u32 = 0x8000_0000;
        const DESKTOP: isize = 0x10010;
        const MESSAGE_ROOT: isize = 0x10020;
        // An owned window's parent is the desktop (its owner is not its
        // parent).
        let rows: &[(&str, u32, isize, bool)] = &[
            ("main window", WS_OVERLAPPEDWINDOW, DESKTOP, true),
            ("dialog owned by the main window", WS_OVERLAPPEDWINDOW, DESKTOP, true),
            ("popup (message box, tooltip, menu)", WS_POPUP, DESKTOP, true),
            ("child control", WS_CHILD, 0x1234, false),
            ("child style, parent the desktop", WS_CHILD, DESKTOP, false),
            ("message-only window", WS_POPUP, MESSAGE_ROOT, false),
        ];
        for &(name, style, parent, expected) in rows {
            assert_eq!(covers(style, parent, DESKTOP), expected, "{}", name);
        }
    }

    #[test]
    fn an_affinity_read_back_other_than_asked_is_a_failure() {
        const WDA_MONITOR: u32 = 0x1;
        assert_eq!(outcome(WDA_EXCLUDEFROMCAPTURE, WDA_EXCLUDEFROMCAPTURE), Ok(()));
        assert_eq!(outcome(WDA_NONE, WDA_NONE), Ok(()));
        let err = outcome(WDA_EXCLUDEFROMCAPTURE, WDA_MONITOR).expect_err("WDA_MONITOR in force is a failure");
        assert!(err.contains("0x11") && err.contains("0x1 "), "{}", err);
        assert!(outcome(WDA_NONE, WDA_EXCLUDEFROMCAPTURE).is_err(), "still hidden after off");
    }

    #[test]
    fn off_walks_the_windows_only_once_the_option_was_on() {
        assert!(needs_walk(true, false));
        assert!(needs_walk(true, true));
        assert!(needs_walk(false, true), "turned off after on: the windows are shown again");
        assert!(!needs_walk(false, false), "never on: nothing to undo");
    }

    /// The sequence of a session: the first failure is told, a second one
    /// is not; a success never is, before or after.
    #[test]
    fn failure_to_tell_tells_the_first_failure_of_the_session_only() {
        TOLD.with(|t| t.set(false));
        let err: Result<(), String> = Err("refused".into());
        assert_eq!(failure_to_tell(&Ok(())), None, "a success before any failure");
        assert_eq!(failure_to_tell(&err), Some("refused".to_string()), "the first failure");
        assert_eq!(failure_to_tell(&err), None, "a second failure");
        assert_eq!(failure_to_tell(&Ok(())), None, "a success after");
        assert!(TOLD.with(|t| t.get()));
    }

    #[test]
    fn a_failure_is_told_once() {
        assert!(should_tell(true, false));
        assert!(!should_tell(true, true));
        assert!(!should_tell(false, false));
        assert!(!should_tell(false, true));
    }

    fn affinity_of(h: isize) -> u32 {
        let mut got = 0u32;
        unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowDisplayAffinity(windows::Win32::Foundation::HWND(h as *mut _), &mut got) }
            .expect("GetWindowDisplayAffinity");
        got
    }

    fn window(title: &str) -> nwg::Window {
        let mut w = nwg::Window::default();
        nwg::Window::builder().size((200, 100)).position((-3000, -3000)).title(title).flags(nwg::WindowFlags::WINDOW).build(&mut w).expect("window");
        w
    }

    fn hwnd(w: &nwg::Window) -> isize {
        w.handle.hwnd().expect("hwnd") as isize
    }

    /// The real hook: on, a window created afterwards is excluded from
    /// capture from its creation, and so is one that existed before; its
    /// child controls are left alone (no failure). Off: every window is
    /// shown again, and a new one is not excluded.
    #[test]
    fn live_every_new_and_existing_window_follows_the_setting() {
        let _ = nwg::init();
        set_enabled(false).expect("off");
        let before = window("capture before");
        assert_eq!(set_enabled(true), Ok(()));
        assert_eq!(affinity_of(hwnd(&before)), WDA_EXCLUDEFROMCAPTURE, "an existing window");
        let after = window("capture after");
        let mut edit = nwg::TextInput::default();
        nwg::TextInput::builder().parent(&after).build(&mut edit).expect("edit");
        assert_eq!(affinity_of(hwnd(&after)), WDA_EXCLUDEFROMCAPTURE, "a window created while on");

        assert_eq!(set_enabled(false), Ok(()));
        assert_eq!(affinity_of(hwnd(&before)), WDA_NONE);
        assert_eq!(affinity_of(hwnd(&after)), WDA_NONE);
        let off = window("capture off");
        assert_eq!(affinity_of(hwnd(&off)), WDA_NONE, "a window created while off");
    }


    thread_local! {
        /// The affinity of the first `#32770` window seen by the timer.
        static SEEN: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
    }

    /// Run `show` (a modal box with its own loop) with the setting on; a
    /// thread timer inside that loop reads the affinity of the first
    /// standard dialog (`#32770`) of this thread, then cancels it. The
    /// affinity seen (`None`: no box found).
    fn affinity_of_the_box_shown_by(show: impl FnOnce()) -> Option<u32> {
        use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{EnumThreadWindows, GetClassNameW, GetWindowDisplayAffinity, KillTimer, PostMessageW, SetTimer};
        unsafe extern "system" fn find(h: HWND, out: LPARAM) -> windows::core::BOOL {
            let mut buf = [0u16; 16];
            let n = GetClassNameW(h, &mut buf) as usize;
            if String::from_utf16_lossy(&buf[..n]) == "#32770" {
                *(out.0 as *mut isize) = h.0 as isize;
                return false.into();
            }
            true.into()
        }
        unsafe extern "system" fn on_timer(_: HWND, _: u32, _: usize, _: u32) {
            let tid = windows::Win32::System::Threading::GetCurrentThreadId();
            let mut found: isize = 0;
            let _stopped_early = EnumThreadWindows(tid, Some(find), LPARAM(&mut found as *mut isize as isize));
            if found == 0 {
                return;
            }
            let h = HWND(found as *mut _);
            // No panic in a callback of the system: recorded, asserted after.
            let mut got = 0u32;
            if SEEN.with(|s| s.get()).is_none() && GetWindowDisplayAffinity(h, &mut got).is_ok() {
                SEEN.with(|s| s.set(Some(got)));
            }
            // IDCANCEL then WM_CLOSE: whichever the box takes.
            let _ = PostMessageW(Some(h), 0x0111, WPARAM(2), LPARAM(0));
            let _ = PostMessageW(Some(h), 0x0010, WPARAM(0), LPARAM(0));
        }
        let _ = nwg::init();
        assert_eq!(set_enabled(true), Ok(()));
        SEEN.with(|s| s.set(None));
        let timer = unsafe { SetTimer(None, 0, 50, Some(on_timer)) };
        assert_ne!(timer, 0, "SetTimer");
        show();
        let _ = unsafe { KillTimer(None, timer) };
        assert_eq!(set_enabled(false), Ok(()));
        SEEN.with(|s| s.get())
    }

    /// A message box (MessageBoxW, as `confirm()` / `inform()` show) is
    /// created by the system: the hook covers it too.
    #[test]
    fn live_a_message_box_is_excluded_too() {
        use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_OK};
        let seen = affinity_of_the_box_shown_by(|| {
            let answer = unsafe { MessageBoxW(None, windows::core::w!("capture test"), windows::core::w!("LockNote test"), MB_OK) };
            assert_ne!(answer.0, 0, "MessageBoxW failed");
        });
        assert_eq!(seen, Some(WDA_EXCLUDEFROMCAPTURE), "the message box was not excluded");
    }

    /// A file dialog (nwg::FileDialog, the system's common item dialog, as
    /// the import and export menus show) is covered too.
    #[test]
    fn live_a_file_dialog_is_excluded_too() {
        let seen = affinity_of_the_box_shown_by(|| {
            let mut dialog = nwg::FileDialog::default();
            nwg::FileDialog::builder().title("capture test").action(nwg::FileDialogAction::Open).build(&mut dialog).expect("file dialog");
            assert!(!dialog.run(None::<&nwg::Window>), "the file dialog was not cancelled");
        });
        assert_eq!(seen, Some(WDA_EXCLUDEFROMCAPTURE), "the file dialog was not excluded");
    }

    /// The single point, read as text: the hook is a WH_CALLWNDPROCRET hook
    /// of this thread; it handles the end of a window's creation, takes its
    /// decision from `covers` / `affinity_for`, and always passes on. No
    /// other code of LockNote sets a display affinity.
    #[test]
    fn every_window_goes_through_the_one_hook() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let own = crate::read_source(root.join("ui").join("capture_exclusion.rs"));
        let body = |src: &str, fun: &str, end: &str| -> String {
            let start = src.find(fun).unwrap_or_else(|| panic!("{}", fun));
            let stop = src[start..].find(end).map_or(src.len(), |e| start + e);
            src[start..stop].to_string()
        };
        let hook = body(&own, "unsafe extern \"system\" fn hook_proc(", "\n}\n");
        assert!(hook.contains("m.message == WM_CREATE && m.lResult.0 != -1 && is_top_level(m.hwnd)"), "{}", hook);
        assert!(own.contains("    covers(style, parent.0 as isize, unsafe { GetDesktopWindow() }.0 as isize)"), "is_top_level decides with covers");
        assert!(hook.contains("apply_logged(m.hwnd, affinity_for(true), \"create\")"), "{}", hook);
        assert!(hook.trim_end().ends_with("CallNextHookEx(None, code, wparam, lparam) }"), "{}", hook);
        let install = body(&own, "fn install()", "\n}\n");
        assert!(install.contains("SetWindowsHookExW(WH_CALLWNDPROCRET, Some(hook_proc), None, GetCurrentThreadId())"), "{}", install);
        let apply = body(&own, "fn apply(", "\n}\n");
        assert!(apply.contains("SetWindowDisplayAffinity("), "{}", apply);
        assert!(apply.contains("outcome(affinity, got)"), "apply decides with outcome
{}", apply);
        let set = body(&own, "pub(crate) fn set_enabled(", "
}
");
        assert!(set.contains("if !needs_walk(enabled, ever_on) {"), "set_enabled decides with needs_walk
{}", set);

        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().map_or(false, |x| x == "rs") {
                    out.push(p);
                }
            }
        }
        let mut files = Vec::new();
        walk(&root, &mut files);
        let call = ["SetWindow", "DisplayAffinity("].concat();
        let others: Vec<_> = files
            .iter()
            .filter(|f| !f.ends_with("capture_exclusion.rs"))
            .filter(|f| crate::read_source(f).contains(&call))
            .collect();
        assert!(others.is_empty(), "display affinity set outside the hook: {:?}", others);
    }
}

