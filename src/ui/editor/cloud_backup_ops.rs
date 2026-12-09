// Cloud backup folder (docs/SPEC.md §10g): the glue between a save and
// `features::cloud_backup`, the File > Cloud backup... window, and the offer
// to delete the files after a password change.
// Part of the EditorForm implementation.
//
// The flows are written against small step traits so their sequences are
// tested with a fake (`run_cloud_backup`, `purge_after_password_change`);
// `EditorForm` implements the steps with the real note, files and boxes.
//
// A decoy session (duress password) never reaches the folder: the names do
// not depend on the password, so a decoy could overwrite or delete the real
// notes' backups. Nothing is logged about it (`import.log` is in clear).
//
// Logs in `import.log`, never a path nor content: `cloud_backup: ok …`,
// `cloud_backup: failed trigger= stage=`, warnings, purge counts.

#[allow(unused_imports)]
use super::*;

use crate::features::cloud_backup::{self, LocalDate, Outcome, PurgeReport, StoreError, Stored};
use std::path::Path;
use std::time::SystemTime;

/// After an automatic failure, the next automatic try waits this long (an
/// encryption costs two Argon2 derivations on the UI thread, and a folder on
/// a lost network drive blocks until the share times out).
pub(super) const RETRY_SECS: u64 = 3600;

/// What started a cloud backup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Trigger {
    /// After a successful save: only what is due, failures shown once a session.
    Auto,
    /// Back up now: today's daily slot rewritten, every failure shown.
    Manual,
}

impl Trigger {
    fn tag(self) -> &'static str {
        match self {
            Trigger::Auto => "auto",
            Trigger::Manual => "manual",
        }
    }
}

/// Session memory of the automatic backup (never saved).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Gate {
    /// The folder this memory is about: another folder starts afresh.
    folder: String,
    /// Today's slots were found fresh or written: no folder access until the
    /// date changes.
    done_on: Option<LocalDate>,
    /// No automatic try before this unix time (after a failure).
    retry_after: u64,
    /// An automatic failure was shown in this session.
    warned: bool,
}

/// What `run_cloud_backup` did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum CloudResult {
    /// No folder set: nothing checked, nothing written.
    Off,
    /// A decoy session: nothing checked, nothing written, nothing logged.
    Decoy,
    /// Locked (or the window outlived a lock): nothing written.
    Locked,
    /// Every slot of today was fresh (or already found so today).
    NothingDue,
    /// Automatic try held back after a recent failure.
    Deferred,
    Written(Outcome),
    /// Not written; the failure was shown or logged per the trigger.
    Failed(StoreError),
}

/// The steps of a cloud backup, real or fake.
pub(super) trait CloudSteps {
    /// The folder setting (empty = off).
    fn folder(&self) -> String;
    /// The open session is a decoy (duress password).
    fn decoy(&self) -> bool;
    fn locked(&self) -> bool;
    /// Today on the local clock; `None` when Windows gives an impossible date.
    fn today(&self) -> Option<LocalDate>;
    /// Now, unix seconds.
    fn now(&self) -> u64;
    /// `cloud_backup::store` with the note's writer.
    fn store(&mut self, dir: &Path, force: bool, today: LocalDate, now: u64) -> Stored;
    fn gate(&self) -> Gate;
    fn set_gate(&mut self, gate: Gate);
    fn show_failure(&mut self, err: &StoreError, folder: &str, once: bool);
    fn log(&mut self, line: &str);
}

fn log_warnings<S: CloudSteps>(s: &mut S, out: &Outcome) {
    for (count, what) in [
        (out.future, "slot dated in the future"),
        (out.unreadable, "slot write time unreadable"),
        (out.stale_failed, "stale temporary files left"),
        (out.tmp_unreadable, "temporary file write time unreadable"),
    ] {
        if count > 0 {
            s.log(&format!("WARN cloud_backup: {} count={}", what, count));
        }
    }
}

