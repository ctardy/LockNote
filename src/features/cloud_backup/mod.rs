// Cloud backup folder — full backups (`.lnbak`) written under a fixed set of
// rotating names into a folder that a cloud sync client sends (docs/SPEC.md
// §10g). LockNote never talks to the cloud: it only writes the folder.
//
// Names (the whole contract of what may be written or deleted), for the exe
// `<stem>.exe`:
//   <stem>-daily-1-mon.lnbak … <stem>-daily-7-sun.lnbak   (ISO weekday)
//   <stem>-weekly-1.lnbak … <stem>-weekly-4.lnbak         (week index mod 4)
//   <stem>-monthly-01.lnbak … <stem>-monthly-12.lnbak     (month)
// The target service keeps no version and its trash counts in the quota:
// fixed names keep the cloud usage at 23 backups at most.
//
// Due rule: a slot of today's date is due when its file is absent, or was
// last written in an earlier period of its kind (day, week index, month),
// or in the future (clock change). Only the daily slot is encrypted (by the
// injected writer, `write_backup_file`); the due weekly and monthly slots get
// a copy of that verified file.
//
// This module decides names, dates and files; the editor glue
// (`ui::editor::cloud_backup_ops`) decides when, and encrypts.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Extension of every file written here.
const EXTENSION: &str = ".lnbak";
/// A leftover `*.tmp` of a crashed write older than this is removed (1 hour).
pub const STALE_TMP_SECS: u64 = 3600;
/// Day names of the daily slots, ISO order (1 = Monday). Never translated:
/// a change of language must not create a second set of files.
const DAY_NAMES: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
/// Days since 1970-01-01 of Monday 1970-01-05, origin of the week index.
const FIRST_MONDAY: i64 = 4;

/// A date of the local calendar of the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct LocalDate {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

impl LocalDate {
    /// `None` for an impossible date (month 13, February 30…).
    pub fn new(year: i32, month: u32, day: u32) -> Option<Self> {
        let d = LocalDate { year, month, day };
        if !(1..=12).contains(&month) || day == 0 {
            return None;
        }
        // Round trip through the day count rejects the days past the month end.
        (LocalDate::from_days(d.days()) == d).then_some(d)
    }

    /// Days since 1970-01-01 (proleptic Gregorian calendar).
    pub fn days(&self) -> i64 {
        let y = i64::from(self.year) - i64::from(self.month <= 2);
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let m = i64::from(self.month);
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(self.day) - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    /// Inverse of `days`.
    pub fn from_days(days: i64) -> Self {
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        let year = (yoe + era * 400 + i64::from(month <= 2)) as i32;
        LocalDate { year, month, day }
    }

    /// ISO weekday, 1 = Monday … 7 = Sunday.
    pub fn weekday(&self) -> u32 {
        // 1970-01-01 was a Thursday (4).
        ((self.days() + 3).rem_euclid(7) + 1) as u32
    }

    /// Whole weeks since Monday 1970-01-05: no year boundary effect.
    pub fn week_index(&self) -> i64 {
        (self.days() - FIRST_MONDAY).div_euclid(7)
    }
}

/// The three kinds of slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Daily,
    Weekly,
    Monthly,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Daily, Kind::Weekly, Kind::Monthly];
}

/// One of the 23 slots: daily 1–7, weekly 1–4, monthly 1–12.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Slot {
    pub kind: Kind,
    pub index: u32,
}

impl Slot {
    /// The slot of `date` for `kind`.
    pub fn of(kind: Kind, date: LocalDate) -> Slot {
        let index = match kind {
            Kind::Daily => date.weekday(),
            Kind::Weekly => (date.week_index().rem_euclid(4) + 1) as u32,
            Kind::Monthly => date.month,
        };
        Slot { kind, index }
    }

    /// `daily-1-mon`, `weekly-3`, `monthly-07`.
    pub fn label(self) -> String {
        match self.kind {
            Kind::Daily => format!("daily-{}-{}", self.index, DAY_NAMES[(self.index - 1) as usize]),
            Kind::Weekly => format!("weekly-{}", self.index),
            Kind::Monthly => format!("monthly-{:02}", self.index),
        }
    }

