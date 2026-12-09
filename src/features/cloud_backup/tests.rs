// Tests of the cloud backup folder (docs/SPEC.md §10g, acceptance tests 1–4
// and the setting checks of 5).

use super::*;
use std::fs;
use std::time::{Duration, UNIX_EPOCH};

const DAY: u64 = 24 * 3600;
const STEM: &str = "LockNote-perso";

fn date(y: i32, m: u32, d: u32) -> LocalDate {
    LocalDate::new(y, m, d).expect("valid test date")
}

/// The tests read write times as UTC dates: independent of the machine.
fn utc_date(t: SystemTime) -> Option<LocalDate> {
    let secs = t.duration_since(UNIX_EPOCH).ok()?.as_secs();
    Some(LocalDate::from_days((secs / DAY) as i64))
}

/// Noon UTC of `d`, as a write time.
fn noon(d: LocalDate) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(d.days() as u64 * DAY + DAY / 2)
}

fn temp_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ln-cloudbackup-{}-{}", tag, std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

/// A file with `content`, last written at `when`.
fn put_at(dir: &Path, name: &str, content: &[u8], when: SystemTime) {
    let path = dir.join(name);
    fs::write(&path, content).unwrap();
    fs::File::options().write(true).open(&path).unwrap().set_modified(when).unwrap();
}

fn names_in(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

/// A writer standing for `write_backup_file`: temporary file, then rename
/// over the final path. Counts its calls.
fn writer<'a>(content: &'a [u8], calls: &'a std::cell::Cell<u32>) -> impl FnOnce(&Path) -> Result<usize, StoreError> + 'a {
    move |path: &Path| {
        calls.set(calls.get() + 1);
        let tmp = path.with_extension("lnbak.999.tmp");
        fs::write(&tmp, content).map_err(|e| ("write", e.to_string()))?;
        fs::rename(&tmp, path).map_err(|e| ("rename", e.to_string()))?;
        Ok(content.len())
    }
}

// --- 1. Names and slots ---------------------------------------------------

#[test]
fn the_23_names_of_a_note() {
    let names = all_names(STEM);
    assert_eq!(names.len(), 23);
    assert_eq!(names[0], "LockNote-perso-daily-1-mon.lnbak");
    assert_eq!(names[6], "LockNote-perso-daily-7-sun.lnbak");
    assert_eq!(names[7], "LockNote-perso-weekly-1.lnbak");
    assert_eq!(names[10], "LockNote-perso-weekly-4.lnbak");
    assert_eq!(names[11], "LockNote-perso-monthly-01.lnbak");
    assert_eq!(names[22], "LockNote-perso-monthly-12.lnbak");
    let mut unique = names.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), 23, "every name is different");
}