/// One cloud backup: see §10g *When a backup is written* and *Failures*.
pub(super) fn run_cloud_backup<S: CloudSteps>(s: &mut S, trigger: Trigger) -> CloudResult {
    let folder = s.folder();
    if folder.is_empty() {
        return CloudResult::Off;
    }
    if s.decoy() {
        return CloudResult::Decoy;
    }
    if s.locked() {
        s.log(&format!("cloud_backup: failed trigger={} stage=locked", trigger.tag()));
        return CloudResult::Locked;
    }
    let mut gate = s.gate();
    if gate.folder != folder {
        gate = Gate { folder: folder.clone(), warned: gate.warned, ..Gate::default() };
    }
    let now = s.now();
    let result = match s.today() {
        None => {
            let err: StoreError = ("clock", "the local date is invalid".to_string());
            s.log(&format!("cloud_backup: failed trigger={} stage=clock", trigger.tag()));
            Err(err)
        }
        Some(today) if trigger == Trigger::Auto && gate.done_on == Some(today) => {
            s.set_gate(gate);
            return CloudResult::NothingDue;
        }
        // A delay longer than RETRY_SECS means the clock went back: not held.
        Some(_) if trigger == Trigger::Auto && now < gate.retry_after && gate.retry_after - now <= RETRY_SECS => {
            s.set_gate(gate);
            return CloudResult::Deferred;
        }
        Some(today) => {
            let stored = s.store(Path::new(&folder), trigger == Trigger::Manual, today, now);
            log_warnings(s, &stored.outcome);
            match stored.result {
                Ok(()) => {
                    gate.done_on = Some(today);
                    gate.retry_after = 0;
                    Ok(stored.outcome)
                }
                Err(err) => {
                    s.log(&format!("cloud_backup: failed trigger={} stage={}", trigger.tag(), err.0));
                    Err(err)
                }
            }
        }
    };
    let outcome = match result {
        Ok(out) if !out.wrote_anything() => CloudResult::NothingDue,
        Ok(out) => {
            let index_of = |kind| {
                out.daily
                    .iter()
                    .chain(out.copies.iter())
                    .find(|slot| slot.kind == kind)
                    .map(|slot| slot.index.to_string())
                    .unwrap_or_else(|| "-".to_string())
            };
            s.log(&format!(
                "cloud_backup: ok trigger={} daily={} weekly={} monthly={} bytes={}",
                trigger.tag(),
                index_of(cloud_backup::Kind::Daily),
                index_of(cloud_backup::Kind::Weekly),
                index_of(cloud_backup::Kind::Monthly),
                out.bytes
            ));
            CloudResult::Written(out)
        }
        Err(err) => {
            // The memory is stored before any box: a run nested in its
            // message loop sees it (and shows no second box).
            match trigger {
                Trigger::Manual => {
                    s.set_gate(gate.clone());
                    s.show_failure(&err, &folder, false);
                }
                Trigger::Auto => {
                    gate.retry_after = now.saturating_add(RETRY_SECS);
                    let show = !gate.warned;
                    gate.warned = true;
                    s.set_gate(gate.clone());
                    if show {
                        s.show_failure(&err, &folder, true);
                    }
                }
            }
            return CloudResult::Failed(err);
        }
    };
    s.set_gate(gate);
    outcome
}

/// The steps of the offer after a password change.
pub(super) trait PurgeSteps {
    fn folder(&self) -> String;
    fn decoy(&self) -> bool;
    /// Files of this note in the folder.
    fn count(&self, dir: &Path) -> usize;
    fn confirm(&mut self, n: usize) -> bool;
    fn purge(&mut self, dir: &Path) -> std::io::Result<PurgeReport>;
    /// The files are gone: the next save writes today's slots again.
    fn forget_done_today(&mut self);
    fn tell_left(&mut self, left: usize, folder: &str);
    fn log(&mut self, line: &str);
}

/// After a password change: the files open with the previous password;
/// offer to delete them (this note's 23 names and their temporary files).
pub(super) fn purge_after_password_change<S: PurgeSteps>(s: &mut S) {
    let folder = s.folder();
    if folder.is_empty() || s.decoy() {
        return;
    }
    let dir = Path::new(&folder);
    let n = s.count(dir);
    if n == 0 {
        return;
    }
    if !s.confirm(n) {
        s.log(&format!("cloud_backup: kept {} after password change reason=user", n));
        return;
    }
    let left = match s.purge(dir) {
        Ok(report) => {
            s.log(&format!("cloud_backup: purge removed={} failed={}", report.removed, report.failed));
            report.failed
        }
        Err(_) => {
            s.log("WARN cloud_backup: purge failed stage=list");
            n
        }
    };
    s.forget_done_today();
    if left > 0 {
        s.tell_left(left, &folder);
    }
}