    /// Every slot, daily then weekly then monthly.
    pub fn all() -> Vec<Slot> {
        let mut v = Vec::with_capacity(23);
        v.extend((1..=7).map(|index| Slot { kind: Kind::Daily, index }));
        v.extend((1..=4).map(|index| Slot { kind: Kind::Weekly, index }));
        v.extend((1..=12).map(|index| Slot { kind: Kind::Monthly, index }));
        v
    }
}

/// `<stem>-<label>.lnbak`.
pub fn file_name(stem: &str, slot: Slot) -> String {
    format!("{}-{}{}", stem, slot.label(), EXTENSION)
}

/// The 23 names of one note.
pub fn all_names(stem: &str) -> Vec<String> {
    Slot::all().into_iter().map(|s| file_name(stem, s)).collect()
}

/// The file name of the exe without `.exe`, as it is. `None` when the path
/// has no file name or it is not valid Unicode.
pub fn stem_of(exe: &Path) -> Option<String> {
    let stem = exe.file_stem()?.to_str()?;
    (!stem.is_empty()).then(|| stem.to_string())
}

/// Two dates fall in the same period of `kind`.
pub fn same_period(kind: Kind, a: LocalDate, b: LocalDate) -> bool {
    match kind {
        Kind::Daily => a == b,
        Kind::Weekly => a.week_index() == b.week_index(),
        Kind::Monthly => (a.year, a.month) == (b.year, b.month),
    }
}

/// State of one slot of today's date.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Due {
    /// Written in the current period: nothing to do.
    Fresh,
    /// No file.
    Absent,
    /// Written in an earlier period.
    Stale,
    /// Written after today (clock change): rewritten, with a warning.
    Future,
    /// The write time could not be read: rewritten, with a warning.
    Unreadable,
}

impl Due {
    pub fn is_due(self) -> bool {
        self != Due::Fresh
    }
}

/// The due rule for one slot, from the local date of its last write.
pub fn due(kind: Kind, today: LocalDate, last_write: Option<Option<LocalDate>>) -> Due {
    match last_write {
        None => Due::Absent,
        Some(None) => Due::Unreadable,
        Some(Some(d)) if d > today => Due::Future,
        Some(Some(d)) if same_period(kind, d, today) => Due::Fresh,
        Some(Some(_)) => Due::Stale,
    }
}

/// Why a folder chosen for the setting is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirRefusal {
    /// Empty, or not an absolute path (`C:\…` or `\\server\share\…`).
    NotAbsolute,
    /// A line break, NUL, `[` or `]`: the value lives in the settings block.
    ForbiddenChar,
    /// Not an existing directory.
    NotADirectory,
}

/// Checks of the setting value when the user chooses a folder.
pub fn check_dir_value(value: &str) -> Result<(), DirRefusal> {
    if value.contains(['\n', '\r', '\0', '[', ']']) {
        return Err(DirRefusal::ForbiddenChar);
    }
    if value.is_empty() || !Path::new(value).is_absolute() {
        return Err(DirRefusal::NotAbsolute);
    }
    if !Path::new(value).is_dir() {
        return Err(DirRefusal::NotADirectory);
    }
    Ok(())
}

/// What a backup must do today.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Plan {
    /// Encrypt today's daily slot.
    pub write_daily: bool,
    /// Weekly and monthly slots to fill with a copy of today's daily file.
    pub copies: Vec<Slot>,
    /// Slots dated in the future (warning).
    pub future: usize,
    /// Slots whose write time could not be read (warning).
    pub unreadable: usize,
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        !self.write_daily && self.copies.is_empty()
    }
}

/// Reads the local date of a write time; injected so tests do not depend on
/// the machine's time zone (the editor passes the Windows conversion).
pub type DateOf<'a> = &'a dyn Fn(SystemTime) -> Option<LocalDate>;

/// The last write of `path`: `None` when absent, `Some(None)` unreadable.
fn last_write(path: &Path, date_of: DateOf<'_>) -> Option<Option<LocalDate>> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        // A directory under a slot name: not ours, and a copy onto it fails.
        return Some(None);
    }
    Some(meta.modified().ok().and_then(date_of))
}

