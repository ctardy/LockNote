// Tests of the cloud backup folder (docs/SPEC.md §10g): names, due rule,
// retention, store, purges, setting checks and the restore of a file.

use super::*;
use std::fs;
use std::time::{Duration, UNIX_EPOCH};

const STEM: &str = "LockNote-perso";

fn date(y: i32, m: u32, d: u32) -> LocalDate {
    LocalDate::new(y, m, d).expect("valid test date")
}

fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> Stamp {
    Stamp::new(date(y, mo, d), h, mi, s).expect("valid test time")
}

fn prefs(interval_min: u32, keep: u32, daily_days: u32) -> Prefs {
    Prefs { interval_min, keep, daily_days }
}

fn temp_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ln-cloudbackup-{}-{}", tag, std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn put(dir: &Path, name: &str, content: &[u8]) {
    fs::write(dir.join(name), content).unwrap();
}

/// A file with `content`, last written at `unix` seconds.
fn put_at(dir: &Path, name: &str, content: &[u8], unix: u64) {
    let path = dir.join(name);
    fs::write(&path, content).unwrap();
    fs::File::options().write(true).open(&path).unwrap().set_modified(UNIX_EPOCH + Duration::from_secs(unix)).unwrap();
}

fn names_in(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

/// A writer standing for the real one: temporary file, then rename over the
/// final path. Counts its calls.
fn writer<'a>(content: &'a [u8], calls: &'a std::cell::Cell<u32>) -> impl FnOnce(&Path) -> Result<usize, StoreError> + 'a {
    move |path: &Path| {
        calls.set(calls.get() + 1);
        let tmp = path.with_extension("lnbak.999.tmp");
        fs::write(&tmp, content).map_err(|e| ("write", e.to_string()))?;
        fs::rename(&tmp, path).map_err(|e| ("rename", e.to_string()))?;
        Ok(content.len())
    }
}

// --- 1. Names ---------------------------------------------------------------

#[test]
fn a_backup_is_named_after_the_note_and_its_local_date_and_time() {
    let s = at(2026, 12, 9, 14, 32, 5);
    assert_eq!(s.label(), "2026-12-09_14-32-05");
    assert_eq!(file_name(STEM, s), "LockNote-perso-2026-12-09_14-32-05.lnbak");
    assert_eq!(parse_name(STEM, "LockNote-perso-2026-12-09_14-32-05.lnbak"), Some(s));
}

#[test]
fn only_this_notes_well_formed_names_are_read_as_its_backups() {
    let ok = "LockNote-perso-2026-12-09_14-32-05.lnbak";
    assert!(parse_name(STEM, ok).is_some());
    for other in [
        // Another note, one whose name starts like this one, or this one's
        // name inside another's.
        "Other-2026-12-09_14-32-05.lnbak",
        "LockNote-perso2-2026-12-09_14-32-05.lnbak",
        "LockNote-2026-12-09_14-32-05.lnbak",
        // Not a backup of this format.
        "LockNote-perso-daily-3-wed.lnbak",
        "LockNote-perso-2026-12-09_14-32-05.lnbak.bak",
        "LockNote-perso-2026-12-09_14-32-05.lnbak.4242.tmp",
        "LockNote-perso-2026-12-09_14-32.lnbak",
        "LockNote-perso-2026-12-09 14-32-05.lnbak",
        "LockNote-perso-2026-12-9_14-32-05.lnbak",
        "LockNote-perso-+026-12-09_14-32-05.lnbak",
        // Impossible dates and times.
        "LockNote-perso-2026-02-30_14-32-05.lnbak",
        "LockNote-perso-2026-12-09_24-00-00.lnbak",
        "LockNote-perso-2026-12-09_14-60-00.lnbak",
        "LockNote-perso-2026-12-09_14-32-60.lnbak",
    ] {
        assert_eq!(parse_name(STEM, other), None, "{other}");
    }
    assert_eq!(parse_name("LockNote", "LockNote-perso-2026-12-09_14-32-05.lnbak"), None);
}

#[test]
fn the_names_sort_like_the_times() {
    let a = file_name(STEM, at(2026, 12, 9, 9, 59, 59));
    let b = file_name(STEM, at(2026, 12, 9, 10, 0, 0));
    let c = file_name(STEM, at(2027, 1, 1, 0, 0, 0));
    assert!(a < b && b < c);
    assert!(at(2026, 12, 9, 9, 59, 59).secs() + 1 == at(2026, 12, 9, 10, 0, 0).secs());
}

#[test]
fn the_names_of_the_previous_format_are_known_for_the_cleanup() {
    let legacy = legacy_names(STEM);
    assert_eq!(legacy.len(), 23);
    assert!(legacy.contains(&"LockNote-perso-daily-1-mon.lnbak".to_string()));
    assert!(legacy.contains(&"LockNote-perso-daily-7-sun.lnbak".to_string()));
    assert!(legacy.contains(&"LockNote-perso-weekly-4.lnbak".to_string()));
    assert!(legacy.contains(&"LockNote-perso-monthly-01.lnbak".to_string()));
    assert!(legacy.contains(&"LockNote-perso-monthly-12.lnbak".to_string()));
}

#[test]
fn the_stem_is_the_exe_name_without_its_extension() {
    assert_eq!(stem_of(Path::new(r"Y:\notes\LockNote-perso.exe")).as_deref(), Some("LockNote-perso"));
    assert_eq!(stem_of(Path::new(r"C:\a b\Mes notes.exe")).as_deref(), Some("Mes notes"));
    assert_eq!(stem_of(Path::new(r"C:\")), None);
}

#[test]
fn day_counts_round_trip() {
    assert_eq!(date(1970, 1, 1).days(), 0);
    for days in [-800_000i64, -1, 0, 1, 19_000, 20_796, 2_000_000] {
        assert_eq!(LocalDate::from_days(days).days(), days);
    }
    assert_eq!(LocalDate::new(2026, 2, 29), None);
    assert_eq!(LocalDate::new(2026, 13, 1), None);
    assert_eq!(Stamp::new(date(2026, 1, 1), 24, 0, 0), None);
}

// --- 2. Settings ------------------------------------------------------------

#[test]
fn the_settings_default_to_10_minutes_15_backups_and_7_days() {
    assert_eq!(Prefs::default(), prefs(10, 15, 7));
}

#[test]
fn settings_out_of_range_are_brought_back_into_it() {
    assert_eq!(prefs(5000, 0, 9999).clamped(), prefs(INTERVAL_MAX_MIN, KEEP_MIN, DAILY_MAX_DAYS));
    assert_eq!(prefs(0, 500, 0).clamped(), prefs(0, KEEP_MAX, 0));
    assert_eq!(prefs(30, 20, 14).clamped(), prefs(30, 20, 14));
}

// --- 3. Due rule ------------------------------------------------------------

#[test]
fn a_backup_is_due_once_the_interval_has_passed_since_the_newest() {
    let now = at(2026, 12, 9, 14, 30, 0);
    assert_eq!(due(None, now, 10), Due::NoBackup);
    assert_eq!(due(Some(at(2026, 12, 9, 14, 20, 1)), now, 10), Due::Recent);
    assert_eq!(due(Some(at(2026, 12, 9, 14, 20, 0)), now, 10), Due::Elapsed);
    assert_eq!(due(Some(at(2026, 12, 8, 23, 0, 0)), now, 10), Due::Elapsed);
    assert_eq!(due(Some(now), now, 0), Due::Elapsed, "0 = every save");
}

#[test]
fn backups_dated_in_the_future_never_hold_the_next_one() {
    let now = at(2026, 12, 9, 14, 30, 0);
    let stamps = [at(2026, 12, 9, 14, 25, 0), at(2027, 3, 1, 8, 0, 0)];
    assert_eq!(newest_past(&stamps, now), Some(at(2026, 12, 9, 14, 25, 0)));
    assert_eq!(newest_past(&[at(2027, 3, 1, 8, 0, 0)], now), None);
}

// --- 4. Retention -----------------------------------------------------------

#[test]
fn only_the_newest_are_kept_when_there_is_no_daily_history() {
    let now = at(2026, 12, 9, 18, 0, 0);
    let stamps: Vec<Stamp> = (0..20).map(|i| at(2026, 12, 9, 9, i * 2, 0)).collect();
    let doomed = to_delete(&stamps, now, &prefs(0, 15, 0));
    assert_eq!(doomed, stamps[..5].to_vec(), "the five oldest");
}

#[test]
fn the_daily_history_keeps_the_newest_of_each_of_the_last_days() {
    let now = at(2026, 12, 9, 18, 0, 0);
    // Two backups a day from December 1st to 9th.
    let mut stamps = Vec::new();
    for d in 1..=9 {
        stamps.push(at(2026, 12, d, 9, 0, 0));
        stamps.push(at(2026, 12, d, 17, 0, 0));
    }
    let doomed = to_delete(&stamps, now, &prefs(10, 3, 7));
    let kept: Vec<Stamp> = stamps.iter().copied().filter(|s| !doomed.contains(s)).collect();
    // The 3 newest (9th 17:00, 9th 9:00, 8th 17:00), then 17:00 of the 7th
    // back to the 3rd: today counts as the first of the 7 days.
    let mut expected = vec![at(2026, 12, 9, 9, 0, 0), at(2026, 12, 9, 17, 0, 0)];
    for d in 3..=8 {
        expected.push(at(2026, 12, d, 17, 0, 0));
    }
    expected.sort();
    assert_eq!(kept, expected);
}

#[test]
fn a_backup_dated_in_the_future_is_neither_deleted_nor_counted() {
    let now = at(2026, 12, 9, 18, 0, 0);
    let future = at(2027, 6, 1, 0, 0, 0);
    let stamps = vec![at(2026, 12, 9, 10, 0, 0), at(2026, 12, 9, 11, 0, 0), future];
    let doomed = to_delete(&stamps, now, &prefs(0, 1, 0));
    assert_eq!(doomed, vec![at(2026, 12, 9, 10, 0, 0)]);
}

#[test]
fn nothing_is_deleted_while_there_are_fewer_than_the_number_to_keep() {
    let now = at(2026, 12, 9, 18, 0, 0);
    let stamps: Vec<Stamp> = (0..15).map(|i| at(2026, 12, 9, 9, i, 0)).collect();
    assert!(to_delete(&stamps, now, &prefs(0, 15, 0)).is_empty());
}

// --- 5. Store ---------------------------------------------------------------

#[test]
fn a_backup_is_written_under_its_time_and_the_oldest_beyond_the_settings_are_deleted() {
    let dir = temp_dir("store");
    for i in 0..15 {
        put(&dir, &file_name(STEM, at(2026, 12, 9, 9, i, 0)), b"OLD");
    }
    let now = at(2026, 12, 9, 18, 0, 0);
    let calls = std::cell::Cell::new(0);
    let out = store(&dir, STEM, now, 0, &prefs(0, 15, 0), false, writer(b"NEW-BACKUP", &calls)).into_result().unwrap();
    assert_eq!(calls.get(), 1);
    assert_eq!(out.written, Some(now));
    assert_eq!(out.bytes, 10);
    assert_eq!((out.kept, out.removed, out.remove_failed), (15, 1, 0));
    assert_eq!(fs::read(dir.join(file_name(STEM, now))).unwrap(), b"NEW-BACKUP");
    assert!(!dir.join(file_name(STEM, at(2026, 12, 9, 9, 0, 0))).exists(), "the oldest went");
    assert_eq!(names_in(&dir).len(), 15);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn foreign_files_older_formats_and_other_notes_are_never_deleted_by_the_rotation() {
    let dir = temp_dir("foreign");
    put(&dir, &file_name("Other", at(2020, 1, 1, 0, 0, 0)), b"OTHER");
    put(&dir, "LockNote-perso-daily-3-wed.lnbak", b"LEGACY");
    put(&dir, "photo.jpg", b"JPG");
    put(&dir, &file_name(STEM, at(2020, 1, 1, 0, 0, 0)), b"MINE-OLD");
    let calls = std::cell::Cell::new(0);
    let out = store(&dir, STEM, at(2026, 12, 9, 18, 0, 0), 0, &prefs(0, 1, 0), false, writer(b"X", &calls)).into_result().unwrap();
    assert_eq!(out.removed, 1, "only this note's old backup");
    for kept in [file_name("Other", at(2020, 1, 1, 0, 0, 0)), "LockNote-perso-daily-3-wed.lnbak".into(), "photo.jpg".into()] {
        assert!(dir.join(&kept).exists(), "{kept}");
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_write_deletes_nothing() {
    let dir = temp_dir("failwrite");
    for i in 0..5 {
        put(&dir, &file_name(STEM, at(2026, 12, 9, 9, i, 0)), b"OLD");
    }
    let stored = store(&dir, STEM, at(2026, 12, 9, 18, 0, 0), 0, &prefs(0, 1, 0), false, |_p: &Path| {
        Err(("verify", "mismatch".to_string()))
    });
    assert_eq!(stored.result, Err(("verify", "mismatch".to_string())));
    assert_eq!(stored.outcome.removed, 0);
    assert_eq!(names_in(&dir).len(), 5);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_writer_that_leaves_no_file_is_an_error() {
    let dir = temp_dir("nofile");
    let err = store(&dir, STEM, at(2026, 12, 9, 18, 0, 0), 0, &Prefs::default(), false, |_p: &Path| Ok(0))
        .into_result()
        .unwrap_err();
    assert_eq!(err.0, "write");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_automatic_backup_writes_nothing_while_the_newest_is_recent() {
    let dir = temp_dir("only-if-due");
    put(&dir, &file_name(STEM, at(2026, 12, 9, 17, 55, 0)), b"RECENT");
    let calls = std::cell::Cell::new(0);
    let out = store(&dir, STEM, at(2026, 12, 9, 18, 0, 0), 0, &prefs(10, 15, 7), true, writer(b"X", &calls)).into_result().unwrap();
    assert_eq!(calls.get(), 0);
    assert_eq!((out.written, out.newest), (None, Some(at(2026, 12, 9, 17, 55, 0))));
    let out = store(&dir, STEM, at(2026, 12, 9, 18, 5, 0), 0, &prefs(10, 15, 7), true, writer(b"X", &calls)).into_result().unwrap();
    assert_eq!(calls.get(), 1, "due once the interval has passed");
    assert_eq!(out.newest, Some(at(2026, 12, 9, 18, 5, 0)));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_missing_folder_is_the_dir_stage_and_is_never_created() {
    let dir = std::env::temp_dir().join(format!("ln-cloudbackup-missing-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let calls = std::cell::Cell::new(0);
    let err = store(&dir, STEM, at(2026, 12, 9, 18, 0, 0), 0, &Prefs::default(), false, writer(b"X", &calls))
        .into_result()
        .unwrap_err();
    assert_eq!(err.0, "dir");
    assert_eq!(calls.get(), 0);
    assert!(!dir.exists());
}

#[test]
fn a_directory_under_a_backup_name_is_not_one_of_the_backups() {
    let dir = temp_dir("dirname");
    fs::create_dir_all(dir.join(file_name(STEM, at(2026, 12, 9, 9, 0, 0)))).unwrap();
    put(&dir, &file_name(STEM, at(2026, 12, 9, 9, 1, 0)), b"OLD");
    let calls = std::cell::Cell::new(0);
    let out = store(&dir, STEM, at(2026, 12, 9, 18, 0, 0), 0, &prefs(0, 1, 0), false, writer(b"X", &calls)).into_result().unwrap();
    assert_eq!((out.removed, out.remove_failed), (1, 0));
    assert!(dir.join(file_name(STEM, at(2026, 12, 9, 9, 0, 0))).is_dir());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_backup_that_cannot_be_deleted_is_counted_and_the_new_one_still_succeeds() {
    let dir = temp_dir("undeletable");
    use std::os::windows::fs::OpenOptionsExt;
    let old = dir.join(file_name(STEM, at(2026, 12, 9, 9, 0, 0)));
    put(&dir, &file_name(STEM, at(2026, 12, 9, 9, 0, 0)), b"OLD");
    // Held open without sharing the delete right (a sync client reading it).
    let held = fs::OpenOptions::new().read(true).share_mode(0).open(&old).unwrap();
    let calls = std::cell::Cell::new(0);
    let out = store(&dir, STEM, at(2026, 12, 9, 18, 0, 0), 0, &prefs(0, 1, 0), false, writer(b"X", &calls)).into_result().unwrap();
    assert_eq!((out.removed, out.remove_failed), (0, 1));
    assert_eq!(out.kept, 2, "the one left is still there");
    assert!(dir.join(file_name(STEM, at(2026, 12, 9, 18, 0, 0))).is_file());
    drop(held);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn backups_dated_in_the_future_are_counted_for_a_warning() {
    let dir = temp_dir("future");
    put(&dir, &file_name(STEM, at(2027, 6, 1, 0, 0, 0)), b"FUTURE");
    let calls = std::cell::Cell::new(0);
    let out = store(&dir, STEM, at(2026, 12, 9, 18, 0, 0), 0, &prefs(0, 1, 0), false, writer(b"X", &calls)).into_result().unwrap();
    assert_eq!(out.future, 1);
    assert_eq!(out.removed, 0);
    assert!(dir.join(file_name(STEM, at(2027, 6, 1, 0, 0, 0))).exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn stale_temporary_files_of_this_note_are_removed_and_fresh_ones_kept() {
    let dir = temp_dir("tmps");
    let now_unix = 1_800_000_000u64;
    let old = format!("{}.4242.tmp", file_name(STEM, at(2026, 12, 9, 9, 0, 0)));
    let old_legacy = "LockNote-perso-weekly-2.lnbak.4241.tmp".to_string();
    let fresh = format!("{}.4243.tmp", file_name(STEM, at(2026, 12, 9, 9, 1, 0)));
    let future = format!("{}.4245.tmp", file_name(STEM, at(2026, 12, 9, 9, 2, 0)));
    let foreign = format!("{}.4244.tmp", file_name("Other", at(2026, 12, 9, 9, 0, 0)));
    put_at(&dir, &old, b"T", now_unix - 2 * STALE_TMP_SECS);
    put_at(&dir, &old_legacy, b"T", now_unix - 2 * STALE_TMP_SECS);
    put_at(&dir, &fresh, b"T", now_unix - 60);
    put_at(&dir, &future, b"T", now_unix + 10 * STALE_TMP_SECS);
    put_at(&dir, &foreign, b"T", now_unix - 10 * STALE_TMP_SECS);
    let calls = std::cell::Cell::new(0);
    let out = store(&dir, STEM, at(2026, 12, 9, 18, 0, 0), now_unix, &Prefs::default(), false, writer(b"X", &calls))
        .into_result()
        .unwrap();
    assert_eq!(out.stale_removed, 2);
    assert!(!dir.join(&old).exists() && !dir.join(&old_legacy).exists());
    assert!(dir.join(&fresh).exists() && dir.join(&future).exists());
    assert!(dir.join(&foreign).exists(), "another note's temporary file");
    let _ = fs::remove_dir_all(&dir);
}

// --- 6. Listing and purges --------------------------------------------------

#[test]
fn the_listing_gives_this_notes_backups_sizes_and_older_format_files() {
    let dir = temp_dir("list");
    put(&dir, &file_name(STEM, at(2026, 12, 9, 10, 0, 0)), b"12345");
    put(&dir, &file_name(STEM, at(2026, 12, 8, 10, 0, 0)), b"123");
    put(&dir, "LockNote-perso-monthly-12.lnbak", b"L");
    put(&dir, &file_name("Other", at(2026, 12, 9, 10, 0, 0)), b"O");
    let l = list(&dir, STEM).unwrap();
    assert_eq!(l.stamps(), vec![at(2026, 12, 8, 10, 0, 0), at(2026, 12, 9, 10, 0, 0)]);
    assert_eq!(l.total_bytes(), 8);
    assert_eq!(l.legacy, vec!["LockNote-perso-monthly-12.lnbak".to_string()]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_purge_after_a_password_change_removes_every_file_of_this_note_only() {
    let dir = temp_dir("purge");
    for i in 0..4 {
        put(&dir, &file_name(STEM, at(2026, 12, 9, 9, i, 0)), b"M");
    }
    put(&dir, "LockNote-perso-daily-1-mon.lnbak", b"L");
    put(&dir, &format!("{}.77.tmp", file_name(STEM, at(2026, 12, 9, 9, 9, 0))), b"T");
    put(&dir, &file_name("Other", at(2026, 12, 9, 9, 0, 0)), b"O");
    put(&dir, "notes.txt", b"N");
    assert_eq!(count_note(&dir, STEM).unwrap(), 5);
    assert_eq!(purge_note(&dir, STEM).unwrap(), PurgeReport { removed: 6, failed: 0 });
    assert_eq!(names_in(&dir), vec![file_name("Other", at(2026, 12, 9, 9, 0, 0)), "notes.txt".to_string()]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_cleanup_of_the_previous_format_removes_only_its_files() {
    let dir = temp_dir("legacy");
    put(&dir, "LockNote-perso-daily-1-mon.lnbak", b"L");
    put(&dir, "LockNote-perso-weekly-3.lnbak", b"L");
    put(&dir, &file_name(STEM, at(2026, 12, 9, 9, 0, 0)), b"NEW");
    put(&dir, "Other-daily-1-mon.lnbak", b"O");
    assert_eq!(purge_legacy(&dir, STEM).unwrap(), PurgeReport { removed: 2, failed: 0 });
    assert_eq!(names_in(&dir), vec![file_name(STEM, at(2026, 12, 9, 9, 0, 0)), "Other-daily-1-mon.lnbak".to_string()]);
    let _ = fs::remove_dir_all(&dir);
}

// --- 7. Setting value -------------------------------------------------------

#[test]
fn the_folder_setting_refuses_what_cannot_be_stored_or_used() {
    let dir = temp_dir("setting");
    let ok = dir.to_string_lossy().into_owned();
    assert_eq!(check_dir_value(&ok), Ok(()));
    assert_eq!(check_dir_value(""), Err(DirRefusal::NotAbsolute));
    assert_eq!(check_dir_value(r"relative\folder"), Err(DirRefusal::NotAbsolute));
    assert_eq!(check_dir_value(r"\no-drive"), Err(DirRefusal::NotAbsolute));
    for bad in ["[", "]", "\n", "\r", "\0"] {
        assert_eq!(check_dir_value(&format!("{}{}", ok, bad)), Err(DirRefusal::ForbiddenChar), "{:?}", bad);
    }
    assert_eq!(check_dir_value(&format!("{}\\missing", ok)), Err(DirRefusal::NotADirectory));
    let file = dir.join("file.txt");
    fs::write(&file, b"x").unwrap();
    assert_eq!(check_dir_value(&file.to_string_lossy()), Err(DirRefusal::NotADirectory));
    let _ = fs::remove_dir_all(&dir);
}

// --- 8. Restore -------------------------------------------------------------

/// What the cloud backup writes restores through the full backup reader
/// with the note password, and through the real writer (encrypt, verify,
/// rename).
#[test]
fn a_cloud_backup_file_restores_through_the_full_backup_reader() {
    use crate::features::backup;
    let dir = temp_dir("restore");
    let note = backup::Backup {
        settings: crate::settings::Settings::default(),
        tabs: vec![crate::features::tabs::NoteTab::with_content("Main", "cloud body", None)],
        snapshots: Vec::new(),
        prompts: Vec::new(),
        secrets: Vec::new(),
        attachments: Vec::new(),
        created_unix: 1_800_000_000,
        app_version: "test".to_string(),
    };
    let now = at(2026, 12, 9, 18, 0, 0);
    let out = store(&dir, STEM, now, 0, &Prefs::default(), false, |path: &Path| {
        backup::write_file(&note, "note-password", (8, 1, 1), path)
    })
    .into_result()
    .unwrap();
    let file = fs::read(dir.join(file_name(STEM, now))).unwrap();
    assert_eq!(out.bytes, file.len() as u64);
    let back = backup::decode(&file, "note-password").unwrap();
    assert_eq!(back.tabs[0].content.as_str(), "cloud body");
    assert!(backup::decode(&file, "wrong").is_err());
    assert_eq!(names_in(&dir).len(), 1, "no temporary file left");
    let _ = fs::remove_dir_all(&dir);
}