/// Today on the local clock of the machine (GetLocalTime cannot fail; an
/// impossible date it returned would be refused, never replaced).
fn local_today() -> Option<LocalDate> {
    // SAFETY: GetLocalTime only fills and returns a SYSTEMTIME by value.
    let st = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    LocalDate::new(i32::from(st.wYear), u32::from(st.wMonth), u32::from(st.wDay))
}

/// The local date of a file write time (`SystemTimeToTzSpecificLocalTime`:
/// the current time zone rules; at worst one write early or late around a
/// rule change near midnight). `None` when Windows cannot convert it.
fn local_date_of(t: SystemTime) -> Option<LocalDate> {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    const EPOCH_DIFF_SECS: u64 = 11_644_473_600;
    let secs = t.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    let ticks = secs.checked_add(EPOCH_DIFF_SECS)?.checked_mul(10_000_000)?;
    let ft = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let mut utc = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    // SAFETY: both calls only read and fill the structures passed by pointer.
    unsafe {
        FileTimeToSystemTime(&ft, &mut utc).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).ok()?;
    }
    LocalDate::new(i32::from(local.wYear), u32::from(local.wMonth), u32::from(local.wDay))
}

/// A write time for the window: local clock, or UTC said as such.
fn format_write_time(t: SystemTime) -> String {
    let secs = t.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    match super::helpers::format_unix_local(secs) {
        Ok(local) => local,
        Err(e) => {
            eprintln!("WARN cloud_backup: local time unavailable, UTC shown err={}", e);
            format!("{} UTC", crate::features::snapshots::format_timestamp(secs))
        }
    }
}

/// The text of a failure, translated, with the stage and the folder.
fn failure_text(err: &StoreError, folder: &str, once: bool) -> String {
    let mut text = t("cloud_backup.failed")
        .replace("{stage}", err.0)
        .replace("{msg}", &err.1)
        .replace("{dir}", folder);
    if once {
        text.push_str("\n\n");
        text.push_str(&t("cloud_backup.failed.once"));
    }
    text
}

/// The real steps: this note, its folder, its boxes.
struct FormSteps<'a> {
    form: &'a EditorForm,
}

impl CloudSteps for FormSteps<'_> {
    fn folder(&self) -> String {
        self.form.settings.borrow().cloud_backup_dir.clone()
    }

    fn decoy(&self) -> bool {
        self.form.is_decoy_session()
    }

    fn locked(&self) -> bool {
        *self.form.is_locked.borrow() || save_precondition(&self.form.password.borrow()).is_err()
    }

    fn today(&self) -> Option<LocalDate> {
        local_today()
    }

    fn now(&self) -> u64 {
        crate::features::snapshots::current_timestamp()
    }

    fn store(&mut self, dir: &Path, force: bool, today: LocalDate, now: u64) -> Stored {
        let Some(stem) = cloud_backup::stem_of(&self.form.exe_path) else {
            return Stored {
                outcome: Outcome::default(),
                result: Err(("dir", "the program file has no usable name".to_string())),
            };
        };
        let form = self.form;
        cloud_backup::store(dir, &stem, today, force, &local_date_of, now, |path| {
            let mut snapshot = form.build_current_backup().map_err(|e| {
                eprintln!("WARN cloud_backup: refused stage=read_editor err={:?}", e);
                ("read_editor", e.user_message())
            })?;
            let written = form.write_backup_file(&snapshot, path);
            snapshot.wipe();
            written
        })
    }

    fn gate(&self) -> Gate {
        self.form.cloud_backup_gate.borrow().clone()
    }

    fn set_gate(&mut self, gate: Gate) {
        *self.form.cloud_backup_gate.borrow_mut() = gate;
    }

    fn show_failure(&mut self, err: &StoreError, folder: &str, once: bool) {
        self.form.inform("LockNote", &failure_text(err, folder, once));
    }

    fn log(&mut self, line: &str) {
        crate::features::import_log::note(line);
    }
}