/// What today's backup must do in `dir`. `force` rewrites the daily slot
/// even when it is fresh (Back up now).
pub fn plan(dir: &Path, stem: &str, today: LocalDate, force: bool, date_of: DateOf<'_>) -> Plan {
    let mut p = Plan::default();
    for kind in Kind::ALL {
        let slot = Slot::of(kind, today);
        let state = due(kind, today, last_write(&dir.join(file_name(stem, slot)), date_of));
        match state {
            Due::Future => p.future += 1,
            Due::Unreadable => p.unreadable += 1,
            _ => {}
        }
        match kind {
            Kind::Daily => p.write_daily = force || state.is_due(),
            _ if state.is_due() => p.copies.push(slot),
            _ => {}
        }
    }
    p
}

/// Error of `store` and the other writes: `(stage, detail)`, the shape
/// `write_backup_file` uses.
pub type StoreError = (&'static str, String);

/// What `store` did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Outcome {
    /// The daily slot written (encrypted), if any.
    pub daily: Option<Slot>,
    /// The slots filled with a copy.
    pub copies: Vec<Slot>,
    /// Size of today's daily file.
    pub bytes: u64,
    pub future: usize,
    pub unreadable: usize,
    /// Stale temporary files removed / that could not be.
    pub stale_removed: usize,
    pub stale_failed: usize,
    /// Temporary files whose write time could not be read: kept (another
    /// process may be writing them), counted for a warning.
    pub tmp_unreadable: usize,
}

/// What `store` did, also when it failed: the warnings found before the
/// failure (future or unreadable slots, temporary files) are not lost.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    pub outcome: Outcome,
    pub result: Result<(), StoreError>,
}

impl Stored {
    /// The outcome when it succeeded, the error otherwise.
    #[cfg(test)]
    pub fn into_result(self) -> Result<Outcome, StoreError> {
        self.result.map(|()| self.outcome)
    }
}

impl Outcome {
    pub fn wrote_anything(&self) -> bool {
        self.daily.is_some() || !self.copies.is_empty()
    }
}

/// `<one of the 23 names of stem>.<pid>.tmp`.
fn is_tmp_of(name: &str, names: &[String]) -> bool {
    let Some(base) = name.strip_suffix(".tmp") else { return false };
    let Some((base, pid)) = base.rsplit_once('.') else { return false };
    !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()) && names.iter().any(|n| n == base)
}

/// The temporary files of this note in `dir`, with their write time (unix
/// seconds; `None` when it cannot be read). A file gone between the listing
/// and its metadata (renamed by a concurrent write) is skipped.
fn tmps_of(dir: &Path, stem: &str) -> std::io::Result<Vec<(String, Option<u64>)>> {
    let names = all_names(stem);
    let mut out = Vec::new();
    for item in std::fs::read_dir(dir)? {
        let item = item?;
        let Ok(name) = item.file_name().into_string() else { continue };
        if !is_tmp_of(&name, &names) {
            continue;
        }
        let meta = match item.metadata() {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        if !meta.is_file() {
            continue;
        }
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs());
        out.push((name, modified));
    }
    Ok(out)
}

