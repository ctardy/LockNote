// Lock LockNote when Windows locks or goes to sleep (option
// `lock_on_system_lock`, on by default).
//
// The main window registers for the session notifications of its own
// session (WTSRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION) and
// receives WM_POWERBROADCAST like every top-level window. A session lock
// (WTS_SESSION_LOCK) or a suspend (PBT_APMSUSPEND) goes through the single
// lock rule of lock_flow.rs (`lock_flow::on_system_lock` → `request`), the
// one of Ctrl+L: curtain at once, harmless answers to the open dialogs, save
// then wipe. There is no other path to the wipe here.
//
// A failed registration is logged (WARN) and told to the user; the option
// stays on (a suspend still locks: WM_POWERBROADCAST needs no registration)
// and the registration is tried again when the preferences are confirmed
// with the option on, or when an import (a backup or another exe) brings
// the option on. The registration is removed when the message loop
// ends (WTSUnRegisterSessionNotification).

#[allow(unused_imports)]
use super::*;
use super::modal_guard::FormLockSteps;

/// Where the session notification registration stands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum SessionNotify {
    NotRegistered,
    Registered,
    /// Windows refused it: the user was told, retried on the next request.
    Failed,
}

/// What the registration needs from the window.
pub(super) trait SessionNotifySteps {
    fn state(&self) -> SessionNotify;
    fn set_state(&mut self, state: SessionNotify);
    /// WTSRegisterSessionNotification(NOTIFY_FOR_THIS_SESSION).
    fn register(&mut self) -> Result<(), String>;
}

/// Register for the session notifications when the option is on and it is
/// not done yet. Returns the reason to tell the user when Windows refused.
pub(super) fn ensure_registered<S: SessionNotifySteps>(s: &mut S, enabled: bool) -> Option<String> {
    if !enabled || s.state() == SessionNotify::Registered {
        return None;
    }
    match s.register() {
        Ok(()) => {
            eprintln!("INFO systemlock: session notifications registered");
            s.set_state(SessionNotify::Registered);
            None
        }
        Err(reason) => {
            eprintln!("WARN systemlock: session notifications not registered, a Windows lock will not lock LockNote reason={}", reason);
            s.set_state(SessionNotify::Failed);
            Some(reason)
        }
    }
}

/// Whether the registration must be removed at the end of the loop.
pub(super) fn needs_unregister(state: SessionNotify) -> bool {
    state == SessionNotify::Registered
}

/// The message telling the user the registration was refused.
pub(super) fn session_notify_failed_text(reason: &str) -> String {
    t("systemlock.register_failed").replace("{detail}", reason)
}

/// The option at a system event, read without holding the settings: when
/// they are borrowed (never across a dialog, CONTRIBUTING.md) the lock wins,
/// the safe side, and a WARN says so.
pub(super) fn system_lock_enabled(settings: &std::cell::RefCell<crate::settings::Settings>, event: super::lock_flow::SystemLockEvent) -> bool {
    match settings.try_borrow() {
        Ok(s) => s.lock_on_system_lock,
        Err(_) => {
            eprintln!("WARN systemlock: settings busy at a system event, the lock is requested event={:?}", event);
            true
        }
    }
}

/// `SessionNotifySteps` on the real window.
struct FormSessionNotify<'a> {
    form: &'a EditorForm,
}

impl SessionNotifySteps for FormSessionNotify<'_> {
    fn state(&self) -> SessionNotify {
        self.form.session_notify.get()
    }
    fn set_state(&mut self, state: SessionNotify) {
        self.form.session_notify.set(state);
    }
    fn register(&mut self) -> Result<(), String> {
        use windows::Win32::System::RemoteDesktop::{WTSRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION};
        let hwnd = self.form.window.handle.hwnd().ok_or_else(|| "the main window has no handle".to_string())?;
        unsafe { WTSRegisterSessionNotification(windows::Win32::Foundation::HWND(hwnd as *mut _), NOTIFY_FOR_THIS_SESSION) }
            .map_err(|e| e.to_string())
    }
}

impl EditorForm {
    /// Register for the session lock notifications when the option is on
    /// (at start, after the preferences and after an import). Returns the reason to tell
    /// the user when Windows refused; the caller tells it once every state
    /// change is done (a message's loop can run a lock).
    pub(super) fn ensure_session_notify(&self) -> Option<String> {
        let enabled = self.settings.borrow().lock_on_system_lock;
        ensure_registered(&mut FormSessionNotify { form: self }, enabled)
    }

