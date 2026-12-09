// Cloud backup folder — full backups (`.lnbak`) named after their local date
// and time, written into a folder that a cloud sync client sends, the oldest
// deleted per the settings (docs/SPEC.md §10g). LockNote never talks to the
// cloud: it only writes and deletes in the folder.
//
// Names (the whole contract of what may be written or deleted), for the exe
// `<stem>.exe`:
//   <stem>-YYYY-MM-DD_HH-MM-SS.lnbak      local wall clock of the write
// and, from 2.6.0, the 23 names of the previous format
//   <stem>-daily-1-mon … -daily-7-sun, -weekly-1 … -weekly-4,
//   -monthly-01 … -monthly-12 (.lnbak)
// which are never written again and only deleted on request (the cleanup in
// the window, the purge after a password change).
//
// Due rule: a backup is due when no backup of this note dated up to now
// exists, or the newest is at least `interval_min` minutes old (wall clock).
// Retention: the `keep` newest, plus the newest of each of the last
// `daily_days` days (today included); a backup dated in the future (clock
// change) is never deleted nor counted.
//
// This module decides names, dates and files; the editor glue
// (`ui::editor::cloud_backup_ops`) decides when, and encrypts.

use std::path::{Path, PathBuf};

/// Extension of every file written here.
const EXTENSION: &str = ".lnbak";
/// A leftover `*.tmp` of a crashed write older than this is removed (1 hour).
pub const STALE_TMP_SECS: u64 = 3600;

/// Longest interval between two automatic backups: a day.
pub const INTERVAL_MAX_MIN: u32 = 1440;
/// Fewest and most backups kept by count.
pub const KEEP_MIN: u32 = 1;
pub const KEEP_MAX: u32 = 100;
/// Longest daily history: a year.
pub const DAILY_MAX_DAYS: u32 = 365;

/// The settings of the cloud backup (besides the folder).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Prefs {
    /// Minutes between two automatic backups; 0 = after every save.
    pub interval_min: u32,
    /// The newest backups kept.
    pub keep: u32,
    /// Also keep the newest backup of each of the last days; 0 = no.
    pub daily_days: u32,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs { interval_min: 10, keep: 15, daily_days: 7 }
    }
}

impl Prefs {
    /// Each value brought back into its range.
    pub fn clamped(self) -> Self {
        Prefs {
            interval_min: self.interval_min.min(INTERVAL_MAX_MIN),
            keep: self.keep.clamp(KEEP_MIN, KEEP_MAX),
            daily_days: self.daily_days.min(DAILY_MAX_DAYS),
        }
    }
}

/// A date of the local calendar of the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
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
}

/// A local wall-clock time, to the second: the name of a backup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Stamp {
    pub date: LocalDate,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

impl Stamp {
    /// `None` for an impossible time (hour 24, minute 60…).
    pub fn new(date: LocalDate, hour: u32, minute: u32, second: u32) -> Option<Self> {
        (hour < 24 && minute < 60 && second < 60).then_some(Stamp { date, hour, minute, second })
    }

    /// Seconds of wall clock since 1970-01-01 00:00:00: compares two local
    /// times (a daylight saving change moves it by one hour, at worst one
    /// backup early or late).
    pub fn secs(&self) -> i64 {
        self.date.days() * 86_400 + i64::from(self.hour * 3600 + self.minute * 60 + self.second)
    }

    /// `2026-12-09_14-32-05`: sorts like the time, safe in a file name.
    pub fn label(&self) -> String {
        format!(
            "{:04}-{:02}-{:02}_{:02}-{:02}-{:02}",
            self.date.year, self.date.month, self.date.day, self.hour, self.minute, self.second
        )
    }

