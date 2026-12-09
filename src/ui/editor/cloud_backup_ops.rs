// Cloud backup folder (docs/SPEC.md §10g): the glue between a save and
// `features::cloud_backup`, the File > Cloud backup... window, and the offer
// to delete the files after a password change.
// Part of the EditorForm implementation.
//
// The flows are written against small step traits so their sequences are
// tested with a fake (`run_cloud_backup`, `poll`, `purge_after_password_change`);
// `EditorForm` implements the steps with the real note, files and boxes.
//
// An automatic backup after a save is encrypted on a worker thread (two
// Argon2 derivations, about a third of a second, plus the folder's disk or
// share): the snapshot and a copy of the password are taken on the UI
// thread, the thread writes and rotates, and its result is reported by the
// 200 ms tick (`poll_cloud_backup`) or by the next flow that needs it. Back
// up now and the close run in place (the close waits for a running one).
//
// A decoy session (duress password) never reaches the folder: the names do
// not depend on the password, so a decoy could overwrite or delete the real
// notes' backups. Nothing is logged about it (`import.log` is in clear).
//
// Logs in `import.log`, never a path nor content: `cloud_backup: ok …`,
// `cloud_backup: failed trigger= stage=`, warnings, purge counts.

#[allow(unused_imports)]
use super::*;

use crate::features::cloud_backup::{self, LocalDate, Outcome, Prefs, PurgeReport, Stamp, StoreError, Stored};
use std::path::Path;

/// After an automatic failure, the next automatic try waits this long (a
/// folder on a lost network drive blocks until the share times out).
pub(super) const RETRY_SECS: u64 = 3600;

/// What started a cloud backup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Trigger {
    /// After a save: only when due, on a worker thread, failures shown once
    /// a session.
    Auto,
    /// The close flow's save: like `Auto`, in place (the program ends next),
    /// after waiting for a running backup.
    Closing,
    /// Back up now: always written, in place, every failure shown.
    Manual,
}

impl Trigger {
    fn tag(self) -> &'static str {
        match self {
            Trigger::Auto => "auto",
            Trigger::Closing => "close",
            Trigger::Manual => "manual",
        }
    }
}

/// Session memory of the automatic backup (never saved).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Gate {
    /// The folder this memory is about: another folder starts afresh.
    folder: String,
    /// The newest backup known in the folder: while it is more recent than
    /// the interval, a save does not read the folder.
    newest: Option<Stamp>,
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
    /// The newest backup is more recent than the interval.
    NothingDue,
    /// Automatic try held back after a recent failure.
    Deferred,
    /// A backup is already running on the worker thread.
    Busy,
    /// Handed to the worker thread; reported when it ends.
    Started,
    Written(Outcome),
    /// Not written; the failure was shown or logged per the trigger.
    Failed(StoreError),
}

/// How `start` went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Started {
    /// Running on the worker thread.
    Spawned,
    /// Done in place (or refused before any write).
    Done(Stored),
}

/// The steps of a cloud backup, real or fake.
pub(super) trait CloudSteps {
    /// The folder setting (empty = off).
    fn folder(&self) -> String;
    fn prefs(&self) -> Prefs;
    /// The open session is a decoy (duress password).
    fn decoy(&self) -> bool;
    fn locked(&self) -> bool;
    /// Now on the local clock; `None` when Windows gives an impossible time.
    fn now_local(&self) -> Option<Stamp>;
    /// Now, unix seconds.
    fn now_unix(&self) -> u64;
    /// A backup was handed to the worker thread and not yet reported.
    fn running(&self) -> bool;
    /// The result of the worker thread once it ended (`wait`: wait for it).
    fn take_finished(&mut self, wait: bool) -> Option<Stored>;
    /// Take the snapshot and write the backup of `now` (`only_if_due`: only
    /// when the folder's newest backup is older than the interval, checked
    /// where the write runs): on the worker thread when `background`, else
    /// in place.
    fn start(&mut self, dir: &Path, now: Stamp, now_unix: u64, background: bool, only_if_due: bool) -> Started;
    fn gate(&self) -> Gate;
    fn set_gate(&mut self, gate: Gate);
    fn show_failure(&mut self, err: &StoreError, folder: &str, once: bool);
    fn log(&mut self, line: &str);
}

fn log_warnings<S: CloudSteps>(s: &mut S, out: &Outcome) {
    for (count, what) in [
        (out.future, "backup dated in the future"),
        (out.remove_failed, "old backups not deleted"),
        (out.stale_failed, "stale temporary files left"),
        (out.tmp_unreadable, "temporary file write time unreadable"),
    ] {
        if count > 0 {
            s.log(&format!("WARN cloud_backup: {} count={}", what, count));
        }
    }
}

/// A failure: logged, remembered, shown per the trigger. The memory is
/// stored before any box: a run nested in its message loop sees it.
fn fail<S: CloudSteps>(s: &mut S, mut gate: Gate, err: StoreError, trigger: Trigger) -> CloudResult {
    s.log(&format!("cloud_backup: failed trigger={} stage={}", trigger.tag(), err.0));
    let folder = gate.folder.clone();
    match trigger {
        Trigger::Manual => {
            s.set_gate(gate);
            s.show_failure(&err, &folder, false);
        }
        Trigger::Auto | Trigger::Closing => {
            gate.retry_after = s.now_unix().saturating_add(RETRY_SECS);
            let show = !gate.warned;
            gate.warned = true;
            s.set_gate(gate);
            if show {
                s.show_failure(&err, &folder, true);
            }
        }
    }
    CloudResult::Failed(err)
}