impl PurgeSteps for FormSteps<'_> {
    fn folder(&self) -> String {
        self.form.settings.borrow().cloud_backup_dir.clone()
    }

    fn decoy(&self) -> bool {
        self.form.is_decoy_session()
    }

    fn count(&self, dir: &Path) -> usize {
        match cloud_backup::stem_of(&self.form.exe_path) {
            Some(stem) => cloud_backup::files_of(dir, &stem).len(),
            None => {
                crate::features::import_log::note("WARN cloud_backup: purge not offered reason=no_program_name");
                0
            }
        }
    }

    fn confirm(&mut self, n: usize) -> bool {
        let params = nwg::MessageParams {
            title: "LockNote",
            content: &t("cloud_backup.purge.ask").replace("{n}", &n.to_string()),
            buttons: nwg::MessageButtons::YesNo,
            icons: nwg::MessageIcons::Warning,
        };
        self.form.confirm(&params)
    }

    fn purge(&mut self, dir: &Path) -> std::io::Result<PurgeReport> {
        let stem = cloud_backup::stem_of(&self.form.exe_path)
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "no program name"))?;
        cloud_backup::purge_note(dir, &stem)
    }

    fn forget_done_today(&mut self) {
        self.form.cloud_backup_gate.borrow_mut().done_on = None;
    }

    fn tell_left(&mut self, left: usize, folder: &str) {
        self.form.inform(
            "LockNote",
            &t("cloud_backup.purge.partial").replace("{n}", &left.to_string()).replace("{dir}", folder),
        );
    }

    fn log(&mut self, line: &str) {
        crate::features::import_log::note(line);
    }
}

impl EditorForm {
    /// The open session is the decoy of a duress password: it must never
    /// reach the cloud backup folder (§10g).
    pub(super) fn is_decoy_session(&self) -> bool {
        self.duress_entry() == crate::features::duress::Entry::Hidden
    }

    /// After a successful save (on_save, the close flow): write what is due.
    pub(super) fn cloud_backup_after_save(&self) {
        let _ = run_cloud_backup(&mut FormSteps { form: self }, Trigger::Auto);
    }

    /// After a password change (Security dialog).
    pub(super) fn offer_purge_cloud_backups(&self) {
        purge_after_password_change(&mut FormSteps { form: self });
    }