    /// Inverse of `label`, exactly: fixed widths, ASCII digits only.
    pub fn parse(label: &str) -> Option<Self> {
        let b = label.as_bytes();
        // ASCII only: the slices below never cut a character.
        if b.len() != 19 || !label.is_ascii() {
            return None;
        }
        let sep_ok = b[4] == b'-' && b[7] == b'-' && b[10] == b'_' && b[13] == b'-' && b[16] == b'-';
        let num = |from: usize, to: usize| -> Option<u32> {
            let part = &label[from..to];
            part.bytes().all(|c| c.is_ascii_digit()).then(|| part.parse().ok())?
        };
        if !sep_ok {
            return None;
        }
        let date = LocalDate::new(num(0, 4)? as i32, num(5, 7)?, num(8, 10)?)?;
        Stamp::new(date, num(11, 13)?, num(14, 16)?, num(17, 19)?)
    }
}

/// `<stem>-<label>.lnbak`.
pub fn file_name(stem: &str, stamp: Stamp) -> String {
    format!("{}-{}{}", stem, stamp.label(), EXTENSION)
}

/// The time of a backup of this note, from its file name; `None` for any
/// other file.
pub fn parse_name(stem: &str, name: &str) -> Option<Stamp> {
    let rest = name.strip_prefix(stem)?.strip_prefix('-')?.strip_suffix(EXTENSION)?;
    Stamp::parse(rest)
}

/// The 23 names the 2.6.0 format used for this note.
pub fn legacy_names(stem: &str) -> Vec<String> {
    const DAY_NAMES: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
    let mut v = Vec::with_capacity(23);
    v.extend(DAY_NAMES.iter().enumerate().map(|(i, d)| format!("{}-daily-{}-{}{}", stem, i + 1, d, EXTENSION)));
    v.extend((1..=4).map(|i| format!("{}-weekly-{}{}", stem, i, EXTENSION)));
    v.extend((1..=12).map(|i| format!("{}-monthly-{:02}{}", stem, i, EXTENSION)));
    v
}

/// The file name of the exe without `.exe`, as it is. `None` when the path
/// has no file name or it is not valid Unicode.
pub fn stem_of(exe: &Path) -> Option<String> {
    let stem = exe.file_stem()?.to_str()?;
    (!stem.is_empty()).then(|| stem.to_string())
}

/// Whether an automatic backup is due.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Due {
    /// No backup of this note dated up to now.
    NoBackup,
    /// The newest is at least the interval old.
    Elapsed,
    /// The newest is more recent than the interval: nothing to do.
    Recent,
}

impl Due {
    pub fn is_due(self) -> bool {
        self != Due::Recent
    }
}

/// The due rule, from the newest backup dated up to now (`newest_past`).
pub fn due(newest: Option<Stamp>, now: Stamp, interval_min: u32) -> Due {
    match newest {
        None => Due::NoBackup,
        Some(n) if now.secs() - n.secs() >= i64::from(interval_min) * 60 => Due::Elapsed,
        Some(_) => Due::Recent,
    }
}

/// The newest of `stamps` that is not after `now`.
pub fn newest_past(stamps: &[Stamp], now: Stamp) -> Option<Stamp> {
    stamps.iter().copied().filter(|s| s.secs() <= now.secs()).max()
}

/// The backups the retention deletes: every backup dated up to `now` that is
/// neither among the `keep` newest nor the newest of one of the last
/// `daily_days` days (today is the first). Oldest first.
pub fn to_delete(stamps: &[Stamp], now: Stamp, prefs: &Prefs) -> Vec<Stamp> {
    let prefs = prefs.clamped();
    let mut past: Vec<Stamp> = stamps.iter().copied().filter(|s| s.secs() <= now.secs()).collect();
    past.sort_unstable_by(|a, b| b.cmp(a));
    past.dedup();
    let mut kept: std::collections::HashSet<Stamp> = past.iter().copied().take(prefs.keep as usize).collect();
    let today = now.date.days();
    for back in 0..i64::from(prefs.daily_days) {
        let day = today - back;
        if let Some(newest) = past.iter().find(|s| s.date.days() == day) {
            kept.insert(*newest);
        }
    }
    let mut doomed: Vec<Stamp> = past.into_iter().filter(|s| !kept.contains(s)).collect();
    doomed.sort_unstable();
    doomed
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

/// What the folder holds for this note.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Listing {
    /// The backups (files only) with their size, oldest first.
    pub backups: Vec<(Stamp, u64)>,
    /// Files of the 2.6.0 format, sorted.
    pub legacy: Vec<String>,
    /// Temporary files of this note with their write time (unix seconds;
    /// `None` when it cannot be read).
    pub tmps: Vec<(String, Option<u64>)>,
}