/// Report the end of a backup (in place or from the worker thread).
fn absorb<S: CloudSteps>(s: &mut S, stored: Stored, trigger: Trigger) -> CloudResult {
    log_warnings(s, &stored.outcome);
    let mut gate = s.gate();
    match stored.result {
        Ok(()) if stored.outcome.written.is_none() => {
            // Not due: the folder holds a recent backup (found by the write).
            gate.newest = stored.outcome.newest;
            gate.retry_after = 0;
            s.set_gate(gate);
            CloudResult::NothingDue
        }
        Ok(()) => {
            let out = stored.outcome;
            gate.newest = out.newest;
            gate.retry_after = 0;
            s.set_gate(gate);
            s.log(&format!(
                "cloud_backup: ok trigger={} bytes={} kept={} removed={}",
                trigger.tag(),
                out.bytes,
                out.kept,
                out.removed
            ));
            CloudResult::Written(out)
        }
        Err(err) => fail(s, gate, err, trigger),
    }
}

/// The end of the program: wait for a running backup and log how it ended
/// (the window is gone: no box, no memory to keep).
pub(super) fn finish_at_exit<S: CloudSteps>(s: &mut S) {
    let Some(stored) = s.take_finished(true) else { return };
    if s.decoy() {
        // Started in the real session, ended in a decoy: nothing logged.
        return;
    }
    log_warnings(s, &stored.outcome);
    match stored.result {
        Ok(()) => s.log(&format!(
            "cloud_backup: ok trigger=auto bytes={} kept={} removed={}",
            stored.outcome.bytes, stored.outcome.kept, stored.outcome.removed
        )),
        Err(err) => s.log(&format!("cloud_backup: failed trigger=auto stage={}", err.0)),
    }
}

/// The 200 ms tick: report a backup the worker thread finished.
pub(super) fn poll<S: CloudSteps>(s: &mut S) -> Option<CloudResult> {
    let stored = s.take_finished(false)?;
    if s.decoy() {
        // A backup of the real session that ended after a lock and an unlock
        // with the duress password: dropped, nothing shown nor logged (its
        // failure box would show the real folder).
        return Some(CloudResult::Decoy);
    }
    Some(absorb(s, stored, Trigger::Auto))
}

/// One cloud backup: see §10g *When a backup is written* and *Failures*.
pub(super) fn run_cloud_backup<S: CloudSteps>(s: &mut S, trigger: Trigger) -> CloudResult {
    // A backup of the worker thread is reported first; the close and Back up
    // now wait for a running one (the close would cut it, and Back up now
    // must not run two at once). In a decoy session it is dropped unseen.
    if let Some(stored) = s.take_finished(trigger != Trigger::Auto) {
        if !s.decoy() {
            absorb(s, stored, Trigger::Auto);
        }
    }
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
    if s.running() {
        return CloudResult::Busy;
    }
    let mut gate = s.gate();
    if gate.folder != folder {
        gate = Gate { folder: folder.clone(), warned: gate.warned, ..Gate::default() };
    }
    let now_unix = s.now_unix();
    let Some(now) = s.now_local() else {
        return fail(s, gate, ("clock", "the local time is invalid".to_string()), trigger);
    };
    let dir = Path::new(&folder);
    if trigger != Trigger::Manual {
        // A delay longer than RETRY_SECS means the clock went back: not held.
        if now_unix < gate.retry_after && gate.retry_after - now_unix <= RETRY_SECS {
            s.set_gate(gate);
            return CloudResult::Deferred;
        }
        // The memory only: the folder is read where the write runs (on the
        // worker thread for a save), never on the UI thread for a save.
        let interval = s.prefs().interval_min;
        if gate.newest.is_some_and(|n| n <= now && !cloud_backup::due(Some(n), now, interval).is_due()) {
            s.set_gate(gate);
            return CloudResult::NothingDue;
        }
    }
    s.set_gate(gate);
    match s.start(dir, now, now_unix, trigger == Trigger::Auto, trigger != Trigger::Manual) {
        Started::Spawned => CloudResult::Started,
        Started::Done(stored) => absorb(s, stored, trigger),
    }
}

/// The steps of the offer after a password change.
pub(super) trait PurgeSteps {
    fn folder(&self) -> String;
    fn decoy(&self) -> bool;
    /// Wait for a running backup and report it: it may still be writing a
    /// file that opens with the previous password.
    fn settle(&mut self);
    /// Files of this note in the folder (backups and 2.6.0 files).
    fn count(&self, dir: &Path) -> usize;
    fn confirm(&mut self, n: usize) -> bool;
    fn purge(&mut self, dir: &Path) -> std::io::Result<PurgeReport>;
    /// The files are gone: the next save writes a backup again.
    fn forget_newest(&mut self);
    fn tell_left(&mut self, left: usize, folder: &str);
    fn log(&mut self, line: &str);
}

/// After a password change: the files open with the previous password;
/// offer to delete them (this note's backups, 2.6.0 files, temporary files).
pub(super) fn purge_after_password_change<S: PurgeSteps>(s: &mut S) {
    let folder = s.folder();
    if folder.is_empty() || s.decoy() {
        return;
    }
    s.settle();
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
    s.forget_newest();
    if left > 0 {
        s.tell_left(left, &folder);
    }
}