/// Copy `from` over `to`: temporary file next to `to`, then rename, so `to`
/// is never half written. The temporary file is removed on failure.
fn copy_replace(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut tmp_name = to.as_os_str().to_owned();
    tmp_name.push(format!(".{}.tmp", std::process::id()));
    let tmp = PathBuf::from(tmp_name);
    let result = std::fs::copy(from, &tmp)
        .and_then(|_| std::fs::OpenOptions::new().write(true).open(&tmp)?.sync_all())
        .and_then(|_| std::fs::rename(&tmp, to));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Write today's backup into `dir`: remove stale temporary files of this
/// note, then, per `plan`, let `write` encrypt the daily slot and copy it to
/// the due weekly and monthly slots. Nothing due: `Ok` with nothing written.
///
/// `write` receives the final path; it must not leave anything under it on
/// failure (`write_backup_file`: temporary file, verify, rename over).
/// A failure stops at once: the slots not yet written stay due. The outcome
/// keeps what was done and found until then.
pub fn store(
    dir: &Path,
    stem: &str,
    today: LocalDate,
    force: bool,
    date_of: DateOf<'_>,
    now_unix: u64,
    write: impl FnOnce(&Path) -> Result<usize, StoreError>,
) -> Stored {
    let mut outcome = Outcome::default();
    let result = store_into(&mut outcome, dir, stem, today, force, date_of, now_unix, write);
    Stored { outcome, result }
}

#[allow(clippy::too_many_arguments)]
fn store_into(
    out: &mut Outcome,
    dir: &Path,
    stem: &str,
    today: LocalDate,
    force: bool,
    date_of: DateOf<'_>,
    now_unix: u64,
    write: impl FnOnce(&Path) -> Result<usize, StoreError>,
) -> Result<(), StoreError> {
    if !dir.is_dir() {
        return Err(("dir", "the folder does not exist or is not a folder".to_string()));
    }
    for (name, modified) in tmps_of(dir, stem).map_err(|e| ("dir", e.to_string()))? {
        match modified {
            // A future time (clock change) is not stale: kept, like a fresh one.
            Some(m) if now_unix.saturating_sub(m) > STALE_TMP_SECS => match std::fs::remove_file(dir.join(&name)) {
                Ok(()) => out.stale_removed += 1,
                Err(_) => out.stale_failed += 1,
            },
            Some(_) => {}
            None => out.tmp_unreadable += 1,
        }
    }

    let p = plan(dir, stem, today, force, date_of);
    out.future = p.future;
    out.unreadable = p.unreadable;
    if p.is_empty() {
        return Ok(());
    }

    let daily_slot = Slot::of(Kind::Daily, today);
    let daily = dir.join(file_name(stem, daily_slot));
    if p.write_daily {
        write(&daily)?;
        if !daily.is_file() {
            return Err(("write", "the backup was not written".to_string()));
        }
        out.daily = Some(daily_slot);
    }
    for slot in p.copies {
        copy_replace(&daily, &dir.join(file_name(stem, slot))).map_err(|e| ("copy", e.to_string()))?;
        out.copies.push(slot);
    }
    out.bytes = std::fs::metadata(&daily).map_err(|e| ("verify", e.to_string()))?.len();
    Ok(())
}

/// What a purge did. `failed` files are still on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PurgeReport {
    pub removed: usize,
    pub failed: usize,
}

/// The files of this note present in `dir` (the 23 names), sorted.
pub fn files_of(dir: &Path, stem: &str) -> Vec<String> {
    all_names(stem).into_iter().filter(|n| dir.join(n).is_file()).collect()
}

/// Delete every file of this note in `dir`: the 23 names and their
/// temporary files (`<name>.<pid>.tmp`); nothing else. Used after a password
/// change.
pub fn purge_note(dir: &Path, stem: &str) -> std::io::Result<PurgeReport> {
    let mut doomed = files_of(dir, stem);
    doomed.extend(tmps_of(dir, stem)?.into_iter().map(|(n, _)| n));
    let mut report = PurgeReport::default();
    for name in doomed {
        match std::fs::remove_file(dir.join(&name)) {
            Ok(()) => report.removed += 1,
            Err(_) => report.failed += 1,
        }
    }
    Ok(report)
}

/// The newest write time of each kind among this note's files in `dir`,
/// in the order of `Kind::ALL`; `None` when the kind has no file.
pub fn newest(dir: &Path, stem: &str) -> [Option<SystemTime>; 3] {
    let mut out = [None; 3];
    for slot in Slot::all() {
        let Ok(meta) = std::fs::metadata(dir.join(file_name(stem, slot))) else { continue };
        if !meta.is_file() {
            continue;
        }
        let Ok(t) = meta.modified() else { continue };
        let i = Kind::ALL.iter().position(|k| *k == slot.kind).unwrap_or(0);
        if out[i].is_none_or(|old| t > old) {
            out[i] = Some(t);
        }
    }
    out
}

#[cfg(test)]
mod tests;