impl Listing {
    pub fn stamps(&self) -> Vec<Stamp> {
        self.backups.iter().map(|(s, _)| *s).collect()
    }

    pub fn total_bytes(&self) -> u64 {
        self.backups.iter().map(|(_, n)| n).sum()
    }
}

/// `<a backup or 2.6.0 name of stem>.<pid>.tmp`.
fn is_tmp_of(name: &str, stem: &str, legacy: &[String]) -> bool {
    let Some(base) = name.strip_suffix(".tmp") else { return false };
    let Some((base, pid)) = base.rsplit_once('.') else { return false };
    !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()) && (parse_name(stem, base).is_some() || legacy.iter().any(|n| n == base))
}

/// Lists this note's files in `dir`. A file gone between the listing and its
/// metadata (renamed or deleted meanwhile) is skipped; any other error stops.
pub fn list(dir: &Path, stem: &str) -> std::io::Result<Listing> {
    let legacy = legacy_names(stem);
    let mut out = Listing::default();
    for item in std::fs::read_dir(dir)? {
        let item = item?;
        let Ok(name) = item.file_name().into_string() else { continue };
        let stamp = parse_name(stem, &name);
        let is_legacy = legacy.contains(&name);
        let is_tmp = !is_legacy && stamp.is_none() && is_tmp_of(&name, stem, &legacy);
        if stamp.is_none() && !is_legacy && !is_tmp {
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
        if let Some(s) = stamp {
            out.backups.push((s, meta.len()));
        } else if is_legacy {
            out.legacy.push(name);
        } else {
            let modified = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs());
            out.tmps.push((name, modified));
        }
    }
    out.backups.sort_unstable();
    out.legacy.sort_unstable();
    Ok(out)
}

/// Error of `store` and the other writes: `(stage, detail)`, the shape
/// `backup::write_file` uses.
pub type StoreError = (&'static str, String);

/// What `store` did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Outcome {
    /// The backup written; `None` when `only_if_due` found it not due.
    pub written: Option<Stamp>,
    /// The newest backup dated up to now after the call (the one written,
    /// or the recent one that made it not due).
    pub newest: Option<Stamp>,
    /// Its size.
    pub bytes: u64,
    /// Backups of this note left in the folder after the retention.
    pub kept: usize,
    /// Old backups deleted / that could not be.
    pub removed: usize,
    pub remove_failed: usize,
    /// Backups dated in the future (kept, warning).
    pub future: usize,
    /// Stale temporary files removed / that could not be.
    pub stale_removed: usize,
    pub stale_failed: usize,
    /// Temporary files whose write time could not be read: kept (another
    /// process may be writing them), counted for a warning.
    pub tmp_unreadable: usize,
}

/// What `store` did, also when it failed: the warnings found before the
/// failure are not lost.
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

/// Write the backup of `now` into `dir`, then delete the old ones beyond
/// `prefs`: stale temporary files of this note are removed first. With
/// `only_if_due` (the automatic backup, on its worker thread so a slow
/// folder never blocks the window), nothing is written when the newest
/// backup is more recent than `prefs.interval_min`: `Ok` with `written` at
/// `None` and `newest` set.
///
/// `write` receives the final path; it must not leave anything under it on
/// failure (`backup::write_file`: temporary file, verify, rename over). A
/// failed write deletes nothing. A backup that cannot be deleted is counted,
/// the new one stays written: the result is `Ok`.
pub fn store(
    dir: &Path,
    stem: &str,
    now: Stamp,
    now_unix: u64,
    prefs: &Prefs,
    only_if_due: bool,
    write: impl FnOnce(&Path) -> Result<usize, StoreError>,
) -> Stored {
    let mut outcome = Outcome::default();
    let result = store_into(&mut outcome, dir, stem, now, now_unix, prefs, only_if_due, write);
    Stored { outcome, result }
}