/// Why the settings typed in the window are refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PrefsRefusal {
    Interval,
    Keep,
    Daily,
}

/// The settings typed in the window: whole numbers in their range, else
/// refused (never brought back silently: the user sees what is kept).
pub(super) fn parse_prefs(interval: &str, keep: &str, daily: &str) -> Result<Prefs, PrefsRefusal> {
    use cloud_backup::{DAILY_MAX_DAYS, INTERVAL_MAX_MIN, KEEP_MAX, KEEP_MIN};
    let num = |text: &str, min: u32, max: u32| text.trim().parse::<u32>().ok().filter(|v| (min..=max).contains(v));
    Ok(Prefs {
        interval_min: num(interval, 0, INTERVAL_MAX_MIN).ok_or(PrefsRefusal::Interval)?,
        keep: num(keep, KEEP_MIN, KEEP_MAX).ok_or(PrefsRefusal::Keep)?,
        daily_days: num(daily, 0, DAILY_MAX_DAYS).ok_or(PrefsRefusal::Daily)?,
    })
}

/// Now on the local clock of the machine (GetLocalTime cannot fail; an
/// impossible time it returned would be refused, never replaced).
fn local_now() -> Option<Stamp> {
    // SAFETY: GetLocalTime only fills and returns a SYSTEMTIME by value.
    let st = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    let date = LocalDate::new(i32::from(st.wYear), u32::from(st.wMonth), u32::from(st.wDay))?;
    Stamp::new(date, u32::from(st.wHour), u32::from(st.wMinute), u32::from(st.wSecond))
}

/// A backup time for the window: `2026-12-09 14:32:05`, local clock.
pub(super) fn format_stamp(s: Stamp) -> String {
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        s.date.year, s.date.month, s.date.day, s.hour, s.minute, s.second
    )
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

fn no_program_name() -> StoreError {
    ("dir", "the program file has no usable name".to_string())
}