    /// File > Cloud backup...: the folder, the newest files, Back up now.
    /// The window reopens after each action so it shows the new state.
    /// Disabled in a decoy session (the menu item too, `set_menu_enabled`).
    pub(super) fn on_cloud_backup(&self) {
        use crate::ui::dialogs::cloud_backup_dialog::{CloudAction, CloudBackupDialog, CloudView};

        loop {
            if *self.is_locked.borrow() || self.is_decoy_session() {
                return;
            }
            let folder = self.settings.borrow().cloud_backup_dir.clone();
            let newest = match cloud_backup::stem_of(&self.exe_path) {
                Some(stem) if !folder.is_empty() => cloud_backup::newest(Path::new(&folder), &stem),
                _ => [None; 3],
            };
            let view = CloudView {
                folder: folder.clone(),
                newest: newest.map(|t| t.map(format_write_time)),
            };
            let epoch = self.lock_epoch();
            let action = CloudBackupDialog::show(&view);
            // An answer returning after a curtain went up does nothing (#30).
            if !matches!(action, CloudAction::Close) && !self.still_valid(epoch) {
                eprintln!("INFO cloud_backup: action dropped, the note locked meanwhile");
                return;
            }
            match action {
                CloudAction::Close => return,
                CloudAction::Choose(chosen) => match cloud_backup::check_dir_value(&chosen) {
                    Ok(()) => {
                        self.settings.borrow_mut().cloud_backup_dir = chosen;
                        self.mark_modified();
                        crate::features::import_log::note("cloud_backup: folder set");
                    }
                    Err(refusal) => {
                        use crate::features::cloud_backup::DirRefusal;
                        let key = match refusal {
                            DirRefusal::NotAbsolute => "cloud_backup.refused.not_absolute",
                            DirRefusal::ForbiddenChar => "cloud_backup.refused.forbidden",
                            DirRefusal::NotADirectory => "cloud_backup.refused.not_dir",
                        };
                        self.inform("LockNote", &t(key).replace("{dir}", &chosen));
                    }
                },
                CloudAction::TurnOff => {
                    let params = nwg::MessageParams {
                        title: "LockNote",
                        content: &t("cloud_backup.turn_off.confirm"),
                        buttons: nwg::MessageButtons::YesNo,
                        icons: nwg::MessageIcons::Question,
                    };
                    if self.confirm(&params) {
                        self.settings.borrow_mut().cloud_backup_dir.clear();
                        self.mark_modified();
                        crate::features::import_log::note("cloud_backup: folder cleared by user");
                    }
                }
                CloudAction::BackUpNow => {
                    if let CloudResult::Written(out) = run_cloud_backup(&mut FormSteps { form: self }, Trigger::Manual) {
                        let files = usize::from(out.daily.is_some()) + out.copies.len();
                        self.inform("LockNote", &t("cloud_backup.now.done").replace("{n}", &files.to_string()));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::cloud_backup::{Kind, Slot};

    const NOW: u64 = 1_800_000_000;

    fn day(d: u32) -> LocalDate {
        LocalDate::new(2026, 12, d).unwrap()
    }

    /// A scripted note: the setting, the lock, the clock, the store results.
    struct Fake {
        folder: String,
        decoy: bool,
        locked: bool,
        today: Option<LocalDate>,
        now: u64,
        results: Vec<Stored>,
        gate: Gate,
        stores: Vec<bool>,
        shown: Vec<(String, bool)>,
        gate_at_show: Vec<Gate>,
        logs: Vec<String>,
    }

    fn fake(folder: &str) -> Fake {
        Fake {
            folder: folder.to_string(),
            decoy: false,
            locked: false,
            today: Some(day(9)),
            now: NOW,
            results: Vec::new(),
            gate: Gate::default(),
            stores: Vec::new(),
            shown: Vec::new(),
            gate_at_show: Vec::new(),
            logs: Vec::new(),
        }
    }

    fn written() -> Outcome {
        Outcome {
            daily: Some(Slot { kind: Kind::Daily, index: 3 }),
            copies: vec![Slot { kind: Kind::Monthly, index: 12 }],
            bytes: 4096,
            ..Outcome::default()
        }
    }

    fn ok(outcome: Outcome) -> Stored {
        Stored { outcome, result: Ok(()) }
    }

    fn failed(stage: &'static str) -> Stored {
        Stored { outcome: Outcome::default(), result: Err((stage, "detail".to_string())) }
    }

    impl CloudSteps for Fake {
        fn folder(&self) -> String {
            self.folder.clone()
        }
        fn decoy(&self) -> bool {
            self.decoy
        }
        fn locked(&self) -> bool {
            self.locked
        }
        fn today(&self) -> Option<LocalDate> {
            self.today
        }
        fn now(&self) -> u64 {
            self.now
        }
        fn store(&mut self, _dir: &Path, force: bool, _today: LocalDate, _now: u64) -> Stored {
            self.stores.push(force);
            if self.results.is_empty() { ok(written()) } else { self.results.remove(0) }
        }
        fn gate(&self) -> Gate {
            self.gate.clone()
        }
        fn set_gate(&mut self, gate: Gate) {
            self.gate = gate;
        }
        fn show_failure(&mut self, err: &StoreError, _folder: &str, once: bool) {
            self.shown.push((err.0.to_string(), once));
            self.gate_at_show.push(self.gate.clone());
        }
        fn log(&mut self, line: &str) {
            self.logs.push(line.to_string());
        }
    }

    #[test]
    fn off_checks_nothing_and_writes_nothing() {
        let mut f = fake("");
        f.locked = true;
        assert_eq!(run_cloud_backup(&mut f, Trigger::Auto), CloudResult::Off);
        assert!(f.stores.is_empty() && f.logs.is_empty() && f.shown.is_empty());
    }

    #[test]
    fn a_decoy_session_never_reaches_the_folder_and_logs_nothing() {
        for trigger in [Trigger::Auto, Trigger::Manual] {
            let mut f = fake(r"C:\Sync");
            f.decoy = true;
            assert_eq!(run_cloud_backup(&mut f, trigger), CloudResult::Decoy);
            assert!(f.stores.is_empty() && f.logs.is_empty() && f.shown.is_empty());
        }
    }

    #[test]
    fn an_automatic_backup_writes_what_is_due_and_logs_it() {
        let mut f = fake(r"C:\Sync");
        assert_eq!(run_cloud_backup(&mut f, Trigger::Auto), CloudResult::Written(written()));
        assert_eq!(f.stores, vec![false], "not forced");
        assert_eq!(f.logs, vec!["cloud_backup: ok trigger=auto daily=3 weekly=- monthly=12 bytes=4096"]);
        assert!(f.shown.is_empty());
    }

    #[test]
    fn once_done_today_the_next_saves_do_not_touch_the_folder_until_tomorrow() {
        let mut f = fake(r"C:\Sync");
        run_cloud_backup(&mut f, Trigger::Auto);
        assert_eq!(run_cloud_backup(&mut f, Trigger::Auto), CloudResult::NothingDue);
        assert_eq!(run_cloud_backup(&mut f, Trigger::Auto), CloudResult::NothingDue);
        assert_eq!(f.stores.len(), 1);
        f.today = Some(day(10));
        run_cloud_backup(&mut f, Trigger::Auto);
        assert_eq!(f.stores.len(), 2, "a new day reads the folder again");
    }

    #[test]
    fn nothing_due_is_silent_and_remembered_for_the_day() {
        let mut f = fake(r"C:\Sync");
        f.results = vec![ok(Outcome::default())];
        assert_eq!(run_cloud_backup(&mut f, Trigger::Auto), CloudResult::NothingDue);
        assert!(f.logs.is_empty() && f.shown.is_empty());
        run_cloud_backup(&mut f, Trigger::Auto);
        assert_eq!(f.stores.len(), 1);
    }

    #[test]
    fn another_folder_starts_afresh() {
        let mut f = fake(r"C:\Sync");
        run_cloud_backup(&mut f, Trigger::Auto);
        f.folder = r"D:\Other".to_string();
        run_cloud_backup(&mut f, Trigger::Auto);
        assert_eq!(f.stores.len(), 2);
    }

    #[test]
    fn locked_writes_nothing() {
        let mut f = fake(r"C:\Sync");
        f.locked = true;
        assert_eq!(run_cloud_backup(&mut f, Trigger::Manual), CloudResult::Locked);
        assert!(f.stores.is_empty() && f.shown.is_empty());
        assert_eq!(f.logs, vec!["cloud_backup: failed trigger=manual stage=locked"]);
    }

    #[test]
    fn an_automatic_failure_is_shown_once_and_retried_only_after_the_delay() {
        let mut f = fake(r"C:\Sync");
        f.results = vec![failed("dir"), failed("dir"), failed("dir")];
        assert!(matches!(run_cloud_backup(&mut f, Trigger::Auto), CloudResult::Failed(_)));
        assert_eq!(run_cloud_backup(&mut f, Trigger::Auto), CloudResult::Deferred);
        f.now = NOW + RETRY_SECS - 1;
        assert_eq!(run_cloud_backup(&mut f, Trigger::Auto), CloudResult::Deferred);
        assert_eq!(f.stores.len(), 1, "no folder access while deferred");
        f.now = NOW + RETRY_SECS;
        assert!(matches!(run_cloud_backup(&mut f, Trigger::Auto), CloudResult::Failed(_)));
        assert_eq!(f.stores.len(), 2);
        assert_eq!(f.shown, vec![("dir".to_string(), true)], "shown once a session");
        assert_eq!(f.logs, vec!["cloud_backup: failed trigger=auto stage=dir"; 2]);
    }

    #[test]
    fn a_clock_moved_back_does_not_hold_the_retry() {
        let mut f = fake(r"C:\Sync");
        f.results = vec![failed("dir")];
        run_cloud_backup(&mut f, Trigger::Auto);
        f.now = NOW - 24 * 3600;
        assert!(matches!(run_cloud_backup(&mut f, Trigger::Auto), CloudResult::Written(_)));
    }

    /// A run nested in the failure box's message loop must see the delay
    /// and the "already shown" mark: they are stored before the box.
    #[test]
    fn the_memory_is_stored_before_the_failure_box() {
        let mut f = fake(r"C:\Sync");
        f.results = vec![failed("dir")];
        run_cloud_backup(&mut f, Trigger::Auto);
        assert_eq!(f.gate_at_show.len(), 1);
        assert!(f.gate_at_show[0].warned);
        assert_eq!(f.gate_at_show[0].retry_after, NOW + RETRY_SECS);
    }

    #[test]
    fn a_success_after_a_failure_clears_the_delay() {
        let mut f = fake(r"C:\Sync");
        f.results = vec![failed("copy")];
        run_cloud_backup(&mut f, Trigger::Auto);
        f.now = NOW + RETRY_SECS;
        assert!(matches!(run_cloud_backup(&mut f, Trigger::Auto), CloudResult::Written(_)));
        assert_eq!(f.gate.retry_after, 0);
    }

    #[test]
    fn a_manual_backup_ignores_the_delay_and_always_shows_its_failure() {
        let mut f = fake(r"C:\Sync");
        f.results = vec![failed("verify"), failed("verify"), failed("verify")];
        run_cloud_backup(&mut f, Trigger::Auto);
        run_cloud_backup(&mut f, Trigger::Manual);
        run_cloud_backup(&mut f, Trigger::Manual);
        assert_eq!(f.stores, vec![false, true, true]);
        assert_eq!(
            f.shown,
            vec![("verify".to_string(), true), ("verify".to_string(), false), ("verify".to_string(), false)]
        );
    }

    #[test]
    fn back_up_now_forces_the_daily_slot_even_when_done_today() {
        let mut f = fake(r"C:\Sync");
        run_cloud_backup(&mut f, Trigger::Auto);
        run_cloud_backup(&mut f, Trigger::Manual);
        assert_eq!(f.stores, vec![false, true]);
        assert!(f.logs[1].starts_with("cloud_backup: ok trigger=manual "), "{:?}", f.logs);
    }

    #[test]
    fn an_impossible_local_date_is_a_clock_failure() {
        let mut f = fake(r"C:\Sync");
        f.today = None;
        assert!(matches!(run_cloud_backup(&mut f, Trigger::Auto), CloudResult::Failed(("clock", _))));
        assert!(f.stores.is_empty());
        assert_eq!(f.shown, vec![("clock".to_string(), true)]);
    }

    #[test]
    fn warnings_are_logged_also_when_the_store_fails() {
        let mut f = fake(r"C:\Sync");
        let outcome = Outcome { future: 1, unreadable: 2, stale_failed: 1, tmp_unreadable: 1, ..Outcome::default() };
        f.results = vec![Stored { outcome, result: Err(("write", "x".to_string())) }];
        run_cloud_backup(&mut f, Trigger::Auto);
        for line in [
            "WARN cloud_backup: slot dated in the future count=1",
            "WARN cloud_backup: slot write time unreadable count=2",
            "WARN cloud_backup: stale temporary files left count=1",
            "WARN cloud_backup: temporary file write time unreadable count=1",
            "cloud_backup: failed trigger=auto stage=write",
        ] {
            assert!(f.logs.contains(&line.to_string()), "{line}: {:?}", f.logs);
        }
    }

    #[test]
    fn a_failure_text_names_the_stage_the_folder_and_says_once() {
        let text = failure_text(&("copy", "denied".to_string()), r"C:\Sync", true);
        assert!(text.contains("copy") && text.contains("denied") && text.contains(r"C:\Sync"), "{text}");
        assert!(text.ends_with(&t("cloud_backup.failed.once")));
        assert!(!failure_text(&("copy", "x".to_string()), "d", false).contains(&t("cloud_backup.failed.once")));
    }

    #[test]
    fn the_local_date_of_now_is_today() {
        // Both read the Windows local clock; a midnight between the two
        // calls is the only way they differ.
        let a = local_today().expect("today");
        let b = local_date_of(SystemTime::now()).expect("now");
        let c = local_today().expect("today");
        assert!(b == a || b == c, "{a:?} {b:?} {c:?}");
    }

    // --- Password change ---------------------------------------------------

    struct PurgeFake {
        folder: String,
        decoy: bool,
        count: usize,
        answer: bool,
        result: Option<PurgeReport>,
        purged: usize,
        forgot: bool,
        left: Vec<usize>,
        logs: Vec<String>,
    }

    impl PurgeSteps for PurgeFake {
        fn folder(&self) -> String {
            self.folder.clone()
        }
        fn decoy(&self) -> bool {
            self.decoy
        }
        fn count(&self, _dir: &Path) -> usize {
            self.count
        }
        fn confirm(&mut self, n: usize) -> bool {
            assert_eq!(n, self.count);
            self.answer
        }
        fn purge(&mut self, _dir: &Path) -> std::io::Result<PurgeReport> {
            self.purged += 1;
            self.result.ok_or_else(|| std::io::Error::other("list"))
        }
        fn forget_done_today(&mut self) {
            self.forgot = true;
        }
        fn tell_left(&mut self, left: usize, _folder: &str) {
            self.left.push(left);
        }
        fn log(&mut self, line: &str) {
            self.logs.push(line.to_string());
        }
    }

    fn purge_fake(folder: &str, count: usize, answer: bool) -> PurgeFake {
        PurgeFake {
            folder: folder.to_string(),
            decoy: false,
            count,
            answer,
            result: Some(PurgeReport { removed: count, failed: 0 }),
            purged: 0,
            forgot: false,
            left: Vec::new(),
            logs: Vec::new(),
        }
    }

    #[test]
    fn no_folder_no_file_or_a_decoy_asks_nothing() {
        let mut f = purge_fake("", 5, true);
        purge_after_password_change(&mut f);
        let mut g = purge_fake(r"C:\Sync", 0, true);
        purge_after_password_change(&mut g);
        let mut h = purge_fake(r"C:\Sync", 23, true);
        h.decoy = true;
        purge_after_password_change(&mut h);
        assert_eq!((f.purged, g.purged, h.purged), (0, 0, 0));
        assert!(f.logs.is_empty() && g.logs.is_empty() && h.logs.is_empty());
    }

    #[test]
    fn yes_deletes_the_files_of_this_note_and_forgets_today() {
        let mut f = purge_fake(r"C:\Sync", 23, true);
        purge_after_password_change(&mut f);
        assert_eq!(f.purged, 1);
        assert!(f.forgot, "the next save writes again");
        assert_eq!(f.logs, vec!["cloud_backup: purge removed=23 failed=0"]);
        assert!(f.left.is_empty());
    }

    #[test]
    fn no_keeps_them_and_says_so_in_the_log() {
        let mut f = purge_fake(r"C:\Sync", 4, false);
        purge_after_password_change(&mut f);
        assert_eq!(f.purged, 0);
        assert!(!f.forgot);
        assert_eq!(f.logs, vec!["cloud_backup: kept 4 after password change reason=user"]);
    }

    #[test]
    fn files_left_are_told_to_the_user() {
        let mut f = purge_fake(r"C:\Sync", 5, true);
        f.result = Some(PurgeReport { removed: 3, failed: 2 });
        purge_after_password_change(&mut f);
        assert_eq!(f.left, vec![2]);
        let mut g = purge_fake(r"C:\Sync", 5, true);
        g.result = None;
        purge_after_password_change(&mut g);
        assert_eq!(g.left, vec![5]);
        assert_eq!(g.logs, vec!["WARN cloud_backup: purge failed stage=list"]);
    }

    /// The hooks of §10g are wired where the spec says, and nowhere else.
    #[test]
    fn the_automatic_backup_follows_on_save_and_the_close_save_only() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("ui").join("editor");
        let file_ops = crate::read_source(dir.join("file_ops.rs"));
        let on_save = &file_ops[file_ops.find("pub(super) fn on_save(&self)").unwrap()..file_ops.find("pub(super) fn save_note(&self)").unwrap()];
        assert!(on_save.contains("self.cloud_backup_after_save();"), "on_save");
        let save_note = &file_ops[file_ops.find("pub(super) fn save_note(&self)").unwrap()..];
        let save_note = &save_note[..save_note.find("\n    }\n").unwrap()];
        assert!(!save_note.contains("cloud_backup"), "not in save_note: the lock and the end of the session use it");
        let close = crate::read_source(dir.join("close_flow.rs"));
        assert!(close.contains("self.form.cloud_backup_after_save();"), "close flow");
        for file in ["end_session.rs", "modal_guard.rs", "lock_flow.rs", "lock_ops.rs"] {
            let src = crate::read_source(dir.join(file));
            assert!(!src.contains("cloud_backup_after_save"), "never from {file}: the lock and the session end save without it");
        }
        let duress = crate::read_source(dir.join("duress_ops.rs"));
        assert!(duress.contains("self.form.offer_purge_cloud_backups();"), "password change");
    }
}