    /// Remove the registration, once the message loop ended.
    pub(super) fn unregister_session_notify(&self) {
        if !needs_unregister(self.session_notify.get()) {
            return;
        }
        use windows::Win32::System::RemoteDesktop::WTSUnRegisterSessionNotification;
        let Some(hwnd) = self.window.handle.hwnd() else {
            eprintln!("WARN systemlock: session notifications not unregistered, no window handle");
            return;
        };
        match unsafe { WTSUnRegisterSessionNotification(windows::Win32::Foundation::HWND(hwnd as *mut _)) } {
            Ok(()) => {
                self.session_notify.set(SessionNotify::NotRegistered);
                eprintln!("INFO systemlock: session notifications unregistered");
            }
            Err(e) => eprintln!("WARN systemlock: session notifications not unregistered reason={}", e),
        }
    }

    /// Windows locked the session or is going to sleep (raw handler of the
    /// main window): the single lock rule, as Ctrl+L, when the option is on.
    pub(super) fn on_system_lock_event(&self, event: super::lock_flow::SystemLockEvent) {
        let enabled = system_lock_enabled(&self.settings, event);
        if super::lock_flow::on_system_lock(&mut FormLockSteps { form: self }, enabled, event) {
            self.update_curtain_subtitle();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The window, recorded: `refuse` makes the next registrations fail.
    struct Fake {
        state: SessionNotify,
        refuse: bool,
        calls: u32,
    }

    impl Fake {
        fn new() -> Fake {
            Fake { state: SessionNotify::NotRegistered, refuse: false, calls: 0 }
        }
    }

    impl SessionNotifySteps for Fake {
        fn state(&self) -> SessionNotify {
            self.state
        }
        fn set_state(&mut self, state: SessionNotify) {
            self.state = state;
        }
        fn register(&mut self) -> Result<(), String> {
            self.calls += 1;
            if self.refuse {
                Err("access denied".into())
            } else {
                Ok(())
            }
        }
    }

    /// Option on (the default): registered once, nothing to tell.
    #[test]
    fn the_option_on_registers_once() {
        let mut f = Fake::new();
        assert_eq!(ensure_registered(&mut f, true), None);
        assert_eq!((f.state, f.calls), (SessionNotify::Registered, 1));
        assert_eq!(ensure_registered(&mut f, true), None);
        assert_eq!(f.calls, 1, "registered twice");
        assert!(needs_unregister(f.state));
    }

    /// Option off: no registration, nothing to remove.
    #[test]
    fn the_option_off_does_not_register() {
        let mut f = Fake::new();
        assert_eq!(ensure_registered(&mut f, false), None);
        assert_eq!((f.state, f.calls), (SessionNotify::NotRegistered, 0));
        assert!(!needs_unregister(f.state));
    }

    /// Windows refuses: the reason is handed back to be told (the option
    /// itself is not touched), nothing to remove; the next confirmation of
    /// the preferences tries again and succeeds.
    #[test]
    fn a_refused_registration_is_told_then_tried_again() {
        let mut f = Fake::new();
        f.refuse = true;
        assert_eq!(ensure_registered(&mut f, true), Some("access denied".to_string()));
        assert_eq!(f.state, SessionNotify::Failed);
        assert!(!needs_unregister(f.state), "nothing was registered");
        // Refused again: told again (the user confirmed the option again).
        assert_eq!(ensure_registered(&mut f, true), Some("access denied".to_string()));
        assert_eq!(f.calls, 2);
        f.refuse = false;
        assert_eq!(ensure_registered(&mut f, true), None);
        assert_eq!((f.state, f.calls), (SessionNotify::Registered, 3));
        assert!(needs_unregister(f.state));
    }

    /// Turning the option off later keeps the registration until the end
    /// of the loop (the handler reads the option at each event).
    #[test]
    fn turning_the_option_off_keeps_the_registration_until_the_end() {
        let mut f = Fake::new();
        ensure_registered(&mut f, true);
        assert_eq!(ensure_registered(&mut f, false), None);
        assert_eq!((f.state, f.calls), (SessionNotify::Registered, 1));
        assert!(needs_unregister(f.state));
    }

    /// The option read at a system event: as set, and the lock (the safe
    /// side) when the settings are borrowed at that moment, even with the
    /// option off.
    #[test]
    fn busy_settings_at_a_system_event_request_the_lock() {
        use super::super::lock_flow::SystemLockEvent;
        let cell = std::cell::RefCell::new(crate::settings::Settings::default());
        assert!(system_lock_enabled(&cell, SystemLockEvent::SessionLocked), "default on");
        cell.borrow_mut().lock_on_system_lock = false;
        assert!(!system_lock_enabled(&cell, SystemLockEvent::Suspending), "option off");
        {
            let _held = cell.borrow_mut();
            assert!(system_lock_enabled(&cell, SystemLockEvent::SessionLocked), "busy (mutably), option off: lock");
        }
        {
            let _read = cell.borrow();
            assert!(!system_lock_enabled(&cell, SystemLockEvent::Suspending), "a shared borrow still reads the option");
        }
        // The window reads the option through this function only.
        let own = crate::read_source(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("ui").join("editor").join("system_lock.rs"));
        let start = own.find("pub(super) fn on_system_lock_event(").unwrap();
        let end = start + own[start..].find("\n    }\n").unwrap();
        assert!(own[start..end].contains("let enabled = system_lock_enabled(&self.settings, event);"));
    }

    /// An import (a backup or another exe) replaces the settings: when the
    /// option arrives on, the registration runs then, and a refusal is told
    /// after every other change of the import, last.
    #[test]
    fn an_import_registers_the_session_notifications() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("ui").join("editor").join("backup_ops.rs");
        let src = crate::read_source(path);
        let start = src.find("pub(super) fn apply_backup(").expect("apply_backup");
        let end = src[start..].find("\n    }\n").map_or(src.len(), |e| start + e);
        let body = &src[start..end];
        let replaced = body.find("*self.settings.borrow_mut() = settings;").expect("settings replaced");
        let ensured = body.find("let session_notify = self.ensure_session_notify();").expect("registered after an import");
        let told = body.find("self.inform(\"LockNote\", &session_notify_failed_text(&reason));").expect("refusal told");
        assert!(replaced < ensured && ensured < told, "{}", body);
        assert!(body.find("layout_controls()").unwrap() < ensured, "after every state change");
        assert!(body.find("settings.font.failed").unwrap() < told, "told last");
        // The sequence itself: off at start, then on by the import.
        let mut f = Fake::new();
        assert_eq!(ensure_registered(&mut f, false), None);
        assert_eq!(ensure_registered(&mut f, true), None);
        assert_eq!((f.state, f.calls), (SessionNotify::Registered, 1));
    }

    /// The wiring of the window: the raw handler hands the two messages to
    /// the lock rule, the registration runs before the loop and after the
    /// preferences, and is removed after the loop.
    #[test]
    fn the_system_lock_is_wired() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("ui").join("editor");
        let read = |f: &str| crate::read_source(dir.join(f));
        let body = |src: &str, fun: &str| -> String {
            let start = src.find(fun).unwrap_or_else(|| panic!("{}", fun));
            let end = src[start..].find("\n    }\n").map_or(src.len(), |e| start + e);
            src[start..end].to_string()
        };
        let events = read("events.rs");
        assert!(events.contains("super::lock_flow::system_lock_event(msg, w_param as usize)"), "raw handler classifies the message");
        assert!(events.contains("f2.on_system_lock_event(event);"), "raw handler hands it to the lock");
        let own = read("system_lock.rs");
        let on_event = body(&own, "pub(super) fn on_system_lock_event(");
        assert!(on_event.contains("super::lock_flow::on_system_lock(&mut FormLockSteps { form: self }, enabled, event)"), "{}", on_event);
        // As Ctrl+L and the auto-lock: the curtain subtitle follows a lock
        // requested by Windows at once, not at the next pending-lock tick.
        let requested = on_event.find("super::lock_flow::on_system_lock(").unwrap();
        let subtitle = on_event.find("self.update_curtain_subtitle();").expect("curtain subtitle updated after a system lock");
        assert!(requested < subtitle, "{}", on_event);
        let code = &own[..own.find("#[cfg(test)]").expect("tests")];
        assert!(!code.contains("do_lock(") && !code.contains("wipe_plaintext_stores(") && !code.contains("lock_now("), "no other path to the wipe");
        let run = read("mod.rs");
        let run = body(&run, "pub fn run(");
        let ensure = run.find("form.ensure_session_notify()").expect("registered at start");
        let dispatch = run.find("nwg::dispatch_thread_events();").expect("loop");
        let unregister = run.find("form.unregister_session_notify();").expect("removed at the end");
        assert!(ensure < dispatch && dispatch < unregister, "register before the loop, remove after it");
        let prefs = body(&read("prefs_ops.rs"), "pub(super) fn on_preferences(");
        assert!(prefs.contains("settings.lock_on_system_lock = changes.lock_on_system_lock;"));
        let applied = prefs.find("settings.lock_on_system_lock = changes.lock_on_system_lock;").unwrap();
        let ensured = prefs.find("self.ensure_session_notify()").expect("registered after the preferences");
        assert!(applied < ensured);
        // Told with the other messages, after every state change.
        let told = prefs.find("self.inform(\"LockNote\", &session_notify_failed_text(").expect("refusal told");
        assert!(ensured < told && prefs.find("apply_theme_live(").unwrap() < told);
    }
}