impl CloudSteps for FormSteps<'_> {
    fn folder(&self) -> String {
        self.form.settings.borrow().cloud_backup_dir.clone()
    }

    fn prefs(&self) -> Prefs {
        self.form.settings.borrow().cloud_backup
    }

    fn decoy(&self) -> bool {
        self.form.is_decoy_session()
    }

    fn locked(&self) -> bool {
        *self.form.is_locked.borrow() || save_precondition(&self.form.password.borrow()).is_err()
    }

    fn now_local(&self) -> Option<Stamp> {
        local_now()
    }

    fn now_unix(&self) -> u64 {
        crate::features::snapshots::current_timestamp()
    }

    fn running(&self) -> bool {
        // Held until taken: a job that ended but was not reported yet still
        // counts, so `start` never replaces it and loses its result.
        self.form.cloud_backup_job.borrow().is_some()
    }

    fn take_finished(&mut self, wait: bool) -> Option<Stored> {
        let mut job = self.form.cloud_backup_job.borrow_mut();
        if !job.as_ref().is_some_and(|h| wait || h.is_finished()) {
            return None;
        }
        let handle = job.take()?;
        drop(job);
        Some(handle.join().unwrap_or_else(|_| Stored {
            outcome: Outcome::default(),
            result: Err(("thread", "the backup thread stopped unexpectedly".to_string())),
        }))
    }

    fn start(&mut self, dir: &Path, now: Stamp, now_unix: u64, background: bool, only_if_due: bool) -> Started {
        let refused = |err: StoreError| Started::Done(Stored { outcome: Outcome::default(), result: Err(err) });
        let Some(stem) = cloud_backup::stem_of(&self.form.exe_path) else {
            return refused(no_program_name());
        };
        // Wiped when dropped: after the write, and also when the thread
        // cannot start or panics.
        struct Wiped(crate::features::backup::Backup);
        impl Drop for Wiped {
            fn drop(&mut self) {
                self.0.wipe();
            }
        }
        let snapshot = match self.form.build_current_backup() {
            Ok(snapshot) => Wiped(snapshot),
            Err(e) => {
                eprintln!("WARN cloud_backup: refused stage=read_editor err={:?}", e);
                return refused(("read_editor", e.user_message()));
            }
        };
        // A copy for the thread, wiped with it; the note's own borrow ends here.
        let password = Zeroizing::new(self.form.password.borrow().as_str().to_owned());
        let prefs = self.prefs();
        let dir = dir.to_path_buf();
        let job = move || {
            let stored = cloud_backup::store(&dir, &stem, now, now_unix, &prefs, only_if_due, |path| {
                crate::features::backup::write_file(&snapshot.0, &password, crate::features::backup::DEFAULT_KDF, path)
            });
            drop(snapshot);
            stored
        };
        if !background {
            return Started::Done(job());
        }
        match std::thread::Builder::new().name("cloud-backup".into()).spawn(job) {
            Ok(handle) => {
                *self.form.cloud_backup_job.borrow_mut() = Some(handle);
                Started::Spawned
            }
            Err(e) => refused(("thread", e.to_string())),
        }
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

    fn settle(&mut self) {
        if let Some(stored) = CloudSteps::take_finished(self, true) {
            absorb(self, stored, Trigger::Auto);
        }
    }

    fn count(&self, dir: &Path) -> usize {
        let Some(stem) = cloud_backup::stem_of(&self.form.exe_path) else {
            crate::features::import_log::note("WARN cloud_backup: purge not offered reason=no_program_name");
            return 0;
        };
        match cloud_backup::count_note(dir, &stem) {
            Ok(n) => n,
            Err(_) => {
                crate::features::import_log::note("WARN cloud_backup: purge not offered reason=list");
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

    fn forget_newest(&mut self) {
        self.form.cloud_backup_gate.borrow_mut().newest = None;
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

    /// After a successful save (on_save): a backup when due, on the worker
    /// thread.
    pub(super) fn cloud_backup_after_save(&self) {
        let _ = run_cloud_backup(&mut FormSteps { form: self }, Trigger::Auto);
    }

    /// The close flow's save: a backup when due, in place, after waiting for
    /// a running one (the program ends next).
    pub(super) fn cloud_backup_on_close(&self) {
        let _ = run_cloud_backup(&mut FormSteps { form: self }, Trigger::Closing);
    }

    /// The 200 ms tick: report a backup the worker thread finished, once no
    /// dialog is open and the note is not locked (the failure box needs both).
    pub(super) fn poll_cloud_backup(&self) {
        if self.cloud_backup_job.borrow().is_none() || self.modal_open() || *self.is_locked.borrow() {
            return;
        }
        let _ = poll(&mut FormSteps { form: self });
    }

    /// After the message loop: a running backup ends before the program.
    pub(super) fn finish_cloud_backup(&self) {
        finish_at_exit(&mut FormSteps { form: self });
    }

    /// After a password change (Security dialog).
    pub(super) fn offer_purge_cloud_backups(&self) {
        purge_after_password_change(&mut FormSteps { form: self });
    }

    /// File > Cloud backup...: the folder, the settings, the state, Back up
    /// now. The window reopens after each action so it shows the new state.
    /// Disabled in a decoy session (the menu item too, `set_menu_enabled`).
    pub(super) fn on_cloud_backup(&self) {
        use crate::ui::dialogs::cloud_backup_dialog::{CloudAction, CloudBackupDialog, CloudView};

        loop {
            if *self.is_locked.borrow() || self.is_decoy_session() {
                return;
            }
            let _ = poll(&mut FormSteps { form: self });
            let folder = self.settings.borrow().cloud_backup_dir.clone();
            let prefs = self.settings.borrow().cloud_backup;
            let stem = cloud_backup::stem_of(&self.exe_path);
            let listing = match (&stem, folder.is_empty()) {
                (_, true) => Ok(Default::default()),
                (Some(stem), false) => cloud_backup::list(Path::new(&folder), stem),
                (None, false) => Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, no_program_name().1)),
            };
            // The example name only: the real names need the program's.
            let stem = stem.unwrap_or_else(|| "LockNote".to_string());
            let view = CloudView {
                folder: folder.clone(),
                prefs,
                example: cloud_backup::file_name(&stem, local_now().unwrap_or(Stamp {
                    date: LocalDate { year: 2026, month: 12, day: 9 },
                    hour: 14,
                    minute: 32,
                    second: 5,
                })),
                state: match &listing {
                    Ok(l) => Ok((l.backups.len(), l.total_bytes(), l.stamps().last().copied().map(format_stamp))),
                    Err(e) => Err(e.to_string()),
                },
                legacy: listing.as_ref().map(|l| l.legacy.len()).unwrap_or(0),
                running: self.cloud_backup_job.borrow().is_some(),
            };
            let epoch = self.lock_epoch();
            let (action, typed) = CloudBackupDialog::show(&view);
            // An answer returning after a curtain went up does nothing (#30).
            if !self.still_valid(epoch) {
                eprintln!("INFO cloud_backup: action dropped, the note locked meanwhile");
                return;
            }
            // The settings typed are taken first, whatever the button.
            match parse_prefs(&typed.interval, &typed.keep, &typed.daily) {
                Ok(new) if new != prefs => {
                    self.settings.borrow_mut().cloud_backup = new;
                    self.mark_modified();
                    crate::features::import_log::note(&format!(
                        "cloud_backup: settings interval_min={} keep={} daily_days={}",
                        new.interval_min, new.keep, new.daily_days
                    ));
                }
                Ok(_) => {}
                Err(refusal) => {
                    use crate::features::cloud_backup::{DAILY_MAX_DAYS, INTERVAL_MAX_MIN, KEEP_MAX, KEEP_MIN};
                    let text = match refusal {
                        PrefsRefusal::Interval => t("cloud_backup.refused.interval").replace("{max}", &INTERVAL_MAX_MIN.to_string()),
                        PrefsRefusal::Keep => t("cloud_backup.refused.keep")
                            .replace("{min}", &KEEP_MIN.to_string())
                            .replace("{max}", &KEEP_MAX.to_string()),
                        PrefsRefusal::Daily => t("cloud_backup.refused.daily").replace("{max}", &DAILY_MAX_DAYS.to_string()),
                    };
                    self.inform("LockNote", &text);
                    continue;
                }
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
                        let name = out.written.map(|s| cloud_backup::file_name(&stem, s)).unwrap_or_default();
                        self.inform(
                            "LockNote",
                            &t("cloud_backup.now.done")
                                .replace("{name}", &name)
                                .replace("{removed}", &out.removed.to_string()),
                        );
                    }
                }
                CloudAction::CleanLegacy => {
                    let report = cloud_backup::purge_legacy(Path::new(&folder), &stem);
                    match report {
                        Ok(r) => {
                            crate::features::import_log::note(&format!(
                                "cloud_backup: legacy cleanup removed={} failed={}",
                                r.removed, r.failed
                            ));
                            if r.failed > 0 {
                                self.inform(
                                    "LockNote",
                                    &t("cloud_backup.purge.partial")
                                        .replace("{n}", &r.failed.to_string())
                                        .replace("{dir}", &folder),
                                );
                            }
                        }
                        Err(e) => {
                            crate::features::import_log::note("WARN cloud_backup: legacy cleanup failed stage=list");
                            self.inform(
                                "LockNote",
                                &failure_text(&("list", e.to_string()), &folder, false),
                            );
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;

    fn at(h: u32, m: u32, s: u32) -> Stamp {
        Stamp::new(LocalDate::new(2026, 12, 9).unwrap(), h, m, s).unwrap()
    }

    /// A scripted note: the setting, the lock, the clock, the worker thread
    /// and the results of the writes.
    struct Fake {
        folder: String,
        prefs: Prefs,
        decoy: bool,
        locked: bool,
        now: Option<Stamp>,
        now_unix: u64,
        /// A backup handed to the worker thread, not yet ended.
        running: bool,
        /// The worker thread ended with this, not yet taken.
        finished: Option<Stored>,
        waited: Vec<bool>,
        results: Vec<Stored>,
        /// (time, on the worker thread, only if due)
        starts: Vec<(Stamp, bool, bool)>,
        gate: Gate,
        shown: Vec<(String, bool)>,
        gate_at_show: Vec<Gate>,
        logs: Vec<String>,
    }

    fn fake(folder: &str) -> Fake {
        Fake {
            folder: folder.to_string(),
            prefs: Prefs::default(),
            decoy: false,
            locked: false,
            now: Some(at(14, 30, 0)),
            now_unix: NOW,
            running: false,
            finished: None,
            waited: Vec::new(),
            results: Vec::new(),
            starts: Vec::new(),
            gate: Gate::default(),
            shown: Vec::new(),
            gate_at_show: Vec::new(),
            logs: Vec::new(),
        }
    }

    fn written(s: Stamp) -> Stored {
        Stored {
            outcome: Outcome { written: Some(s), newest: Some(s), bytes: 4096, kept: 15, removed: 1, ..Outcome::default() },
            result: Ok(()),
        }
    }

    fn not_due(newest: Stamp) -> Stored {
        Stored { outcome: Outcome { newest: Some(newest), ..Outcome::default() }, result: Ok(()) }
    }

    fn failed(stage: &'static str) -> Stored {
        Stored { outcome: Outcome::default(), result: Err((stage, "detail".to_string())) }
    }

    impl CloudSteps for Fake {
        fn folder(&self) -> String {
            self.folder.clone()
        }
        fn prefs(&self) -> Prefs {
            self.prefs
        }
        fn decoy(&self) -> bool {
            self.decoy
        }
        fn locked(&self) -> bool {
            self.locked
        }
        fn now_local(&self) -> Option<Stamp> {
            self.now
        }
        fn now_unix(&self) -> u64 {
            self.now_unix
        }
        fn running(&self) -> bool {
            // As the real one: held until taken, ended or not.
            self.running || self.finished.is_some()
        }
        fn take_finished(&mut self, wait: bool) -> Option<Stored> {
            self.waited.push(wait);
            if self.running && wait {
                // Waiting lets the running backup end.
                self.running = false;
                return Some(self.finished.take().unwrap_or_else(|| written(at(14, 0, 0))));
            }
            if self.running {
                return None;
            }
            self.finished.take()
        }
        fn start(&mut self, _dir: &Path, now: Stamp, _now_unix: u64, background: bool, only_if_due: bool) -> Started {
            self.starts.push((now, background, only_if_due));
            if background {
                self.running = true;
                return Started::Spawned;
            }
            Started::Done(if self.results.is_empty() { written(now) } else { self.results.remove(0) })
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

    /// The worker thread ends with `stored`.
    fn end(f: &mut Fake, stored: Stored) {
        f.running = false;
        f.finished = Some(stored);
    }

    #[test]
    fn off_checks_nothing_and_writes_nothing() {
        let mut f = fake("");
        f.locked = true;
        assert_eq!(run_cloud_backup(&mut f, Trigger::Auto), CloudResult::Off);
        assert!(f.starts.is_empty() && f.logs.is_empty() && f.shown.is_empty());
    }

    #[test]
    fn a_decoy_session_never_reaches_the_folder_and_logs_nothing() {
        for trigger in [Trigger::Auto, Trigger::Closing, Trigger::Manual] {
            let mut f = fake(r"C:\Sync");
            f.decoy = true;
            assert_eq!(run_cloud_backup(&mut f, trigger), CloudResult::Decoy);
            assert!(f.starts.is_empty() && f.logs.is_empty() && f.shown.is_empty());
        }
    }

    /// A backup of the real session still running at a lock, ended after an
    /// unlock with the duress password: never shown nor logged (its failure
    /// box would name the real folder), by the tick, a flow or the exit.
    #[test]
    fn a_real_backup_that_ends_in_a_decoy_session_is_dropped_unseen() {
        for how in 0..3 {
            let mut f = fake(r"C:\Sync");
            run_cloud_backup(&mut f, Trigger::Auto);
            end(&mut f, failed("dir"));
            f.decoy = true;
            match how {
                0 => assert_eq!(poll(&mut f), Some(CloudResult::Decoy)),
                1 => assert_eq!(run_cloud_backup(&mut f, Trigger::Manual), CloudResult::Decoy),
                _ => finish_at_exit(&mut f),
            }
            assert!(f.shown.is_empty() && f.logs.is_empty(), "case {how}: {:?} {:?}", f.shown, f.logs);
            assert!(f.finished.is_none(), "taken, so not reported later either");
        }
    }

    #[test]
    fn a_save_with_no_known_backup_starts_one_on_the_worker_thread() {
        let mut f = fake(r"C:\Sync");
        assert_eq!(run_cloud_backup(&mut f, Trigger::Auto), CloudResult::Started);
        assert_eq!(f.starts, vec![(at(14, 30, 0), true, true)], "the due check runs on the thread");
        assert!(f.logs.is_empty(), "reported when the thread ends");
    }

    #[test]
    fn the_end_of_the_worker_thread_is_reported_by_the_tick() {
        let mut f = fake(r"C:\Sync");
        run_cloud_backup(&mut f, Trigger::Auto);
        assert_eq!(poll(&mut f), None, "still running");
        end(&mut f, written(at(14, 30, 0)));
        assert!(matches!(poll(&mut f), Some(CloudResult::Written(_))));
        assert_eq!(f.logs, vec!["cloud_backup: ok trigger=auto bytes=4096 kept=15 removed=1"]);
        assert_eq!(f.gate.newest, Some(at(14, 30, 0)));
        assert_eq!(poll(&mut f), None, "reported once");
    }

    #[test]
    fn a_save_during_a_running_backup_starts_no_second_one() {
        let mut f = fake(r"C:\Sync");
        run_cloud_backup(&mut f, Trigger::Auto);
        f.prefs.interval_min = 0;
        assert_eq!(run_cloud_backup(&mut f, Trigger::Auto), CloudResult::Busy);
        assert_eq!(f.starts.len(), 1);
    }

    /// The thread ended between two ticks: the next save reports it before
    /// it may start another, so its result is never replaced unseen.
    #[test]
    fn a_backup_ended_but_not_reported_is_reported_before_the_next_starts() {
        let mut f = fake(r"C:\Sync");
        f.prefs.interval_min = 0;
        run_cloud_backup(&mut f, Trigger::Auto);
        end(&mut f, written(at(14, 30, 0)));
        assert_eq!(run_cloud_backup(&mut f, Trigger::Auto), CloudResult::Started);
        assert_eq!(f.logs, vec!["cloud_backup: ok trigger=auto bytes=4096 kept=15 removed=1"]);
        assert_eq!(f.starts.len(), 2);
    }

    #[test]
    fn saves_within_the_interval_start_nothing() {
        let mut f = fake(r"C:\Sync");
        run_cloud_backup(&mut f, Trigger::Auto);
        end(&mut f, written(at(14, 30, 0)));
        poll(&mut f);
        f.now = Some(at(14, 39, 59));
        assert_eq!(run_cloud_backup(&mut f, Trigger::Auto), CloudResult::NothingDue);
        assert_eq!(f.starts.len(), 1, "the memory answers");
        f.now = Some(at(14, 40, 0));
        assert_eq!(run_cloud_backup(&mut f, Trigger::Auto), CloudResult::Started);
    }

    #[test]
    fn a_recent_backup_found_by_the_thread_is_remembered_silently() {
        let mut f = fake(r"C:\Sync");
        run_cloud_backup(&mut f, Trigger::Auto);
        end(&mut f, not_due(at(14, 25, 0)));
        assert_eq!(poll(&mut f), Some(CloudResult::NothingDue));
        assert!(f.logs.is_empty() && f.shown.is_empty());
        assert_eq!(f.gate.newest, Some(at(14, 25, 0)));
        assert_eq!(run_cloud_backup(&mut f, Trigger::Auto), CloudResult::NothingDue);
        assert_eq!(f.starts.len(), 1);
    }

    #[test]
    fn an_interval_of_zero_backs_up_after_every_save() {
        let mut f = fake(r"C:\Sync");
        f.prefs.interval_min = 0;
        f.gate = Gate { folder: r"C:\Sync".into(), newest: Some(at(14, 30, 0)), ..Gate::default() };
        assert_eq!(run_cloud_backup(&mut f, Trigger::Auto), CloudResult::Started);
    }

    #[test]
    fn a_backup_dated_in_the_future_does_not_hold_the_next_one() {
        let mut f = fake(r"C:\Sync");
        f.gate = Gate { folder: r"C:\Sync".into(), newest: Some(at(23, 0, 0)), ..Gate::default() };
        assert_eq!(run_cloud_backup(&mut f, Trigger::Auto), CloudResult::Started);
    }

    #[test]
    fn another_folder_starts_afresh() {
        let mut f = fake(r"C:\Sync");
        f.gate = Gate { folder: r"C:\Sync".into(), newest: Some(at(14, 29, 0)), ..Gate::default() };
        f.folder = r"D:\Other".to_string();
        assert_eq!(run_cloud_backup(&mut f, Trigger::Auto), CloudResult::Started);
    }

    #[test]
    fn locked_writes_nothing() {
        let mut f = fake(r"C:\Sync");
        f.locked = true;
        assert_eq!(run_cloud_backup(&mut f, Trigger::Manual), CloudResult::Locked);
        assert!(f.starts.is_empty() && f.shown.is_empty());
        assert_eq!(f.logs, vec!["cloud_backup: failed trigger=manual stage=locked"]);
    }

    #[test]
    fn an_automatic_failure_is_shown_once_and_retried_only_after_the_delay() {
        let mut f = fake(r"C:\Sync");
        run_cloud_backup(&mut f, Trigger::Auto);
        end(&mut f, failed("dir"));
        assert!(matches!(poll(&mut f), Some(CloudResult::Failed(_))));
        assert_eq!(run_cloud_backup(&mut f, Trigger::Auto), CloudResult::Deferred);
        f.now_unix = NOW + RETRY_SECS - 1;
        assert_eq!(run_cloud_backup(&mut f, Trigger::Auto), CloudResult::Deferred);
        assert_eq!(f.starts.len(), 1, "nothing started while deferred");
        f.now_unix = NOW + RETRY_SECS;
        assert_eq!(run_cloud_backup(&mut f, Trigger::Auto), CloudResult::Started);
        end(&mut f, failed("dir"));
        assert!(matches!(poll(&mut f), Some(CloudResult::Failed(_))));
        assert_eq!(f.shown, vec![("dir".to_string(), true)], "shown once a session");
        assert_eq!(f.logs, vec!["cloud_backup: failed trigger=auto stage=dir"; 2]);
    }

    #[test]
    fn a_clock_moved_back_does_not_hold_the_retry() {
        let mut f = fake(r"C:\Sync");
        run_cloud_backup(&mut f, Trigger::Auto);
        end(&mut f, failed("dir"));
        poll(&mut f);
        f.now_unix = NOW - 24 * 3600;
        assert_eq!(run_cloud_backup(&mut f, Trigger::Auto), CloudResult::Started);
    }

    /// A run nested in the failure box's message loop must see the delay
    /// and the "already shown" mark: they are stored before the box.
    #[test]
    fn the_memory_is_stored_before_the_failure_box() {
        let mut f = fake(r"C:\Sync");
        run_cloud_backup(&mut f, Trigger::Auto);
        end(&mut f, failed("dir"));
        poll(&mut f);
        assert_eq!(f.gate_at_show.len(), 1);
        assert!(f.gate_at_show[0].warned);
        assert_eq!(f.gate_at_show[0].retry_after, NOW + RETRY_SECS);
    }

    #[test]
    fn a_success_after_a_failure_clears_the_delay() {
        let mut f = fake(r"C:\Sync");
        run_cloud_backup(&mut f, Trigger::Auto);
        end(&mut f, failed("dir"));
        poll(&mut f);
        f.now_unix = NOW + RETRY_SECS;
        run_cloud_backup(&mut f, Trigger::Auto);
        end(&mut f, written(at(14, 30, 0)));
        poll(&mut f);
        assert_eq!(f.gate.retry_after, 0);
    }

    #[test]
    fn back_up_now_writes_in_place_even_within_the_interval_and_shows_every_failure() {
        let mut f = fake(r"C:\Sync");
        f.gate = Gate { folder: r"C:\Sync".into(), newest: Some(at(14, 29, 0)), retry_after: NOW + 10, warned: true };
        assert!(matches!(run_cloud_backup(&mut f, Trigger::Manual), CloudResult::Written(_)));
        assert_eq!(f.starts, vec![(at(14, 30, 0), false, false)], "in place, whatever the interval");
        f.results = vec![failed("write"), failed("write")];
        run_cloud_backup(&mut f, Trigger::Manual);
        run_cloud_backup(&mut f, Trigger::Manual);
        assert_eq!(f.shown, vec![("write".to_string(), false), ("write".to_string(), false)]);
        assert!(f.logs[0].starts_with("cloud_backup: ok trigger=manual "), "{:?}", f.logs);
    }

    #[test]
    fn back_up_now_waits_for_a_running_backup_and_reports_it_first() {
        let mut f = fake(r"C:\Sync");
        run_cloud_backup(&mut f, Trigger::Auto);
        f.finished = Some(written(at(14, 30, 0)));
        f.now = Some(at(14, 31, 0));
        assert!(matches!(run_cloud_backup(&mut f, Trigger::Manual), CloudResult::Written(_)));
        assert_eq!(f.waited.last(), Some(&true));
        assert_eq!(f.logs[0], "cloud_backup: ok trigger=auto bytes=4096 kept=15 removed=1");
        assert!(f.logs[1].starts_with("cloud_backup: ok trigger=manual "));
    }

    #[test]
    fn the_close_waits_for_a_running_backup_then_backs_up_in_place_when_due() {
        let mut f = fake(r"C:\Sync");
        run_cloud_backup(&mut f, Trigger::Auto);
        f.finished = Some(written(at(14, 30, 0)));
        // Within the interval: nothing more after the wait.
        f.now = Some(at(14, 35, 0));
        assert_eq!(run_cloud_backup(&mut f, Trigger::Closing), CloudResult::NothingDue);
        assert_eq!(f.waited.last(), Some(&true));
        assert_eq!(f.starts.len(), 1);
        // Due: written in place, not on a thread the end of the program cuts.
        f.now = Some(at(15, 0, 0));
        assert!(matches!(run_cloud_backup(&mut f, Trigger::Closing), CloudResult::Written(_)));
        assert_eq!(f.starts.last(), Some(&(at(15, 0, 0), false, true)));
    }

    #[test]
    fn the_close_waits_for_a_running_backup_even_when_the_folder_was_turned_off() {
        let mut f = fake(r"C:\Sync");
        run_cloud_backup(&mut f, Trigger::Auto);
        f.folder.clear();
        assert_eq!(run_cloud_backup(&mut f, Trigger::Closing), CloudResult::Off);
        assert_eq!(f.waited, vec![false, true]);
        assert!(!f.running);
    }

    #[test]
    fn the_end_of_the_program_waits_for_a_running_backup_and_only_logs() {
        let mut f = fake(r"C:\Sync");
        run_cloud_backup(&mut f, Trigger::Auto);
        f.finished = Some(failed("write"));
        finish_at_exit(&mut f);
        assert_eq!(f.waited.last(), Some(&true));
        assert_eq!(f.logs, vec!["cloud_backup: failed trigger=auto stage=write"]);
        assert!(f.shown.is_empty(), "no box after the window is gone");
        let mut g = fake(r"C:\Sync");
        finish_at_exit(&mut g);
        assert!(g.logs.is_empty(), "nothing running, nothing logged");
    }

    #[test]
    fn an_impossible_local_time_is_a_clock_failure() {
        let mut f = fake(r"C:\Sync");
        f.now = None;
        assert!(matches!(run_cloud_backup(&mut f, Trigger::Auto), CloudResult::Failed(("clock", _))));
        assert!(f.starts.is_empty());
        assert_eq!(f.shown, vec![("clock".to_string(), true)]);
    }

    #[test]
    fn warnings_are_logged_also_when_the_store_fails() {
        let mut f = fake(r"C:\Sync");
        let outcome = Outcome { future: 1, remove_failed: 2, stale_failed: 1, tmp_unreadable: 1, ..Outcome::default() };
        f.results = vec![Stored { outcome, result: Err(("write", "x".to_string())) }];
        run_cloud_backup(&mut f, Trigger::Manual);
        for line in [
            "WARN cloud_backup: backup dated in the future count=1",
            "WARN cloud_backup: old backups not deleted count=2",
            "WARN cloud_backup: stale temporary files left count=1",
            "WARN cloud_backup: temporary file write time unreadable count=1",
            "cloud_backup: failed trigger=manual stage=write",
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
    fn the_local_clock_gives_a_valid_time() {
        assert!(local_now().is_some());
    }

    #[test]
    fn the_settings_typed_are_whole_numbers_in_their_range() {
        assert_eq!(parse_prefs("10", "15", "7"), Ok(Prefs::default()));
        assert_eq!(parse_prefs(" 0 ", "1", "0"), Ok(Prefs { interval_min: 0, keep: 1, daily_days: 0 }));
        assert_eq!(parse_prefs("1441", "15", "7"), Err(PrefsRefusal::Interval));
        assert_eq!(parse_prefs("-1", "15", "7"), Err(PrefsRefusal::Interval));
        assert_eq!(parse_prefs("10", "0", "7"), Err(PrefsRefusal::Keep));
        assert_eq!(parse_prefs("10", "101", "7"), Err(PrefsRefusal::Keep));
        assert_eq!(parse_prefs("10", "15", "366"), Err(PrefsRefusal::Daily));
        assert_eq!(parse_prefs("10", "15", "sept"), Err(PrefsRefusal::Daily));
    }

    #[test]
    fn a_backup_time_shows_as_date_and_time() {
        assert_eq!(format_stamp(at(9, 5, 7)), "2026-12-09 09:05:07");
    }

    // --- Password change ---------------------------------------------------

    struct PurgeFake {
        folder: String,
        decoy: bool,
        count: usize,
        answer: bool,
        result: Option<PurgeReport>,
        settled: bool,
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
        fn settle(&mut self) {
            self.settled = true;
        }
        fn count(&self, _dir: &Path) -> usize {
            assert!(self.settled, "a running backup ends before the files are counted");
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
        fn forget_newest(&mut self) {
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
            settled: false,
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
        assert!(!h.settled, "a decoy does not touch the worker thread's result either");
    }

    #[test]
    fn yes_deletes_the_files_of_this_note_and_forgets_the_newest() {
        let mut f = purge_fake(r"C:\Sync", 17, true);
        purge_after_password_change(&mut f);
        assert_eq!(f.purged, 1);
        assert!(f.forgot, "the next save writes again");
        assert_eq!(f.logs, vec!["cloud_backup: purge removed=17 failed=0"]);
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
        assert!(close.contains("self.form.cloud_backup_on_close();"), "close flow");
        for file in ["end_session.rs", "modal_guard.rs", "lock_flow.rs", "lock_ops.rs"] {
            let src = crate::read_source(dir.join(file));
            assert!(!src.contains("cloud_backup_after_save") && !src.contains("cloud_backup_on_close"), "never from {file}");
        }
        let events = crate::read_source(dir.join("events.rs"));
        assert!(events.contains("f.poll_cloud_backup();"), "the tick reports the worker thread");
        let duress = crate::read_source(dir.join("duress_ops.rs"));
        assert!(duress.contains("self.form.offer_purge_cloud_backups();"), "password change");
    }
}