#[test]
fn the_stem_is_the_exe_name_without_its_extension() {
    assert_eq!(stem_of(Path::new(r"Y:\notes\LockNote-perso.exe")).as_deref(), Some("LockNote-perso"));
    assert_eq!(stem_of(Path::new(r"C:\a b\Mes notes.exe")).as_deref(), Some("Mes notes"));
    assert_eq!(stem_of(Path::new(r"C:\")), None);
}

#[test]
fn day_counts_round_trip_and_known_weekdays() {
    assert_eq!(date(1970, 1, 1).days(), 0);
    assert_eq!(date(1970, 1, 1).weekday(), 4, "a Thursday");
    assert_eq!(date(2026, 12, 9).weekday(), 3, "a Wednesday");
    assert_eq!(date(2024, 2, 29).weekday(), 4);
    for days in [-800_000i64, -1, 0, 1, 19_000, 20_796, 2_000_000] {
        assert_eq!(LocalDate::from_days(days).days(), days);
    }
    assert_eq!(LocalDate::new(2026, 2, 29), None);
    assert_eq!(LocalDate::new(2026, 13, 1), None);
    assert_eq!(LocalDate::new(2026, 4, 31), None);
}

#[test]
fn a_date_gives_its_daily_weekly_and_monthly_slot() {
    let wed = date(2026, 12, 9);
    assert_eq!(Slot::of(Kind::Daily, wed).label(), "daily-3-wed");
    assert_eq!(Slot::of(Kind::Monthly, wed).label(), "monthly-12");
    // Monday 1970-01-05 starts week 0, slot 1.
    assert_eq!(Slot::of(Kind::Weekly, date(1970, 1, 5)).index, 1);
    assert_eq!(Slot::of(Kind::Weekly, date(1970, 1, 11)).index, 1, "Sunday, same week");
    assert_eq!(Slot::of(Kind::Weekly, date(1970, 1, 12)).index, 2);
}

#[test]
fn sunday_to_monday_changes_the_daily_and_the_weekly_slot() {
    let sun = date(2026, 12, 13);
    let mon = date(2026, 12, 14);
    assert_eq!(Slot::of(Kind::Daily, sun).label(), "daily-7-sun");
    assert_eq!(Slot::of(Kind::Daily, mon).label(), "daily-1-mon");
    assert_ne!(Slot::of(Kind::Weekly, sun), Slot::of(Kind::Weekly, mon));
}

#[test]
fn weekly_slots_cycle_every_four_weeks_across_years() {
    // Every Monday from 2020 to 2030: the slot follows 1,2,3,4,1,… with no
    // early reuse at a year change (ISO week 53 included).
    let mut d = date(2020, 1, 6);
    assert_eq!(d.weekday(), 1);
    let mut prev = Slot::of(Kind::Weekly, d).index;
    while d.year < 2031 {
        d = LocalDate::from_days(d.days() + 7);
        let idx = Slot::of(Kind::Weekly, d).index;
        assert_eq!(idx, prev % 4 + 1, "at {:?}", d);
        prev = idx;
    }
}

#[test]
fn december_to_january_changes_the_monthly_slot() {
    assert_eq!(Slot::of(Kind::Monthly, date(2026, 12, 31)).label(), "monthly-12");
    assert_eq!(Slot::of(Kind::Monthly, date(2027, 1, 1)).label(), "monthly-01");
    assert!(!same_period(Kind::Monthly, date(2026, 1, 15), date(2027, 1, 15)), "same month, other year");
}

#[test]
fn day_names_never_depend_on_the_language() {
    let labels: Vec<String> = (1..=7).map(|i| Slot { kind: Kind::Daily, index: i }.label()).collect();
    assert_eq!(labels, ["daily-1-mon", "daily-2-tue", "daily-3-wed", "daily-4-thu", "daily-5-fri", "daily-6-sat", "daily-7-sun"]);
}

// --- 2. Due rule ----------------------------------------------------------

#[test]
fn the_due_rule() {
    let today = date(2026, 12, 9);
    assert_eq!(due(Kind::Daily, today, None), Due::Absent);
    assert_eq!(due(Kind::Daily, today, Some(Some(today))), Due::Fresh);
    assert_eq!(due(Kind::Daily, today, Some(Some(date(2026, 12, 8)))), Due::Stale);
    // Monday of the same week: weekly fresh, daily stale.
    assert_eq!(due(Kind::Weekly, today, Some(Some(date(2026, 12, 7)))), Due::Fresh);
    assert_eq!(due(Kind::Weekly, today, Some(Some(date(2026, 12, 6)))), Due::Stale, "Sunday before");
    assert_eq!(due(Kind::Monthly, today, Some(Some(date(2026, 12, 1)))), Due::Fresh);
    assert_eq!(due(Kind::Monthly, today, Some(Some(date(2026, 11, 30)))), Due::Stale);
    assert_eq!(due(Kind::Daily, today, Some(Some(date(2026, 12, 10)))), Due::Future);
    assert_eq!(due(Kind::Monthly, today, Some(Some(date(2027, 1, 1)))), Due::Future);
    assert_eq!(due(Kind::Daily, today, Some(None)), Due::Unreadable);
    assert!(Due::Future.is_due() && Due::Unreadable.is_due() && Due::Absent.is_due() && Due::Stale.is_due());
    assert!(!Due::Fresh.is_due());
}

// --- 3. Store -------------------------------------------------------------

#[test]
fn a_first_backup_writes_the_daily_once_and_copies_it_to_the_weekly_and_monthly() {
    let dir = temp_dir("first");
    let today = date(2026, 12, 9);
    let calls = std::cell::Cell::new(0);
    let out = store(&dir, STEM, today, false, &utc_date, 0, writer(b"BACKUP-1", &calls)).into_result().unwrap();
    assert_eq!(calls.get(), 1, "one encryption only");
    assert_eq!(out.daily, Some(Slot::of(Kind::Daily, today)));
    assert_eq!(out.copies, vec![Slot::of(Kind::Weekly, today), Slot::of(Kind::Monthly, today)]);
    assert_eq!(out.bytes, 8);
    let weekly = file_name(STEM, Slot::of(Kind::Weekly, today));
    assert_eq!(fs::read(dir.join(weekly)).unwrap(), b"BACKUP-1");
    assert_eq!(fs::read(dir.join(file_name(STEM, Slot::of(Kind::Monthly, today)))).unwrap(), b"BACKUP-1");
    assert_eq!(names_in(&dir).len(), 3, "{:?}", names_in(&dir));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn nothing_is_written_when_every_slot_of_today_is_fresh() {
    let dir = temp_dir("fresh");
    let today = date(2026, 12, 9);
    for kind in Kind::ALL {
        put_at(&dir, &file_name(STEM, Slot::of(kind, today)), b"OLD", noon(today));
    }
    let calls = std::cell::Cell::new(0);
    let out = store(&dir, STEM, today, false, &utc_date, 0, writer(b"NEW", &calls)).into_result().unwrap();
    assert_eq!(calls.get(), 0);
    assert!(!out.wrote_anything());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_stale_slot_is_replaced_and_fresh_ones_are_kept() {
    let dir = temp_dir("stale");
    let today = date(2026, 12, 9);
    let daily = file_name(STEM, Slot::of(Kind::Daily, today));
    let weekly = file_name(STEM, Slot::of(Kind::Weekly, today));
    let monthly = file_name(STEM, Slot::of(Kind::Monthly, today));
    put_at(&dir, &daily, b"LAST-WEEK", noon(date(2026, 12, 2)));
    put_at(&dir, &weekly, b"MONDAY", noon(date(2026, 12, 7)));
    put_at(&dir, &monthly, b"LAST-YEAR", noon(date(2025, 12, 20)));
    let calls = std::cell::Cell::new(0);
    let out = store(&dir, STEM, today, false, &utc_date, 0, writer(b"TODAY", &calls)).into_result().unwrap();
    assert_eq!(calls.get(), 1);
    assert_eq!(out.copies, vec![Slot::of(Kind::Monthly, today)]);
    assert_eq!(fs::read(dir.join(&daily)).unwrap(), b"TODAY");
    assert_eq!(fs::read(dir.join(&weekly)).unwrap(), b"MONDAY", "fresh this week: kept");
    assert_eq!(fs::read(dir.join(&monthly)).unwrap(), b"TODAY", "same month of another year: replaced");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_due_weekly_is_copied_from_todays_daily_without_encrypting_again() {
    // The daily slot was written today but the weekly copy failed then: the
    // next save copies it, with no new encryption.
    let dir = temp_dir("retry-copy");
    let today = date(2026, 12, 9);
    let daily = file_name(STEM, Slot::of(Kind::Daily, today));
    put_at(&dir, &daily, b"TODAY", noon(today));
    put_at(&dir, &file_name(STEM, Slot::of(Kind::Monthly, today)), b"M", noon(today));
    let calls = std::cell::Cell::new(0);
    let out = store(&dir, STEM, today, false, &utc_date, 0, writer(b"NEW", &calls)).into_result().unwrap();
    assert_eq!(calls.get(), 0);
    assert_eq!(out.daily, None);
    assert_eq!(out.copies, vec![Slot::of(Kind::Weekly, today)]);
    assert_eq!(fs::read(dir.join(file_name(STEM, Slot::of(Kind::Weekly, today)))).unwrap(), b"TODAY");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn back_up_now_rewrites_a_fresh_daily_slot() {
    let dir = temp_dir("force");
    let today = date(2026, 12, 9);
    for kind in Kind::ALL {
        put_at(&dir, &file_name(STEM, Slot::of(kind, today)), b"MORNING", noon(today));
    }
    let calls = std::cell::Cell::new(0);
    let out = store(&dir, STEM, today, true, &utc_date, 0, writer(b"EVENING", &calls)).into_result().unwrap();
    assert_eq!(calls.get(), 1);
    assert_eq!(out.daily, Some(Slot::of(Kind::Daily, today)));
    assert!(out.copies.is_empty(), "weekly and monthly are fresh");
    assert_eq!(fs::read(dir.join(file_name(STEM, Slot::of(Kind::Daily, today)))).unwrap(), b"EVENING");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_slot_dated_in_the_future_is_rewritten_and_counted() {
    let dir = temp_dir("future");
    let today = date(2026, 12, 9);
    put_at(&dir, &file_name(STEM, Slot::of(Kind::Daily, today)), b"FUTURE", noon(date(2027, 3, 1)));
    let calls = std::cell::Cell::new(0);
    let out = store(&dir, STEM, today, false, &utc_date, 0, writer(b"NOW", &calls)).into_result().unwrap();
    assert_eq!(out.future, 1);
    assert_eq!(calls.get(), 1);
    assert_eq!(fs::read(dir.join(file_name(STEM, Slot::of(Kind::Daily, today)))).unwrap(), b"NOW");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_write_copies_nothing_and_keeps_the_old_files() {
    let dir = temp_dir("failwrite");
    let today = date(2026, 12, 9);
    let daily = file_name(STEM, Slot::of(Kind::Daily, today));
    let monthly = file_name(STEM, Slot::of(Kind::Monthly, today));
    put_at(&dir, &daily, b"OLD-DAILY", noon(date(2026, 12, 2)));
    put_at(&dir, &monthly, b"OLD-MONTHLY", noon(date(2025, 12, 2)));
    let err = store(&dir, STEM, today, false, &utc_date, 0, |_p: &Path| Err(("verify", "mismatch".to_string()))).into_result().unwrap_err();
    assert_eq!(err.0, "verify");
    assert_eq!(fs::read(dir.join(&daily)).unwrap(), b"OLD-DAILY");
    assert_eq!(fs::read(dir.join(&monthly)).unwrap(), b"OLD-MONTHLY");
    assert!(!dir.join(file_name(STEM, Slot::of(Kind::Weekly, today))).exists());
    assert_eq!(names_in(&dir).len(), 2, "no temporary file left: {:?}", names_in(&dir));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_writer_that_leaves_no_file_is_an_error() {
    let dir = temp_dir("nofile");
    let err = store(&dir, STEM, date(2026, 12, 9), false, &utc_date, 0, |_p: &Path| Ok(0)).into_result().unwrap_err();
    assert_eq!(err.0, "write");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_copy_stops_with_the_copy_stage_and_leaves_no_temporary_file() {
    let dir = temp_dir("failcopy");
    let today = date(2026, 12, 9);
    // A directory under the weekly name: the rename over it fails.
    fs::create_dir_all(dir.join(file_name(STEM, Slot::of(Kind::Weekly, today)))).unwrap();
    let calls = std::cell::Cell::new(0);
    let err = store(&dir, STEM, today, false, &utc_date, 0, writer(b"TODAY", &calls)).into_result().unwrap_err();
    assert_eq!(err.0, "copy");
    assert!(dir.join(file_name(STEM, Slot::of(Kind::Daily, today))).is_file(), "the daily slot is written");
    assert!(names_in(&dir).iter().all(|n| !n.ends_with(".tmp")), "{:?}", names_in(&dir));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_missing_folder_is_the_dir_stage() {
    let dir = std::env::temp_dir().join(format!("ln-cloudbackup-missing-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let calls = std::cell::Cell::new(0);
    let err = store(&dir, STEM, date(2026, 12, 9), false, &utc_date, 0, writer(b"X", &calls)).into_result().unwrap_err();
    assert_eq!(err.0, "dir");
    assert_eq!(calls.get(), 0);
    assert!(!dir.exists(), "the folder is never created");
}

#[test]
fn foreign_files_and_another_notes_files_are_never_touched() {
    let dir = temp_dir("foreign");
    let today = date(2026, 12, 9);
    let other = file_name("Other", Slot::of(Kind::Daily, today));
    put_at(&dir, &other, b"OTHER", noon(date(2026, 12, 2)));
    put_at(&dir, "photo.jpg", b"JPG", noon(date(2020, 1, 1)));
    put_at(&dir, "LockNote-perso-daily-3-wed.lnbak.bak", b"B", noon(date(2020, 1, 1)));
    let calls = std::cell::Cell::new(0);
    store(&dir, STEM, today, false, &utc_date, 10 * DAY, writer(b"MINE", &calls)).into_result().unwrap();
    assert_eq!(fs::read(dir.join(&other)).unwrap(), b"OTHER");
    assert_eq!(fs::read(dir.join("photo.jpg")).unwrap(), b"JPG");
    assert!(dir.join("LockNote-perso-daily-3-wed.lnbak.bak").exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn stale_temporary_files_are_removed_and_fresh_ones_kept() {
    let dir = temp_dir("tmps");
    let today = date(2026, 12, 9);
    let now = 1_800_000_000u64;
    let old = format!("{}.4242.tmp", file_name(STEM, Slot { kind: Kind::Monthly, index: 3 }));
    let fresh = format!("{}.4243.tmp", file_name(STEM, Slot { kind: Kind::Weekly, index: 2 }));
    let foreign = format!("{}.4244.tmp", file_name("Other", Slot { kind: Kind::Weekly, index: 2 }));
    put_at(&dir, &old, b"T", UNIX_EPOCH + Duration::from_secs(now - 2 * STALE_TMP_SECS));
    put_at(&dir, &fresh, b"T", UNIX_EPOCH + Duration::from_secs(now - 60));
    put_at(&dir, &foreign, b"T", UNIX_EPOCH + Duration::from_secs(now - 10 * STALE_TMP_SECS));
    for kind in Kind::ALL {
        put_at(&dir, &file_name(STEM, Slot::of(kind, today)), b"F", noon(today));
    }
    let calls = std::cell::Cell::new(0);
    let out = store(&dir, STEM, today, false, &utc_date, now, writer(b"X", &calls)).into_result().unwrap();
    assert_eq!(out.stale_removed, 1);
    assert!(!dir.join(&old).exists());
    assert!(dir.join(&fresh).exists());
    assert!(dir.join(&foreign).exists(), "another note's temporary file");
    let _ = fs::remove_dir_all(&dir);
}

// --- 4. Purge after a password change -------------------------------------

#[test]
fn the_purge_removes_only_this_notes_names() {
    let dir = temp_dir("purge");
    let t = noon(date(2026, 12, 9));
    for name in all_names(STEM) {
        put_at(&dir, &name, b"M", t);
    }
    put_at(&dir, &format!("{}.77.tmp", file_name(STEM, Slot { kind: Kind::Daily, index: 1 })), b"T", t);
    for name in all_names("Other").into_iter().take(3) {
        put_at(&dir, &name, b"O", t);
    }
    put_at(&dir, "notes.txt", b"N", t);
    assert_eq!(files_of(&dir, STEM).len(), 23);
    let report = purge_note(&dir, STEM).unwrap();
    assert_eq!(report, PurgeReport { removed: 24, failed: 0 });
    assert_eq!(files_of(&dir, STEM).len(), 0);
    assert_eq!(names_in(&dir).len(), 4, "{:?}", names_in(&dir));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_newest_file_of_each_kind() {
    let dir = temp_dir("newest");
    let a = noon(date(2026, 12, 1));
    let b = noon(date(2026, 12, 8));
    put_at(&dir, &file_name(STEM, Slot { kind: Kind::Daily, index: 2 }), b"x", a);
    put_at(&dir, &file_name(STEM, Slot { kind: Kind::Daily, index: 5 }), b"x", b);
    put_at(&dir, &file_name(STEM, Slot { kind: Kind::Monthly, index: 12 }), b"x", a);
    put_at(&dir, &file_name("Other", Slot { kind: Kind::Weekly, index: 1 }), b"x", b);
    assert_eq!(newest(&dir, STEM), [Some(b), None, Some(a)]);
    let _ = fs::remove_dir_all(&dir);
}

// --- 5. Setting value -----------------------------------------------------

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

// --- Failures keep their warnings, temporary files, restore (test 6) ------

#[test]
fn the_warnings_found_before_a_failure_are_kept() {
    let dir = temp_dir("warn-fail");
    let today = date(2026, 12, 9);
    put_at(&dir, &file_name(STEM, Slot::of(Kind::Daily, today)), b"FUTURE", noon(date(2027, 3, 1)));
    let stored = store(&dir, STEM, today, false, &utc_date, 0, |_p: &Path| Err(("encode", "boom".to_string())));
    assert_eq!(stored.result, Err(("encode", "boom".to_string())));
    assert_eq!(stored.outcome.future, 1);
    assert_eq!(stored.outcome.daily, None);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_temporary_file_dated_in_the_future_is_kept() {
    let dir = temp_dir("tmp-future");
    let today = date(2026, 12, 9);
    let now = 1_800_000_000u64;
    let tmp = format!("{}.4245.tmp", file_name(STEM, Slot { kind: Kind::Daily, index: 1 }));
    put_at(&dir, &tmp, b"T", UNIX_EPOCH + Duration::from_secs(now + 10 * STALE_TMP_SECS));
    let calls = std::cell::Cell::new(0);
    let out = store(&dir, STEM, today, false, &utc_date, now, writer(b"X", &calls)).into_result().unwrap();
    assert_eq!(out.stale_removed, 0);
    assert!(dir.join(&tmp).exists());
    let _ = fs::remove_dir_all(&dir);
}

/// Acceptance test 6: what the cloud backup writes, and copies, restores
/// through the full backup reader with the note password.
#[test]
fn a_cloud_backup_file_restores_through_the_full_backup_reader() {
    use crate::features::backup;
    let dir = temp_dir("restore");
    let today = date(2026, 12, 9);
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
    let bytes = backup::encode(&note, "note-password", (8, 1, 1)).unwrap();
    let out = store(&dir, STEM, today, false, &utc_date, 0, |path: &Path| {
        fs::write(path, &bytes).map_err(|e| ("write", e.to_string()))?;
        Ok(bytes.len())
    })
    .into_result()
    .unwrap();
    assert_eq!(out.copies.len(), 2);
    for kind in Kind::ALL {
        let file = fs::read(dir.join(file_name(STEM, Slot::of(kind, today)))).unwrap();
        let back = backup::decode(&file, "note-password").unwrap();
        assert_eq!(back.tabs.len(), 1);
        assert_eq!(back.tabs[0].content.as_str(), "cloud body");
        assert!(backup::decode(&file, "wrong").is_err());
    }
    let _ = fs::remove_dir_all(&dir);
}