#[allow(clippy::too_many_arguments)]
fn store_into(
    out: &mut Outcome,
    dir: &Path,
    stem: &str,
    now: Stamp,
    now_unix: u64,
    prefs: &Prefs,
    only_if_due: bool,
    write: impl FnOnce(&Path) -> Result<usize, StoreError>,
) -> Result<(), StoreError> {
    // The real reason (missing, access denied, share gone), never a guess.
    match std::fs::metadata(dir) {
        Ok(m) if m.is_dir() => {}
        Ok(_) => return Err(("dir", "the path is not a folder".to_string())),
        Err(e) => return Err(("dir", e.to_string())),
    }
    let before = list(dir, stem).map_err(|e| ("dir", e.to_string()))?;
    for (name, modified) in &before.tmps {
        match modified {
            // A future time (clock change) is not stale: kept, like a fresh one.
            Some(m) if now_unix.saturating_sub(*m) > STALE_TMP_SECS => match std::fs::remove_file(dir.join(name)) {
                Ok(()) => out.stale_removed += 1,
                Err(_) => out.stale_failed += 1,
            },
            Some(_) => {}
            None => out.tmp_unreadable += 1,
        }
    }
    out.future = before.backups.iter().filter(|(s, _)| s.secs() > now.secs()).count();
    if only_if_due {
        let newest = newest_past(&before.stamps(), now);
        if !due(newest, now, prefs.interval_min).is_due() {
            out.newest = newest;
            return Ok(());
        }
    }

    let path: PathBuf = dir.join(file_name(stem, now));
    write(&path)?;
    let meta = std::fs::metadata(&path).map_err(|_| ("write", "the backup was not written".to_string()))?;
    if !meta.is_file() {
        return Err(("write", "the backup was not written".to_string()));
    }
    out.written = Some(now);
    out.newest = Some(now);
    out.bytes = meta.len();

    let after = list(dir, stem).map_err(|e| ("list", e.to_string()))?;
    let stamps = after.stamps();
    let doomed = to_delete(&stamps, now, prefs);
    for s in &doomed {
        // The backup just written is the newest dated up to now: never doomed.
        debug_assert!(*s != now);
        match std::fs::remove_file(dir.join(file_name(stem, *s))) {
            Ok(()) => out.removed += 1,
            Err(_) => out.remove_failed += 1,
        }
    }
    out.kept = stamps.len() - out.removed;
    Ok(())
}

/// What a purge did. `failed` files are still on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PurgeReport {
    pub removed: usize,
    pub failed: usize,
}

fn remove_all(dir: &Path, names: impl IntoIterator<Item = String>) -> PurgeReport {
    let mut report = PurgeReport::default();
    for name in names {
        match std::fs::remove_file(dir.join(&name)) {
            Ok(()) => report.removed += 1,
            Err(_) => report.failed += 1,
        }
    }
    report
}

/// This note's backups and 2.6.0 files in `dir` (not the temporary files).
pub fn count_note(dir: &Path, stem: &str) -> std::io::Result<usize> {
    let l = list(dir, stem)?;
    Ok(l.backups.len() + l.legacy.len())
}

/// Delete every file of this note in `dir`: its backups, its 2.6.0 files and
/// their temporary files; nothing else. Used after a password change.
pub fn purge_note(dir: &Path, stem: &str) -> std::io::Result<PurgeReport> {
    let l = list(dir, stem)?;
    let names = l
        .backups
        .iter()
        .map(|(s, _)| file_name(stem, *s))
        .chain(l.legacy)
        .chain(l.tmps.into_iter().map(|(n, _)| n));
    Ok(remove_all(dir, names))
}

/// Delete this note's files of the 2.6.0 format only.
pub fn purge_legacy(dir: &Path, stem: &str) -> std::io::Result<PurgeReport> {
    Ok(remove_all(dir, list(dir, stem)?.legacy))
}

#[cfg(test)]
mod tests;
